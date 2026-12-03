use rusqlite::{Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Component, Path, PathBuf};
use thiserror::Error;
use uuid::Uuid;

use crate::db;

const ALLOWED_TIERS: &[&str] = &["ro", "rw_no_delete", "full"];
const MAX_SEARCH_RESULTS: usize = 500;

#[derive(Debug, Error)]
pub enum FsGuardError {
    #[error("Invalid filesystem policy input: {0}")]
    InvalidInput(String),
    #[error("Path traversal attempt blocked: {0}")]
    PathTraversal(String),
    #[error("Symlink or junction escape outside allowed directory blocked: {0}")]
    SymlinkEscape(String),
    #[error("Path is outside all configured filesystem policy roots: {0}")]
    PathOutsidePolicy(String),
    #[error("Access to protected MyAgent internal data directory is denied: {0}")]
    ProtectedSystemPath(String),
    #[error("Operation '{operation}' denied under '{tier}' policy for {path}")]
    PermissionDenied {
        operation: String,
        tier: String,
        path: String,
    },
    #[error("Destructive operation '{operation}' is strictly blocked under RW-NoDelete policy for {path}")]
    DeleteBlocked { operation: String, path: String },
    #[error(
        "Truncate-to-zero on existing non-empty file is blocked under RW-NoDelete policy: {0}"
    )]
    TruncateToZeroBlocked(String),
    #[error("Policy or backup record not found: {0}")]
    NotFound(String),
    #[error("I/O error: {0}")]
    Io(String),
    #[error("Database error: {0}")]
    Database(String),
}

impl From<rusqlite::Error> for FsGuardError {
    fn from(value: rusqlite::Error) -> Self {
        Self::Database(value.to_string())
    }
}

impl From<db::DbError> for FsGuardError {
    fn from(value: db::DbError) -> Self {
        Self::Database(value.to_string())
    }
}

