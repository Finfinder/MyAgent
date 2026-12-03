use cap_std::ambient_authority;
use cap_std::fs::{Dir, OpenOptions};
use rusqlite::{Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use std::fs;
use std::io;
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
    #[error(
        "Destructive operation '{operation}' is strictly blocked under RW-NoDelete policy for {path}"
    )]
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

impl From<io::Error> for FsGuardError {
    fn from(value: io::Error) -> Self {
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

/// Handle-pinned authorization result: retains the opened `cap_std::fs::Dir` handle
/// for the verified policy root so callers execute handle-relative, no-follow operations
/// instead of reopening raw pathnames (eliminating TOCTOU directory-swap races).
struct AuthorizedEntry {
    policy: FsPolicyRule,
    root_dir: Dir,
    root_canon: PathBuf,
    /// Relative path inside `root_dir` (empty `PathBuf` means the policy root itself).
    rel_path: PathBuf,
    /// Full path of the directory entry (without dereferencing the final component).
    entry_path: PathBuf,
    display_path: String,
}

struct PlannedRemovalNode {
    /// Path relative to the policy root (`root_dir`).
    rel_path: PathBuf,
    is_dir: bool,
    is_symlink_dir: bool,
    is_symlink_file: bool,
}

/// 3-tier Filesystem Policy Guard enforcing `RO`, `RW-NoDelete` (with automatic Shadow Backup
/// in `.myagent/trash-history/`), and `Full` access rules using handle-pinned `cap_std::fs::Dir`
/// operations, no-follow traversal, symlink/junction escape protection, and immutable SQLite
/// audit logging.
pub struct FsPolicyGuard {
    canonical_data_dir: PathBuf,
    canonical_trash_dir: PathBuf,
    /// Pinned directory handle to `.myagent/trash-history/` for TOCTOU-free backups & restores.
    trash_dir: Dir,
}

impl FsPolicyGuard {
    pub fn new(data_dir: &Path) -> Result<Self, FsGuardError> {
        let trash_path = data_dir.join("trash-history");
        fs::create_dir_all(&trash_path)?;
        let canonical_data_dir = fs::canonicalize(data_dir)?;
        let canonical_trash_dir = fs::canonicalize(&trash_path)?;
        let trash_dir = Dir::open_ambient_dir(&canonical_trash_dir, ambient_authority())?;
        Ok(Self {
            canonical_data_dir,
            canonical_trash_dir,
            trash_dir,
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
    /// Rejects symlinked roots and paths inside MyAgent's own protected `.myagent` data directory.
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

        let existing = self
            .list_policies(conn)?
            .into_iter()
            .find(|rule| paths_equal(Path::new(&rule.root_path), &canonical));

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
        let managed_acl_active: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM fs_policy_ntfs_acls WHERE policy_id = ?1",
                [id],
                |row| row.get(0),
            )
            .unwrap_or(0);
        if managed_acl_active > 0 {
            let _ = db::record_audit_log(
                conn,
                "user",
                "fs.policy.delete",
                Some(&existing.root_path),
                "denied",
                Some("ntfs_acl_active"),
            );
            return Err(FsGuardError::InvalidInput(
                "Disable Windows NTFS DENY Delete protection before removing this folder policy"
                    .to_string(),
            ));
        }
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

    /// Restores a Shadow Backup snapshot back to its exact canonical original path.
    /// - Reads strictly through the pinned `.myagent/trash-history/` `Dir` handle.
    /// - Rejects if the destination or any parent component was replaced with a symlink/junction
    ///   or no longer resolves to the recorded original path within a valid policy root.
    /// - Snapshots any existing destination file before overwriting so restore is undoable
    ///   (preserving `v2` when restoring `v1` under `RW-NoDelete`).
    pub fn restore_shadow_backup(
        &self,
        conn: &mut Connection,
        backup_id: &str,
        actor: &str,
    ) -> Result<ShadowBackupEntry, FsGuardError> {
        let entry = load_backup_by_id(conn, backup_id)?
            .ok_or_else(|| FsGuardError::NotFound(backup_id.to_string()))?;

        // 1. Verify backup path strictly inside `.myagent/trash-history/` and open via pinned handle.
        let backup_file_name =
            self.extract_trash_filename(&entry.backup_path)
                .ok_or_else(|| {
                    let _ = db::record_audit_log(
                        conn,
                        actor,
                        "fs.backup.restore",
                        Some(&entry.original_path),
                        "denied",
                        Some("backup_outside_trash_history"),
                    );
                    FsGuardError::SymlinkEscape(entry.backup_path.clone())
                })?;

        let backup_meta = self
            .trash_dir
            .symlink_metadata(&backup_file_name)
            .map_err(|e| {
                FsGuardError::NotFound(format!("backup file missing on disk ({}): {e}", entry.id))
            })?;
        if is_cap_symlink(&backup_meta) || !backup_meta.is_file() {
            let _ = db::record_audit_log(
                conn,
                actor,
                "fs.backup.restore",
                Some(&entry.original_path),
                "denied",
                Some("backup_symlink_or_non_file"),
            );
            return Err(FsGuardError::SymlinkEscape(entry.backup_path));
        }

        // 2. Verify destination has zero symlinks/junctions along its path, still matches the
        //    recorded canonical original path, is outside `.myagent`, and sits inside a valid policy.
        let orig_path = Path::new(&entry.original_path);
        verify_no_symlinks_along_path(orig_path).inspect_err(|_| {
            let _ = db::record_audit_log(
                conn,
                actor,
                "fs.backup.restore",
                Some(&entry.original_path),
                "denied",
                Some("restore_symlink_blocked"),
            );
        })?;

        let auth = self.authorize_entry(conn, orig_path, false, "fs.backup.restore", actor)?;
        if !paths_equal(&auth.entry_path, orig_path) {
            let _ = db::record_audit_log(
                conn,
                actor,
                "fs.backup.restore",
                Some(&entry.original_path),
                "denied",
                Some("restore_path_mismatch"),
            );
            return Err(FsGuardError::SymlinkEscape(entry.original_path));
        }

        let (parent_dir, file_name) =
            open_or_create_pinned_parent(&auth.root_dir, &auth.rel_path, true)?;

        // 3. If destination already exists, reject symlinks/dirs and create a pre-restore Shadow
        //    Backup first so the overwritten version (e.g. v2 in RW-NoDelete) is never lost!
        if let Ok(existing_meta) = parent_dir.symlink_metadata(&file_name) {
            if is_cap_symlink(&existing_meta) {
                let _ = db::record_audit_log(
                    conn,
                    actor,
                    "fs.backup.restore",
                    Some(&entry.original_path),
                    "denied",
                    Some("restore_target_is_symlink"),
                );
                return Err(FsGuardError::SymlinkEscape(entry.original_path));
            }
            if existing_meta.is_dir() {
                return Err(FsGuardError::InvalidInput(format!(
                    "restore destination is a directory: {}",
                    entry.original_path
                )));
            }
            let _ = self.create_shadow_backup_from_pinned(
                conn,
                &auth.policy.id,
                &parent_dir,
                &file_name,
                &auth.display_path,
                "pre_write",
                actor,
            )?;
        }

        // 4. Stream directly from pinned backup handle into pinned destination handle (no pathname reopen).
        let mut src_file = self.trash_dir.open(&backup_file_name)?;
        let mut dst_opts = OpenOptions::new();
        dst_opts.write(true).create(true).truncate(true);
        let mut dst_file = parent_dir.open_with(&file_name, &dst_opts)?;
        io::copy(&mut src_file, &mut dst_file)?;
        dst_file.sync_all()?;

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

    /// Resolves the longest-prefix validated policy covering `raw_path`, if any.
    /// Used by the Shell AST Command Guard to enforce `RO` and `RW-NoDelete` rules.
    pub fn effective_policy_for_path(
        &self,
        conn: &Connection,
        raw_path: &Path,
    ) -> Result<Option<FsPolicyRule>, FsGuardError> {
        let Ok((resolved_path, _)) = resolve_path_preserving_leaf(raw_path, true) else {
            return Ok(None);
        };
        let policies = self.list_policies(conn)?;
        let mut best: Option<(usize, FsPolicyRule)> = None;
        for policy in policies {
            let persisted_root = Path::new(&policy.root_path);
            if !is_path_within(&resolved_path, persisted_root) {
                continue;
            }
            if let Ok(valid_canon) = validate_persisted_policy_root(&policy) {
                let depth = valid_canon.components().count();
                if best.as_ref().is_none_or(|(d, _)| depth > *d) {
                    best = Some((depth, policy));
                }
            }
        }
        Ok(best.map(|(_, p)| p))
    }

    /// Returns all validated persisted policies whose root is strictly inside `raw_path`
    /// (i.e. `raw_path` is an ancestor of that nested policy root).
    pub fn descendant_policies_for_path(
        &self,
        conn: &Connection,
        raw_path: &Path,
    ) -> Result<Vec<FsPolicyRule>, FsGuardError> {
        let Ok((resolved_path, _)) = resolve_path_preserving_leaf(raw_path, true) else {
            return Ok(Vec::new());
        };
        let policies = self.list_policies(conn)?;
        let mut matches = Vec::new();
        for policy in policies {
            let Ok(valid_canon) = validate_persisted_policy_root(&policy) else {
                continue;
            };
            if valid_canon != resolved_path && is_path_within(&valid_canon, &resolved_path) {
                matches.push(policy);
            }
        }
        Ok(matches)
    }

    /// Returns true if `raw_path` resolves inside `.myagent` or is an ancestor of `.myagent`.
    pub fn is_protected_data_path(&self, raw_path: &Path, include_ancestors: bool) -> bool {
        let Ok((resolved_path, _)) = resolve_path_preserving_leaf(raw_path, true) else {
            return false;
        };
        if is_path_within(&resolved_path, &self.canonical_data_dir) {
            return true;
        }
        include_ancestors && is_path_within(&self.canonical_data_dir, &resolved_path)
    }

    /// Loads and validates a persisted policy root by ID (ensuring it has not been replaced with a symlink).
    pub fn get_validated_policy_by_id(
        &self,
        conn: &Connection,
        policy_id: &str,
    ) -> Result<(FsPolicyRule, PathBuf), FsGuardError> {
        let policy = load_policy_by_id(conn, policy_id)?
            .ok_or_else(|| FsGuardError::NotFound(policy_id.to_string()))?;
        let canon = validate_persisted_policy_root(&policy)?;
        if is_path_within(&canon, &self.canonical_data_dir) {
            return Err(FsGuardError::ProtectedSystemPath(policy.root_path));
        }
        Ok((policy, canon))
    }

    // -------------------------------------------------------------------------
    // Policy-enforced, handle-pinned agent filesystem operations (RO / RW-NoDelete / Full)
    // -------------------------------------------------------------------------

    #[allow(dead_code)]
    pub fn read_file(
        &self,
        conn: &Connection,
        path: &Path,
        actor: &str,
    ) -> Result<Vec<u8>, FsGuardError> {
        let auth = self.authorize_entry(conn, path, true, "fs.read", actor)?;
        let (parent_dir, file_name) =
            open_or_create_pinned_parent(&auth.root_dir, &auth.rel_path, false)?;
        let bytes = parent_dir.read(&file_name)?;
        db::record_audit_log(
            conn,
            actor,
            "fs.read",
            Some(&auth.display_path),
            "ok",
            Some(&auth.policy.tier),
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
        let auth = self.authorize_entry(conn, path, true, "fs.stat", actor)?;
        let meta = if auth.rel_path.as_os_str().is_empty() {
            auth.root_dir.metadata(".")?
        } else {
            let (parent_dir, leaf) =
                open_or_create_pinned_parent(&auth.root_dir, &auth.rel_path, false)?;
            parent_dir.metadata(&leaf)?
        };
        let name = auth
            .entry_path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| auth.display_path.clone());
        db::record_audit_log(
            conn,
            actor,
            "fs.stat",
            Some(&auth.display_path),
            "ok",
            Some(&auth.policy.tier),
        )?;
        Ok(FsDirEntryInfo {
            name,
            path: auth.display_path,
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
        let auth = self.authorize_entry(conn, path, true, "fs.list", actor)?;
        let dir_handle = if auth.rel_path.as_os_str().is_empty() {
            auth.root_dir.try_clone()?
        } else {
            open_pinned_subdir(&auth.root_dir, &auth.rel_path)?
        };

        let mut entries = Vec::new();
        for item in dir_handle.entries()? {
            let item = item?;
            let file_name = item.file_name();
            let sym_meta = match dir_handle.symlink_metadata(&file_name) {
                Ok(m) => m,
                Err(_) => continue,
            };
            let child_full = auth.entry_path.join(&file_name);
            if is_path_within(&child_full, &self.canonical_data_dir) {
                continue;
            }
            if is_cap_symlink(&sym_meta) {
                // Skip symlinks/junctions whose resolved target escapes the policy root or points into `.myagent`.
                let Ok(target_canon) = fs::canonicalize(&child_full) else {
                    continue;
                };
                if is_path_within(&target_canon, &self.canonical_data_dir)
                    || !is_path_within(&target_canon, &auth.root_canon)
                {
                    continue;
                }
            }
            let meta = match dir_handle.metadata(&file_name) {
                Ok(m) => m,
                Err(_) => continue,
            };
            entries.push(FsDirEntryInfo {
                name: file_name.to_string_lossy().into_owned(),
                path: normalize_display_path(&child_full),
                is_dir: meta.is_dir(),
                size_bytes: meta.len(),
            });
        }

        entries.sort_by(|a, b| a.name.cmp(&b.name));
        db::record_audit_log(
            conn,
            actor,
            "fs.list",
            Some(&auth.display_path),
            "ok",
            Some(&auth.policy.tier),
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
        let auth = self.authorize_entry(conn, dir_path, true, "fs.search", actor)?;
        let start_dir = if auth.rel_path.as_os_str().is_empty() {
            auth.root_dir.try_clone()?
        } else {
            open_pinned_subdir(&auth.root_dir, &auth.rel_path)?
        };
        let needle = query.to_ascii_lowercase();
        let mut matches = Vec::new();
        let mut stack: Vec<(PathBuf, Dir)> = vec![(auth.entry_path.clone(), start_dir)];

        while let Some((cur_path, cur_dir)) = stack.pop() {
            if matches.len() >= MAX_SEARCH_RESULTS {
                break;
            }
            let Ok(iter) = cur_dir.entries() else {
                continue;
            };
            for item in iter.flatten() {
                if matches.len() >= MAX_SEARCH_RESULTS {
                    break;
                }
                let file_name = item.file_name();
                let Ok(sym_meta) = cur_dir.symlink_metadata(&file_name) else {
                    continue;
                };
                if is_cap_symlink(&sym_meta) {
                    // Never traverse into symlinks/junctions during recursive search.
                    continue;
                }
                let child_full = cur_path.join(&file_name);
                if is_path_within(&child_full, &self.canonical_data_dir) {
                    continue;
                }
                let name = file_name.to_string_lossy().into_owned();
                if name.to_ascii_lowercase().contains(&needle) {
                    matches.push(normalize_display_path(&child_full));
                }
                if sym_meta.is_dir() {
                    if let Ok(sub_dir) = cur_dir.open_dir(&file_name) {
                        stack.push((child_full, sub_dir));
                    }
                }
            }
        }

        matches.sort();
        db::record_audit_log(
            conn,
            actor,
            "fs.search",
            Some(&auth.display_path),
            "ok",
            Some(&auth.policy.tier),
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
        let auth = self.authorize_entry(conn, path, false, "fs.mkdir", actor)?;
        if auth.policy.tier == "ro" {
            let _ = db::record_audit_log(
                conn,
                actor,
                "fs.mkdir",
                Some(&auth.display_path),
                "denied",
                Some("ro_policy"),
            );
            return Err(FsGuardError::PermissionDenied {
                operation: "mkdir".to_string(),
                tier: auth.policy.tier,
                path: auth.display_path,
            });
        }

        if !auth.rel_path.as_os_str().is_empty() {
            let (parent_dir, dir_name) =
                open_or_create_pinned_parent(&auth.root_dir, &auth.rel_path, true)?;
            parent_dir.create_dir_all(&dir_name)?;
        }
        db::record_audit_log(
            conn,
            actor,
            "fs.mkdir",
            Some(&auth.display_path),
            "ok",
            Some(&auth.policy.tier),
        )?;
        Ok(())
    }

    /// Writes a file strictly via handle-pinned, no-follow `cap_std::fs::Dir` operations.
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
        let auth = self.authorize_entry(conn, path, false, "fs.write", actor)?;
        if auth.policy.tier == "ro" {
            let _ = db::record_audit_log(
                conn,
                actor,
                "fs.write",
                Some(&auth.display_path),
                "denied",
                Some("ro_policy"),
            );
            return Err(FsGuardError::PermissionDenied {
                operation: "write".to_string(),
                tier: auth.policy.tier,
                path: auth.display_path,
            });
        }

        let (parent_dir, file_name) =
            open_or_create_pinned_parent(&auth.root_dir, &auth.rel_path, true)?;

        let mut created_backup = None;
        if let Ok(existing_meta) = parent_dir.symlink_metadata(&file_name) {
            if is_cap_symlink(&existing_meta) {
                let _ = db::record_audit_log(
                    conn,
                    actor,
                    "fs.write",
                    Some(&auth.display_path),
                    "denied",
                    Some("symlink_leaf_write_blocked"),
                );
                return Err(FsGuardError::SymlinkEscape(auth.display_path));
            }
            if existing_meta.is_dir() {
                return Err(FsGuardError::InvalidInput(format!(
                    "target path is a directory: {}",
                    auth.display_path
                )));
            }

            if auth.policy.tier == "rw_no_delete" {
                if existing_meta.len() > 0 && content.is_empty() {
                    let _ = db::record_audit_log(
                        conn,
                        actor,
                        "fs.write",
                        Some(&auth.display_path),
                        "denied",
                        Some("truncate_to_zero_blocked"),
                    );
                    return Err(FsGuardError::TruncateToZeroBlocked(auth.display_path));
                }

                // Mandatory handle-pinned Shadow Backup BEFORE overwriting an existing file.
                created_backup = Some(self.create_shadow_backup_from_pinned(
                    conn,
                    &auth.policy.id,
                    &parent_dir,
                    &file_name,
                    &auth.display_path,
                    "pre_write",
                    actor,
                )?);
            }
        }

        let mut opts = OpenOptions::new();
        opts.write(true).create(true).truncate(true);
        let mut file = parent_dir.open_with(&file_name, &opts)?;
        io::Write::write_all(&mut file, content)?;
        file.sync_all()?;

        db::record_audit_log(
            conn,
            actor,
            "fs.write",
            Some(&auth.display_path),
            "ok",
            Some(&auth.policy.tier),
        )?;
        Ok(created_backup)
    }

    /// Renames a directory entry without dereferencing final symlinks/junctions.
    /// - Rejects renaming ancestors of `.myagent` or any policy root.
    /// - Under `RW-NoDelete`, blocks moving outside the source policy root AND blocks
    ///   replacing a non-empty file with an empty file (truncate-to-zero via rename).
    #[allow(dead_code)]
    pub fn rename_path(
        &self,
        conn: &mut Connection,
        src: &Path,
        dst: &Path,
        actor: &str,
    ) -> Result<(), FsGuardError> {
        let src_auth = self.authorize_entry(conn, src, false, "fs.rename", actor)?;
        if src_auth.policy.tier == "ro" {
            let _ = db::record_audit_log(
                conn,
                actor,
                "fs.rename",
                Some(&src_auth.display_path),
                "denied",
                Some("ro_policy"),
            );
            return Err(FsGuardError::PermissionDenied {
                operation: "rename".to_string(),
                tier: src_auth.policy.tier,
                path: src_auth.display_path,
            });
        }

        // Reject renaming `.myagent` ancestors or any policy root / ancestor of a nested policy root.
        self.reject_if_protected_ancestor(conn, &src_auth, "rename", "fs.rename", actor)?;

        let dst_auth = self.authorize_entry(conn, dst, false, "fs.rename", actor)?;
        if dst_auth.policy.tier == "ro" {
            let _ = db::record_audit_log(
                conn,
                actor,
                "fs.rename",
                Some(&dst_auth.display_path),
                "denied",
                Some("dst_ro_policy"),
            );
            return Err(FsGuardError::PermissionDenied {
                operation: "rename".to_string(),
                tier: dst_auth.policy.tier,
                path: dst_auth.display_path,
            });
        }

        if src_auth.policy.tier == "rw_no_delete" && src_auth.policy.id != dst_auth.policy.id {
            let _ = db::record_audit_log(
                conn,
                actor,
                "fs.rename",
                Some(&src_auth.display_path),
                "denied",
                Some("rename_outside_allowed_tree"),
            );
            return Err(FsGuardError::DeleteBlocked {
                operation: "rename_outside_tree".to_string(),
                path: dst_auth.display_path,
            });
        }

        let (src_parent, src_name) =
            open_or_create_pinned_parent(&src_auth.root_dir, &src_auth.rel_path, false)?;
        let src_meta = src_parent.symlink_metadata(&src_name)?;

        let (dst_parent, dst_name) =
            open_or_create_pinned_parent(&dst_auth.root_dir, &dst_auth.rel_path, true)?;

        if let Ok(dst_meta) = dst_parent.symlink_metadata(&dst_name) {
            if is_cap_symlink(&dst_meta) {
                let _ = db::record_audit_log(
                    conn,
                    actor,
                    "fs.rename",
                    Some(&dst_auth.display_path),
                    "denied",
                    Some("rename_onto_symlink_blocked"),
                );
                return Err(FsGuardError::SymlinkEscape(dst_auth.display_path));
            }
            if dst_auth.policy.tier == "rw_no_delete" && dst_meta.is_file() {
                // Block truncate-to-zero bypass via renaming a 0-byte file onto a non-empty file!
                if dst_meta.len() > 0 && src_meta.is_file() && src_meta.len() == 0 {
                    let _ = db::record_audit_log(
                        conn,
                        actor,
                        "fs.rename",
                        Some(&dst_auth.display_path),
                        "denied",
                        Some("truncate_to_zero_via_rename_blocked"),
                    );
                    return Err(FsGuardError::TruncateToZeroBlocked(dst_auth.display_path));
                }

                let _ = self.create_shadow_backup_from_pinned(
                    conn,
                    &dst_auth.policy.id,
                    &dst_parent,
                    &dst_name,
                    &dst_auth.display_path,
                    "pre_write",
                    actor,
                )?;
            }
        }

        // Handle-relative rename preserves final symlink entries without moving their targets.
        src_parent.rename(&src_name, &dst_parent, &dst_name)?;

        db::record_audit_log(
            conn,
            actor,
            "fs.rename",
            Some(&src_auth.display_path),
            "ok",
            Some(&dst_auth.display_path),
        )?;
        Ok(())
    }

    /// Deletes a file (or unlinks a file symlink without touching its target).
    #[allow(dead_code)]
    pub fn delete_file(
        &self,
        conn: &mut Connection,
        path: &Path,
        actor: &str,
    ) -> Result<Option<ShadowBackupEntry>, FsGuardError> {
        let auth = self.authorize_entry(conn, path, false, "fs.delete", actor)?;

        match auth.policy.tier.as_str() {
            "ro" => {
                let _ = db::record_audit_log(
                    conn,
                    actor,
                    "fs.delete",
                    Some(&auth.display_path),
                    "denied",
                    Some("ro_policy"),
                );
                return Err(FsGuardError::PermissionDenied {
                    operation: "delete".to_string(),
                    tier: auth.policy.tier,
                    path: auth.display_path,
                });
            }
            "rw_no_delete" => {
                let _ = db::record_audit_log(
                    conn,
                    actor,
                    "fs.delete",
                    Some(&auth.display_path),
                    "denied",
                    Some("rw_no_delete_policy"),
                );
                return Err(FsGuardError::DeleteBlocked {
                    operation: "delete".to_string(),
                    path: auth.display_path,
                });
            }
            "full" => {}
            other => {
                return Err(FsGuardError::InvalidInput(format!(
                    "unknown tier in database: {other}"
                )));
            }
        }

        let (parent_dir, file_name) =
            open_or_create_pinned_parent(&auth.root_dir, &auth.rel_path, false)?;
        let meta = parent_dir.symlink_metadata(&file_name)?;

        // Explicitly preserve final symlink entry: unlink ONLY the link itself, never its target.
        if is_cap_symlink(&meta) {
            if is_cap_symlink_dir(&meta) {
                return Err(FsGuardError::InvalidInput(format!(
                    "use remove_dir for directory links/junctions: {}",
                    auth.display_path
                )));
            }
            parent_dir.remove_file(&file_name)?;
            db::record_audit_log(
                conn,
                actor,
                "fs.delete",
                Some(&auth.display_path),
                "ok",
                Some("symlink_unlinked"),
            )?;
            return Ok(None);
        }

        if meta.is_dir() {
            return Err(FsGuardError::InvalidInput(format!(
                "use remove_dir for directories: {}",
                auth.display_path
            )));
        }

        let mut soft_backup = None;
        if auth.policy.soft_delete && meta.is_file() {
            soft_backup = Some(self.create_shadow_backup_from_pinned(
                conn,
                &auth.policy.id,
                &parent_dir,
                &file_name,
                &auth.display_path,
                "soft_delete",
                actor,
            )?);
        }

        parent_dir.remove_file(&file_name)?;
        db::record_audit_log(
            conn,
            actor,
            "fs.delete",
            Some(&auth.display_path),
            "ok",
            Some(if auth.policy.soft_delete {
                "full_soft_delete"
            } else {
                "full_hard_delete"
            }),
        )?;
        Ok(soft_backup)
    }

    /// Removes a directory (or unlinks a directory symlink/junction without descending into its target).
    /// - Rejects removing ancestors of `.myagent` or any policy root / nested policy root.
    /// - When `recursive == true` and `policy.soft_delete == true`, snapshots EVERY regular file
    ///   in the subtree into `.myagent/trash-history/` BEFORE removing anything, aborting if any
    ///   backup fails.
    #[allow(dead_code)]
    pub fn remove_dir(
        &self,
        conn: &mut Connection,
        path: &Path,
        recursive: bool,
        actor: &str,
    ) -> Result<(), FsGuardError> {
        let auth = self.authorize_entry(conn, path, false, "fs.rmdir", actor)?;

        match auth.policy.tier.as_str() {
            "ro" => {
                let _ = db::record_audit_log(
                    conn,
                    actor,
                    "fs.rmdir",
                    Some(&auth.display_path),
                    "denied",
                    Some("ro_policy"),
                );
                return Err(FsGuardError::PermissionDenied {
                    operation: "rmdir".to_string(),
                    tier: auth.policy.tier,
                    path: auth.display_path,
                });
            }
            "rw_no_delete" => {
                let _ = db::record_audit_log(
                    conn,
                    actor,
                    "fs.rmdir",
                    Some(&auth.display_path),
                    "denied",
                    Some("rw_no_delete_policy"),
                );
                return Err(FsGuardError::DeleteBlocked {
                    operation: "rmdir".to_string(),
                    path: auth.display_path,
                });
            }
            "full" => {}
            other => {
                return Err(FsGuardError::InvalidInput(format!(
                    "unknown tier in database: {other}"
                )));
            }
        }

        // Reject deleting policy root, ancestors of `.myagent`, or ancestors of nested policy roots.
        self.reject_if_protected_ancestor(conn, &auth, "rmdir", "fs.rmdir", actor)?;

        let (parent_dir, dir_name) =
            open_or_create_pinned_parent(&auth.root_dir, &auth.rel_path, false)?;
        let meta = parent_dir.symlink_metadata(&dir_name)?;

        // If the target itself is a directory symlink/junction, unlink ONLY the link without descending!
        if is_cap_symlink(&meta) {
            if is_cap_symlink_dir(&meta) {
                parent_dir.remove_dir(&dir_name)?;
            } else {
                parent_dir.remove_file(&dir_name)?;
            }
            db::record_audit_log(
                conn,
                actor,
                "fs.rmdir",
                Some(&auth.display_path),
                "ok",
                Some("dir_link_unlinked"),
            )?;
            return Ok(());
        }

        if !recursive {
            parent_dir.remove_dir(&dir_name)?;
        } else {
            // Phase 1: Walk strictly via pinned Dir handles (no symlink descent) and snapshot ALL files
            // if soft_delete is enabled. If ANY backup fails, abort before deleting anything!
            let mut plan: Vec<PlannedRemovalNode> = Vec::new();
            let target_dir = parent_dir.open_dir(&dir_name)?;
            self.plan_and_backup_recursive(
                conn,
                &auth.policy,
                &target_dir,
                &auth.rel_path,
                &auth.entry_path,
                actor,
                &mut plan,
            )?;

            // Phase 2: Bottom-up handle-pinned removal (files & links first, then empty dirs).
            for node in plan {
                let (node_parent, node_name) =
                    open_or_create_pinned_parent(&auth.root_dir, &node.rel_path, false)?;
                if node.is_symlink_dir {
                    node_parent.remove_dir(&node_name)?;
                } else if node.is_symlink_file || !node.is_dir {
                    node_parent.remove_file(&node_name)?;
                } else {
                    node_parent.remove_dir(&node_name)?;
                }
            }

            // Drop the open handle to target_dir before removing it (required on Windows!).
            drop(target_dir);
            parent_dir.remove_dir(&dir_name)?;
        }

        db::record_audit_log(
            conn,
            actor,
            "fs.rmdir",
            Some(&auth.display_path),
            "ok",
            Some(&auth.policy.tier),
        )?;
        Ok(())
    }

    // -------------------------------------------------------------------------
    // Internal authorization, validation, backup, and traversal helpers
    // -------------------------------------------------------------------------

    #[allow(clippy::too_many_arguments)]
    fn plan_and_backup_recursive(
        &self,
        conn: &mut Connection,
        policy: &FsPolicyRule,
        cur_dir: &Dir,
        cur_rel: &Path,
        cur_abs: &Path,
        actor: &str,
        plan: &mut Vec<PlannedRemovalNode>,
    ) -> Result<(), FsGuardError> {
        let mut subdirs: Vec<(std::ffi::OsString, PathBuf, PathBuf)> = Vec::new();

        for item in cur_dir.entries()? {
            let item = item?;
            let file_name = item.file_name();
            let sym_meta = cur_dir.symlink_metadata(&file_name)?;
            let child_rel = cur_rel.join(&file_name);
            let child_abs = cur_abs.join(&file_name);

            if is_cap_symlink(&sym_meta) {
                // Never follow or back up targets of symlinks/junctions inside a deleted directory.
                let is_dir_link = is_cap_symlink_dir(&sym_meta);
                plan.push(PlannedRemovalNode {
                    rel_path: child_rel,
                    is_dir: false,
                    is_symlink_dir: is_dir_link,
                    is_symlink_file: !is_dir_link,
                });
            } else if sym_meta.is_dir() {
                subdirs.push((file_name, child_rel, child_abs));
            } else {
                if policy.soft_delete && sym_meta.is_file() {
                    let _ = self.create_shadow_backup_from_pinned(
                        conn,
                        &policy.id,
                        cur_dir,
                        Path::new(&file_name),
                        &normalize_display_path(&child_abs),
                        "soft_delete",
                        actor,
                    )?;
                }
                plan.push(PlannedRemovalNode {
                    rel_path: child_rel,
                    is_dir: false,
                    is_symlink_dir: false,
                    is_symlink_file: false,
                });
            }
        }

        for (dir_name, child_rel, child_abs) in subdirs {
            let sub_handle = cur_dir.open_dir(&dir_name)?;
            self.plan_and_backup_recursive(
                conn,
                policy,
                &sub_handle,
                &child_rel,
                &child_abs,
                actor,
                plan,
            )?;
            drop(sub_handle);
            // Push directory AFTER its children for bottom-up removal.
            plan.push(PlannedRemovalNode {
                rel_path: child_rel,
                is_dir: true,
                is_symlink_dir: false,
                is_symlink_file: false,
            });
        }

        Ok(())
    }

    fn reject_if_protected_ancestor(
        &self,
        conn: &Connection,
        auth: &AuthorizedEntry,
        operation: &str,
        audit_action: &str,
        actor: &str,
    ) -> Result<(), FsGuardError> {
        // 1. Reject if target is `.myagent` itself or an ANCESTOR of `.myagent` (e.g. `/home/alice`).
        if is_path_within(&self.canonical_data_dir, &auth.entry_path) {
            let _ = db::record_audit_log(
                conn,
                actor,
                audit_action,
                Some(&auth.display_path),
                "denied",
                Some("protected_data_dir_ancestor"),
            );
            return Err(FsGuardError::ProtectedSystemPath(auth.display_path.clone()));
        }

        // 2. Reject if target is ANY policy root itself or an ANCESTOR of another policy root
        //    (e.g. deleting/renaming `/work/project` when `/work/project/private` has its own RO/RW-NoDelete rule).
        for other in self.list_policies(conn)? {
            if is_path_within(Path::new(&other.root_path), &auth.entry_path) {
                let _ = db::record_audit_log(
                    conn,
                    actor,
                    audit_action,
                    Some(&auth.display_path),
                    "denied",
                    Some("policy_root_or_ancestor_protected"),
                );
                return Err(FsGuardError::PermissionDenied {
                    operation: operation.to_string(),
                    tier: auth.policy.tier.clone(),
                    path: auth.display_path.clone(),
                });
            }
        }

        Ok(())
    }

    /// Authorizes `raw_path` and returns a handle-pinned `AuthorizedEntry`.
    /// - Resolves parent directory components while blocking `..` and symlink/junction escapes.
    /// - When `follow_leaf_for_read` is `false`, preserves the final path component without
    ///   dereferencing it so delete/rename/rmdir operate on the directory entry itself.
    /// - Validates every candidate policy root against its persisted canonical location so a
    ///   policy root replaced with a symlink/junction is never trusted.
    fn authorize_entry(
        &self,
        conn: &Connection,
        raw_path: &Path,
        follow_leaf_for_read: bool,
        audit_action: &str,
        actor: &str,
    ) -> Result<AuthorizedEntry, FsGuardError> {
        let (entry_path, encountered_symlink) =
            match resolve_path_preserving_leaf(raw_path, follow_leaf_for_read) {
                Ok(res) => res,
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

        let display = normalize_display_path(&entry_path);
        if is_path_within(&entry_path, &self.canonical_data_dir) {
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
        // Longest-prefix (most specific) validated policy wins.
        let mut best: Option<(usize, FsPolicyRule, PathBuf)> = None;
        let mut tampered_root_hit = false;

        for policy in policies {
            let persisted_root = Path::new(&policy.root_path);
            if !is_path_within(&entry_path, persisted_root) {
                continue;
            }
            match validate_persisted_policy_root(&policy) {
                Ok(valid_root_canon) => {
                    let depth = valid_root_canon.components().count();
                    if best
                        .as_ref()
                        .is_none_or(|(best_depth, _, _)| depth > *best_depth)
                    {
                        best = Some((depth, policy, valid_root_canon));
                    }
                }
                Err(_) => {
                    tampered_root_hit = true;
                }
            }
        }

        let Some((_, policy, root_canon)) = best else {
            let reason = if tampered_root_hit {
                "policy_root_tampered"
            } else if encountered_symlink {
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
            if tampered_root_hit || encountered_symlink {
                return Err(FsGuardError::SymlinkEscape(display));
            }
            return Err(FsGuardError::PathOutsidePolicy(display));
        };

        let rel_path = compute_relative_subpath(&entry_path, &root_canon)?;
        let root_dir = Dir::open_ambient_dir(&root_canon, ambient_authority())?;

        // Re-verify the policy root was not swapped into a symlink while opening the handle.
        if validate_persisted_policy_root(&policy).is_err() {
            let _ = db::record_audit_log(
                conn,
                actor,
                audit_action,
                Some(&display),
                "denied",
                Some("policy_root_tampered"),
            );
            return Err(FsGuardError::SymlinkEscape(display));
        }

        Ok(AuthorizedEntry {
            policy,
            root_dir,
            root_canon,
            rel_path,
            entry_path,
            display_path: display,
        })
    }

    #[allow(clippy::too_many_arguments)]
    fn create_shadow_backup_from_pinned(
        &self,
        conn: &mut Connection,
        policy_id: &str,
        source_parent_dir: &Dir,
        source_file_name: &Path,
        original_display: &str,
        reason: &str,
        actor: &str,
    ) -> Result<ShadowBackupEntry, FsGuardError> {
        let backup_id = Uuid::new_v4().to_string();
        let safe_name = sanitize_backup_filename(&source_file_name.to_string_lossy());
        let backup_file_name = format!("{backup_id}_{safe_name}.bak");

        let mut src_file = source_parent_dir.open(source_file_name)?;
        let mut dst_opts = OpenOptions::new();
        dst_opts.write(true).create_new(true);
        let mut dst_file = self.trash_dir.open_with(&backup_file_name, &dst_opts)?;
        let size_bytes = io::copy(&mut src_file, &mut dst_file)? as i64;
        dst_file.sync_all()?;
        drop(dst_file);

        let backup_display =
            normalize_display_path(&self.canonical_trash_dir.join(&backup_file_name));

        let db_res = (|| -> Result<(), FsGuardError> {
            let tx = conn.transaction()?;
            tx.execute(
                "INSERT INTO fs_shadow_backups (id, policy_id, original_path, backup_path, size_bytes, reason)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                rusqlite::params![
                    &backup_id,
                    policy_id,
                    original_display,
                    &backup_display,
                    size_bytes,
                    reason
                ],
            )?;
            db::record_audit_log(
                &tx,
                actor,
                "fs.backup.create",
                Some(original_display),
                "ok",
                Some(reason),
            )?;
            tx.commit()?;
            Ok(())
        })();

        if let Err(err) = db_res {
            let _ = self.trash_dir.remove_file(&backup_file_name);
            return Err(err);
        }

        load_backup_by_id(conn, &backup_id)?.ok_or(FsGuardError::NotFound(backup_id))
    }

    fn extract_trash_filename(&self, backup_path: &str) -> Option<PathBuf> {
        let p = Path::new(backup_path);
        let parent = p.parent()?;
        let file_name = p.file_name()?;
        if !paths_equal(parent, &self.canonical_trash_dir) {
            return None;
        }
        // Must be a single normal filename component with no path separators or `..`.
        let rel = PathBuf::from(file_name);
        let mut comps = rel.components();
        match (comps.next(), comps.next()) {
            (Some(Component::Normal(_)), None) => Some(rel),
            _ => None,
        }
    }
}

/// Validates that a persisted policy root has NOT been replaced with a symlink/junction
/// and still resolves to the exact canonical path recorded when the policy was saved.
fn validate_persisted_policy_root(policy: &FsPolicyRule) -> Result<PathBuf, FsGuardError> {
    let persisted = Path::new(&policy.root_path);
    let sym_meta = fs::symlink_metadata(persisted)
        .map_err(|_| FsGuardError::PathOutsidePolicy(policy.root_path.clone()))?;
    if is_std_symlink_or_reparse(&sym_meta) || !sym_meta.is_dir() {
        return Err(FsGuardError::SymlinkEscape(policy.root_path.clone()));
    }
    let current_canon = fs::canonicalize(persisted)
        .map_err(|_| FsGuardError::PathOutsidePolicy(policy.root_path.clone()))?;
    if !paths_equal(&current_canon, persisted) {
        return Err(FsGuardError::SymlinkEscape(policy.root_path.clone()));
    }
    Ok(current_canon)
}

/// Verifies that NO existing component along `raw` is a symlink or Windows reparse point/junction.
fn verify_no_symlinks_along_path(raw: &Path) -> Result<(), FsGuardError> {
    if !raw.is_absolute() {
        return Err(FsGuardError::InvalidInput(format!(
            "path must be absolute: {}",
            raw.display()
        )));
    }
    let mut cur = PathBuf::new();
    for comp in raw.components() {
        match comp {
            Component::Prefix(p) => cur.push(p.as_os_str()),
            Component::RootDir => cur.push(comp.as_os_str()),
            Component::CurDir => {}
            Component::ParentDir => {
                return Err(FsGuardError::PathTraversal(raw.display().to_string()));
            }
            Component::Normal(seg) => {
                cur.push(seg);
                match fs::symlink_metadata(&cur) {
                    Ok(meta) => {
                        if is_std_symlink_or_reparse(&meta) {
                            return Err(FsGuardError::SymlinkEscape(cur.display().to_string()));
                        }
                    }
                    Err(e) if e.kind() == io::ErrorKind::NotFound => {}
                    Err(e) => return Err(FsGuardError::Io(e.to_string())),
                }
            }
        }
    }
    Ok(())
}

/// Resolves an absolute path component-by-component.
/// - All parent components are resolved (detecting `..` traversal and symlink/junction redirects).
/// - When `follow_leaf` is `false`, the final component is NOT dereferenced so `delete_file`,
///   `rename_path`, `remove_dir`, and `write_file` operate on the actual directory entry rather
///   than following a leaf symlink to its target.
/// - When `follow_leaf` is `true`, a leaf symlink is resolved and flagged via `encountered_symlink`
///   so escapes outside the policy root are caught as `SymlinkEscape`.
fn resolve_path_preserving_leaf(
    raw: &Path,
    follow_leaf: bool,
) -> Result<(PathBuf, bool), FsGuardError> {
    if !raw.is_absolute() {
        return Err(FsGuardError::InvalidInput(format!(
            "path must be absolute: {}",
            raw.display()
        )));
    }

    let comps: Vec<Component<'_>> = raw.components().collect();
    let last_normal_idx = comps
        .iter()
        .rposition(|c| matches!(c, Component::Normal(_)));

    let mut cur = PathBuf::new();
    let mut encountered_symlink = false;

    for (idx, comp) in comps.iter().enumerate() {
        match comp {
            Component::Prefix(p) => cur.push(p.as_os_str()),
            Component::RootDir => cur.push(comp.as_os_str()),
            Component::CurDir => {}
            Component::ParentDir => {
                if let Ok(meta) = fs::symlink_metadata(&cur) {
                    if is_std_symlink_or_reparse(&meta) {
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
                let is_leaf = Some(idx) == last_normal_idx;
                if is_leaf && !follow_leaf {
                    // Do NOT dereference the final directory entry.
                    continue;
                }
                match fs::symlink_metadata(&cur) {
                    Ok(meta) => {
                        if is_std_symlink_or_reparse(&meta) {
                            encountered_symlink = true;
                            cur = fs::canonicalize(&cur).map_err(|_| {
                                FsGuardError::SymlinkEscape(raw.display().to_string())
                            })?;
                        } else if let Ok(real) = fs::canonicalize(&cur) {
                            cur = real;
                        }
                    }
                    Err(err) if err.kind() == io::ErrorKind::NotFound => {}
                    Err(err) => return Err(FsGuardError::Io(err.to_string())),
                }
            }
        }
    }

    Ok((cur, encountered_symlink))
}

/// Walks down from the pinned policy `root_dir` component-by-component without following
/// any intermediate symlink/junction, returning the pinned handle to the immediate parent
/// directory together with the single-component leaf filename.
fn open_or_create_pinned_parent(
    root_dir: &Dir,
    rel_path: &Path,
    create_missing_parents: bool,
) -> Result<(Dir, PathBuf), FsGuardError> {
    let mut parts: Vec<PathBuf> = Vec::new();
    for comp in rel_path.components() {
        match comp {
            Component::Normal(seg) => parts.push(PathBuf::from(seg)),
            Component::CurDir => {}
            _ => {
                return Err(FsGuardError::PathTraversal(rel_path.display().to_string()));
            }
        }
    }

    let Some(leaf) = parts.pop() else {
        return Err(FsGuardError::InvalidInput(
            "operation requires a path inside the policy root".to_string(),
        ));
    };

    let mut cur_dir = root_dir.try_clone()?;
    for seg in parts {
        match cur_dir.symlink_metadata(&seg) {
            Ok(meta) => {
                if is_cap_symlink(&meta) {
                    return Err(FsGuardError::SymlinkEscape(seg.display().to_string()));
                }
                cur_dir = cur_dir.open_dir(&seg)?;
            }
            Err(err) if err.kind() == io::ErrorKind::NotFound && create_missing_parents => {
                cur_dir.create_dir(&seg)?;
                cur_dir = cur_dir.open_dir(&seg)?;
            }
            Err(err) => return Err(FsGuardError::Io(err.to_string())),
        }
    }

    Ok((cur_dir, leaf))
}

/// Opens a subdirectory inside `root_dir` component-by-component while rejecting any
/// intermediate symlink/junction.
fn open_pinned_subdir(root_dir: &Dir, rel_path: &Path) -> Result<Dir, FsGuardError> {
    let mut cur_dir = root_dir.try_clone()?;
    for comp in rel_path.components() {
        match comp {
            Component::Normal(seg) => {
                let seg_path = Path::new(seg);
                let meta = cur_dir.symlink_metadata(seg_path)?;
                if is_cap_symlink(&meta) {
                    return Err(FsGuardError::SymlinkEscape(seg_path.display().to_string()));
                }
                cur_dir = cur_dir.open_dir(seg_path)?;
            }
            Component::CurDir => {}
            _ => {
                return Err(FsGuardError::PathTraversal(rel_path.display().to_string()));
            }
        }
    }
    Ok(cur_dir)
}

fn compute_relative_subpath(target: &Path, root: &Path) -> Result<PathBuf, FsGuardError> {
    let target_comps: Vec<Component<'_>> = target.components().collect();
    let root_comps: Vec<Component<'_>> = root.components().collect();
    if target_comps.len() < root_comps.len() {
        return Err(FsGuardError::PathOutsidePolicy(
            target.display().to_string(),
        ));
    }
    for (t, r) in target_comps.iter().zip(root_comps.iter()) {
        if normalize_component_key(*t) != normalize_component_key(*r) {
            return Err(FsGuardError::PathOutsidePolicy(
                target.display().to_string(),
            ));
        }
    }
    let mut rel = PathBuf::new();
    for comp in &target_comps[root_comps.len()..] {
        match comp {
            Component::Normal(seg) => rel.push(seg),
            Component::CurDir => {}
            _ => return Err(FsGuardError::PathTraversal(target.display().to_string())),
        }
    }
    Ok(rel)
}

fn is_std_symlink_or_reparse(meta: &fs::Metadata) -> bool {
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

fn is_cap_symlink(meta: &cap_std::fs::Metadata) -> bool {
    if meta.file_type().is_symlink() {
        return true;
    }
    #[cfg(target_os = "windows")]
    {
        use cap_std::fs::MetadataExt;
        const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x0400;
        (meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT) != 0
    }
    #[cfg(not(target_os = "windows"))]
    {
        false
    }
}

fn is_cap_symlink_dir(meta: &cap_std::fs::Metadata) -> bool {
    #[cfg(target_os = "windows")]
    {
        use cap_std::fs::MetadataExt;
        const FILE_ATTRIBUTE_DIRECTORY: u32 = 0x0010;
        is_cap_symlink(meta) && (meta.file_attributes() & FILE_ATTRIBUTE_DIRECTORY) != 0
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = meta;
        false
    }
}

fn normalize_component_key(comp: Component<'_>) -> String {
    let raw = comp.as_os_str().to_string_lossy();
    #[cfg(target_os = "windows")]
    {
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
            Self { base, conn, guard }
        }
    }

    impl Drop for TestEnv {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.base);
        }
    }

    fn create_dir_link(link: &Path, target: &Path) {
        #[cfg(target_os = "windows")]
        {
            let status = std::process::Command::new("cmd")
                .args([
                    "/C",
                    "mklink",
                    "/J",
                    &link.display().to_string(),
                    &target.display().to_string(),
                ])
                .status()
                .expect("spawn mklink /J");
            assert!(status.success(), "mklink /J must succeed on Windows");
        }
        #[cfg(not(target_os = "windows"))]
        {
            std::os::unix::fs::symlink(target, link).unwrap();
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
    fn enforces_rw_no_delete_with_undoable_restore_and_blocks_truncate_via_rename() {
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

        // Editing v1 -> v2 creates Shadow Backup of v1
        let backup_v1 = env
            .guard
            .write_file(&mut env.conn, &file, b"v2 modified content", "agent")
            .unwrap()
            .expect("shadow backup must be created before edit");
        assert_eq!(backup_v1.reason, "pre_write");
        assert_eq!(fs::read(&file).unwrap(), b"v2 modified content");

        // Direct truncate-to-zero MUST be blocked
        assert!(matches!(
            env.guard.write_file(&mut env.conn, &file, b"", "agent"),
            Err(FsGuardError::TruncateToZeroBlocked(_))
        ));

        // Truncate-to-zero bypass via renaming an empty sibling file over a non-empty file MUST ALSO be blocked!
        let empty_sibling = work_dir.join("empty.md");
        env.guard
            .write_file(&mut env.conn, &empty_sibling, b"", "agent")
            .unwrap();
        assert!(matches!(
            env.guard
                .rename_path(&mut env.conn, &empty_sibling, &file, "agent"),
            Err(FsGuardError::TruncateToZeroBlocked(_))
        ));
        assert_eq!(fs::read(&file).unwrap(), b"v2 modified content");

        // Delete, rmdir, and rename outside allowed tree MUST be blocked
        env.guard
            .create_dir(&env.conn, &work_dir.join("nested"), "agent")
            .unwrap();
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

        // Restoring v1 MUST snapshot v2 first so restore can be undone!
        let restored = env
            .guard
            .restore_shadow_backup(&mut env.conn, &backup_v1.id, "user")
            .unwrap();
        assert!(restored.restored_at.is_some());
        assert_eq!(fs::read(&file).unwrap(), b"v1 original content");

        let all_backups = env.guard.list_shadow_backups(&env.conn, 10).unwrap();
        assert_eq!(
            all_backups.len(),
            2,
            "restore must snapshot v2 before writing v1"
        );
        let backup_v2 = all_backups.iter().find(|b| b.id != backup_v1.id).unwrap();
        assert_eq!(
            fs::read(&backup_v2.backup_path).unwrap(),
            b"v2 modified content"
        );

        // Undoing the restore brings back v2 cleanly!
        env.guard
            .restore_shadow_backup(&mut env.conn, &backup_v2.id, "user")
            .unwrap();
        assert_eq!(fs::read(&file).unwrap(), b"v2 modified content");
    }

    #[test]
    fn enforces_soft_delete_on_recursive_rmdir_and_preserves_linked_dir_targets() {
        let mut env = TestEnv::new("full_recursive");
        let full_dir = env.base.join("sandbox_full");
        let sub = full_dir.join("tree");
        let deep = sub.join("deep");
        let external_target = env.base.join("external_preserved");
        fs::create_dir_all(&deep).unwrap();
        fs::create_dir_all(&external_target).unwrap();
        let deep_file = deep.join("important.txt");
        let external_file = external_target.join("must_survive.txt");
        fs::write(&deep_file, b"nested payload").unwrap();
        fs::write(&external_file, b"external target payload").unwrap();

        // Create a directory junction/symlink inside `sub` pointing to `external_target`
        let linked_subdir = sub.join("link_to_external");
        create_dir_link(&linked_subdir, &external_target);

        env.guard
            .upsert_policy(
                &mut env.conn,
                &full_dir.display().to_string(),
                "full",
                true,
                Some("Full SoftDelete"),
            )
            .unwrap();

        // Recursive removal under Full(soft_delete=true) MUST:
        // 1. Back up `deep/important.txt` before deleting `sub`
        // 2. Unlink `link_to_external` WITHOUT erasing `external_preserved/must_survive.txt`!
        env.guard
            .remove_dir(&mut env.conn, &sub, true, "agent")
            .unwrap();
        assert!(!sub.exists());
        assert_eq!(
            fs::read(&external_file).unwrap(),
            b"external target payload",
            "recursive rmdir must never erase a linked directory's contents!"
        );

        let backups = env.guard.list_shadow_backups(&env.conn, 10).unwrap();
        let nested_bak = backups
            .iter()
            .find(|b| b.original_path.ends_with("important.txt"))
            .expect("recursive rmdir with soft_delete=true must back up nested files");
        assert_eq!(nested_bak.reason, "soft_delete");

        // Restoring recovers `deep/important.txt` even though `sub/deep/` was deleted!
        env.guard
            .restore_shadow_backup(&mut env.conn, &nested_bak.id, "user")
            .unwrap();
        assert_eq!(fs::read(&deep_file).unwrap(), b"nested payload");
    }

    #[test]
    fn blocks_ancestor_attacks_on_data_dir_and_nested_policies_and_tampered_roots() {
        let mut env = TestEnv::new("ancestors_and_roots");
        let work = env.base.join("work");
        let project = work.join("project");
        let private_dir = project.join("private");
        fs::create_dir_all(&private_dir).unwrap();
        fs::write(private_dir.join("secret.txt"), b"private").unwrap();

        // Grant Full on `base` (ancestor of `.myagent`!) AND Full on `work` AND RO on `work/project/private`
        env.guard
            .upsert_policy(
                &mut env.conn,
                &env.base.display().to_string(),
                "full",
                false,
                None,
            )
            .unwrap();
        env.guard
            .upsert_policy(
                &mut env.conn,
                &work.display().to_string(),
                "full",
                false,
                None,
            )
            .unwrap();
        env.guard
            .upsert_policy(
                &mut env.conn,
                &private_dir.display().to_string(),
                "ro",
                false,
                None,
            )
            .unwrap();

        // 1. Deleting or renaming an ancestor of a nested policy (`work/project`) MUST be blocked!
        assert!(matches!(
            env.guard.remove_dir(&mut env.conn, &project, true, "agent"),
            Err(FsGuardError::PermissionDenied { .. })
        ));
        assert!(matches!(
            env.guard.rename_path(
                &mut env.conn,
                &project,
                &work.join("project_moved"),
                "agent"
            ),
            Err(FsGuardError::PermissionDenied { .. })
        ));
        assert!(private_dir.join("secret.txt").exists());

        // 2. Deleting or renaming an ancestor of `.myagent` MUST be blocked!
        let parent_of_data_dir = env.base.join("home_sim");
        let nested_data = parent_of_data_dir.join("alice").join(".myagent");
        fs::create_dir_all(&nested_data).unwrap();
        let nested_conn = db::init_database(&nested_data.join("myagent.db")).unwrap();
        let mut nested_conn = nested_conn;
        let nested_guard = FsPolicyGuard::new(&nested_data).unwrap();
        nested_guard
            .upsert_policy(
                &mut nested_conn,
                &parent_of_data_dir.display().to_string(),
                "full",
                false,
                None,
            )
            .unwrap();
        assert!(matches!(
            nested_guard.remove_dir(
                &mut nested_conn,
                &parent_of_data_dir.join("alice"),
                true,
                "agent",
            ),
            Err(FsGuardError::ProtectedSystemPath(_))
        ));
        assert!(matches!(
            nested_guard.rename_path(
                &mut nested_conn,
                &parent_of_data_dir.join("alice"),
                &parent_of_data_dir.join("alice_moved"),
                "agent",
            ),
            Err(FsGuardError::ProtectedSystemPath(_))
        ));

        // 3. Replacing a persisted policy root with a symlink/junction pointing outside MUST be rejected!
        let grant_dir = env.base.join("grant_root");
        let outside = env.base.join("outside_victim");
        fs::create_dir_all(&grant_dir).unwrap();
        fs::create_dir_all(&outside).unwrap();
        fs::write(outside.join("victim.txt"), b"do not touch").unwrap();

        // Use a clean guard with ONLY `grant_root` configured
        let mut env2 = TestEnv::new("tampered_root");
        let grant2 = env2.base.join("grant_root");
        let outside2 = env2.base.join("outside_victim");
        fs::create_dir_all(&grant2).unwrap();
        fs::create_dir_all(&outside2).unwrap();
        fs::write(outside2.join("victim.txt"), b"do not touch").unwrap();

        env2.guard
            .upsert_policy(
                &mut env2.conn,
                &grant2.display().to_string(),
                "full",
                false,
                None,
            )
            .unwrap();

        // Tamper: replace `grant2` directory with a junction/symlink to `outside2`
        fs::remove_dir(&grant2).unwrap();
        create_dir_link(&grant2, &outside2);

        assert!(matches!(
            env2.guard
                .read_file(&env2.conn, &grant2.join("victim.txt"), "agent"),
            Err(FsGuardError::SymlinkEscape(_))
        ));
        assert!(matches!(
            env2.guard
                .read_file(&env2.conn, &outside2.join("victim.txt"), "agent"),
            Err(FsGuardError::PathOutsidePolicy(_))
        ));

        // 4. Restore MUST reject if destination parent was replaced with a symlink/junction!
        let mut env3 = TestEnv::new("restore_symlink");
        let safe_root = env3.base.join("safe_root");
        let sub_dir = safe_root.join("sub");
        let evil_outside = env3.base.join("evil_outside");
        fs::create_dir_all(&sub_dir).unwrap();
        fs::create_dir_all(&evil_outside).unwrap();
        let target_file = sub_dir.join("config.txt");
        let evil_file = evil_outside.join("config.txt");
        fs::write(&target_file, b"original safe").unwrap();
        fs::write(&evil_file, b"outside untouched").unwrap();

        env3.guard
            .upsert_policy(
                &mut env3.conn,
                &safe_root.display().to_string(),
                "rw_no_delete",
                true,
                None,
            )
            .unwrap();
        let bak = env3
            .guard
            .write_file(&mut env3.conn, &target_file, b"updated", "agent")
            .unwrap()
            .unwrap();

        // Tamper: replace `sub` with a junction/symlink to `evil_outside`
        fs::remove_dir_all(&sub_dir).unwrap();
        create_dir_link(&sub_dir, &evil_outside);

        assert!(matches!(
            env3.guard
                .restore_shadow_backup(&mut env3.conn, &bak.id, "user"),
            Err(FsGuardError::SymlinkEscape(_))
        ));
        assert_eq!(fs::read(&evil_file).unwrap(), b"outside untouched");
    }

    #[test]
    fn blocks_parent_traversal_and_symlink_or_junction_escapes() {
        let mut env = TestEnv::new("escapes");
        let isolated = env.base.join("isolated_tree");
        let outside_target = env.base.join("outside_target");
        fs::create_dir_all(&isolated).unwrap();
        fs::create_dir_all(&outside_target).unwrap();
        fs::write(outside_target.join("vault.txt"), b"outside").unwrap();

        env.guard
            .upsert_policy(
                &mut env.conn,
                &isolated.display().to_string(),
                "full",
                false,
                None,
            )
            .unwrap();

        // 1. ../ path traversal MUST be blocked
        let traversal_read = isolated.join("..").join("outside_target").join("vault.txt");
        assert!(matches!(
            env.guard.read_file(&env.conn, &traversal_read, "agent"),
            Err(FsGuardError::PathOutsidePolicy(_))
        ));
        let traversal_write = isolated
            .join("sub")
            .join("..")
            .join("..")
            .join("outside_target")
            .join("pwn.txt");
        assert!(matches!(
            env.guard
                .write_file(&mut env.conn, &traversal_write, b"x", "agent"),
            Err(FsGuardError::PathOutsidePolicy(_))
        ));

        // 2. Real OS directory junction (Windows) or symlink (Unix) escape outside allowed tree
        let escape_link = isolated.join("escape_link");
        create_dir_link(&escape_link, &outside_target);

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

        // Deleting the directory junction itself MUST unlink only the junction and leave target intact!
        env.guard
            .remove_dir(&mut env.conn, &escape_link, true, "agent")
            .unwrap();
        assert!(!escape_link.exists());
        assert_eq!(
            fs::read(outside_target.join("vault.txt")).unwrap(),
            b"outside"
        );
    }
}
