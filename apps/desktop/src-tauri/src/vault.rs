use aes_gcm::aead::{Aead, KeyInit, Payload};
use aes_gcm::{Aes256Gcm, Nonce};
use argon2::{Algorithm, Argon2, Params, Version};
use rand::RngCore;
use rusqlite::{Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::sync::Mutex;
use thiserror::Error;
use uuid::Uuid;
use zeroize::Zeroizing;

use crate::db;

const KEYRING_SERVICE: &str = "com.myagent.desktop";
const KEYRING_ACCOUNT_PREFIX: &str = "vault_master_encryption_key_v1";
const MEK_WRAP_AAD: &[u8] = b"myagent:vault:mek:v1";
const MIN_MASTER_PASSWORD_LEN: usize = 8;

fn keyring_account_for(vault_id: &str) -> String {
    format!("{KEYRING_ACCOUNT_PREFIX}:{vault_id}")
}

const ALLOWED_ENTRY_TYPES: &[&str] = &[
    "api_key",
    "oauth_token",
    "smtp_imap",
    "cloud_storage",
    "website_login",
];

#[derive(Debug, Error)]
pub enum VaultError {
    #[error("Vault is locked")]
    Locked,
    #[error("Invalid vault input: {0}")]
    InvalidInput(String),
    #[error("Vault entry not found: {0}")]
    NotFound(String),
    #[error("Authentication failed: invalid master password or verification rejected")]
    AuthFailed,
    #[error("Vault state changed while operation was in progress; please retry")]
    StateChanged,
    #[error("Master encryption key is unavailable in OS keychain while encrypted entries exist")]
    KeyUnavailable,
    #[error("Windows Hello is not available on this device")]
    WindowsHelloUnavailable,
    #[error("OS keychain error: {0}")]
    KeyStore(String),
    #[error("Cryptography error: {0}")]
    Crypto(String),
    #[error("Database error: {0}")]
    Database(String),
}

impl From<rusqlite::Error> for VaultError {
    fn from(value: rusqlite::Error) -> Self {
        Self::Database(value.to_string())
    }
}

impl From<db::DbError> for VaultError {
    fn from(value: db::DbError) -> Self {
        Self::Database(value.to_string())
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct VaultEntrySummary {
    pub id: String,
    pub handle: String,
    pub entry_type: String,
    pub name: String,
    pub service_url: Option<String>,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct VaultStatus {
    pub locked: bool,
    pub protection_mode: String,
    pub entry_count: i64,
    pub windows_hello_available: bool,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VaultEntryInput {
    pub entry_type: String,
    pub name: String,
    pub service_url: Option<String>,
    pub secrets: BTreeMap<String, String>,
}

/// Abstract OS-native key store (Windows Credential Manager / DPAPI, macOS Keychain, Linux Secret Service).
pub trait KeyStore: Send + Sync {
    fn load_mek(&self, vault_id: &str) -> Result<Option<Zeroizing<[u8; 32]>>, VaultError>;
    fn save_mek(&self, vault_id: &str, mek: &[u8; 32]) -> Result<(), VaultError>;
    fn delete_mek(&self, vault_id: &str) -> Result<(), VaultError>;
}

/// Production key store backed by the host OS credential manager (`keyring`).
pub struct OsKeyringStore;

impl KeyStore for OsKeyringStore {
    fn load_mek(&self, vault_id: &str) -> Result<Option<Zeroizing<[u8; 32]>>, VaultError> {
        let account = keyring_account_for(vault_id);
        let entry = keyring::Entry::new(KEYRING_SERVICE, &account)
            .map_err(|e| VaultError::KeyStore(e.to_string()))?;
        match entry.get_password() {
            Ok(raw_encoded) => {
                // Wrap immediately so the hex MEK string is zeroized on all return and error paths.
                let encoded = Zeroizing::new(raw_encoded);
                let raw = Zeroizing::new(
                    hex::decode(encoded.trim())
                        .map_err(|e| VaultError::KeyStore(format!("corrupt MEK hex: {e}")))?,
                );
                if raw.len() != 32 {
                    return Err(VaultError::KeyStore("invalid MEK byte length".to_string()));
                }
                let mut key = Zeroizing::new([0u8; 32]);
                key.copy_from_slice(&raw);
                Ok(Some(key))
            }
            Err(keyring::Error::NoEntry) => Ok(None),
            Err(err) => Err(VaultError::KeyStore(err.to_string())),
        }
    }

    fn save_mek(&self, vault_id: &str, mek: &[u8; 32]) -> Result<(), VaultError> {
        let account = keyring_account_for(vault_id);
        let entry = keyring::Entry::new(KEYRING_SERVICE, &account)
            .map_err(|e| VaultError::KeyStore(e.to_string()))?;
        let encoded = Zeroizing::new(hex::encode(mek));
        entry
            .set_password(&encoded)
            .map_err(|e| VaultError::KeyStore(e.to_string()))
    }

    fn delete_mek(&self, vault_id: &str) -> Result<(), VaultError> {
        let account = keyring_account_for(vault_id);
        let entry = keyring::Entry::new(KEYRING_SERVICE, &account)
            .map_err(|e| VaultError::KeyStore(e.to_string()))?;
        match entry.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(err) => Err(VaultError::KeyStore(err.to_string())),
        }
    }
}

/// Abstract biometric/OS user consent verifier (Windows Hello on Windows).
pub trait ConsentVerifier: Send + Sync {
    fn is_available(&self) -> bool;
    fn verify(&self, message: &str) -> Result<bool, VaultError>;
}

/// Production verifier using Windows Hello (`UserConsentVerifier`) on Windows.
pub struct WindowsHelloVerifier;

impl ConsentVerifier for WindowsHelloVerifier {
    fn is_available(&self) -> bool {
        #[cfg(target_os = "windows")]
        {
            check_windows_hello_available()
        }
        #[cfg(not(target_os = "windows"))]
        {
            false
        }
    }

    fn verify(&self, message: &str) -> Result<bool, VaultError> {
        #[cfg(target_os = "windows")]
        {
            verify_windows_hello_consent(message)
        }
        #[cfg(not(target_os = "windows"))]
        {
            let _ = message;
            Err(VaultError::WindowsHelloUnavailable)
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct VaultMeta {
    vault_id: String,
    protection_mode: String,
    kdf_salt: Option<Vec<u8>>,
    wrapped_mek_nonce: Option<Vec<u8>>,
    wrapped_mek: Option<Vec<u8>>,
}

struct VaultMemoryState {
    mek: Option<Zeroizing<[u8; 32]>>,
    /// Monotonically incremented on every lock or protection-mode mutation so
    /// in-flight unlocks or consent prompts cannot publish stale state.
    generation: u64,
    /// Set if startup or rollback could not delete a leftover OS keychain copy
    /// while `master_password` mode was persisted in SQLite.
    reconciliation_pending: bool,
}

/// Encrypted local Credential Vault holding an in-memory `Zeroizing` Master Encryption Key
/// while unlocked and persisting AES-256-GCM ciphertexts in SQLite.
///
/// Lock ordering invariant: whenever both `db_conn` and `self.state` must be held together,
/// always acquire `db_conn` FIRST and `self.state` SECOND.
pub struct CredentialVault {
    key_store: Box<dyn KeyStore>,
    consent_verifier: Box<dyn ConsentVerifier>,
    state: Mutex<VaultMemoryState>,
    windows_hello_available: bool,
}

impl CredentialVault {
    /// Initializes the vault using the host OS keychain and Windows Hello verifier.
    /// Reconciles any leftover OS keychain key when `master_password` mode is persisted.
    /// If OS keychain access is temporarily unavailable at startup, starts safely locked
    /// instead of panicking the desktop application.
    pub fn initialize_resilient(conn: &Connection) -> Self {
        let key_store: Box<dyn KeyStore> = Box::new(OsKeyringStore);
        let consent_verifier: Box<dyn ConsentVerifier> = Box::new(WindowsHelloVerifier);
        let windows_hello_available = consent_verifier.is_available();

        let mut reconciliation_pending = false;
        let initial_mek = match load_vault_meta(conn) {
            Ok(meta) if meta.protection_mode == "os_keychain" => {
                match load_or_bootstrap_os_mek(conn, &meta.vault_id, key_store.as_ref()) {
                    Ok(mek) => Some(mek),
                    Err(err) => {
                        eprintln!("[myagent] warning: vault starting locked: {err}");
                        None
                    }
                }
            }
            Ok(meta) if meta.protection_mode == "master_password" => {
                if let Err(err) = key_store.delete_mek(&meta.vault_id) {
                    eprintln!(
                        "[myagent] warning: failed to purge leftover OS keychain MEK during startup reconciliation: {err}"
                    );
                    reconciliation_pending = true;
                }
                None
            }
            _ => None,
        };

        Self {
            key_store,
            consent_verifier,
            state: Mutex::new(VaultMemoryState {
                mek: initial_mek,
                generation: 0,
                reconciliation_pending,
            }),
            windows_hello_available,
        }
    }

    #[cfg(test)]
    pub fn initialize_with(
        conn: &Connection,
        key_store: Box<dyn KeyStore>,
        consent_verifier: Box<dyn ConsentVerifier>,
    ) -> Result<Self, VaultError> {
        let windows_hello_available = consent_verifier.is_available();
        let meta = load_vault_meta(conn)?;

        let initial_mek = match meta.protection_mode.as_str() {
            "os_keychain" => Some(load_or_bootstrap_os_mek(
                conn,
                &meta.vault_id,
                key_store.as_ref(),
            )?),
            "master_password" => {
                // Startup reconciliation: guarantee no unwrapped OS keychain copy remains
                // before reporting master_password protection as active.
                key_store.delete_mek(&meta.vault_id)?;
                None
            }
            "windows_hello" => None,
            other => {
                return Err(VaultError::Database(format!(
                    "unknown vault protection_mode: {other}"
                )));
            }
        };

        Ok(Self {
            key_store,
            consent_verifier,
            state: Mutex::new(VaultMemoryState {
                mek: initial_mek,
                generation: 0,
                reconciliation_pending: false,
            }),
            windows_hello_available,
        })
    }

    pub fn status(&self, conn: &Connection) -> Result<VaultStatus, VaultError> {
        let meta = load_vault_meta(conn)?;
        self.ensure_reconciled(&meta)?;
        let entry_count = count_entries(conn)?;
        let locked = self
            .state
            .lock()
            .map_err(|e| VaultError::Crypto(e.to_string()))?
            .mek
            .is_none();

        Ok(VaultStatus {
            locked,
            protection_mode: meta.protection_mode,
            entry_count,
            windows_hello_available: self.windows_hello_available,
        })
    }

    pub fn lock(&self, conn: &Connection) -> Result<(), VaultError> {
        {
            let mut guard = self
                .state
                .lock()
                .map_err(|e| VaultError::Crypto(e.to_string()))?;
            guard.mek = None;
            guard.generation = guard.generation.wrapping_add(1);
        }
        db::record_audit_log(conn, "user", "vault.lock", None, "ok", None)?;
        Ok(())
    }

    /// Unlocks the vault without holding the SQLite connection mutex during blocking
    /// Argon2id derivation or interactive Windows Hello verification.
    /// Re-verifies generation and persisted metadata before publishing the key so a
    /// concurrent `lock_vault` or protection-mode change invalidates stale unlocks.
    pub fn unlock_shared(
        &self,
        db_conn: &Mutex<Connection>,
        master_password: Option<&str>,
    ) -> Result<VaultStatus, VaultError> {
        let (meta, start_generation) = {
            let conn = db_conn
                .lock()
                .map_err(|e| VaultError::Database(e.to_string()))?;
            let meta = load_vault_meta(&conn)?;
            self.ensure_reconciled(&meta)?;
            let gen = self
                .state
                .lock()
                .map_err(|e| VaultError::Crypto(e.to_string()))?
                .generation;
            (meta, gen)
        };

        let candidate_mek = match meta.protection_mode.as_str() {
            "os_keychain" => None,
            "windows_hello" => {
                if !self.consent_verifier.is_available() {
                    if let Ok(conn) = db_conn.lock() {
                        let _ = db::record_audit_log(
                            &conn,
                            "user",
                            "vault.unlock",
                            None,
                            "denied",
                            Some("windows_hello_unavailable"),
                        );
                    }
                    return Err(VaultError::WindowsHelloUnavailable);
                }
                // Interactive biometric prompt runs outside db_conn lock.
                let verified = self
                    .consent_verifier
                    .verify("Unlock MyAgent Credential Vault")?;
                if !verified {
                    if let Ok(conn) = db_conn.lock() {
                        let _ = db::record_audit_log(
                            &conn,
                            "user",
                            "vault.unlock",
                            None,
                            "denied",
                            Some("windows_hello_rejected"),
                        );
                    }
                    return Err(VaultError::AuthFailed);
                }
                None
            }
            "master_password" => {
                let password = master_password.ok_or(VaultError::AuthFailed)?;
                let salt = meta
                    .kdf_salt
                    .as_deref()
                    .ok_or_else(|| VaultError::Database("missing kdf_salt".to_string()))?;
                let nonce = meta
                    .wrapped_mek_nonce
                    .as_deref()
                    .ok_or_else(|| VaultError::Database("missing wrapped_mek_nonce".to_string()))?;
                let wrapped = meta
                    .wrapped_mek
                    .as_deref()
                    .ok_or_else(|| VaultError::Database("missing wrapped_mek".to_string()))?;

                // Argon2id derivation runs outside db_conn lock.
                let wrapping_key = derive_argon2id_key(password, salt)?;
                let raw_mek = match decrypt_bytes(&wrapping_key, nonce, wrapped, MEK_WRAP_AAD) {
                    Ok(bytes) => bytes,
                    Err(_) => {
                        if let Ok(conn) = db_conn.lock() {
                            let _ = db::record_audit_log(
                                &conn,
                                "user",
                                "vault.unlock",
                                None,
                                "denied",
                                Some("invalid_master_password"),
                            );
                        }
                        return Err(VaultError::AuthFailed);
                    }
                };
                if raw_mek.len() != 32 {
                    return Err(VaultError::Crypto(
                        "invalid unwrapped MEK length".to_string(),
                    ));
                }
                let mut key = Zeroizing::new([0u8; 32]);
                key.copy_from_slice(&raw_mek);
                Some(key)
            }
            other => {
                return Err(VaultError::Database(format!(
                    "unknown protection_mode: {other}"
                )));
            }
        };

        // Reacquire db_conn first, then state lock, and confirm nothing invalidated this attempt.
        let conn = db_conn
            .lock()
            .map_err(|e| VaultError::Database(e.to_string()))?;
        let current_meta = load_vault_meta(&conn)?;
        {
            let mut guard = self
                .state
                .lock()
                .map_err(|e| VaultError::Crypto(e.to_string()))?;
            if guard.generation != start_generation || current_meta != meta {
                drop(guard);
                let _ = db::record_audit_log(
                    &conn,
                    "user",
                    "vault.unlock",
                    None,
                    "denied",
                    Some("stale_unlock_invalidated"),
                );
                return Err(VaultError::StateChanged);
            }
            let unlocked_mek = match candidate_mek {
                Some(key) => key,
                None => load_or_bootstrap_os_mek(
                    &conn,
                    &current_meta.vault_id,
                    self.key_store.as_ref(),
                )?,
            };
            guard.mek = Some(unlocked_mek);
        }

        db::record_audit_log(
            &conn,
            "user",
            "vault.unlock",
            None,
            "ok",
            Some(&current_meta.protection_mode),
        )?;
        self.status(&conn)
    }

    /// Toggles Windows Hello without holding the SQLite connection mutex during interactive consent.
    /// Requires the vault to be unlocked for both enabling and disabling, and revalidates
    /// generation + protection mode under locks before touching OS keychain or SQLite.
    pub fn set_windows_hello_shared(
        &self,
        db_conn: &Mutex<Connection>,
        enabled: bool,
    ) -> Result<VaultStatus, VaultError> {
        let (initial_meta, start_generation) = {
            let conn = db_conn
                .lock()
                .map_err(|e| VaultError::Database(e.to_string()))?;
            let meta = load_vault_meta(&conn)?;
            self.ensure_reconciled(&meta)?;
            let guard = self
                .state
                .lock()
                .map_err(|e| VaultError::Crypto(e.to_string()))?;
            if guard.mek.is_none() {
                return Err(VaultError::Locked);
            }
            if meta.protection_mode == "master_password" {
                return Err(VaultError::InvalidInput(
                    "disable master password before changing Windows Hello mode".to_string(),
                ));
            }
            (meta, guard.generation)
        };

        if enabled {
            if !self.consent_verifier.is_available() {
                return Err(VaultError::WindowsHelloUnavailable);
            }
            let verified = self
                .consent_verifier
                .verify("Enable Windows Hello for MyAgent Credential Vault")?;
            if !verified {
                if let Ok(conn) = db_conn.lock() {
                    let _ = db::record_audit_log(
                        &conn,
                        "user",
                        "vault.set_windows_hello",
                        None,
                        "denied",
                        Some("verification_rejected"),
                    );
                }
                return Err(VaultError::AuthFailed);
            }
        }

        let target_mode = if enabled {
            "windows_hello"
        } else {
            "os_keychain"
        };

        let mut conn = db_conn
            .lock()
            .map_err(|e| VaultError::Database(e.to_string()))?;
        let current_meta = load_vault_meta(&conn)?;
        {
            let mut guard = self
                .state
                .lock()
                .map_err(|e| VaultError::Crypto(e.to_string()))?;
            if guard.generation != start_generation || current_meta != initial_meta {
                return Err(VaultError::StateChanged);
            }
            if current_meta.protection_mode == "master_password" {
                return Err(VaultError::InvalidInput(
                    "disable master password before changing Windows Hello mode".to_string(),
                ));
            }
            let mek = copy_mek(&guard.mek)?;

            let had_existing_key = self.key_store.load_mek(&current_meta.vault_id)?.is_some();
            self.key_store.save_mek(&current_meta.vault_id, &mek)?;

            let db_result = with_full_sync(&mut conn, |conn| {
                let tx = conn.transaction()?;
                tx.execute(
                    "UPDATE vault_meta SET protection_mode = ?1, updated_at = datetime('now') WHERE id = 1",
                    [target_mode],
                )?;
                db::record_audit_log(
                    &tx,
                    "user",
                    "vault.set_windows_hello",
                    None,
                    "ok",
                    Some(target_mode),
                )?;
                tx.commit()?;
                Ok(())
            });
            if let Err(err) = db_result {
                if !had_existing_key {
                    let _ = self.key_store.delete_mek(&current_meta.vault_id);
                }
                return Err(err);
            }

            guard.generation = guard.generation.wrapping_add(1);
        }

        self.status(&conn)
    }

    pub fn unlock(
        &self,
        conn: &Connection,
        master_password: Option<&str>,
    ) -> Result<VaultStatus, VaultError> {
        let meta = load_vault_meta(conn)?;
        self.ensure_reconciled(&meta)?;
        let start_generation = self
            .state
            .lock()
            .map_err(|e| VaultError::Crypto(e.to_string()))?
            .generation;

        let candidate_mek = match meta.protection_mode.as_str() {
            "os_keychain" => None,
            "windows_hello" => {
                if !self.consent_verifier.is_available() {
                    db::record_audit_log(
                        conn,
                        "user",
                        "vault.unlock",
                        None,
                        "denied",
                        Some("windows_hello_unavailable"),
                    )?;
                    return Err(VaultError::WindowsHelloUnavailable);
                }
                let verified = self
                    .consent_verifier
                    .verify("Unlock MyAgent Credential Vault")?;
                if !verified {
                    db::record_audit_log(
                        conn,
                        "user",
                        "vault.unlock",
                        None,
                        "denied",
                        Some("windows_hello_rejected"),
                    )?;
                    return Err(VaultError::AuthFailed);
                }
                None
            }
            "master_password" => {
                let password = master_password.ok_or(VaultError::AuthFailed)?;
                let salt = meta
                    .kdf_salt
                    .as_deref()
                    .ok_or_else(|| VaultError::Database("missing kdf_salt".to_string()))?;
                let nonce = meta
                    .wrapped_mek_nonce
                    .as_deref()
                    .ok_or_else(|| VaultError::Database("missing wrapped_mek_nonce".to_string()))?;
                let wrapped = meta
                    .wrapped_mek
                    .as_deref()
                    .ok_or_else(|| VaultError::Database("missing wrapped_mek".to_string()))?;

                let wrapping_key = derive_argon2id_key(password, salt)?;
                let raw_mek = match decrypt_bytes(&wrapping_key, nonce, wrapped, MEK_WRAP_AAD) {
                    Ok(bytes) => bytes,
                    Err(_) => {
                        db::record_audit_log(
                            conn,
                            "user",
                            "vault.unlock",
                            None,
                            "denied",
                            Some("invalid_master_password"),
                        )?;
                        return Err(VaultError::AuthFailed);
                    }
                };
                if raw_mek.len() != 32 {
                    return Err(VaultError::Crypto(
                        "invalid unwrapped MEK length".to_string(),
                    ));
                }
                let mut key = Zeroizing::new([0u8; 32]);
                key.copy_from_slice(&raw_mek);
                Some(key)
            }
            other => {
                return Err(VaultError::Database(format!(
                    "unknown protection_mode: {other}"
                )));
            }
        };

        let current_meta = load_vault_meta(conn)?;
        {
            let mut guard = self
                .state
                .lock()
                .map_err(|e| VaultError::Crypto(e.to_string()))?;
            if guard.generation != start_generation || current_meta != meta {
                drop(guard);
                let _ = db::record_audit_log(
                    conn,
                    "user",
                    "vault.unlock",
                    None,
                    "denied",
                    Some("stale_unlock_invalidated"),
                );
                return Err(VaultError::StateChanged);
            }
            let unlocked_mek = match candidate_mek {
                Some(key) => key,
                None => {
                    load_or_bootstrap_os_mek(conn, &current_meta.vault_id, self.key_store.as_ref())?
                }
            };
            guard.mek = Some(unlocked_mek);
        }

        db::record_audit_log(
            conn,
            "user",
            "vault.unlock",
            None,
            "ok",
            Some(&current_meta.protection_mode),
        )?;
        self.status(conn)
    }

    /// Enables or rotates Argon2id master-password protection, durably persisting the wrapped MEK
    /// with `PRAGMA synchronous = FULL` before removing the unwrapped MEK from OS keychain, and
    /// rolling back SQLite if OS keychain deletion fails.
    pub fn set_master_password(
        &self,
        conn: &mut Connection,
        new_password: &str,
        current_password: Option<&str>,
    ) -> Result<VaultStatus, VaultError> {
        if new_password.chars().count() < MIN_MASTER_PASSWORD_LEN {
            return Err(VaultError::InvalidInput(format!(
                "master password must be at least {MIN_MASTER_PASSWORD_LEN} characters"
            )));
        }

        let prev_meta = load_vault_meta(conn)?;
        if prev_meta.protection_mode == "master_password" {
            // Re-verify current password before rotation.
            let _ = self.unlock(conn, current_password)?;
        }

        let mek = self.current_mek_copy()?;
        let mut salt = [0u8; 16];
        rand::thread_rng().fill_bytes(&mut salt);
        let wrapping_key = derive_argon2id_key(new_password, &salt)?;
        let (nonce, wrapped_mek) = encrypt_bytes(&wrapping_key, &*mek, MEK_WRAP_AAD)?;

        with_full_sync(conn, |conn| {
            let tx = conn.transaction()?;
            tx.execute(
                "UPDATE vault_meta
                 SET protection_mode = 'master_password',
                     kdf_salt = ?1,
                     wrapped_mek_nonce = ?2,
                     wrapped_mek = ?3,
                     updated_at = datetime('now')
                 WHERE id = 1",
                rusqlite::params![salt.as_slice(), nonce.as_slice(), wrapped_mek.as_slice()],
            )?;
            db::record_audit_log(&tx, "user", "vault.set_master_password", None, "ok", None)?;
            tx.commit()?;
            Ok(())
        })?;

        // Invalidate any in-flight unlocks started against the prior protection metadata.
        {
            let mut guard = self
                .state
                .lock()
                .map_err(|e| VaultError::Crypto(e.to_string()))?;
            guard.generation = guard.generation.wrapping_add(1);
        }

        // Remove unwrapped MEK from OS keychain now that SQLite durably holds the wrapped copy.
        if let Err(del_err) = self.key_store.delete_mek(&prev_meta.vault_id) {
            let rollback_result = with_full_sync(conn, |conn| {
                let tx = conn.transaction()?;
                tx.execute(
                    "UPDATE vault_meta
                     SET protection_mode = ?1,
                         kdf_salt = ?2,
                         wrapped_mek_nonce = ?3,
                         wrapped_mek = ?4,
                         updated_at = datetime('now')
                     WHERE id = 1",
                    rusqlite::params![
                        &prev_meta.protection_mode,
                        prev_meta.kdf_salt.as_deref(),
                        prev_meta.wrapped_mek_nonce.as_deref(),
                        prev_meta.wrapped_mek.as_deref()
                    ],
                )?;
                db::record_audit_log(
                    &tx,
                    "user",
                    "vault.set_master_password",
                    None,
                    "rollback",
                    Some("keychain_delete_failed"),
                )?;
                tx.commit()?;
                Ok(())
            });

            if let Ok(mut guard) = self.state.lock() {
                guard.generation = guard.generation.wrapping_add(1);
                if rollback_result.is_err() {
                    guard.reconciliation_pending = true;
                }
            }
            return Err(del_err);
        }

        if let Ok(mut guard) = self.state.lock() {
            guard.reconciliation_pending = false;
        }

        self.status(conn)
    }

    /// Disables master-password protection after verifying the current password, moving the MEK
    /// back to the OS native keychain and cleaning up the OS keychain copy if SQLite fails.
    pub fn disable_master_password(
        &self,
        conn: &mut Connection,
        current_password: &str,
    ) -> Result<VaultStatus, VaultError> {
        let prev_meta = load_vault_meta(conn)?;
        if prev_meta.protection_mode != "master_password" {
            return Err(VaultError::InvalidInput(
                "master password mode is not active".to_string(),
            ));
        }

        // Verify password and ensure MEK is loaded.
        let _ = self.unlock(conn, Some(current_password))?;
        let mek = self.current_mek_copy()?;

        // Persist MEK into OS keychain BEFORE clearing the wrapped copy in SQLite.
        self.key_store.save_mek(&prev_meta.vault_id, &mek)?;

        let db_result = with_full_sync(conn, |conn| {
            let tx = conn.transaction()?;
            tx.execute(
                "UPDATE vault_meta
                 SET protection_mode = 'os_keychain',
                     kdf_salt = NULL,
                     wrapped_mek_nonce = NULL,
                     wrapped_mek = NULL,
                     updated_at = datetime('now')
                 WHERE id = 1",
                [],
            )?;
            db::record_audit_log(
                &tx,
                "user",
                "vault.disable_master_password",
                None,
                "ok",
                None,
            )?;
            tx.commit()?;
            Ok(())
        });

        if let Err(err) = db_result {
            // Roll back the OS keychain write so no unwrapped copy lingers under master_password mode.
            if self.key_store.delete_mek(&prev_meta.vault_id).is_err() {
                if let Ok(mut guard) = self.state.lock() {
                    guard.reconciliation_pending = true;
                }
            }
            return Err(err);
        }

        {
            let mut guard = self
                .state
                .lock()
                .map_err(|e| VaultError::Crypto(e.to_string()))?;
            guard.reconciliation_pending = false;
            guard.generation = guard.generation.wrapping_add(1);
        }

        self.status(conn)
    }

    /// Toggles Windows Hello biometric/PIN protection (requires unlocked vault and non-master-password mode).
    pub fn set_windows_hello(
        &self,
        conn: &mut Connection,
        enabled: bool,
    ) -> Result<VaultStatus, VaultError> {
        let initial_meta = load_vault_meta(conn)?;
        self.ensure_reconciled(&initial_meta)?;
        let start_generation = {
            let guard = self
                .state
                .lock()
                .map_err(|e| VaultError::Crypto(e.to_string()))?;
            if guard.mek.is_none() {
                return Err(VaultError::Locked);
            }
            if initial_meta.protection_mode == "master_password" {
                return Err(VaultError::InvalidInput(
                    "disable master password before changing Windows Hello mode".to_string(),
                ));
            }
            guard.generation
        };

        if enabled {
            if !self.consent_verifier.is_available() {
                return Err(VaultError::WindowsHelloUnavailable);
            }
            let verified = self
                .consent_verifier
                .verify("Enable Windows Hello for MyAgent Credential Vault")?;
            if !verified {
                db::record_audit_log(
                    conn,
                    "user",
                    "vault.set_windows_hello",
                    None,
                    "denied",
                    Some("verification_rejected"),
                )?;
                return Err(VaultError::AuthFailed);
            }
        }

        let target_mode = if enabled {
            "windows_hello"
        } else {
            "os_keychain"
        };

        let current_meta = load_vault_meta(conn)?;
        {
            let mut guard = self
                .state
                .lock()
                .map_err(|e| VaultError::Crypto(e.to_string()))?;
            if guard.generation != start_generation || current_meta != initial_meta {
                return Err(VaultError::StateChanged);
            }
            if current_meta.protection_mode == "master_password" {
                return Err(VaultError::InvalidInput(
                    "disable master password before changing Windows Hello mode".to_string(),
                ));
            }
            let mek = copy_mek(&guard.mek)?;

            let had_existing_key = self.key_store.load_mek(&current_meta.vault_id)?.is_some();
            self.key_store.save_mek(&current_meta.vault_id, &mek)?;

            let db_result = with_full_sync(conn, |conn| {
                let tx = conn.transaction()?;
                tx.execute(
                    "UPDATE vault_meta SET protection_mode = ?1, updated_at = datetime('now') WHERE id = 1",
                    [target_mode],
                )?;
                db::record_audit_log(
                    &tx,
                    "user",
                    "vault.set_windows_hello",
                    None,
                    "ok",
                    Some(target_mode),
                )?;
                tx.commit()?;
                Ok(())
            });
            if let Err(err) = db_result {
                if !had_existing_key {
                    let _ = self.key_store.delete_mek(&current_meta.vault_id);
                }
                return Err(err);
            }

            guard.generation = guard.generation.wrapping_add(1);
        }

        self.status(conn)
    }

    /// Lists non-secret metadata for all vault entries. Never returns secret values.
    pub fn list_entries(&self, conn: &Connection) -> Result<Vec<VaultEntrySummary>, VaultError> {
        let mut stmt = conn.prepare(
            "SELECT id, entry_type, name, service_url, created_at, updated_at
             FROM vault_entries
             ORDER BY updated_at DESC, name ASC",
        )?;
        let rows = stmt.query_map([], |row| {
            let id: String = row.get(0)?;
            Ok(VaultEntrySummary {
                handle: format!("vault://{id}"),
                id,
                entry_type: row.get(1)?,
                name: row.get(2)?,
                service_url: row.get(3)?,
                created_at: row.get(4)?,
                updated_at: row.get(5)?,
            })
        })?;

        let mut results = Vec::new();
        for row in rows {
            results.push(row?);
        }
        Ok(results)
    }

    /// Encrypts and stores a new credential entry via AES-256-GCM.
    pub fn create_entry(
        &self,
        conn: &mut Connection,
        input: &VaultEntryInput,
    ) -> Result<VaultEntrySummary, VaultError> {
        validate_entry_input(input)?;
        let mek = self.current_mek_copy()?;

        let id = Uuid::new_v4().to_string();
        let handle = format!("vault://{id}");
        let name = input.name.trim().to_string();
        let service_url = normalize_optional_url(input.service_url.as_deref());

        let payload_json = Zeroizing::new(
            serde_json::to_vec(&input.secrets)
                .map_err(|e| VaultError::Crypto(format!("serialize secrets: {e}")))?,
        );
        let aad = build_entry_aad(&id, &input.entry_type);
        let (nonce, ciphertext) = encrypt_bytes(&mek, &payload_json, aad.as_bytes())?;

        let tx = conn.transaction()?;
        tx.execute(
            "INSERT INTO vault_entries (id, entry_type, name, service_url, nonce, ciphertext)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            rusqlite::params![
                &id,
                &input.entry_type,
                &name,
                &service_url,
                nonce.as_slice(),
                ciphertext.as_slice()
            ],
        )?;
        db::record_audit_log(
            &tx,
            "user",
            "vault.create",
            Some(&handle),
            "ok",
            Some(&input.entry_type),
        )?;
        tx.commit()?;

        load_entry_summary(conn, &id)?.ok_or(VaultError::NotFound(id))
    }

    /// Re-encrypts and updates an existing credential entry with a fresh random nonce.
    pub fn update_entry(
        &self,
        conn: &mut Connection,
        id: &str,
        input: &VaultEntryInput,
    ) -> Result<VaultEntrySummary, VaultError> {
        validate_entry_input(input)?;
        let mek = self.current_mek_copy()?;

        let handle = format!("vault://{id}");
        let name = input.name.trim().to_string();
        let service_url = normalize_optional_url(input.service_url.as_deref());

        let payload_json = Zeroizing::new(
            serde_json::to_vec(&input.secrets)
                .map_err(|e| VaultError::Crypto(format!("serialize secrets: {e}")))?,
        );
        let aad = build_entry_aad(id, &input.entry_type);
        let (nonce, ciphertext) = encrypt_bytes(&mek, &payload_json, aad.as_bytes())?;

        let tx = conn.transaction()?;
        let affected = tx.execute(
            "UPDATE vault_entries
             SET entry_type = ?1,
                 name = ?2,
                 service_url = ?3,
                 nonce = ?4,
                 ciphertext = ?5,
                 updated_at = datetime('now')
             WHERE id = ?6",
            rusqlite::params![
                &input.entry_type,
                &name,
                &service_url,
                nonce.as_slice(),
                ciphertext.as_slice(),
                id
            ],
        )?;
        if affected == 0 {
            return Err(VaultError::NotFound(id.to_string()));
        }
        db::record_audit_log(
            &tx,
            "user",
            "vault.update",
            Some(&handle),
            "ok",
            Some(&input.entry_type),
        )?;
        tx.commit()?;

        load_entry_summary(conn, id)?.ok_or_else(|| VaultError::NotFound(id.to_string()))
    }

    /// Deletes a stored credential entry and logs the event to `audit_logs`.
    /// Requires the vault to be unlocked so locked entries cannot be erased via IPC.
    pub fn delete_entry(&self, conn: &mut Connection, id: &str) -> Result<(), VaultError> {
        let _mek = self.current_mek_copy()?;
        let handle = format!("vault://{id}");
        let tx = conn.transaction()?;
        let affected = tx.execute("DELETE FROM vault_entries WHERE id = ?1", [id])?;
        if affected == 0 {
            return Err(VaultError::NotFound(id.to_string()));
        }
        db::record_audit_log(&tx, "user", "vault.delete", Some(&handle), "ok", None)?;
        tx.commit()?;
        Ok(())
    }

    /// Trusted internal resolution of a `vault://<id>` entry for native connectors (Phase 2 #7+).
    /// Always logs access to `audit_logs` and returns `Zeroizing<String>` values so decrypted
    /// buffers are wiped on both success and error paths.
    pub fn resolve_secret_map(
        &self,
        conn: &Connection,
        id: &str,
        actor: &str,
    ) -> Result<BTreeMap<String, Zeroizing<String>>, VaultError> {
        let mek = self.current_mek_copy()?;
        let handle = format!("vault://{id}");

        let row: Option<(String, Vec<u8>, Vec<u8>)> = conn
            .query_row(
                "SELECT entry_type, nonce, ciphertext FROM vault_entries WHERE id = ?1",
                [id],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .optional()?;

        let Some((entry_type, nonce, ciphertext)) = row else {
            db::record_audit_log(
                conn,
                actor,
                "vault.resolve",
                Some(&handle),
                "not_found",
                None,
            )?;
            return Err(VaultError::NotFound(id.to_string()));
        };

        let aad = build_entry_aad(id, &entry_type);
        let plaintext = match decrypt_bytes(&mek, &nonce, &ciphertext, aad.as_bytes()) {
            Ok(bytes) => bytes,
            Err(err) => {
                db::record_audit_log(conn, actor, "vault.resolve", Some(&handle), "error", None)?;
                return Err(err);
            }
        };

        let raw_secrets: BTreeMap<String, String> = serde_json::from_slice(&plaintext)
            .map_err(|e| VaultError::Crypto(format!("deserialize secrets: {e}")))?;
        let secrets: BTreeMap<String, Zeroizing<String>> = raw_secrets
            .into_iter()
            .map(|(k, v)| (k, Zeroizing::new(v)))
            .collect();

        db::record_audit_log(
            conn,
            actor,
            "vault.resolve",
            Some(&handle),
            "ok",
            Some(&entry_type),
        )?;
        Ok(secrets)
    }

    /// Trusted single-field resolution for `vault://<id>` or `vault://<id>#<field>`.
    /// Always records access in SQLite `audit_logs` and returns a `Zeroizing<String>`.
    pub fn resolve_secret_field(
        &self,
        conn: &Connection,
        id: &str,
        field: Option<&str>,
        actor: &str,
    ) -> Result<Zeroizing<String>, VaultError> {
        const PRIMARY_FIELD_PRIORITY: &[&str] = &[
            "apiKey",
            "accessToken",
            "password",
            "clientSecret",
            "refreshToken",
            "totpSeed",
        ];

        // All values in `secrets` are `Zeroizing<String>`, so both error and success paths wipe RAM.
        let mut secrets = self.resolve_secret_map(conn, id, actor)?;
        let selected_key = match field {
            Some(explicit) => {
                if secrets.contains_key(explicit) {
                    explicit.to_string()
                } else {
                    let handle = format!("vault://{id}#{explicit}");
                    let _ = db::record_audit_log(
                        conn,
                        actor,
                        "vault.resolve",
                        Some(&handle),
                        "not_found",
                        Some("missing_field"),
                    );
                    return Err(VaultError::InvalidInput(format!(
                        "secret field '{explicit}' not found in vault://{id}"
                    )));
                }
            }
            None => {
                if let Some(found) = PRIMARY_FIELD_PRIORITY
                    .iter()
                    .find(|key| secrets.contains_key(**key))
                {
                    (*found).to_string()
                } else if secrets.len() == 1 {
                    secrets.keys().next().cloned().unwrap_or_default()
                } else {
                    return Err(VaultError::InvalidInput(format!(
                        "ambiguous secret field for vault://{id}; specify vault://{id}#<field>"
                    )));
                }
            }
        };

        secrets
            .remove(&selected_key)
            .ok_or_else(|| VaultError::NotFound(id.to_string()))
    }

    /// Exports `(vault://<id>, secret_value)` pairs for sensitive fields solely to build
    /// the in-memory Aho-Corasick Secret Scrubber while the vault is unlocked.
    /// Returns an empty list when the vault is locked so no plaintext stays in RAM.
    pub fn export_scrubber_entries(
        &self,
        conn: &Connection,
    ) -> Result<Vec<(String, Zeroizing<String>)>, VaultError> {
        let mek = match self.current_mek_copy() {
            Ok(key) => key,
            Err(VaultError::Locked) => return Ok(Vec::new()),
            Err(err) => return Err(err),
        };

        let mut stmt =
            conn.prepare("SELECT id, entry_type, nonce, ciphertext FROM vault_entries")?;
        let rows = stmt.query_map([], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, Vec<u8>>(2)?,
                row.get::<_, Vec<u8>>(3)?,
            ))
        })?;

        let mut exported = Vec::new();
        for row in rows {
            let (id, entry_type, nonce, ciphertext) = row?;
            let aad = build_entry_aad(&id, &entry_type);
            let plaintext = match decrypt_bytes(&mek, &nonce, &ciphertext, aad.as_bytes()) {
                Ok(bytes) => bytes,
                Err(_) => continue,
            };
            let secrets: BTreeMap<String, String> = match serde_json::from_slice(&plaintext) {
                Ok(map) => map,
                Err(_) => continue,
            };
            let handle = format!("vault://{id}");
            for (field, raw_value) in secrets {
                let value = Zeroizing::new(raw_value);
                // Skip non-sensitive identifiers like usernames to avoid false-positive redactions.
                if field == "username" {
                    continue;
                }
                if value.len() >= 4 {
                    exported.push((handle.clone(), value));
                }
            }
        }

        Ok(exported)
    }

    fn current_mek_copy(&self) -> Result<Zeroizing<[u8; 32]>, VaultError> {
        let guard = self
            .state
            .lock()
            .map_err(|e| VaultError::Crypto(e.to_string()))?;
        copy_mek(&guard.mek)
    }

    /// Retries pending OS-keychain deletion if startup or rollback left cleanup pending while
    /// `master_password` mode is active, refusing to report protection as active until purged.
    fn ensure_reconciled(&self, meta: &VaultMeta) -> Result<(), VaultError> {
        let needs_reconcile = self
            .state
            .lock()
            .map_err(|e| VaultError::Crypto(e.to_string()))?
            .reconciliation_pending;

        if !needs_reconcile {
            return Ok(());
        }

        if meta.protection_mode == "master_password" {
            self.key_store.delete_mek(&meta.vault_id)?;
        }

        self.state
            .lock()
            .map_err(|e| VaultError::Crypto(e.to_string()))?
            .reconciliation_pending = false;
        Ok(())
    }
}

fn copy_mek(mek: &Option<Zeroizing<[u8; 32]>>) -> Result<Zeroizing<[u8; 32]>, VaultError> {
    match mek.as_ref() {
        Some(key) => {
            let mut copy = Zeroizing::new([0u8; 32]);
            copy.copy_from_slice(&**key);
            Ok(copy)
        }
        None => Err(VaultError::Locked),
    }
}

/// Temporarily upgrades WAL durability to `PRAGMA synchronous = FULL` so key-wrapping
/// and protection-mode transitions survive sudden power loss before OS keychain changes.
fn with_full_sync<T, F>(conn: &mut Connection, f: F) -> Result<T, VaultError>
where
    F: FnOnce(&mut Connection) -> Result<T, VaultError>,
{
    conn.pragma_update(None, "synchronous", "FULL")?;
    let result = f(conn);
    let _ = conn.pragma_update(None, "synchronous", "NORMAL");
    result
}

fn load_or_bootstrap_os_mek(
    conn: &Connection,
    vault_id: &str,
    key_store: &dyn KeyStore,
) -> Result<Zeroizing<[u8; 32]>, VaultError> {
    if let Some(existing) = key_store.load_mek(vault_id)? {
        return Ok(existing);
    }
    if count_entries(conn)? > 0 {
        return Err(VaultError::KeyUnavailable);
    }

    let mut fresh = Zeroizing::new([0u8; 32]);
    rand::thread_rng().fill_bytes(&mut *fresh);
    key_store.save_mek(vault_id, &fresh)?;
    Ok(fresh)
}

fn load_vault_meta(conn: &Connection) -> Result<VaultMeta, VaultError> {
    let meta = conn
        .query_row(
            "SELECT vault_id, protection_mode, kdf_salt, wrapped_mek_nonce, wrapped_mek
             FROM vault_meta
             WHERE id = 1",
            [],
            |row| {
                Ok(VaultMeta {
                    vault_id: row.get(0)?,
                    protection_mode: row.get(1)?,
                    kdf_salt: row.get(2)?,
                    wrapped_mek_nonce: row.get(3)?,
                    wrapped_mek: row.get(4)?,
                })
            },
        )
        .map_err(VaultError::from)?;

    if meta.vault_id.trim().is_empty() {
        return Err(VaultError::Database(
            "missing vault_id in vault_meta".to_string(),
        ));
    }
    Ok(meta)
}

fn count_entries(conn: &Connection) -> Result<i64, VaultError> {
    conn.query_row("SELECT COUNT(*) FROM vault_entries", [], |row| row.get(0))
        .map_err(VaultError::from)
}

fn load_entry_summary(
    conn: &Connection,
    id: &str,
) -> Result<Option<VaultEntrySummary>, VaultError> {
    conn.query_row(
        "SELECT id, entry_type, name, service_url, created_at, updated_at
         FROM vault_entries
         WHERE id = ?1",
        [id],
        |row| {
            let entry_id: String = row.get(0)?;
            Ok(VaultEntrySummary {
                handle: format!("vault://{entry_id}"),
                id: entry_id,
                entry_type: row.get(1)?,
                name: row.get(2)?,
                service_url: row.get(3)?,
                created_at: row.get(4)?,
                updated_at: row.get(5)?,
            })
        },
    )
    .optional()
    .map_err(VaultError::from)
}

fn validate_entry_input(input: &VaultEntryInput) -> Result<(), VaultError> {
    if !ALLOWED_ENTRY_TYPES.contains(&input.entry_type.as_str()) {
        return Err(VaultError::InvalidInput(format!(
            "unsupported entryType: {}",
            input.entry_type
        )));
    }
    if input.name.trim().is_empty() {
        return Err(VaultError::InvalidInput(
            "entry name cannot be empty".to_string(),
        ));
    }
    let has_non_empty_secret = input.secrets.values().any(|v| !v.trim().is_empty());
    if !has_non_empty_secret {
        return Err(VaultError::InvalidInput(
            "at least one non-empty secret value is required".to_string(),
        ));
    }
    Ok(())
}

fn normalize_optional_url(raw: Option<&str>) -> Option<String> {
    raw.map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToOwned::to_owned)
}

fn build_entry_aad(id: &str, entry_type: &str) -> String {
    format!("myagent:vault:entry:v1:{id}:{entry_type}")
}

fn derive_argon2id_key(password: &str, salt: &[u8]) -> Result<Zeroizing<[u8; 32]>, VaultError> {
    let params = Params::new(65_536, 3, 1, Some(32))
        .map_err(|e| VaultError::Crypto(format!("argon2 params: {e}")))?;
    let argon2 = Argon2::new(Algorithm::Argon2id, Version::V0x13, params);
    let mut output = Zeroizing::new([0u8; 32]);
    argon2
        .hash_password_into(password.as_bytes(), salt, &mut *output)
        .map_err(|e| VaultError::Crypto(format!("argon2id derive: {e}")))?;
    Ok(output)
}

fn encrypt_bytes(
    key: &[u8; 32],
    plaintext: &[u8],
    aad: &[u8],
) -> Result<([u8; 12], Vec<u8>), VaultError> {
    let cipher = Aes256Gcm::new_from_slice(key)
        .map_err(|e| VaultError::Crypto(format!("cipher init: {e}")))?;
    let mut nonce_bytes = [0u8; 12];
    rand::thread_rng().fill_bytes(&mut nonce_bytes);
    let nonce = Nonce::from_slice(&nonce_bytes);
    let ciphertext = cipher
        .encrypt(
            nonce,
            Payload {
                msg: plaintext,
                aad,
            },
        )
        .map_err(|e| VaultError::Crypto(format!("encrypt failed: {e}")))?;
    Ok((nonce_bytes, ciphertext))
}

fn decrypt_bytes(
    key: &[u8; 32],
    nonce_bytes: &[u8],
    ciphertext: &[u8],
    aad: &[u8],
) -> Result<Zeroizing<Vec<u8>>, VaultError> {
    if nonce_bytes.len() != 12 {
        return Err(VaultError::Crypto("invalid nonce length".to_string()));
    }
    let cipher = Aes256Gcm::new_from_slice(key)
        .map_err(|e| VaultError::Crypto(format!("cipher init: {e}")))?;
    let nonce = Nonce::from_slice(nonce_bytes);
    let plaintext = cipher
        .decrypt(
            nonce,
            Payload {
                msg: ciphertext,
                aad,
            },
        )
        .map_err(|_| VaultError::Crypto("decryption or authentication tag failed".to_string()))?;
    Ok(Zeroizing::new(plaintext))
}

#[cfg(target_os = "windows")]
fn run_powershell_with_timeout(script: &str, timeout: std::time::Duration) -> Option<String> {
    use std::io::Read;
    use std::os::windows::process::CommandExt;
    use std::process::{Command, Stdio};
    use std::time::{Duration, Instant};

    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let mut cmd = Command::new("powershell");
    cmd.args(["-NoProfile", "-NonInteractive", "-Command", script])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .creation_flags(CREATE_NO_WINDOW);

    let mut child = cmd.spawn().ok()?;
    let stdout_pipe = child.stdout.take()?;
    let reader_handle = std::thread::spawn(move || {
        let mut buf = Vec::new();
        let mut reader = stdout_pipe;
        let _ = reader.read_to_end(&mut buf);
        buf
    });

    let started = Instant::now();
    loop {
        if started.elapsed() >= timeout {
            let _ = child.kill();
            let _ = child.wait();
            let _ = reader_handle.join();
            return None;
        }
        match child.try_wait() {
            Ok(Some(status)) => {
                let bytes = reader_handle.join().ok()?;
                if !status.success() {
                    return None;
                }
                return Some(String::from_utf8_lossy(&bytes).into_owned());
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(25)),
            Err(_) => {
                let _ = child.kill();
                let _ = child.wait();
                let _ = reader_handle.join();
                return None;
            }
        }
    }
}

#[cfg(target_os = "windows")]
fn check_windows_hello_available() -> bool {
    let script = r#"
Add-Type -AssemblyName System.Runtime.WindowsRuntime
$null = [Windows.Security.Credentials.UI.UserConsentVerifier, Windows.Security.Credentials.UI, ContentType=WindowsRuntime]
$op = [Windows.Security.Credentials.UI.UserConsentVerifier]::CheckAvailabilityAsync()
$asTask = ([System.WindowsRuntimeSystemExtensions].GetMethods() | Where-Object { $_.Name -eq 'AsTask' -and $_.GetParameters().Count -eq 1 -and $_.GetParameters()[0].ParameterType.Name -eq 'IAsyncOperation`1' })[0]
$task = $asTask.MakeGenericMethod([Windows.Security.Credentials.UI.UserConsentVerifierAvailability]).Invoke($null, @($op))
$task.Wait(2000) | Out-Null
if ($task.IsCompleted) { $task.Result.ToString() }
"#;

    run_powershell_with_timeout(script, std::time::Duration::from_secs(3))
        .is_some_and(|out| out.trim() == "Available")
}

#[cfg(target_os = "windows")]
fn verify_windows_hello_consent(message: &str) -> Result<bool, VaultError> {
    let escaped_msg = message.replace('\'', "''");
    let script = format!(
        r#"
Add-Type -AssemblyName System.Runtime.WindowsRuntime
$null = [Windows.Security.Credentials.UI.UserConsentVerifier, Windows.Security.Credentials.UI, ContentType=WindowsRuntime]
$op = [Windows.Security.Credentials.UI.UserConsentVerifier]::RequestVerificationAsync('{escaped_msg}')
$asTask = ([System.WindowsRuntimeSystemExtensions].GetMethods() | Where-Object {{ $_.Name -eq 'AsTask' -and $_.GetParameters().Count -eq 1 -and $_.GetParameters()[0].ParameterType.Name -eq 'IAsyncOperation`1' }})[0]
$task = $asTask.MakeGenericMethod([Windows.Security.Credentials.UI.UserConsentVerificationResult]).Invoke($null, @($op))
$task.Wait(60000) | Out-Null
if ($task.IsCompleted) {{ $task.Result.ToString() }}
"#
    );

    Ok(
        run_powershell_with_timeout(&script, std::time::Duration::from_secs(65))
            .is_some_and(|out| out.trim() == "Verified"),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::Arc;

    type SharedMekMap = Arc<Mutex<BTreeMap<String, Zeroizing<[u8; 32]>>>>;
    type VerifyHook = Arc<Mutex<Option<Box<dyn FnMut() + Send>>>>;

    #[derive(Clone)]
    struct InMemoryKeyStore {
        keys: SharedMekMap,
        fail_delete: Arc<AtomicBool>,
    }

    impl InMemoryKeyStore {
        fn new() -> (Self, SharedMekMap, Arc<AtomicBool>) {
            let shared = Arc::new(Mutex::new(BTreeMap::new()));
            let fail_delete = Arc::new(AtomicBool::new(false));
            (
                Self {
                    keys: Arc::clone(&shared),
                    fail_delete: Arc::clone(&fail_delete),
                },
                shared,
                fail_delete,
            )
        }
    }

    impl KeyStore for InMemoryKeyStore {
        fn load_mek(&self, vault_id: &str) -> Result<Option<Zeroizing<[u8; 32]>>, VaultError> {
            let guard = self.keys.lock().unwrap();
            Ok(guard.get(vault_id).map(|k| {
                let mut copy = Zeroizing::new([0u8; 32]);
                copy.copy_from_slice(&**k);
                copy
            }))
        }

        fn save_mek(&self, vault_id: &str, mek: &[u8; 32]) -> Result<(), VaultError> {
            let mut copy = Zeroizing::new([0u8; 32]);
            copy.copy_from_slice(mek);
            self.keys.lock().unwrap().insert(vault_id.to_string(), copy);
            Ok(())
        }

        fn delete_mek(&self, vault_id: &str) -> Result<(), VaultError> {
            if self.fail_delete.load(Ordering::SeqCst) {
                return Err(VaultError::KeyStore("injected delete failure".to_string()));
            }
            self.keys.lock().unwrap().remove(vault_id);
            Ok(())
        }
    }

    struct MockConsentVerifier {
        available: bool,
        allow: Arc<AtomicBool>,
        on_verify: VerifyHook,
    }

    impl MockConsentVerifier {
        fn simple(available: bool, allow: Arc<AtomicBool>) -> Self {
            Self {
                available,
                allow,
                on_verify: Arc::new(Mutex::new(None)),
            }
        }
    }

    impl ConsentVerifier for MockConsentVerifier {
        fn is_available(&self) -> bool {
            self.available
        }

        fn verify(&self, _message: &str) -> Result<bool, VaultError> {
            let hook = self.on_verify.lock().unwrap().take();
            if let Some(mut f) = hook {
                f();
            }
            Ok(self.allow.load(Ordering::SeqCst))
        }
    }

    fn temp_db(name: &str) -> (std::path::PathBuf, Connection) {
        let dir =
            std::env::temp_dir().join(format!("myagent_vault_test_{name}_{}", Uuid::new_v4()));
        fs::create_dir_all(&dir).expect("create temp dir");
        let db_path = dir.join("myagent.db");
        let conn = db::init_database(&db_path).expect("init db");
        (dir, conn)
    }

    #[test]
    fn encrypts_all_secret_types_with_zero_plaintext_on_disk_and_logs_audit() {
        let (dir, mut conn) = temp_db("roundtrip");
        let (store, _, _) = InMemoryKeyStore::new();
        let verifier = MockConsentVerifier::simple(false, Arc::new(AtomicBool::new(false)));

        let vault = CredentialVault::initialize_with(&conn, Box::new(store), Box::new(verifier))
            .expect("vault init");

        let secret_sentinel = "  sk-myagent-ultra-secret-token-987654321  ";
        let mut secrets = BTreeMap::new();
        secrets.insert("apiKey".to_string(), secret_sentinel.to_string());

        let created = vault
            .create_entry(
                &mut conn,
                &VaultEntryInput {
                    entry_type: "api_key".to_string(),
                    name: "OpenAI Test".to_string(),
                    service_url: Some("https://api.openai.com".to_string()),
                    secrets,
                },
            )
            .expect("create entry");

        assert!(created.handle.starts_with("vault://"));

        // Verify decryption round-trip preserves whitespace verbatim
        let resolved = vault
            .resolve_secret_map(&conn, &created.id, "test-runner")
            .expect("resolve entry");
        assert_eq!(
            resolved.get("apiKey").map(|v| v.as_str()),
            Some(secret_sentinel)
        );

        // Force WAL checkpoint and scan raw database files for any plaintext leak
        let _ = conn.execute_batch("PRAGMA wal_checkpoint(TRUNCATE);");
        let db_bytes = fs::read(dir.join("myagent.db")).expect("read db file");
        assert!(
            !db_bytes
                .windows(secret_sentinel.trim().len())
                .any(|w| w == secret_sentinel.trim().as_bytes()),
            "plaintext secret leaked into SQLite database file!"
        );

        // Verify audit log recorded create + resolve without containing the secret
        let audit_count: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM audit_logs WHERE action IN ('vault.create', 'vault.resolve')",
                [],
                |row| row.get(0),
            )
            .expect("query audit count");
        assert_eq!(audit_count, 2);

        drop(conn);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn enforces_aad_integrity_against_ciphertext_swapping() {
        let (dir, mut conn) = temp_db("aad");
        let (store, _, _) = InMemoryKeyStore::new();
        let verifier = MockConsentVerifier::simple(false, Arc::new(AtomicBool::new(false)));
        let vault = CredentialVault::initialize_with(&conn, Box::new(store), Box::new(verifier))
            .expect("vault init");

        let e1 = vault
            .create_entry(
                &mut conn,
                &VaultEntryInput {
                    entry_type: "api_key".to_string(),
                    name: "Key 1".to_string(),
                    service_url: None,
                    secrets: BTreeMap::from([("apiKey".to_string(), "secret-1".to_string())]),
                },
            )
            .unwrap();
        let e2 = vault
            .create_entry(
                &mut conn,
                &VaultEntryInput {
                    entry_type: "website_login".to_string(),
                    name: "Site 2".to_string(),
                    service_url: Some("https://example.com".to_string()),
                    secrets: BTreeMap::from([
                        ("username".to_string(), "alice".to_string()),
                        ("password".to_string(), "pass-2".to_string()),
                    ]),
                },
            )
            .unwrap();

        // Tamper: copy e1's nonce + ciphertext onto e2's row
        conn.execute(
            "UPDATE vault_entries
             SET nonce = (SELECT nonce FROM vault_entries WHERE id = ?1),
                 ciphertext = (SELECT ciphertext FROM vault_entries WHERE id = ?1)
             WHERE id = ?2",
            rusqlite::params![&e1.id, &e2.id],
        )
        .unwrap();

        assert!(vault.resolve_secret_map(&conn, &e2.id, "test").is_err());

        drop(conn);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn supports_argon2id_master_password_lifecycle_and_windows_hello() {
        let (dir, mut conn) = temp_db("master_pw");
        let (store, shared_os_keys, _) = InMemoryKeyStore::new();
        let allow_hello = Arc::new(AtomicBool::new(true));
        let verifier = MockConsentVerifier::simple(true, Arc::clone(&allow_hello));
        let vault = CredentialVault::initialize_with(&conn, Box::new(store), Box::new(verifier))
            .expect("vault init");
        let vault_id = load_vault_meta(&conn).unwrap().vault_id;

        let entry = vault
            .create_entry(
                &mut conn,
                &VaultEntryInput {
                    entry_type: "smtp_imap".to_string(),
                    name: "Work Mail".to_string(),
                    service_url: Some("imap.example.com".to_string()),
                    secrets: BTreeMap::from([
                        ("username".to_string(), "rafal@example.com".to_string()),
                        ("password".to_string(), "mail-secret-123".to_string()),
                    ]),
                },
            )
            .unwrap();

        // Enable Argon2id master password -> OS keychain for this vault_id must be cleared
        let st = vault
            .set_master_password(&mut conn, "StrongPass!2026", None)
            .expect("set master password");
        assert_eq!(st.protection_mode, "master_password");
        assert!(!shared_os_keys.lock().unwrap().contains_key(&vault_id));

        // Lock vault -> resolve AND delete must fail
        vault.lock(&conn).unwrap();
        assert!(matches!(
            vault.resolve_secret_map(&conn, &entry.id, "test"),
            Err(VaultError::Locked)
        ));
        assert!(matches!(
            vault.delete_entry(&mut conn, &entry.id),
            Err(VaultError::Locked)
        ));

        // Wrong password must fail
        assert!(matches!(
            vault.unlock(&conn, Some("WrongPassword")),
            Err(VaultError::AuthFailed)
        ));

        // Correct password unlocks and decrypts
        let st_unlocked = vault.unlock(&conn, Some("StrongPass!2026")).unwrap();
        assert!(!st_unlocked.locked);
        let decrypted = vault.resolve_secret_map(&conn, &entry.id, "test").unwrap();
        assert_eq!(
            decrypted.get("password").map(|v| v.as_str()),
            Some("mail-secret-123")
        );

        // Disable master password -> moves MEK back to OS keychain
        let st_os = vault
            .disable_master_password(&mut conn, "StrongPass!2026")
            .unwrap();
        assert_eq!(st_os.protection_mode, "os_keychain");
        assert!(shared_os_keys.lock().unwrap().contains_key(&vault_id));

        // Enable Windows Hello -> lock -> disabling while locked must fail -> reject -> accept
        let st_wh = vault.set_windows_hello(&mut conn, true).unwrap();
        assert_eq!(st_wh.protection_mode, "windows_hello");
        vault.lock(&conn).unwrap();
        assert!(matches!(
            vault.set_windows_hello(&mut conn, false),
            Err(VaultError::Locked)
        ));
        assert_eq!(
            load_vault_meta(&conn).unwrap().protection_mode,
            "windows_hello"
        );
        allow_hello.store(false, Ordering::SeqCst);
        assert!(matches!(
            vault.unlock(&conn, None),
            Err(VaultError::AuthFailed)
        ));
        allow_hello.store(true, Ordering::SeqCst);
        assert!(!vault.unlock(&conn, None).unwrap().locked);

        // Once unlocked, deleting the entry and disabling Windows Hello succeed
        vault.delete_entry(&mut conn, &entry.id).unwrap();
        assert_eq!(vault.list_entries(&conn).unwrap().len(), 0);
        let st_back = vault.set_windows_hello(&mut conn, false).unwrap();
        assert_eq!(st_back.protection_mode, "os_keychain");

        drop(conn);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn isolates_os_keychain_per_vault_identity() {
        let (dir_a, mut conn_a) = temp_db("iso_a");
        let (dir_b, mut conn_b) = temp_db("iso_b");
        let (store, shared_keys, _) = InMemoryKeyStore::new();

        let vault_a = CredentialVault::initialize_with(
            &conn_a,
            Box::new(store.clone()),
            Box::new(MockConsentVerifier::simple(
                false,
                Arc::new(AtomicBool::new(false)),
            )),
        )
        .unwrap();
        let vault_b = CredentialVault::initialize_with(
            &conn_b,
            Box::new(store.clone()),
            Box::new(MockConsentVerifier::simple(
                false,
                Arc::new(AtomicBool::new(false)),
            )),
        )
        .unwrap();

        let id_a = load_vault_meta(&conn_a).unwrap().vault_id;
        let id_b = load_vault_meta(&conn_b).unwrap().vault_id;
        assert_ne!(id_a, id_b);
        assert!(shared_keys.lock().unwrap().contains_key(&id_a));
        assert!(shared_keys.lock().unwrap().contains_key(&id_b));

        let entry_b = vault_b
            .create_entry(
                &mut conn_b,
                &VaultEntryInput {
                    entry_type: "api_key".to_string(),
                    name: "Vault B Key".to_string(),
                    service_url: None,
                    secrets: BTreeMap::from([("apiKey".to_string(), "secret-b".to_string())]),
                },
            )
            .unwrap();

        // Enabling master password on Vault A deletes only Vault A's OS keychain entry.
        vault_a
            .set_master_password(&mut conn_a, "VaultAPass!2026", None)
            .unwrap();
        assert!(!shared_keys.lock().unwrap().contains_key(&id_a));
        assert!(shared_keys.lock().unwrap().contains_key(&id_b));

        // Simulating a restart of Vault B must still decrypt its existing entries.
        let vault_b_restarted = CredentialVault::initialize_with(
            &conn_b,
            Box::new(store),
            Box::new(MockConsentVerifier::simple(
                false,
                Arc::new(AtomicBool::new(false)),
            )),
        )
        .unwrap();
        let resolved = vault_b_restarted
            .resolve_secret_map(&conn_b, &entry_b.id, "test")
            .unwrap();
        assert_eq!(resolved.get("apiKey").map(|v| v.as_str()), Some("secret-b"));

        drop(conn_a);
        drop(conn_b);
        let _ = fs::remove_dir_all(&dir_a);
        let _ = fs::remove_dir_all(&dir_b);
    }

    #[test]
    fn rejects_stale_unlock_and_windows_hello_race_conditions() {
        let (dir, conn) = temp_db("race");
        let db_conn = Arc::new(Mutex::new(conn));
        let (store, shared_keys, _) = InMemoryKeyStore::new();
        let on_verify: VerifyHook = Arc::new(Mutex::new(None));
        let verifier = MockConsentVerifier {
            available: true,
            allow: Arc::new(AtomicBool::new(true)),
            on_verify: Arc::clone(&on_verify),
        };

        let vault = {
            let conn = db_conn.lock().unwrap();
            Arc::new(
                CredentialVault::initialize_with(&conn, Box::new(store), Box::new(verifier))
                    .unwrap(),
            )
        };
        let vault_id = load_vault_meta(&db_conn.lock().unwrap()).unwrap().vault_id;

        // Race 1: set_master_password completes while set_windows_hello_shared is awaiting consent.
        {
            let db_clone = Arc::clone(&db_conn);
            let vault_clone = Arc::clone(&vault);
            *on_verify.lock().unwrap() = Some(Box::new(move || {
                let mut conn = db_clone.lock().unwrap();
                vault_clone
                    .set_master_password(&mut conn, "RaceMaster!2026", None)
                    .expect("concurrent set_master_password should succeed");
            }));
        }
        let hello_res = vault.set_windows_hello_shared(&db_conn, true);
        assert!(matches!(hello_res, Err(VaultError::StateChanged)));
        assert_eq!(
            load_vault_meta(&db_conn.lock().unwrap())
                .unwrap()
                .protection_mode,
            "master_password"
        );
        // Critical: unwrapped MEK must NOT have been written back into OS keychain!
        assert!(!shared_keys.lock().unwrap().contains_key(&vault_id));

        // Disable master password and enable Windows Hello cleanly for Race 2.
        {
            let mut conn = db_conn.lock().unwrap();
            vault
                .disable_master_password(&mut conn, "RaceMaster!2026")
                .unwrap();
        }
        vault.set_windows_hello_shared(&db_conn, true).unwrap();
        {
            let conn = db_conn.lock().unwrap();
            vault.lock(&conn).unwrap();
        }
        // Locked set_windows_hello_shared(false) must also be rejected!
        assert!(matches!(
            vault.set_windows_hello_shared(&db_conn, false),
            Err(VaultError::Locked)
        ));

        // Race 2: lock_vault runs while unlock_shared is mid-verification -> unlock must be rejected.
        {
            let db_clone = Arc::clone(&db_conn);
            let vault_clone = Arc::clone(&vault);
            *on_verify.lock().unwrap() = Some(Box::new(move || {
                let conn = db_clone.lock().unwrap();
                vault_clone.lock(&conn).expect("concurrent lock");
            }));
        }
        let unlock_res = vault.unlock_shared(&db_conn, None);
        assert!(matches!(unlock_res, Err(VaultError::StateChanged)));
        assert!(vault.status(&db_conn.lock().unwrap()).unwrap().locked);

        drop(db_conn);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn rolls_back_and_reconciles_keychain_on_transition_failures() {
        let (dir, mut conn) = temp_db("recovery");
        let (store, shared_keys, fail_delete) = InMemoryKeyStore::new();
        let vault = CredentialVault::initialize_with(
            &conn,
            Box::new(store.clone()),
            Box::new(MockConsentVerifier::simple(
                false,
                Arc::new(AtomicBool::new(false)),
            )),
        )
        .unwrap();
        let vault_id = load_vault_meta(&conn).unwrap().vault_id;

        // 1. If deleting OS keychain key fails during set_master_password, SQLite rolls back.
        fail_delete.store(true, Ordering::SeqCst);
        let res = vault.set_master_password(&mut conn, "StrongPass!2026", None);
        assert!(matches!(res, Err(VaultError::KeyStore(_))));
        let meta_after = load_vault_meta(&conn).unwrap();
        assert_eq!(meta_after.protection_mode, "os_keychain");
        assert!(meta_after.wrapped_mek.is_none());
        assert!(shared_keys.lock().unwrap().contains_key(&vault_id));

        // 2. Enable master password cleanly, then simulate a crash that left an unwrapped OS key.
        fail_delete.store(false, Ordering::SeqCst);
        vault
            .set_master_password(&mut conn, "StrongPass!2026", None)
            .unwrap();
        let mek = vault.current_mek_copy().unwrap();
        store.save_mek(&vault_id, &mek).unwrap();

        // Startup reconciliation must fail if leftover OS key cannot be deleted.
        fail_delete.store(true, Ordering::SeqCst);
        assert!(matches!(
            CredentialVault::initialize_with(
                &conn,
                Box::new(store.clone()),
                Box::new(MockConsentVerifier::simple(
                    false,
                    Arc::new(AtomicBool::new(false)),
                )),
            ),
            Err(VaultError::KeyStore(_))
        ));

        // Once keychain delete works, startup reconciliation purges the leftover key automatically.
        fail_delete.store(false, Ordering::SeqCst);
        let reconciled = CredentialVault::initialize_with(
            &conn,
            Box::new(store),
            Box::new(MockConsentVerifier::simple(
                false,
                Arc::new(AtomicBool::new(false)),
            )),
        )
        .unwrap();
        assert!(!shared_keys.lock().unwrap().contains_key(&vault_id));

        // 3. If SQLite update fails during disable_master_password, the newly written OS key is cleaned up.
        conn.execute_batch(
            "CREATE TRIGGER fail_vault_meta_update
             BEFORE UPDATE ON vault_meta
             BEGIN
                 SELECT RAISE(ABORT, 'simulated db failure');
             END;",
        )
        .unwrap();
        let disable_res = reconciled.disable_master_password(&mut conn, "StrongPass!2026");
        assert!(matches!(disable_res, Err(VaultError::Database(_))));
        assert!(
            !shared_keys.lock().unwrap().contains_key(&vault_id),
            "orphaned OS keychain key was not cleaned up after SQLite failure"
        );
        assert_eq!(
            load_vault_meta(&conn).unwrap().protection_mode,
            "master_password"
        );

        drop(conn);
        let _ = fs::remove_dir_all(&dir);
    }
}