impl From<std::io::Error> for FsGuardError {
    fn from(value: std::io::Error) -> Self {
        Self::Io(value.to_string())
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct FsPolicyRule {
    pub id: String,
    pub root_path: String,
    pub tier: String,
    pub soft_delete: bool,
    pub label: Option<String>,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ShadowBackupEntry {
    pub id: String,
    pub policy_id: String,
    pub original_path: String,
    pub backup_path: String,
    pub size_bytes: i64,
    pub reason: String,
    pub created_at: String,
    pub restored_at: Option<String>,
}

#[allow(dead_code)]
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct FsDirEntryInfo {
    pub name: String,
    pub path: String,
    pub is_dir: bool,
    pub size_bytes: u64,
}

#[derive(Debug, Clone)]
struct ResolvedPath {
    canonical: PathBuf,
    encountered_symlink: bool,
}

/// 3-tier Filesystem Policy Guard enforcing `RO`, `RW-NoDelete` (with automatic Shadow Backup
/// in `.myagent/trash-history/`), and `Full` access rules with canonical path & symlink-escape
/// protection and immutable SQLite audit logging.
pub struct FsPolicyGuard {
    canonical_data_dir: PathBuf,
    canonical_trash_dir: PathBuf,
}

impl FsPolicyGuard {
    pub fn new(data_dir: &Path) -> Result<Self, FsGuardError> {
        let trash_dir = data_dir.join("trash-history");
        fs::create_dir_all(&trash_dir)?;
        let canonical_data_dir = fs::canonicalize(data_dir)?;
        let canonical_trash_dir = fs::canonicalize(&trash_dir)?;
        Ok(Self {
            canonical_data_dir,
            canonical_trash_dir,
        })
    }

    pub fn list_policies(&self, conn: &Connection) -> Result<Vec<FsPolicyRule>, FsGuardError> {
        let mut stmt = conn.prepare(
            "SELECT id, root_path, tier, soft_delete, label, created_at, updated_at
             FROM fs_policy_rules
             ORDER BY length(root_path) ASC, root_path ASC",
        )?;
        let rows = stmt.query_map([], |row| {
            Ok(FsPolicyRule {
                id: row.get(0)?,
                root_path: row.get(1)?,
                tier: row.get(2)?,
                soft_delete: row.get::<_, i64>(3)? != 0,
                label: row.get(4)?,
                created_at: row.get(5)?,
                updated_at: row.get(6)?,
            })
        })?;
        let mut policies = Vec::new();
        for row in rows {
            policies.push(row?);
        }
        Ok(policies)
    }

    /// Creates or updates a filesystem policy rule for an existing directory.
    /// Rejects paths inside MyAgent's own protected `.myagent` data directory.
    pub fn upsert_policy(
        &self,
        conn: &mut Connection,
        raw_root_path: &str,
        tier: &str,
        soft_delete: bool,
        label: Option<&str>,
    ) -> Result<FsPolicyRule, FsGuardError> {
        if !ALLOWED_TIERS.contains(&tier) {
            return Err(FsGuardError::InvalidInput(format!(
                "unsupported access tier: {tier}"
            )));
        }

        let trimmed = raw_root_path.trim();
        if trimmed.is_empty() {
            return Err(FsGuardError::InvalidInput(
                "folder path cannot be empty".to_string(),
            ));
        }
        let path = Path::new(trimmed);
        if !path.is_absolute() {
            return Err(FsGuardError::InvalidInput(
                "folder policy path must be absolute".to_string(),
            ));
        }
        let canonical = fs::canonicalize(path).map_err(|e| {
            FsGuardError::InvalidInput(format!("folder does not exist or cannot be resolved: {e}"))
        })?;
        if !canonical.is_dir() {
            return Err(FsGuardError::InvalidInput(
                "folder policy root must be an existing directory".to_string(),
            ));
        }
        if is_path_within(&canonical, &self.canonical_data_dir) {
            let _ = db::record_audit_log(
                conn,
                "user",
                "fs.policy.upsert",
                Some(&normalize_display_path(&canonical)),
                "denied",
                Some("protected_data_dir"),
            );
            return Err(FsGuardError::ProtectedSystemPath(normalize_display_path(
                &canonical,
            )));
        }

        let display_root = normalize_display_path(&canonical);
        let normalized_label = label
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(ToOwned::to_owned);

        // Check if an equivalent policy already exists (case-insensitive on Windows).
        let existing = self.list_policies(conn)?.into_iter().find(|rule| {
            match fs::canonicalize(&rule.root_path) {
                Ok(existing_canon) => paths_equal(&existing_canon, &canonical),
                Err(_) => rule.root_path.eq_ignore_ascii_case(&display_root),
            }
        });

        let id = existing
            .as_ref()
            .map(|r| r.id.clone())
            .unwrap_or_else(|| Uuid::new_v4().to_string());

        let tx = conn.transaction()?;
        if existing.is_some() {
            tx.execute(
                "UPDATE fs_policy_rules
                 SET root_path = ?1,
                     tier = ?2,
                     soft_delete = ?3,
                     label = ?4,
                     updated_at = datetime('now')
                 WHERE id = ?5",
                rusqlite::params![
                    &display_root,
                    tier,
                    i64::from(soft_delete),
                    &normalized_label,
                    &id
                ],
            )?;
            db::record_audit_log(
                &tx,
                "user",
                "fs.policy.update",
                Some(&display_root),
                "ok",
                Some(tier),
            )?;
        } else {
            tx.execute(
                "INSERT INTO fs_policy_rules (id, root_path, tier, soft_delete, label)
                 VALUES (?1, ?2, ?3, ?4, ?5)",
                rusqlite::params![
                    &id,
                    &display_root,
                    tier,
                    i64::from(soft_delete),
                    &normalized_label
                ],
            )?;
            db::record_audit_log(
                &tx,
                "user",
                "fs.policy.add",
                Some(&display_root),
                "ok",
                Some(tier),
            )?;
        }
        tx.commit()?;

        load_policy_by_id(conn, &id)?.ok_or(FsGuardError::NotFound(id))
    }

    pub fn delete_policy(&self, conn: &mut Connection, id: &str) -> Result<(), FsGuardError> {
        let existing =
            load_policy_by_id(conn, id)?.ok_or_else(|| FsGuardError::NotFound(id.to_string()))?;
        let tx = conn.transaction()?;
        tx.execute("DELETE FROM fs_policy_rules WHERE id = ?1", [id])?;
        db::record_audit_log(
            &tx,
            "user",
            "fs.policy.delete",
            Some(&existing.root_path),
            "ok",
            Some(&existing.tier),
        )?;
        tx.commit()?;
        Ok(())
    }

    pub fn list_shadow_backups(
        &self,
        conn: &Connection,
        limit: usize,
    ) -> Result<Vec<ShadowBackupEntry>, FsGuardError> {
        let clamped = limit.clamp(1, 500) as i64;
        let mut stmt = conn.prepare(
            "SELECT id, policy_id, original_path, backup_path, size_bytes, reason, created_at, restored_at
             FROM fs_shadow_backups
             ORDER BY created_at DESC, rowid DESC
             LIMIT ?1",
        )?;
        let rows = stmt.query_map([clamped], |row| {
            Ok(ShadowBackupEntry {
                id: row.get(0)?,
                policy_id: row.get(1)?,
                original_path: row.get(2)?,
                backup_path: row.get(3)?,
                size_bytes: row.get(4)?,
                reason: row.get(5)?,
                created_at: row.get(6)?,
                restored_at: row.get(7)?,
            })
        })?;
        let mut items = Vec::new();
        for row in rows {
            items.push(row?);
        }
        Ok(items)
    }

    /// Restores a Shadow Backup snapshot back to its original path (one-click UI restore).
    /// Verifies backup containment inside `.myagent/trash-history/` and target symlink safety.
    pub fn restore_shadow_backup(
        &self,
        conn: &mut Connection,
        backup_id: &str,
        actor: &str,
    ) -> Result<ShadowBackupEntry, FsGuardError> {
        let entry = load_backup_by_id(conn, backup_id)?
            .ok_or_else(|| FsGuardError::NotFound(backup_id.to_string()))?;

        let canonical_backup = fs::canonicalize(&entry.backup_path).map_err(|e| {
            FsGuardError::NotFound(format!("backup file missing on disk ({}): {e}", entry.id))
        })?;
        if !is_path_within(&canonical_backup, &self.canonical_trash_dir) {
            let _ = db::record_audit_log(
                conn,
                actor,
                "fs.backup.restore",
                Some(&entry.original_path),
                "denied",
                Some("backup_outside_trash_history"),
            );
            return Err(FsGuardError::SymlinkEscape(entry.backup_path));
        }

        let resolved_dest = resolve_target_path(Path::new(&entry.original_path))?;
        if is_path_within(&resolved_dest.canonical, &self.canonical_data_dir) {
            let _ = db::record_audit_log(
                conn,
                actor,
                "fs.backup.restore",
                Some(&entry.original_path),
                "denied",
                Some("protected_data_dir"),
            );
            return Err(FsGuardError::ProtectedSystemPath(entry.original_path));
        }

        if let Some(parent) = resolved_dest.canonical.parent() {
            fs::create_dir_all(parent)?;
        }
        fs::copy(&canonical_backup, &resolved_dest.canonical)?;

        let tx = conn.transaction()?;
        tx.execute(
            "UPDATE fs_shadow_backups SET restored_at = datetime('now') WHERE id = ?1",
            [backup_id],
        )?;
        db::record_audit_log(
            &tx,
            actor,
            "fs.backup.restore",
            Some(&entry.original_path),
            "ok",
            Some(backup_id),
        )?;
        tx.commit()?;

        load_backup_by_id(conn, backup_id)?
            .ok_or_else(|| FsGuardError::NotFound(backup_id.to_string()))
    }

    // -------------------------------------------------------------------------
    // Policy-enforced agent filesystem operations (RO / RW-NoDelete / Full)
    // -------------------------------------------------------------------------

    #[allow(dead_code)]
    pub fn read_file(
        &self,
        conn: &Connection,
        path: &Path,
        actor: &str,
    ) -> Result<Vec<u8>, FsGuardError> {
        let (resolved, policy) = self.authorize_path(conn, path, "fs.read", actor)?;
        let bytes = fs::read(&resolved.canonical)?;
        db::record_audit_log(
            conn,
            actor,
            "fs.read",
            Some(&normalize_display_path(&resolved.canonical)),
            "ok",
            Some(&policy.tier),
        )?;
        Ok(bytes)
    }

    #[allow(dead_code)]
    pub fn stat_path(
        &self,
        conn: &Connection,
        path: &Path,
        actor: &str,
    ) -> Result<FsDirEntryInfo, FsGuardError> {
        let (resolved, policy) = self.authorize_path(conn, path, "fs.stat", actor)?;
        let meta = fs::metadata(&resolved.canonical)?;
        let display = normalize_display_path(&resolved.canonical);
        let name = resolved
            .canonical
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| display.clone());
        db::record_audit_log(
            conn,
            actor,
            "fs.stat",
            Some(&display),
            "ok",
            Some(&policy.tier),
        )?;
        Ok(FsDirEntryInfo {
            name,
            path: display,
            is_dir: meta.is_dir(),
            size_bytes: meta.len(),
        })
    }

    #[allow(dead_code)]
    pub fn list_dir(
        &self,
        conn: &Connection,
        path: &Path,
        actor: &str,
    ) -> Result<Vec<FsDirEntryInfo>, FsGuardError> {
        let (resolved, policy) = self.authorize_path(conn, path, "fs.list", actor)?;
        let policy_root_canon = fs::canonicalize(&policy.root_path)?;
        let mut entries = Vec::new();

        for item in fs::read_dir(&resolved.canonical)? {
            let item = item?;
            let item_path = item.path();
            let sym_meta = match fs::symlink_metadata(&item_path) {
                Ok(m) => m,
                Err(_) => continue,
            };

            let target_canon = match fs::canonicalize(&item_path) {
                Ok(c) => c,
                Err(_) => continue, // Skip dangling symlinks safely
            };
            if is_path_within(&target_canon, &self.canonical_data_dir) {
                continue;
            }
            if is_symlink_or_reparse(&sym_meta)
                && !is_path_within(&target_canon, &policy_root_canon)
            {
                // Never expose symlink targets that escape the authorized root.
                continue;
            }
            let meta = match fs::metadata(&target_canon) {
                Ok(m) => m,
                Err(_) => continue,
            };
            entries.push(FsDirEntryInfo {
                name: item.file_name().to_string_lossy().into_owned(),
                path: normalize_display_path(&target_canon),
                is_dir: meta.is_dir(),
                size_bytes: meta.len(),
            });
        }

        entries.sort_by(|a, b| a.name.cmp(&b.name));
        db::record_audit_log(
            conn,
            actor,
            "fs.list",
            Some(&normalize_display_path(&resolved.canonical)),
            "ok",
            Some(&policy.tier),
        )?;
        Ok(entries)
    }

    #[allow(dead_code)]
    pub fn search_files(
        &self,
        conn: &Connection,
        dir_path: &Path,
        query: &str,
        actor: &str,
    ) -> Result<Vec<String>, FsGuardError> {
        let (resolved, policy) = self.authorize_path(conn, dir_path, "fs.search", actor)?;
        let policy_root_canon = fs::canonicalize(&policy.root_path)?;
        let needle = query.to_ascii_lowercase();
        let mut matches = Vec::new();
        let mut stack = vec![resolved.canonical.clone()];

        while let Some(current_dir) = stack.pop() {
            if matches.len() >= MAX_SEARCH_RESULTS {
                break;
            }
            let Ok(read_dir) = fs::read_dir(&current_dir) else {
                continue;
            };
            for item in read_dir.flatten() {
                if matches.len() >= MAX_SEARCH_RESULTS {
                    break;
                }
                let item_path = item.path();
                let Ok(sym_meta) = fs::symlink_metadata(&item_path) else {
                    continue;
                };
                if is_symlink_or_reparse(&sym_meta) {
                    // Never traverse into symlinks/junctions during recursive search.
                    continue;
                }
                let Ok(canon) = fs::canonicalize(&item_path) else {
                    continue;
                };
                if is_path_within(&canon, &self.canonical_data_dir)
                    || !is_path_within(&canon, &policy_root_canon)
                {
                    continue;
                }
                let name = item.file_name().to_string_lossy().into_owned();
                if name.to_ascii_lowercase().contains(&needle) {
                    matches.push(normalize_display_path(&canon));
                }
                if sym_meta.is_dir() {
                    stack.push(canon);
                }
            }
        }

        matches.sort();
        db::record_audit_log(
            conn,
            actor,
            "fs.search",
            Some(&normalize_display_path(&resolved.canonical)),
            "ok",
            Some(&policy.tier),
        )?;
        Ok(matches)
    }

    #[allow(dead_code)]
    pub fn create_dir(
        &self,
        conn: &Connection,
        path: &Path,
        actor: &str,
    ) -> Result<(), FsGuardError> {
        let (resolved, policy) = self.authorize_path(conn, path, "fs.mkdir", actor)?;
        let display = normalize_display_path(&resolved.canonical);
        if policy.tier == "ro" {
            let _ = db::record_audit_log(
                conn,
                actor,
                "fs.mkdir",
                Some(&display),
                "denied",
                Some("ro_policy"),
            );
            return Err(FsGuardError::PermissionDenied {
                operation: "mkdir".to_string(),
                tier: policy.tier,
                path: display,
            });
        }

        fs::create_dir_all(&resolved.canonical)?;
        db::record_audit_log(
            conn,
            actor,
            "fs.mkdir",
            Some(&display),
            "ok",
            Some(&policy.tier),
        )?;
        Ok(())
    }

    /// Writes a file under policy enforcement.
    /// - `RO`: always rejected.
    /// - `RW-NoDelete`: rejects truncate-to-zero on existing non-empty files and automatically
    ///   creates a Shadow Backup in `.myagent/trash-history/` BEFORE modifying any existing file.
    /// - `Full`: writes directly within the allowed tree.
    #[allow(dead_code)]
    pub fn write_file(
        &self,
        conn: &mut Connection,
        path: &Path,
        content: &[u8],
        actor: &str,
    ) -> Result<Option<ShadowBackupEntry>, FsGuardError> {
        let (resolved, policy) = self.authorize_path(conn, path, "fs.write", actor)?;
        let display = normalize_display_path(&resolved.canonical);

        if policy.tier == "ro" {
            let _ = db::record_audit_log(
                conn,
                actor,
                "fs.write",
                Some(&display),
                "denied",
                Some("ro_policy"),
            );
            return Err(FsGuardError::PermissionDenied {
                operation: "write".to_string(),
                tier: policy.tier,
                path: display,
            });
        }

        let mut created_backup = None;
        if let Ok(existing_meta) = fs::symlink_metadata(&resolved.canonical) {
            if is_symlink_or_reparse(&existing_meta) {
                let _ = db::record_audit_log(
                    conn,
                    actor,
                    "fs.write",
                    Some(&display),
                    "denied",
                    Some("symlink_leaf_write_blocked"),
                );
                return Err(FsGuardError::SymlinkEscape(display));
            }
            if existing_meta.is_dir() {
                return Err(FsGuardError::InvalidInput(format!(
                    "target path is a directory: {display}"
                )));
            }

            if policy.tier == "rw_no_delete" {
                if existing_meta.len() > 0 && content.is_empty() {
                    let _ = db::record_audit_log(
                        conn,
                        actor,
                        "fs.write",
                        Some(&display),
                        "denied",
                        Some("truncate_to_zero_blocked"),
                    );
                    return Err(FsGuardError::TruncateToZeroBlocked(display));
                }

                // Mandatory Shadow Backup BEFORE overwriting an existing file in RW-NoDelete mode.
                created_backup = Some(self.create_shadow_backup(
                    conn,
                    &policy.id,
                    &resolved.canonical,
                    "pre_write",
                    actor,
                )?);
            }
        }

        if let Some(parent) = resolved.canonical.parent() {
            fs::create_dir_all(parent)?;
        }
        fs::write(&resolved.canonical, content)?;

        db::record_audit_log(
            conn,
            actor,
            "fs.write",
            Some(&display),
            "ok",
            Some(&policy.tier),
        )?;
        Ok(created_backup)
    }

    #[allow(dead_code)]
    pub fn rename_path(
        &self,
        conn: &mut Connection,
        src: &Path,
        dst: &Path,
        actor: &str,
    ) -> Result<(), FsGuardError> {
        let (resolved_src, src_policy) = self.authorize_path(conn, src, "fs.rename", actor)?;
        let src_display = normalize_display_path(&resolved_src.canonical);

        if src_policy.tier == "ro" {
            let _ = db::record_audit_log(
                conn,
                actor,
                "fs.rename",
                Some(&src_display),
                "denied",
                Some("ro_policy"),
            );
            return Err(FsGuardError::PermissionDenied {
                operation: "rename".to_string(),
                tier: src_policy.tier,
                path: src_display,
            });
        }

        // Prevent moving the policy root directory itself.
        let src_root_canon = fs::canonicalize(&src_policy.root_path)?;
        if paths_equal(&resolved_src.canonical, &src_root_canon) {
            let _ = db::record_audit_log(
                conn,
                actor,
                "fs.rename",
                Some(&src_display),
                "denied",
                Some("cannot_rename_policy_root"),
            );
            return Err(FsGuardError::PermissionDenied {
                operation: "rename".to_string(),
                tier: src_policy.tier,
                path: src_display,
            });
        }

        let (resolved_dst, dst_policy) = self.authorize_path(conn, dst, "fs.rename", actor)?;
        let dst_display = normalize_display_path(&resolved_dst.canonical);

        if dst_policy.tier == "ro" {
            let _ = db::record_audit_log(
                conn,
                actor,
                "fs.rename",
                Some(&dst_display),
                "denied",
                Some("dst_ro_policy"),
            );
            return Err(FsGuardError::PermissionDenied {
                operation: "rename".to_string(),
                tier: dst_policy.tier,
                path: dst_display,
            });
        }

        // Under RW-NoDelete, renaming outside the source policy's allowed tree is strictly blocked.
        if src_policy.tier == "rw_no_delete" && src_policy.id != dst_policy.id {
            let _ = db::record_audit_log(
                conn,
                actor,
                "fs.rename",
                Some(&src_display),
                "denied",
                Some("rename_outside_allowed_tree"),
            );
            return Err(FsGuardError::DeleteBlocked {
                operation: "rename_outside_tree".to_string(),
                path: dst_display,
            });
        }

        // If renaming onto an existing file in RW-NoDelete, create a Shadow Backup of destination first.
        if dst_policy.tier == "rw_no_delete" {
            if let Ok(dst_meta) = fs::symlink_metadata(&resolved_dst.canonical) {
                if dst_meta.is_file() {
                    let _ = self.create_shadow_backup(
                        conn,
                        &dst_policy.id,
                        &resolved_dst.canonical,
                        "pre_write",
                        actor,
                    )?;
                }
            }
        }

        if let Some(parent) = resolved_dst.canonical.parent() {
            fs::create_dir_all(parent)?;
        }
        fs::rename(&resolved_src.canonical, &resolved_dst.canonical)?;

        db::record_audit_log(
            conn,
            actor,
            "fs.rename",
            Some(&src_display),
            "ok",
            Some(&dst_display),
        )?;
        Ok(())
    }

    #[allow(dead_code)]
    pub fn delete_file(
        &self,
        conn: &mut Connection,
        path: &Path,
        actor: &str,
    ) -> Result<Option<ShadowBackupEntry>, FsGuardError> {
        let (resolved, policy) = self.authorize_path(conn, path, "fs.delete", actor)?;
        let display = normalize_display_path(&resolved.canonical);

        match policy.tier.as_str() {
            "ro" => {
                let _ = db::record_audit_log(
                    conn,
                    actor,
                    "fs.delete",
                    Some(&display),
                    "denied",
                    Some("ro_policy"),
                );
                return Err(FsGuardError::PermissionDenied {
                    operation: "delete".to_string(),
                    tier: policy.tier,
                    path: display,
                });
            }
            "rw_no_delete" => {
                let _ = db::record_audit_log(
                    conn,
                    actor,
                    "fs.delete",
                    Some(&display),
                    "denied",
                    Some("rw_no_delete_policy"),
                );
                return Err(FsGuardError::DeleteBlocked {
                    operation: "delete".to_string(),
                    path: display,
                });
            }
            "full" => {}
            other => {
                return Err(FsGuardError::InvalidInput(format!(
                    "unknown tier in database: {other}"
                )));
            }
        }

        let meta = fs::symlink_metadata(&resolved.canonical)?;
        if meta.is_dir() {
            return Err(FsGuardError::InvalidInput(format!(
                "use remove_dir for directories: {display}"
            )));
        }

        let mut soft_backup = None;
        if policy.soft_delete && meta.is_file() {
            soft_backup = Some(self.create_shadow_backup(
                conn,
                &policy.id,
                &resolved.canonical,
                "soft_delete",
                actor,
            )?);
        }

        fs::remove_file(&resolved.canonical)?;
        db::record_audit_log(
            conn,
            actor,
            "fs.delete",
            Some(&display),
            "ok",
            Some(if policy.soft_delete {
                "full_soft_delete"
            } else {
                "full_hard_delete"
            }),
        )?;
        Ok(soft_backup)
    }

    #[allow(dead_code)]
    pub fn remove_dir(
        &self,
        conn: &mut Connection,
        path: &Path,
        recursive: bool,
        actor: &str,
    ) -> Result<(), FsGuardError> {
        let (resolved, policy) = self.authorize_path(conn, path, "fs.rmdir", actor)?;
        let display = normalize_display_path(&resolved.canonical);

        match policy.tier.as_str() {
            "ro" => {
                let _ = db::record_audit_log(
                    conn,
                    actor,
                    "fs.rmdir",
                    Some(&display),
                    "denied",
                    Some("ro_policy"),
                );
                return Err(FsGuardError::PermissionDenied {
                    operation: "rmdir".to_string(),
                    tier: policy.tier,
                    path: display,
                });
            }
            "rw_no_delete" => {
                let _ = db::record_audit_log(
                    conn,
                    actor,
                    "fs.rmdir",
                    Some(&display),
                    "denied",
                    Some("rw_no_delete_policy"),
                );
                return Err(FsGuardError::DeleteBlocked {
                    operation: "rmdir".to_string(),
                    path: display,
                });
            }
            "full" => {}
            other => {
                return Err(FsGuardError::InvalidInput(format!(
                    "unknown tier in database: {other}"
                )));
            }
        }

        // Never allow deleting the policy root itself.
        let policy_root_canon = fs::canonicalize(&policy.root_path)?;
        if paths_equal(&resolved.canonical, &policy_root_canon) {
            let _ = db::record_audit_log(
                conn,
                actor,
                "fs.rmdir",
                Some(&display),
                "denied",
                Some("cannot_delete_policy_root"),
            );
            return Err(FsGuardError::PermissionDenied {
                operation: "rmdir".to_string(),
                tier: policy.tier,
                path: display,
            });
        }

        if recursive {
            fs::remove_dir_all(&resolved.canonical)?;
        } else {
            fs::remove_dir(&resolved.canonical)?;
        }

        db::record_audit_log(
            conn,
            actor,
            "fs.rmdir",
            Some(&display),
            "ok",
            Some(&policy.tier),
        )?;
        Ok(())
    }

    // -------------------------------------------------------------------------
    // Internal helpers
    // -------------------------------------------------------------------------

    fn authorize_path(
        &self,
        conn: &Connection,
        raw_path: &Path,
        audit_action: &str,
        actor: &str,
    ) -> Result<(ResolvedPath, FsPolicyRule), FsGuardError> {
        let resolved = match resolve_target_path(raw_path) {
            Ok(r) => r,
            Err(err) => {
                let _ = db::record_audit_log(
                    conn,
                    actor,
                    audit_action,
                    Some(&raw_path.display().to_string()),
                    "denied",
                    Some(&err.to_string()),
                );
                return Err(err);
            }
        };

        let display = normalize_display_path(&resolved.canonical);
        if is_path_within(&resolved.canonical, &self.canonical_data_dir) {
            let _ = db::record_audit_log(
                conn,
                actor,
                audit_action,
                Some(&display),
                "denied",
                Some("protected_data_dir"),
            );
            return Err(FsGuardError::ProtectedSystemPath(display));
        }

        let policies = self.list_policies(conn)?;
        // Longest-prefix (most specific) policy wins.
        let mut best: Option<(usize, FsPolicyRule)> = None;
        for policy in policies {
            let Ok(root_canon) = fs::canonicalize(&policy.root_path) else {
                continue;
            };
            if is_path_within(&resolved.canonical, &root_canon) {
                let depth = root_canon.components().count();
                if best
                    .as_ref()
                    .is_none_or(|(best_depth, _)| depth > *best_depth)
                {
                    best = Some((depth, policy));
                }
            }
        }

        match best {
            Some((_, policy)) => Ok((resolved, policy)),
            None => {
                let reason = if resolved.encountered_symlink {
                    "symlink_escape"
                } else {
                    "outside_policy"
                };
                let _ = db::record_audit_log(
                    conn,
                    actor,
                    audit_action,
                    Some(&display),
                    "denied",
                    Some(reason),
                );
                if resolved.encountered_symlink {
                    Err(FsGuardError::SymlinkEscape(display))
                } else {
                    Err(FsGuardError::PathOutsidePolicy(display))
                }
            }
        }
    }

    fn create_shadow_backup(
        &self,
        conn: &mut Connection,
        policy_id: &str,
        canonical_source: &Path,
        reason: &str,
        actor: &str,
    ) -> Result<ShadowBackupEntry, FsGuardError> {
        fs::create_dir_all(&self.canonical_trash_dir)?;
        let backup_id = Uuid::new_v4().to_string();
        let file_name = canonical_source
            .file_name()
            .map(|n| sanitize_backup_filename(&n.to_string_lossy()))
            .unwrap_or_else(|| "file".to_string());
        let backup_path = self
            .canonical_trash_dir
            .join(format!("{backup_id}_{file_name}.bak"));

        let size_bytes = fs::copy(canonical_source, &backup_path)? as i64;
        let original_display = normalize_display_path(canonical_source);
        let backup_display = normalize_display_path(&backup_path);

        let db_res = (|| -> Result<(), FsGuardError> {
            let tx = conn.transaction()?;
            tx.execute(
                "INSERT INTO fs_shadow_backups (id, policy_id, original_path, backup_path, size_bytes, reason)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                rusqlite::params![
                    &backup_id,
                    policy_id,
                    &original_display,
                    &backup_display,
                    size_bytes,
                    reason
                ],
            )?;
            db::record_audit_log(
                &tx,
                actor,
                "fs.backup.create",
                Some(&original_display),
                "ok",
                Some(reason),
            )?;
            tx.commit()?;
            Ok(())
        })();

        if let Err(err) = db_res {
            let _ = fs::remove_file(&backup_path);
            return Err(err);
        }

        load_backup_by_id(conn, &backup_id)?.ok_or(FsGuardError::NotFound(backup_id))
    }
}

/// Resolves an absolute target path component-by-component, canonicalizing every existing
/// prefix and immediately rejecting dangling symlinks or escaping `..` traversals.
fn resolve_target_path(raw: &Path) -> Result<ResolvedPath, FsGuardError> {
    if !raw.is_absolute() {
        return Err(FsGuardError::InvalidInput(format!(
            "path must be absolute: {}",
            raw.display()
        )));
    }

    let mut cur = PathBuf::new();
    let mut encountered_symlink = false;

    for comp in raw.components() {
        match comp {
            Component::Prefix(p) => cur.push(p.as_os_str()),
            Component::RootDir => cur.push(comp.as_os_str()),
            Component::CurDir => {}
            Component::ParentDir => {
                // Canonicalize before popping `..` so symlinks are resolved first.
                if let Ok(meta) = fs::symlink_metadata(&cur) {
                    if is_symlink_or_reparse(&meta) {
                        encountered_symlink = true;
                        cur = fs::canonicalize(&cur)
                            .map_err(|_| FsGuardError::SymlinkEscape(raw.display().to_string()))?;
                    } else if let Ok(real) = fs::canonicalize(&cur) {
                        cur = real;
                    }
                }
                if !cur.pop() {
                    return Err(FsGuardError::PathTraversal(raw.display().to_string()));
                }
            }
            Component::Normal(seg) => {
                cur.push(seg);
                match fs::symlink_metadata(&cur) {
                    Ok(meta) => {
                        if is_symlink_or_reparse(&meta) {
                            encountered_symlink = true;
                            cur = fs::canonicalize(&cur).map_err(|_| {
                                FsGuardError::SymlinkEscape(raw.display().to_string())
                            })?;
                        } else if let Ok(real) = fs::canonicalize(&cur) {
                            cur = real;
                        }
                    }
                    Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
                        // Non-existent suffix; keep parent already canonicalized.
                    }
                    Err(err) => return Err(FsGuardError::Io(err.to_string())),
                }
            }
        }
    }

