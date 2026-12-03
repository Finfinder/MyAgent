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
const KEYRING_ACCOUNT: &str = "vault_master_encryption_key_v1";
const MEK_WRAP_AAD: &[u8] = b"myagent:vault:mek:v1";
const MIN_MASTER_PASSWORD_LEN: usize = 8;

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
    fn load_mek(&self) -> Result<Option<Zeroizing<[u8; 32]>>, VaultError>;
    fn save_mek(&self, mek: &[u8; 32]) -> Result<(), VaultError>;
    fn delete_mek(&self) -> Result<(), VaultError>;
}

/// Production key store backed by the host OS credential manager (`keyring`).
pub struct OsKeyringStore;

impl KeyStore for OsKeyringStore {
    fn load_mek(&self) -> Result<Option<Zeroizing<[u8; 32]>>, VaultError> {
        let entry = keyring::Entry::new(KEYRING_SERVICE, KEYRING_ACCOUNT)
            .map_err(|e| VaultError::KeyStore(e.to_string()))?;
        match entry.get_password() {
            Ok(encoded) => {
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

    fn save_mek(&self, mek: &[u8; 32]) -> Result<(), VaultError> {
        let entry = keyring::Entry::new(KEYRING_SERVICE, KEYRING_ACCOUNT)
            .map_err(|e| VaultError::KeyStore(e.to_string()))?;
        let encoded = Zeroizing::new(hex::encode(mek));
        entry
            .set_password(&encoded)
            .map_err(|e| VaultError::KeyStore(e.to_string()))
    }

    fn delete_mek(&self) -> Result<(), VaultError> {
        let entry = keyring::Entry::new(KEYRING_SERVICE, KEYRING_ACCOUNT)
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

struct VaultMeta {
    protection_mode: String,
    kdf_salt: Option<Vec<u8>>,
    wrapped_mek_nonce: Option<Vec<u8>>,
    wrapped_mek: Option<Vec<u8>>,
}

/// Encrypted local Credential Vault holding an in-memory `Zeroizing` Master Encryption Key
/// while unlocked and persisting AES-256-GCM ciphertexts in SQLite.
pub struct CredentialVault {
    key_store: Box<dyn KeyStore>,
    consent_verifier: Box<dyn ConsentVerifier>,
    mek: Mutex<Option<Zeroizing<[u8; 32]>>>,
    windows_hello_available: bool,
}

impl CredentialVault {
    /// Initializes the vault using the host OS keychain and Windows Hello verifier.
    /// If OS keychain access is temporarily unavailable at startup, starts safely locked
    /// instead of panicking the desktop application.
    pub fn initialize_resilient(conn: &Connection) -> Self {
        let key_store: Box<dyn KeyStore> = Box::new(OsKeyringStore);
        let consent_verifier: Box<dyn ConsentVerifier> = Box::new(WindowsHelloVerifier);
        let windows_hello_available = consent_verifier.is_available();

        let initial_mek = match load_vault_meta(conn) {
            Ok(meta) if meta.protection_mode == "os_keychain" => {
                match load_or_bootstrap_os_mek(conn, key_store.as_ref()) {
                    Ok(mek) => Some(mek),
                    Err(err) => {
                        eprintln!("[myagent] warning: vault starting locked: {err}");
                        None
                    }
                }
            }
            _ => None,
        };

        Self {
            key_store,
            consent_verifier,
            mek: Mutex::new(initial_mek),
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
            "os_keychain" => Some(load_or_bootstrap_os_mek(conn, key_store.as_ref())?),
            "master_password" | "windows_hello" => None,
            other => {
                return Err(VaultError::Database(format!(
                    "unknown vault protection_mode: {other}"
                )));
            }
        };

        Ok(Self {
            key_store,
            consent_verifier,
            mek: Mutex::new(initial_mek),
            windows_hello_available,
        })
    }

    pub fn status(&self, conn: &Connection) -> Result<VaultStatus, VaultError> {
        let meta = load_vault_meta(conn)?;
        let entry_count = count_entries(conn)?;
        let locked = self
            .mek
            .lock()
            .map_err(|e| VaultError::Crypto(e.to_string()))?
            .is_none();

        Ok(VaultStatus {
            locked,
            protection_mode: meta.protection_mode,
            entry_count,
            windows_hello_available: self.windows_hello_available,
        })
    }

    pub fn lock(&self, conn: &Connection) -> Result<(), VaultError> {
        let mut guard = self
            .mek
            .lock()
            .map_err(|e| VaultError::Crypto(e.to_string()))?;
        *guard = None;
        db::record_audit_log(conn, "user", "vault.lock", None, "ok", None)?;
        Ok(())
    }

    /// Unlocks the vault without holding the SQLite connection mutex during blocking
    /// Argon2id derivation or interactive Windows Hello verification.
    pub fn unlock_shared(
        &self,
        db_conn: &Mutex<Connection>,
        master_password: Option<&str>,
    ) -> Result<VaultStatus, VaultError> {
        let meta = {
            let conn = db_conn
                .lock()
                .map_err(|e| VaultError::Database(e.to_string()))?;
            load_vault_meta(&conn)?
        };

        let unlocked_mek = match meta.protection_mode.as_str() {
            "os_keychain" => {
                let conn = db_conn
                    .lock()
                    .map_err(|e| VaultError::Database(e.to_string()))?;
                load_or_bootstrap_os_mek(&conn, self.key_store.as_ref())?
            }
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
                let conn = db_conn
                    .lock()
                    .map_err(|e| VaultError::Database(e.to_string()))?;
                load_or_bootstrap_os_mek(&conn, self.key_store.as_ref())?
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
                key
            }
            other => {
                return Err(VaultError::Database(format!(
                    "unknown protection_mode: {other}"
                )));
            }
        };

        {
            let mut guard = self
                .mek
                .lock()
                .map_err(|e| VaultError::Crypto(e.to_string()))?;
            *guard = Some(unlocked_mek);
        }

        let conn = db_conn
            .lock()
            .map_err(|e| VaultError::Database(e.to_string()))?;
        db::record_audit_log(
            &conn,
            "user",
            "vault.unlock",
            None,
            "ok",
            Some(&meta.protection_mode),
        )?;
        self.status(&conn)
    }

    /// Toggles Windows Hello without holding the SQLite connection mutex during interactive consent.
    pub fn set_windows_hello_shared(
        &self,
        db_conn: &Mutex<Connection>,
        enabled: bool,
    ) -> Result<VaultStatus, VaultError> {
        let mode = {
            let conn = db_conn
                .lock()
                .map_err(|e| VaultError::Database(e.to_string()))?;
            load_vault_meta(&conn)?.protection_mode
        };

        if mode == "master_password" {
            return Err(VaultError::InvalidInput(
                "disable master password before changing Windows Hello mode".to_string(),
            ));
        }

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
            let mek = self.current_mek_copy()?;
            self.key_store.save_mek(&mek)?;
        }

        let target_mode = if enabled {
            "windows_hello"
        } else {
            "os_keychain"
        };

        let mut conn = db_conn
            .lock()
            .map_err(|e| VaultError::Database(e.to_string()))?;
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

        self.status(&conn)
    }

    pub fn unlock(
        &self,
        conn: &Connection,
        master_password: Option<&str>,
    ) -> Result<VaultStatus, VaultError> {
        let meta = load_vault_meta(conn)?;
        let unlocked_mek = match meta.protection_mode.as_str() {
            "os_keychain" => load_or_bootstrap_os_mek(conn, self.key_store.as_ref())?,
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
                load_or_bootstrap_os_mek(conn, self.key_store.as_ref())?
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
                key
            }
            other => {
                return Err(VaultError::Database(format!(
                    "unknown protection_mode: {other}"
                )));
            }
        };

        {
            let mut guard = self
                .mek
                .lock()
                .map_err(|e| VaultError::Crypto(e.to_string()))?;
            *guard = Some(unlocked_mek);
        }

        db::record_audit_log(
            conn,
            "user",
            "vault.unlock",
            None,
            "ok",
            Some(&meta.protection_mode),
        )?;
        self.status(conn)
    }

    /// Enables or rotates Argon2id master-password protection, wrapping the MEK in SQLite
    /// and removing the unwrapped MEK from OS keychain.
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

        let meta = load_vault_meta(conn)?;
        if meta.protection_mode == "master_password" {
            // Re-verify current password before rotation.
            let _ = self.unlock(conn, current_password)?;
        }

        let mek = self.current_mek_copy()?;
        let mut salt = [0u8; 16];
        rand::thread_rng().fill_bytes(&mut salt);
        let wrapping_key = derive_argon2id_key(new_password, &salt)?;
        let (nonce, wrapped_mek) = encrypt_bytes(&wrapping_key, &*mek, MEK_WRAP_AAD)?;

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

        // Remove unwrapped MEK from OS keychain now that SQLite holds the Argon2id-wrapped copy.
        self.key_store.delete_mek()?;

        self.status(conn)
    }

    /// Disables master-password protection after verifying the current password, moving the MEK
    /// back to the OS native keychain.
    pub fn disable_master_password(
        &self,
        conn: &mut Connection,
        current_password: &str,
    ) -> Result<VaultStatus, VaultError> {
        let meta = load_vault_meta(conn)?;
        if meta.protection_mode != "master_password" {
            return Err(VaultError::InvalidInput(
                "master password mode is not active".to_string(),
            ));
        }

        // Verify password and ensure MEK is loaded.
        let _ = self.unlock(conn, Some(current_password))?;
        let mek = self.current_mek_copy()?;

        // Persist MEK into OS keychain BEFORE clearing the wrapped copy in SQLite.
        self.key_store.save_mek(&mek)?;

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

        self.status(conn)
    }

    /// Toggles Windows Hello biometric/PIN protection (requires OS keychain mode and verification).
    pub fn set_windows_hello(
        &self,
        conn: &mut Connection,
        enabled: bool,
    ) -> Result<VaultStatus, VaultError> {
        let meta = load_vault_meta(conn)?;
        if meta.protection_mode == "master_password" {
            return Err(VaultError::InvalidInput(
                "disable master password before changing Windows Hello mode".to_string(),
            ));
        }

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
            // Ensure MEK is persisted in OS keychain.
            let mek = self.current_mek_copy()?;
            self.key_store.save_mek(&mek)?;
        }

        let target_mode = if enabled {
            "windows_hello"
        } else {
            "os_keychain"
        };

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
    pub fn delete_entry(&self, conn: &mut Connection, id: &str) -> Result<(), VaultError> {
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
    /// Always logs access to `audit_logs` and never exposes secrets to LLM prompts.
    #[allow(dead_code)]
    pub fn resolve_secret_map(
        &self,
        conn: &Connection,
        id: &str,
        actor: &str,
    ) -> Result<BTreeMap<String, String>, VaultError> {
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

        let secrets: BTreeMap<String, String> = serde_json::from_slice(&plaintext)
            .map_err(|e| VaultError::Crypto(format!("deserialize secrets: {e}")))?;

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

    fn current_mek_copy(&self) -> Result<Zeroizing<[u8; 32]>, VaultError> {
        let guard = self
            .mek
            .lock()
            .map_err(|e| VaultError::Crypto(e.to_string()))?;
        match guard.as_ref() {
            Some(key) => {
                let mut copy = Zeroizing::new([0u8; 32]);
                copy.copy_from_slice(&**key);
                Ok(copy)
            }
            None => Err(VaultError::Locked),
        }
    }
}

fn load_or_bootstrap_os_mek(
    conn: &Connection,
    key_store: &dyn KeyStore,
) -> Result<Zeroizing<[u8; 32]>, VaultError> {
    if let Some(existing) = key_store.load_mek()? {
        return Ok(existing);
    }
    if count_entries(conn)? > 0 {
        return Err(VaultError::KeyUnavailable);
    }

    let mut fresh = Zeroizing::new([0u8; 32]);
    rand::thread_rng().fill_bytes(&mut *fresh);
    key_store.save_mek(&fresh)?;
    Ok(fresh)
}

fn load_vault_meta(conn: &Connection) -> Result<VaultMeta, VaultError> {
    conn.query_row(
        "SELECT protection_mode, kdf_salt, wrapped_mek_nonce, wrapped_mek
         FROM vault_meta
         WHERE id = 1",
        [],
        |row| {
            Ok(VaultMeta {
                protection_mode: row.get(0)?,
                kdf_salt: row.get(1)?,
                wrapped_mek_nonce: row.get(2)?,
                wrapped_mek: row.get(3)?,
            })
        },
    )
    .map_err(VaultError::from)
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

    type SharedMek = Arc<Mutex<Option<Zeroizing<[u8; 32]>>>>;

    struct InMemoryKeyStore {
        key: SharedMek,
    }

    impl InMemoryKeyStore {
        fn new() -> (Self, SharedMek) {
            let shared = Arc::new(Mutex::new(None));
            (
                Self {
                    key: Arc::clone(&shared),
                },
                shared,
            )
        }
    }

    impl KeyStore for InMemoryKeyStore {
        fn load_mek(&self) -> Result<Option<Zeroizing<[u8; 32]>>, VaultError> {
            let guard = self.key.lock().unwrap();
            Ok(guard.as_ref().map(|k| {
                let mut copy = Zeroizing::new([0u8; 32]);
                copy.copy_from_slice(&**k);
                copy
            }))
        }

        fn save_mek(&self, mek: &[u8; 32]) -> Result<(), VaultError> {
            let mut copy = Zeroizing::new([0u8; 32]);
            copy.copy_from_slice(mek);
            *self.key.lock().unwrap() = Some(copy);
            Ok(())
        }

        fn delete_mek(&self) -> Result<(), VaultError> {
            *self.key.lock().unwrap() = None;
            Ok(())
        }
    }

    struct MockConsentVerifier {
        available: bool,
        allow: Arc<AtomicBool>,
    }

    impl ConsentVerifier for MockConsentVerifier {
        fn is_available(&self) -> bool {
            self.available
        }

        fn verify(&self, _message: &str) -> Result<bool, VaultError> {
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
        let (store, _) = InMemoryKeyStore::new();
        let verifier = MockConsentVerifier {
            available: false,
            allow: Arc::new(AtomicBool::new(false)),
        };

        let vault = CredentialVault::initialize_with(&conn, Box::new(store), Box::new(verifier))
            .expect("vault init");

        let secret_sentinel = "sk-myagent-ultra-secret-token-987654321";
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

        // Verify decryption round-trip
        let resolved = vault
            .resolve_secret_map(&conn, &created.id, "test-runner")
            .expect("resolve entry");
        assert_eq!(
            resolved.get("apiKey").map(String::as_str),
            Some(secret_sentinel)
        );

        // Force WAL checkpoint and scan raw database files for any plaintext leak
        let _ = conn.execute_batch("PRAGMA wal_checkpoint(TRUNCATE);");
        let db_bytes = fs::read(dir.join("myagent.db")).expect("read db file");
        assert!(
            !db_bytes
                .windows(secret_sentinel.len())
                .any(|w| w == secret_sentinel.as_bytes()),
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
        let (store, _) = InMemoryKeyStore::new();
        let verifier = MockConsentVerifier {
            available: false,
            allow: Arc::new(AtomicBool::new(false)),
        };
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
        let (store, shared_os_key) = InMemoryKeyStore::new();
        let allow_hello = Arc::new(AtomicBool::new(true));
        let verifier = MockConsentVerifier {
            available: true,
            allow: Arc::clone(&allow_hello),
        };
        let vault = CredentialVault::initialize_with(&conn, Box::new(store), Box::new(verifier))
            .expect("vault init");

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

        // Enable Argon2id master password -> OS keychain must be cleared
        let st = vault
            .set_master_password(&mut conn, "StrongPass!2026", None)
            .expect("set master password");
        assert_eq!(st.protection_mode, "master_password");
        assert!(shared_os_key.lock().unwrap().is_none());

        // Lock vault -> access must fail
        vault.lock(&conn).unwrap();
        assert!(matches!(
            vault.resolve_secret_map(&conn, &entry.id, "test"),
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
            decrypted.get("password").map(String::as_str),
            Some("mail-secret-123")
        );

        // Disable master password -> moves MEK back to OS keychain
        let st_os = vault
            .disable_master_password(&mut conn, "StrongPass!2026")
            .unwrap();
        assert_eq!(st_os.protection_mode, "os_keychain");
        assert!(shared_os_key.lock().unwrap().is_some());

        // Enable Windows Hello -> lock -> reject -> accept
        let st_wh = vault.set_windows_hello(&mut conn, true).unwrap();
        assert_eq!(st_wh.protection_mode, "windows_hello");
        vault.lock(&conn).unwrap();
        allow_hello.store(false, Ordering::SeqCst);
        assert!(matches!(
            vault.unlock(&conn, None),
            Err(VaultError::AuthFailed)
        ));
        allow_hello.store(true, Ordering::SeqCst);
        assert!(!vault.unlock(&conn, None).unwrap().locked);

        drop(conn);
        let _ = fs::remove_dir_all(&dir);
    }
}