    if let Ok(meta) = fs::symlink_metadata(&cur) {
        if is_symlink_or_reparse(&meta) {
            encountered_symlink = true;
            cur = fs::canonicalize(&cur)
                .map_err(|_| FsGuardError::SymlinkEscape(raw.display().to_string()))?;
        } else if let Ok(real) = fs::canonicalize(&cur) {
            cur = real;
        }
    }

    Ok(ResolvedPath {
        canonical: cur,
        encountered_symlink,
    })
}

fn is_symlink_or_reparse(meta: &fs::Metadata) -> bool {
    if meta.file_type().is_symlink() {
        return true;
    }
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::fs::MetadataExt;
        const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x0400;
        (meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT) != 0
    }
    #[cfg(not(target_os = "windows"))]
    {
        false
    }
}

fn normalize_component_key(comp: Component<'_>) -> String {
    let raw = comp.as_os_str().to_string_lossy();
    #[cfg(target_os = "windows")]
    {
        // Strip extended-length prefix for uniform comparison across canonicalized & non-canonicalized components.
        let stripped = raw
            .strip_prefix(r"\\?\UNC\")
            .map(|rest| format!(r"\\{rest}"))
            .or_else(|| raw.strip_prefix(r"\\?\").map(ToOwned::to_owned))
            .unwrap_or_else(|| raw.into_owned());
        stripped.to_ascii_lowercase()
    }
    #[cfg(not(target_os = "windows"))]
    {
        raw.into_owned()
    }
}

fn is_path_within(candidate: &Path, root: &Path) -> bool {
    let cand_parts: Vec<String> = candidate
        .components()
        .map(normalize_component_key)
        .collect();
    let root_parts: Vec<String> = root.components().map(normalize_component_key).collect();
    if root_parts.is_empty() || cand_parts.len() < root_parts.len() {
        return false;
    }
    cand_parts[..root_parts.len()] == root_parts[..]
}

fn paths_equal(a: &Path, b: &Path) -> bool {
    let a_parts: Vec<String> = a.components().map(normalize_component_key).collect();
    let b_parts: Vec<String> = b.components().map(normalize_component_key).collect();
    a_parts == b_parts
}

fn normalize_display_path(path: &Path) -> String {
    let raw = path.display().to_string();
    #[cfg(target_os = "windows")]
    {
        if let Some(rest) = raw.strip_prefix(r"\\?\UNC\") {
            return format!(r"\\{rest}");
        }
        if let Some(rest) = raw.strip_prefix(r"\\?\") {
            return rest.to_string();
        }
    }
    raw
}

fn sanitize_backup_filename(name: &str) -> String {
    let cleaned: String = name
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_') {
                c
            } else {
                '_'
            }
        })
        .take(64)
        .collect();
    if cleaned.is_empty() {
        "file".to_string()
    } else {
        cleaned
    }
}

fn load_policy_by_id(conn: &Connection, id: &str) -> Result<Option<FsPolicyRule>, FsGuardError> {
    conn.query_row(
        "SELECT id, root_path, tier, soft_delete, label, created_at, updated_at
         FROM fs_policy_rules
         WHERE id = ?1",
        [id],
        |row| {
            Ok(FsPolicyRule {
                id: row.get(0)?,
                root_path: row.get(1)?,
                tier: row.get(2)?,
                soft_delete: row.get::<_, i64>(3)? != 0,
                label: row.get(4)?,
                created_at: row.get(5)?,
                updated_at: row.get(6)?,
            })
        },
    )
    .optional()
    .map_err(FsGuardError::from)
}

fn load_backup_by_id(
    conn: &Connection,
    id: &str,
) -> Result<Option<ShadowBackupEntry>, FsGuardError> {
    conn.query_row(
        "SELECT id, policy_id, original_path, backup_path, size_bytes, reason, created_at, restored_at
         FROM fs_shadow_backups
         WHERE id = ?1",
        [id],
        |row| {
            Ok(ShadowBackupEntry {
                id: row.get(0)?,
                policy_id: row.get(1)?,
                original_path: row.get(2)?,
                backup_path: row.get(3)?,
                size_bytes: row.get(4)?,
                reason: row.get(5)?,
                created_at: row.get(6)?,
                restored_at: row.get(7)?,
            })
        },
    )
    .optional()
    .map_err(FsGuardError::from)
}

#[cfg(test)]
mod tests {
    use super::*;

    struct TestEnv {
        base: PathBuf,
        data_dir: PathBuf,
        conn: Connection,
        guard: FsPolicyGuard,
    }

    impl TestEnv {
        fn new(name: &str) -> Self {
            let base =
                std::env::temp_dir().join(format!("myagent_fs_guard_{name}_{}", Uuid::new_v4()));
            let data_dir = base.join(".myagent");
            fs::create_dir_all(&data_dir).unwrap();
            let conn = db::init_database(&data_dir.join("myagent.db")).unwrap();
            let guard = FsPolicyGuard::new(&data_dir).unwrap();
            Self {
                base,
                data_dir,
                conn,
                guard,
            }
        }
    }

    impl Drop for TestEnv {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.base);
        }
    }

    #[test]
    fn enforces_ro_tier_allowing_reads_and_blocking_all_mutations() {
        let mut env = TestEnv::new("ro");
        let ro_dir = env.base.join("docs_ro");
        fs::create_dir_all(&ro_dir).unwrap();
        let file = ro_dir.join("readme.txt");
        fs::write(&file, b"important docs").unwrap();

        env.guard
            .upsert_policy(
                &mut env.conn,
                &ro_dir.display().to_string(),
                "ro",
                true,
                Some("Docs"),
            )
            .unwrap();

        // Allowed operations: read, stat, list, search
        let content = env.guard.read_file(&env.conn, &file, "agent").unwrap();
        assert_eq!(content, b"important docs");
        let stat = env.guard.stat_path(&env.conn, &file, "agent").unwrap();
        assert_eq!(stat.size_bytes, 14);
        let listed = env.guard.list_dir(&env.conn, &ro_dir, "agent").unwrap();
        assert_eq!(listed.len(), 1);
        let found = env
            .guard
            .search_files(&env.conn, &ro_dir, "readme", "agent")
            .unwrap();
        assert_eq!(found.len(), 1);

        // Blocked operations: write, mkdir, rename, delete, rmdir
        assert!(matches!(
            env.guard
                .write_file(&mut env.conn, &file, b"hacked", "agent"),
            Err(FsGuardError::PermissionDenied { .. })
        ));
        assert!(matches!(
            env.guard
                .create_dir(&env.conn, &ro_dir.join("sub"), "agent"),
            Err(FsGuardError::PermissionDenied { .. })
        ));
        assert!(matches!(
            env.guard
                .rename_path(&mut env.conn, &file, &ro_dir.join("moved.txt"), "agent"),
            Err(FsGuardError::PermissionDenied { .. })
        ));
        assert!(matches!(
            env.guard.delete_file(&mut env.conn, &file, "agent"),
            Err(FsGuardError::PermissionDenied { .. })
        ));
        assert!(matches!(
            env.guard.remove_dir(&mut env.conn, &ro_dir, false, "agent"),
            Err(FsGuardError::PermissionDenied { .. })
        ));
        assert_eq!(fs::read(&file).unwrap(), b"important docs");
    }

    #[test]
    fn enforces_rw_no_delete_with_shadow_backup_restore_and_blocks_destructive_ops() {
        let mut env = TestEnv::new("rw_no_delete");
        let work_dir = env.base.join("work_rw");
        let other_dir = env.base.join("other_full");
        fs::create_dir_all(&work_dir).unwrap();
        fs::create_dir_all(&other_dir).unwrap();
        let file = work_dir.join("notes.md");
        fs::write(&file, b"v1 original content").unwrap();

        env.guard
            .upsert_policy(
                &mut env.conn,
                &work_dir.display().to_string(),
                "rw_no_delete",
                true,
                Some("Work"),
            )
            .unwrap();
        env.guard
            .upsert_policy(
                &mut env.conn,
                &other_dir.display().to_string(),
                "full",
                true,
                Some("Scratch"),
            )
            .unwrap();

        // Editing an existing file MUST create a Shadow Backup in .myagent/trash-history/
        let backup = env
            .guard
            .write_file(&mut env.conn, &file, b"v2 modified content", "agent")
            .unwrap()
            .expect("shadow backup must be created before edit");
        assert_eq!(backup.reason, "pre_write");
        assert!(Path::new(&backup.backup_path).exists());
        assert!(is_path_within(
            &fs::canonicalize(&backup.backup_path).unwrap(),
            &fs::canonicalize(env.data_dir.join("trash-history")).unwrap()
        ));
        assert_eq!(fs::read(&file).unwrap(), b"v2 modified content");

        // Truncate-to-zero on existing non-empty file MUST be blocked
        assert!(matches!(
            env.guard.write_file(&mut env.conn, &file, b"", "agent"),
            Err(FsGuardError::TruncateToZeroBlocked(_))
        ));
        assert_eq!(fs::read(&file).unwrap(), b"v2 modified content");

        // Creating a brand-new file & subdir IS allowed
        env.guard
            .create_dir(&env.conn, &work_dir.join("nested"), "agent")
            .unwrap();
        let created_backup = env
            .guard
            .write_file(
                &mut env.conn,
                &work_dir.join("nested").join("new.txt"),
                b"hello",
                "agent",
            )
            .unwrap();
        assert!(created_backup.is_none());

        // Delete, rmdir, and rename outside allowed tree MUST be blocked
        assert!(matches!(
            env.guard.delete_file(&mut env.conn, &file, "agent"),
            Err(FsGuardError::DeleteBlocked { .. })
        ));
        assert!(matches!(
            env.guard
                .remove_dir(&mut env.conn, &work_dir.join("nested"), true, "agent"),
            Err(FsGuardError::DeleteBlocked { .. })
        ));
        assert!(matches!(
            env.guard
                .rename_path(&mut env.conn, &file, &other_dir.join("stolen.md"), "agent"),
            Err(FsGuardError::DeleteBlocked { .. })
        ));

        // One-click restore brings back v1 original content
        let restored = env
            .guard
            .restore_shadow_backup(&mut env.conn, &backup.id, "user")
            .unwrap();
        assert!(restored.restored_at.is_some());
        assert_eq!(fs::read(&file).unwrap(), b"v1 original content");
    }

    #[test]
    fn enforces_full_tier_with_optional_soft_delete_and_root_protection() {
        let mut env = TestEnv::new("full");
        let full_dir = env.base.join("sandbox_full");
        let sub = full_dir.join("temp_dir");
        fs::create_dir_all(&sub).unwrap();
        let file = sub.join("ephemeral.txt");
        fs::write(&file, b"recoverable payload").unwrap();

        env.guard
            .upsert_policy(
                &mut env.conn,
                &full_dir.display().to_string(),
                "full",
                true,
                Some("Full Sandbox"),
            )
            .unwrap();

        // Soft-delete moves copy to trash-history before unlink
        let soft_backup = env
            .guard
            .delete_file(&mut env.conn, &file, "agent")
            .unwrap()
            .expect("soft_delete=true should record backup");
        assert_eq!(soft_backup.reason, "soft_delete");
        assert!(!file.exists());

        // Restoring recovers the deleted file
        env.guard
            .restore_shadow_backup(&mut env.conn, &soft_backup.id, "user")
            .unwrap();
        assert_eq!(fs::read(&file).unwrap(), b"recoverable payload");

        // Deleting subdirectory succeeds, but deleting the policy root itself is blocked
        env.guard
            .remove_dir(&mut env.conn, &sub, true, "agent")
            .unwrap();
        assert!(!sub.exists());
        assert!(matches!(
            env.guard
                .remove_dir(&mut env.conn, &full_dir, true, "agent"),
            Err(FsGuardError::PermissionDenied { .. })
        ));
    }

    #[test]
    fn blocks_parent_traversal_protected_data_dir_and_symlink_or_junction_escapes() {
        let mut env = TestEnv::new("escapes");
        let allowed = env.base.join("allowed");
        let outside = env.base.join("outside_secret");
        fs::create_dir_all(&allowed).unwrap();
        fs::create_dir_all(&outside).unwrap();
        let outside_file = outside.join("secret.txt");
        fs::write(&outside_file, b"top secret").unwrap();

        env.guard
            .upsert_policy(
                &mut env.conn,
                &allowed.display().to_string(),
                "full",
                false,
                None,
            )
            .unwrap();

        // 1. ../ path traversal MUST be blocked (both existing and non-existing targets)
        let traversal_read = allowed.join("..").join("outside_secret").join("secret.txt");
        assert!(matches!(
            env.guard.read_file(&env.conn, &traversal_read, "agent"),
            Err(FsGuardError::PathOutsidePolicy(_))
        ));
        let traversal_write = allowed
            .join("sub")
            .join("..")
            .join("..")
            .join("outside_secret")
            .join("pwn.txt");
        assert!(matches!(
            env.guard
                .write_file(&mut env.conn, &traversal_write, b"x", "agent"),
            Err(FsGuardError::PathOutsidePolicy(_))
        ));

        // 2. Protected .myagent data directory MUST be rejected even if a parent directory is authorized
        assert!(matches!(
            env.guard.upsert_policy(
                &mut env.conn,
                &env.data_dir.display().to_string(),
                "full",
                false,
                None,
            ),
            Err(FsGuardError::ProtectedSystemPath(_))
        ));
        env.guard
            .upsert_policy(
                &mut env.conn,
                &env.base.display().to_string(),
                "full",
                false,
                None,
            )
            .unwrap();
        assert!(matches!(
            env.guard
                .read_file(&env.conn, &env.data_dir.join("myagent.db"), "agent"),
            Err(FsGuardError::ProtectedSystemPath(_))
        ));

        // 3. Real OS directory junction (Windows) or symlink (Unix) escape outside allowed tree
        let isolated = env.base.join("isolated_tree");
        let outside_target = env.base.join("outside_target");
        fs::create_dir_all(&isolated).unwrap();
        fs::create_dir_all(&outside_target).unwrap();
        fs::write(outside_target.join("vault.txt"), b"outside").unwrap();

        // Remove broad base policy so only `isolated` is authorized
        for rule in env.guard.list_policies(&env.conn).unwrap() {
            env.guard.delete_policy(&mut env.conn, &rule.id).unwrap();
        }
        env.guard
            .upsert_policy(
                &mut env.conn,
                &isolated.display().to_string(),
                "full",
                false,
                None,
            )
            .unwrap();

        let escape_link = isolated.join("escape_link");
        #[cfg(target_os = "windows")]
        {
            let status = std::process::Command::new("cmd")
                .args([
                    "/C",
                    "mklink",
                    "/J",
                    &escape_link.display().to_string(),
                    &outside_target.display().to_string(),
                ])
                .status()
                .expect("spawn mklink /J");
            assert!(status.success(), "mklink /J must succeed on Windows");
        }
        #[cfg(not(target_os = "windows"))]
        {
            std::os::unix::fs::symlink(&outside_target, &escape_link).unwrap();
        }

        // Reading, writing, or listing through the escape link MUST be blocked!
        assert!(matches!(
            env.guard
                .read_file(&env.conn, &escape_link.join("vault.txt"), "agent"),
            Err(FsGuardError::SymlinkEscape(_))
        ));
        assert!(matches!(
            env.guard.write_file(
                &mut env.conn,
                &escape_link.join("evil_new.txt"),
                b"boom",
                "agent",
            ),
            Err(FsGuardError::SymlinkEscape(_))
        ));

        // Audit log must contain denied records for these attempts
        let logs = db::list_audit_logs(&env.conn, 50).unwrap();
        assert!(logs.iter().any(|l| l.status == "denied"));
    }
}
