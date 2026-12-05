use rusqlite::{Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use std::path::Path;
use thiserror::Error;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct LanguagePreferences {
    pub ui_language: String,
    pub ai_language: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct SidebarLayout {
    pub order: Vec<String>,
    pub hidden_ids: Vec<String>,
    pub collapsed: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct AppSettings {
    pub theme: String,
    pub compute_backend: String,
    pub vram_limit_gb: Option<f64>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct AuditLogEntry {
    pub id: i64,
    pub actor: String,
    pub action: String,
    pub target: Option<String>,
    pub status: String,
    pub details: Option<String>,
    pub created_at: String,
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            theme: "dark".to_string(),
            compute_backend: "auto".to_string(),
            vram_limit_gb: None,
        }
    }
}

impl Default for SidebarLayout {
    fn default() -> Self {
        Self {
            order: vec![
                "models".to_string(),
                "chats".to_string(),
                "projects".to_string(),
                "images".to_string(),
                "video".to_string(),
                "translator".to_string(),
                "rag".to_string(),
                "agents".to_string(),
                "kanban".to_string(),
                "settings".to_string(),
            ],
            hidden_ids: Vec::new(),
            collapsed: false,
        }
    }
}

impl Default for LanguagePreferences {
    fn default() -> Self {
        Self {
            ui_language: "pl".to_string(),
            ai_language: "auto".to_string(),
        }
    }
}

#[derive(Debug, Error)]
pub enum DbError {
    #[error("SQLite error: {0}")]
    Sqlite(#[from] rusqlite::Error),
    #[error("Invalid language preference: {0}")]
    InvalidValue(String),
}

const MIGRATION_001: &str = r#"
CREATE TABLE IF NOT EXISTS schema_migrations (
    version INTEGER PRIMARY KEY,
    applied_at TEXT NOT NULL DEFAULT (datetime('now'))
);

CREATE TABLE IF NOT EXISTS app_preferences (
    key TEXT PRIMARY KEY,
    value TEXT NOT NULL,
    updated_at TEXT NOT NULL DEFAULT (datetime('now'))
);

CREATE TABLE IF NOT EXISTS audit_logs (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    actor TEXT NOT NULL,
    action TEXT NOT NULL,
    target TEXT,
    status TEXT NOT NULL,
    details TEXT,
    created_at TEXT NOT NULL DEFAULT (datetime('now'))
);
"#;

const MIGRATION_002: &str = r#"
CREATE TABLE IF NOT EXISTS vault_entries (
    id TEXT PRIMARY KEY,
    entry_type TEXT NOT NULL,
    name TEXT NOT NULL,
    service_url TEXT,
    nonce BLOB NOT NULL,
    ciphertext BLOB NOT NULL,
    created_at TEXT NOT NULL DEFAULT (datetime('now')),
    updated_at TEXT NOT NULL DEFAULT (datetime('now'))
);

CREATE TABLE IF NOT EXISTS vault_meta (
    id INTEGER PRIMARY KEY CHECK (id = 1),
    vault_id TEXT NOT NULL DEFAULT '',
    protection_mode TEXT NOT NULL DEFAULT 'os_keychain',
    kdf_salt BLOB,
    wrapped_mek_nonce BLOB,
    wrapped_mek BLOB,
    updated_at TEXT NOT NULL DEFAULT (datetime('now'))
);

INSERT OR IGNORE INTO vault_meta (id, vault_id, protection_mode) VALUES (1, '', 'os_keychain');
"#;

const MIGRATION_003: &str = r#"
CREATE TRIGGER IF NOT EXISTS audit_logs_prevent_update
BEFORE UPDATE ON audit_logs
BEGIN
    SELECT RAISE(ABORT, 'audit_logs is immutable and cannot be updated');
END;

CREATE TRIGGER IF NOT EXISTS audit_logs_prevent_delete
BEFORE DELETE ON audit_logs
BEGIN
    SELECT RAISE(ABORT, 'audit_logs is immutable and cannot be deleted');
END;
"#;

const MIGRATION_004: &str = r#"
CREATE TABLE IF NOT EXISTS fs_policy_rules (
    id TEXT PRIMARY KEY,
    root_path TEXT NOT NULL UNIQUE,
    tier TEXT NOT NULL CHECK (tier IN ('ro', 'rw_no_delete', 'full')),
    soft_delete INTEGER NOT NULL DEFAULT 1,
    label TEXT,
    created_at TEXT NOT NULL DEFAULT (datetime('now')),
    updated_at TEXT NOT NULL DEFAULT (datetime('now'))
);

CREATE TABLE IF NOT EXISTS fs_shadow_backups (
    id TEXT PRIMARY KEY,
    policy_id TEXT NOT NULL,
    original_path TEXT NOT NULL,
    backup_path TEXT NOT NULL UNIQUE,
    size_bytes INTEGER NOT NULL,
    reason TEXT NOT NULL CHECK (reason IN ('pre_write', 'soft_delete')),
    created_at TEXT NOT NULL DEFAULT (datetime('now')),
    restored_at TEXT
);
"#;

const MIGRATION_005: &str = r#"
CREATE TABLE IF NOT EXISTS hitl_approvals (
    id TEXT PRIMARY KEY,
    actor TEXT NOT NULL,
    dialect TEXT NOT NULL CHECK (dialect IN ('powershell', 'bash', 'cmd')),
    command TEXT NOT NULL,
    working_dir TEXT,
    risk_level TEXT NOT NULL CHECK (risk_level IN ('read', 'write', 'network', 'destructive')),
    reasons_json TEXT NOT NULL,
    status TEXT NOT NULL CHECK (status IN ('pending', 'approved', 'rejected', 'expired')) DEFAULT 'pending',
    decision_note TEXT,
    created_at TEXT NOT NULL DEFAULT (datetime('now')),
    decided_at TEXT
);

CREATE TABLE IF NOT EXISTS fs_policy_ntfs_acls (
    policy_id TEXT PRIMARY KEY REFERENCES fs_policy_rules(id) ON DELETE RESTRICT,
    user_sid TEXT NOT NULL,
    managed_ace TEXT NOT NULL DEFAULT '(OI)(CI)(DENY)(DE,DC)',
    enabled_at TEXT NOT NULL DEFAULT (datetime('now'))
);
"#;

const MIGRATION_006: &str = r#"
CREATE TABLE IF NOT EXISTS llama_binaries (
    backend TEXT PRIMARY KEY CHECK (backend IN ('cuda', 'vulkan', 'rocm', 'metal', 'cpu')),
    version_tag TEXT NOT NULL,
    asset_name TEXT NOT NULL,
    binary_path TEXT NOT NULL,
    sha256 TEXT NOT NULL,
    installed_at TEXT NOT NULL DEFAULT (datetime('now')),
    updated_at TEXT NOT NULL DEFAULT (datetime('now'))
);

CREATE TABLE IF NOT EXISTS llama_model_configs (
    id TEXT PRIMARY KEY,
    name TEXT NOT NULL,
    role TEXT NOT NULL CHECK (role IN ('chat', 'embedding', 'vision', 'custom')) DEFAULT 'chat',
    model_path TEXT NOT NULL,
    backend TEXT NOT NULL CHECK (backend IN ('auto', 'cuda', 'vulkan', 'rocm', 'metal', 'cpu')) DEFAULT 'auto',
    ctx_size INTEGER NOT NULL DEFAULT 8192,
    n_gpu_layers INTEGER NOT NULL DEFAULT 999,
    flash_attn TEXT NOT NULL CHECK (flash_attn IN ('auto', 'on', 'off')) DEFAULT 'auto',
    kv_cache_type_k TEXT NOT NULL CHECK (kv_cache_type_k IN ('f16', 'q8_0', 'q4_0')) DEFAULT 'q8_0',
    kv_cache_type_v TEXT NOT NULL CHECK (kv_cache_type_v IN ('f16', 'q8_0', 'q4_0')) DEFAULT 'q8_0',
    prompt_caching INTEGER NOT NULL DEFAULT 1,
    chat_template TEXT,
    sampling_preset TEXT NOT NULL CHECK (sampling_preset IN ('balanced', 'precise', 'creative', 'coding', 'custom')) DEFAULT 'balanced',
    temperature REAL NOT NULL DEFAULT 0.7,
    top_p REAL NOT NULL DEFAULT 0.9,
    top_k INTEGER NOT NULL DEFAULT 40,
    repeat_penalty REAL NOT NULL DEFAULT 1.1,
    parallel_slots INTEGER NOT NULL DEFAULT 1,
    port INTEGER,
    created_at TEXT NOT NULL DEFAULT (datetime('now')),
    updated_at TEXT NOT NULL DEFAULT (datetime('now'))
);
"#;

const MIGRATION_007: &str = r#"
CREATE TABLE IF NOT EXISTS local_models (
    id TEXT PRIMARY KEY,
    repo_id TEXT NOT NULL,
    repo_name TEXT NOT NULL,
    author TEXT NOT NULL,
    verified_author INTEGER NOT NULL DEFAULT 0,
    quant_tag TEXT NOT NULL,
    format TEXT NOT NULL CHECK (format IN ('gguf', 'mlx')) DEFAULT 'gguf',
    pipeline_tag TEXT,
    capabilities_json TEXT NOT NULL DEFAULT '["text"]',
    params_billions REAL,
    context_length INTEGER,
    license TEXT,
    base_model TEXT,
    local_path TEXT NOT NULL UNIQUE,
    part_paths_json TEXT NOT NULL DEFAULT '[]',
    mmproj_path TEXT,
    size_bytes INTEGER NOT NULL DEFAULT 0,
    sha256 TEXT,
    is_pinned INTEGER NOT NULL DEFAULT 0,
    created_at TEXT NOT NULL DEFAULT (datetime('now')),
    updated_at TEXT NOT NULL DEFAULT (datetime('now'))
);

CREATE TABLE IF NOT EXISTS hf_download_tasks (
    id TEXT PRIMARY KEY,
    repo_id TEXT NOT NULL,
    quant_id TEXT NOT NULL,
    filename TEXT NOT NULL,
    part_filenames_json TEXT NOT NULL,
    current_part INTEGER NOT NULL DEFAULT 0,
    downloaded_bytes INTEGER NOT NULL DEFAULT 0,
    total_bytes INTEGER,
    transport TEXT NOT NULL CHECK (transport IN ('auto', 'http', 'xet')) DEFAULT 'auto',
    status TEXT NOT NULL CHECK (status IN ('idle', 'downloading', 'paused', 'verifying', 'completed', 'cancelled', 'error')) DEFAULT 'paused',
    local_path TEXT,
    sha256 TEXT,
    updated_at TEXT NOT NULL DEFAULT (datetime('now'))
);

CREATE TABLE IF NOT EXISTS llama_model_configs_v2 (
    id TEXT PRIMARY KEY,
    name TEXT NOT NULL,
    role TEXT NOT NULL CHECK (role IN ('chat', 'embedding', 'vision', 'image_gen', 'video_gen', 'custom')) DEFAULT 'chat',
    model_path TEXT NOT NULL,
    backend TEXT NOT NULL CHECK (backend IN ('auto', 'cuda', 'vulkan', 'rocm', 'metal', 'cpu')) DEFAULT 'auto',
    ctx_size INTEGER NOT NULL DEFAULT 8192,
    n_gpu_layers INTEGER NOT NULL DEFAULT 999,
    flash_attn TEXT NOT NULL CHECK (flash_attn IN ('auto', 'on', 'off')) DEFAULT 'auto',
    kv_cache_type_k TEXT NOT NULL CHECK (kv_cache_type_k IN ('f16', 'q8_0', 'q4_0')) DEFAULT 'q8_0',
    kv_cache_type_v TEXT NOT NULL CHECK (kv_cache_type_v IN ('f16', 'q8_0', 'q4_0')) DEFAULT 'q8_0',
    prompt_caching INTEGER NOT NULL DEFAULT 1,
    chat_template TEXT,
    sampling_preset TEXT NOT NULL CHECK (sampling_preset IN ('balanced', 'precise', 'creative', 'coding', 'custom')) DEFAULT 'balanced',
    temperature REAL NOT NULL DEFAULT 0.7,
    top_p REAL NOT NULL DEFAULT 0.9,
    top_k INTEGER NOT NULL DEFAULT 40,
    repeat_penalty REAL NOT NULL DEFAULT 1.1,
    parallel_slots INTEGER NOT NULL DEFAULT 1,
    port INTEGER,
    repo_id TEXT,
    quant_tag TEXT,
    vram_budget_pct INTEGER NOT NULL DEFAULT 95,
    gpu_memory_mode TEXT NOT NULL CHECK (gpu_memory_mode IN ('default', 'balanced', 'max_vram', 'cpu_offload')) DEFAULT 'default',
    vision_enabled INTEGER NOT NULL DEFAULT 0,
    mmproj_path TEXT,
    speculative_decoding TEXT NOT NULL CHECK (speculative_decoding IN ('off', 'auto')) DEFAULT 'off',
    batch_size INTEGER,
    ubatch_size INTEGER,
    tensor_parallelism INTEGER NOT NULL DEFAULT 0,
    reasoning_budget INTEGER,
    reasoning_budget_message TEXT,
    mmap_mode TEXT NOT NULL CHECK (mmap_mode IN ('auto', 'mmap', 'mlock', 'none')) DEFAULT 'auto',
    checkpoints INTEGER,
    cache_ram_mb INTEGER,
    extra_args TEXT,
    always_load_with_settings INTEGER NOT NULL DEFAULT 1,
    target_tab TEXT NOT NULL CHECK (target_tab IN ('chats', 'images', 'video', 'rag', 'models')) DEFAULT 'chats',
    created_at TEXT NOT NULL DEFAULT (datetime('now')),
    updated_at TEXT NOT NULL DEFAULT (datetime('now'))
);

INSERT INTO llama_model_configs_v2 (
    id, name, role, model_path, backend, ctx_size, n_gpu_layers, flash_attn,
    kv_cache_type_k, kv_cache_type_v, prompt_caching, chat_template,
    sampling_preset, temperature, top_p, top_k, repeat_penalty, parallel_slots,
    port, created_at, updated_at
)
SELECT
    id, name, role, model_path, backend, ctx_size, n_gpu_layers, flash_attn,
    kv_cache_type_k, kv_cache_type_v, prompt_caching, chat_template,
    sampling_preset, temperature, top_p, top_k, repeat_penalty, parallel_slots,
    port, created_at, updated_at
FROM llama_model_configs;

DROP TABLE llama_model_configs;
ALTER TABLE llama_model_configs_v2 RENAME TO llama_model_configs;
"#;

const MIGRATION_008: &str = r#"
CREATE TABLE IF NOT EXISTS llama_model_configs_v3 (
    id TEXT PRIMARY KEY,
    name TEXT NOT NULL,
    role TEXT NOT NULL CHECK (role IN ('chat', 'embedding', 'vision', 'image_gen', 'video_gen', 'custom')) DEFAULT 'chat',
    model_path TEXT NOT NULL,
    backend TEXT NOT NULL CHECK (backend IN ('auto', 'cuda', 'vulkan', 'rocm', 'metal', 'cpu')) DEFAULT 'auto',
    ctx_size INTEGER NOT NULL DEFAULT 8192,
    n_gpu_layers INTEGER NOT NULL DEFAULT 999,
    flash_attn TEXT NOT NULL CHECK (flash_attn IN ('auto', 'on', 'off')) DEFAULT 'auto',
    kv_cache_type_k TEXT NOT NULL CHECK (kv_cache_type_k IN ('f16', 'q8_0', 'q4_0')) DEFAULT 'q8_0',
    kv_cache_type_v TEXT NOT NULL CHECK (kv_cache_type_v IN ('f16', 'q8_0', 'q4_0')) DEFAULT 'q8_0',
    prompt_caching INTEGER NOT NULL DEFAULT 1,
    chat_template TEXT,
    sampling_preset TEXT NOT NULL CHECK (sampling_preset IN ('balanced', 'precise', 'creative', 'coding', 'custom')) DEFAULT 'balanced',
    temperature REAL NOT NULL DEFAULT 0.7,
    top_p REAL NOT NULL DEFAULT 0.9,
    top_k INTEGER NOT NULL DEFAULT 40,
    repeat_penalty REAL NOT NULL DEFAULT 1.1,
    parallel_slots INTEGER NOT NULL DEFAULT 1,
    port INTEGER,
    repo_id TEXT,
    quant_tag TEXT,
    vram_budget_pct INTEGER NOT NULL DEFAULT 95,
    gpu_memory_mode TEXT NOT NULL CHECK (gpu_memory_mode IN ('default', 'balanced', 'max_vram', 'cpu_offload')) DEFAULT 'default',
    vision_enabled INTEGER NOT NULL DEFAULT 0,
    mmproj_path TEXT,
    speculative_decoding TEXT NOT NULL CHECK (speculative_decoding IN ('off', 'auto')) DEFAULT 'off',
    batch_size INTEGER,
    ubatch_size INTEGER,
    tensor_parallelism INTEGER NOT NULL DEFAULT 0,
    reasoning_budget INTEGER,
    reasoning_budget_message TEXT,
    mmap_mode TEXT NOT NULL CHECK (mmap_mode IN ('auto', 'mmap', 'mlock', 'none')) DEFAULT 'auto',
    checkpoints INTEGER,
    cache_ram_mb INTEGER,
    extra_args TEXT,
    always_load_with_settings INTEGER NOT NULL DEFAULT 1,
    target_tab TEXT NOT NULL CHECK (target_tab IN ('chats', 'agents', 'images', 'video', 'rag', 'models')) DEFAULT 'chats',
    assigned_modules_json TEXT NOT NULL DEFAULT '["chats"]',
    created_at TEXT NOT NULL DEFAULT (datetime('now')),
    updated_at TEXT NOT NULL DEFAULT (datetime('now'))
);

INSERT INTO llama_model_configs_v3 (
    id, name, role, model_path, backend, ctx_size, n_gpu_layers, flash_attn,
    kv_cache_type_k, kv_cache_type_v, prompt_caching, chat_template,
    sampling_preset, temperature, top_p, top_k, repeat_penalty, parallel_slots,
    port, repo_id, quant_tag, vram_budget_pct, gpu_memory_mode, vision_enabled,
    mmproj_path, speculative_decoding, batch_size, ubatch_size, tensor_parallelism,
    reasoning_budget, reasoning_budget_message, mmap_mode, checkpoints, cache_ram_mb,
    extra_args, always_load_with_settings, target_tab, created_at, updated_at
)
SELECT
    id, name, role, model_path, backend, ctx_size, n_gpu_layers, flash_attn,
    kv_cache_type_k, kv_cache_type_v, prompt_caching, chat_template,
    sampling_preset, temperature, top_p, top_k, repeat_penalty, parallel_slots,
    port, repo_id, quant_tag, vram_budget_pct, gpu_memory_mode, vision_enabled,
    mmproj_path, speculative_decoding, batch_size, ubatch_size, tensor_parallelism,
    reasoning_budget, reasoning_budget_message, mmap_mode, checkpoints, cache_ram_mb,
    extra_args, always_load_with_settings, target_tab, created_at, updated_at
FROM llama_model_configs;

DROP TABLE llama_model_configs;
ALTER TABLE llama_model_configs_v3 RENAME TO llama_model_configs;
"#;

const MIGRATION_009: &str = r#"
CREATE TABLE IF NOT EXISTS chat_folders (
    id TEXT PRIMARY KEY,
    name TEXT NOT NULL,
    color TEXT NOT NULL DEFAULT 'indigo',
    sort_order INTEGER NOT NULL DEFAULT 0,
    created_at TEXT NOT NULL DEFAULT (datetime('now')),
    updated_at TEXT NOT NULL DEFAULT (datetime('now'))
);

CREATE TABLE IF NOT EXISTS chat_conversations (
    id TEXT PRIMARY KEY,
    title TEXT NOT NULL,
    folder_id TEXT REFERENCES chat_folders(id) ON DELETE SET NULL,
    is_pinned INTEGER NOT NULL DEFAULT 0,
    model_config_id TEXT,
    secondary_model_config_id TEXT,
    split_view_enabled INTEGER NOT NULL DEFAULT 0,
    execution_mode TEXT NOT NULL CHECK (execution_mode IN ('sandbox', 'system')) DEFAULT 'sandbox',
    system_prompt TEXT,
    active_leaf_message_id TEXT,
    created_at TEXT NOT NULL DEFAULT (datetime('now')),
    updated_at TEXT NOT NULL DEFAULT (datetime('now'))
);

CREATE TABLE IF NOT EXISTS chat_messages (
    id TEXT PRIMARY KEY,
    conversation_id TEXT NOT NULL REFERENCES chat_conversations(id) ON DELETE CASCADE,
    parent_id TEXT REFERENCES chat_messages(id) ON DELETE CASCADE,
    role TEXT NOT NULL CHECK (role IN ('system', 'user', 'assistant', 'tool')),
    content TEXT NOT NULL DEFAULT '',
    reasoning_content TEXT,
    tool_calls_json TEXT NOT NULL DEFAULT '[]',
    attachments_json TEXT NOT NULL DEFAULT '[]',
    model_name TEXT,
    arena_side TEXT NOT NULL CHECK (arena_side IN ('primary', 'secondary')) DEFAULT 'primary',
    prompt_tokens INTEGER,
    completion_tokens INTEGER,
    tokens_per_sec REAL,
    status TEXT NOT NULL CHECK (status IN ('streaming', 'completed', 'stopped', 'error')) DEFAULT 'completed',
    error_message TEXT,
    created_at TEXT NOT NULL DEFAULT (datetime('now'))
);

CREATE INDEX IF NOT EXISTS idx_chat_messages_conv ON chat_messages(conversation_id, created_at);
CREATE INDEX IF NOT EXISTS idx_chat_messages_parent ON chat_messages(parent_id);
CREATE INDEX IF NOT EXISTS idx_chat_conversations_folder ON chat_conversations(folder_id, is_pinned, updated_at);

CREATE VIRTUAL TABLE IF NOT EXISTS chat_messages_fts USING fts5(
    message_id UNINDEXED,
    conversation_id UNINDEXED,
    title,
    content,
    reasoning_content,
    tokenize='unicode61 remove_diacritics 2'
);
"#;

/// Opens the SQLite database in WAL mode and runs pending schema migrations.
pub fn init_database(db_path: &Path) -> Result<Connection, DbError> {
    let conn = Connection::open(db_path)?;
    conn.pragma_update(None, "journal_mode", "WAL")?;
    conn.pragma_update(None, "synchronous", "NORMAL")?;
    conn.pragma_update(None, "foreign_keys", "ON")?;

    run_migrations(&conn)?;
    Ok(conn)
}

fn run_migrations(conn: &Connection) -> Result<(), DbError> {
    conn.execute_batch(MIGRATION_001)?;

    let v1_applied: i64 = conn.query_row(
        "SELECT COUNT(*) FROM schema_migrations WHERE version = 1",
        [],
        |row| row.get(0),
    )?;

    if v1_applied == 0 {
        conn.execute(
            "INSERT INTO schema_migrations (version) VALUES (?1)",
            [1_i64],
        )?;
    }

    let v2_applied: i64 = conn.query_row(
        "SELECT COUNT(*) FROM schema_migrations WHERE version = 2",
        [],
        |row| row.get(0),
    )?;

    if v2_applied == 0 {
        conn.execute_batch(MIGRATION_002)?;
        conn.execute(
            "INSERT INTO schema_migrations (version) VALUES (?1)",
            [2_i64],
        )?;
    }

    ensure_vault_identity(conn)?;

    let v3_applied: i64 = conn.query_row(
        "SELECT COUNT(*) FROM schema_migrations WHERE version = 3",
        [],
        |row| row.get(0),
    )?;

    if v3_applied == 0 {
        conn.execute_batch(MIGRATION_003)?;
        conn.execute(
            "INSERT INTO schema_migrations (version) VALUES (?1)",
            [3_i64],
        )?;
    }

    let v4_applied: i64 = conn.query_row(
        "SELECT COUNT(*) FROM schema_migrations WHERE version = 4",
        [],
        |row| row.get(0),
    )?;

    if v4_applied == 0 {
        conn.execute_batch(MIGRATION_004)?;
        conn.execute(
            "INSERT INTO schema_migrations (version) VALUES (?1)",
            [4_i64],
        )?;
    }

    let v5_applied: i64 = conn.query_row(
        "SELECT COUNT(*) FROM schema_migrations WHERE version = 5",
        [],
        |row| row.get(0),
    )?;

    if v5_applied == 0 {
        conn.execute_batch(MIGRATION_005)?;
        conn.execute(
            "INSERT INTO schema_migrations (version) VALUES (?1)",
            [5_i64],
        )?;
    }

    let v6_applied: i64 = conn.query_row(
        "SELECT COUNT(*) FROM schema_migrations WHERE version = 6",
        [],
        |row| row.get(0),
    )?;

    if v6_applied == 0 {
        conn.execute_batch(MIGRATION_006)?;
        conn.execute(
            "INSERT INTO schema_migrations (version) VALUES (?1)",
            [6_i64],
        )?;
    }

    let v7_applied: i64 = conn.query_row(
        "SELECT COUNT(*) FROM schema_migrations WHERE version = 7",
        [],
        |row| row.get(0),
    )?;

    if v7_applied == 0 {
        conn.execute_batch(MIGRATION_007)?;
        conn.execute(
            "INSERT INTO schema_migrations (version) VALUES (?1)",
            [7_i64],
        )?;
    }

    let v8_applied: i64 = conn.query_row(
        "SELECT COUNT(*) FROM schema_migrations WHERE version = 8",
        [],
        |row| row.get(0),
    )?;

    if v8_applied == 0 {
        conn.execute_batch(MIGRATION_008)?;
        conn.execute(
            "INSERT INTO schema_migrations (version) VALUES (?1)",
            [8_i64],
        )?;
    }

    let v9_applied: i64 = conn.query_row(
        "SELECT COUNT(*) FROM schema_migrations WHERE version = 9",
        [],
        |row| row.get(0),
    )?;

    if v9_applied == 0 {
        conn.execute_batch(MIGRATION_009)?;
        conn.execute(
            "INSERT INTO schema_migrations (version) VALUES (?1)",
            [9_i64],
        )?;
    }

    Ok(())
}

/// Ensures `vault_meta` contains a persistent unique `vault_id` so separate databases
/// (e.g. via `MYAGENT_DATA_DIR`) never collide in the host OS keychain.
fn ensure_vault_identity(conn: &Connection) -> Result<(), DbError> {
    let mut stmt = conn.prepare("PRAGMA table_info(vault_meta)")?;
    let has_vault_id = stmt
        .query_map([], |row| row.get::<_, String>(1))?
        .filter_map(Result::ok)
        .any(|col| col == "vault_id");

    if !has_vault_id {
        conn.execute(
            "ALTER TABLE vault_meta ADD COLUMN vault_id TEXT NOT NULL DEFAULT ''",
            [],
        )?;
    }

    let existing_id: Option<String> = conn
        .query_row("SELECT vault_id FROM vault_meta WHERE id = 1", [], |row| {
            row.get(0)
        })
        .optional()?;

    match existing_id {
        None => {
            let new_id = uuid::Uuid::new_v4().to_string();
            conn.execute(
                "INSERT INTO vault_meta (id, vault_id, protection_mode) VALUES (1, ?1, 'os_keychain')",
                [new_id],
            )?;
        }
        Some(id) if id.trim().is_empty() => {
            let new_id = uuid::Uuid::new_v4().to_string();
            conn.execute(
                "UPDATE vault_meta SET vault_id = ?1, updated_at = datetime('now') WHERE id = 1",
                [new_id],
            )?;
        }
        Some(_) => {}
    }

    Ok(())
}

/// Appends a non-secret security/operational event to `audit_logs`.
pub fn record_audit_log(
    conn: &Connection,
    actor: &str,
    action: &str,
    target: Option<&str>,
    status: &str,
    details: Option<&str>,
) -> Result<(), DbError> {
    conn.execute(
        "INSERT INTO audit_logs (actor, action, target, status, details) VALUES (?1, ?2, ?3, ?4, ?5)",
        rusqlite::params![actor, action, target, status, details],
    )?;
    Ok(())
}

/// Lists the most recent non-secret security audit events (bounded to prevent unbounded reads).
pub fn list_audit_logs(conn: &Connection, limit: usize) -> Result<Vec<AuditLogEntry>, DbError> {
    let clamped_limit = limit.clamp(1, 500) as i64;
    let mut stmt = conn.prepare(
        "SELECT id, actor, action, target, status, details, created_at
         FROM audit_logs
         ORDER BY id DESC
         LIMIT ?1",
    )?;
    let rows = stmt.query_map([clamped_limit], |row| {
        Ok(AuditLogEntry {
            id: row.get(0)?,
            actor: row.get(1)?,
            action: row.get(2)?,
            target: row.get(3)?,
            status: row.get(4)?,
            details: row.get(5)?,
            created_at: row.get(6)?,
        })
    })?;
    let mut entries = Vec::new();
    for row in rows {
        entries.push(row?);
    }
    Ok(entries)
}

/// Reads persisted UI and AI language preferences from `app_preferences`.
pub fn get_language_preferences(conn: &Connection) -> Result<LanguagePreferences, DbError> {
    let ui_language: Option<String> = conn
        .query_row(
            "SELECT value FROM app_preferences WHERE key = 'ui_language'",
            [],
            |row| row.get(0),
        )
        .optional()?;
    let ai_language: Option<String> = conn
        .query_row(
            "SELECT value FROM app_preferences WHERE key = 'ai_language'",
            [],
            |row| row.get(0),
        )
        .optional()?;

    let defaults = LanguagePreferences::default();
    Ok(LanguagePreferences {
        ui_language: ui_language.unwrap_or(defaults.ui_language),
        ai_language: ai_language.unwrap_or(defaults.ai_language),
    })
}

/// Validates and persists UI and AI language preferences atomically in `app_preferences`.
pub fn set_language_preferences(
    conn: &mut Connection,
    prefs: &LanguagePreferences,
) -> Result<(), DbError> {
    if !matches!(prefs.ui_language.as_str(), "pl" | "en") {
        return Err(DbError::InvalidValue(format!(
            "unsupported uiLanguage: {}",
            prefs.ui_language
        )));
    }
    if !matches!(prefs.ai_language.as_str(), "auto" | "pl" | "en") {
        return Err(DbError::InvalidValue(format!(
            "unsupported aiLanguage: {}",
            prefs.ai_language
        )));
    }

    let tx = conn.transaction()?;
    tx.execute(
        "INSERT INTO app_preferences (key, value, updated_at) VALUES ('ui_language', ?1, datetime('now'))
         ON CONFLICT(key) DO UPDATE SET value = excluded.value, updated_at = datetime('now')",
        [&prefs.ui_language],
    )?;
    tx.execute(
        "INSERT INTO app_preferences (key, value, updated_at) VALUES ('ai_language', ?1, datetime('now'))
         ON CONFLICT(key) DO UPDATE SET value = excluded.value, updated_at = datetime('now')",
        [&prefs.ai_language],
    )?;
    tx.commit()?;

    Ok(())
}

/// Reads persisted sidebar layout from `app_preferences`.
pub fn get_sidebar_layout(conn: &Connection) -> Result<SidebarLayout, DbError> {
    let raw: Option<String> = conn
        .query_row(
            "SELECT value FROM app_preferences WHERE key = 'sidebar_layout'",
            [],
            |row| row.get(0),
        )
        .optional()?;

    match raw {
        Some(json) => serde_json::from_str::<SidebarLayout>(&json)
            .map_err(|e| DbError::InvalidValue(format!("corrupt sidebar_layout JSON: {e}"))),
        None => Ok(SidebarLayout::default()),
    }
}

/// Persists sidebar layout (order, hidden tabs, collapsed state) in `app_preferences`.
pub fn set_sidebar_layout(conn: &Connection, layout: &SidebarLayout) -> Result<(), DbError> {
    let json = serde_json::to_string(layout)
        .map_err(|e| DbError::InvalidValue(format!("failed to serialize sidebar_layout: {e}")))?;
    conn.execute(
        "INSERT INTO app_preferences (key, value, updated_at) VALUES ('sidebar_layout', ?1, datetime('now'))
         ON CONFLICT(key) DO UPDATE SET value = excluded.value, updated_at = datetime('now')",
        [json],
    )?;
    Ok(())
}

/// Reads persisted general and hardware settings from `app_preferences`.
pub fn get_app_settings(conn: &Connection) -> Result<AppSettings, DbError> {
    let raw: Option<String> = conn
        .query_row(
            "SELECT value FROM app_preferences WHERE key = 'app_settings'",
            [],
            |row| row.get(0),
        )
        .optional()?;

    match raw {
        Some(json) => serde_json::from_str::<AppSettings>(&json)
            .map_err(|e| DbError::InvalidValue(format!("corrupt app_settings JSON: {e}"))),
        None => Ok(AppSettings::default()),
    }
}

/// Validates and persists general and hardware settings in `app_preferences`.
pub fn set_app_settings(conn: &Connection, settings: &AppSettings) -> Result<(), DbError> {
    if !matches!(settings.theme.as_str(), "dark" | "light") {
        return Err(DbError::InvalidValue(format!(
            "unsupported theme: {}",
            settings.theme
        )));
    }
    if !matches!(
        settings.compute_backend.as_str(),
        "auto" | "cuda" | "vulkan" | "rocm" | "metal" | "cpu"
    ) {
        return Err(DbError::InvalidValue(format!(
            "unsupported computeBackend: {}",
            settings.compute_backend
        )));
    }
    if let Some(limit) = settings.vram_limit_gb {
        if !limit.is_finite() || limit < 0.0 {
            return Err(DbError::InvalidValue(format!(
                "invalid vramLimitGb: {limit}"
            )));
        }
    }

    let json = serde_json::to_string(settings)
        .map_err(|e| DbError::InvalidValue(format!("failed to serialize app_settings: {e}")))?;
    conn.execute(
        "INSERT INTO app_preferences (key, value, updated_at) VALUES ('app_settings', ?1, datetime('now'))
         ON CONFLICT(key) DO UPDATE SET value = excluded.value, updated_at = datetime('now')",
        [json],
    )?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn initializes_wal_and_migrations_idempotently() {
        let temp_dir = std::env::temp_dir().join(format!("myagent_test_db_{}", std::process::id()));
        let _ = fs::remove_dir_all(&temp_dir);
        fs::create_dir_all(&temp_dir).expect("create temp dir");
        let db_path = temp_dir.join("myagent.db");

        let conn = init_database(&db_path).expect("first init should succeed");
        let mode: String = conn
            .query_row("PRAGMA journal_mode;", [], |row| row.get(0))
            .expect("query journal_mode");
        assert_eq!(mode.to_lowercase(), "wal");
        drop(conn);

        // Re-opening must remain idempotent
        let mut conn2 = init_database(&db_path).expect("second init should succeed");
        let count: i64 = conn2
            .query_row("SELECT COUNT(*) FROM schema_migrations", [], |row| {
                row.get(0)
            })
            .expect("count migrations");
        assert_eq!(count, 9);

        // Verify audit_logs immutability triggers block UPDATE and DELETE
        record_audit_log(&conn2, "test", "audit.check", None, "ok", None)
            .expect("insert audit log");
        let logs = list_audit_logs(&conn2, 10).expect("list audit logs");
        assert_eq!(logs.len(), 1);
        assert_eq!(logs[0].action, "audit.check");
        assert!(conn2
            .execute("UPDATE audit_logs SET status = 'tampered'", [])
            .is_err());
        assert!(conn2.execute("DELETE FROM audit_logs", []).is_err());

        let defaults = get_language_preferences(&conn2).expect("read defaults");
        assert_eq!(defaults, LanguagePreferences::default());

        let updated = LanguagePreferences {
            ui_language: "en".to_string(),
            ai_language: "pl".to_string(),
        };
        set_language_preferences(&mut conn2, &updated).expect("save preferences");
        let loaded = get_language_preferences(&conn2).expect("reload preferences");
        assert_eq!(loaded, updated);

        let invalid = LanguagePreferences {
            ui_language: "de".to_string(),
            ai_language: "auto".to_string(),
        };
        assert!(set_language_preferences(&mut conn2, &invalid).is_err());

        let default_layout = get_sidebar_layout(&conn2).expect("read default layout");
        assert_eq!(default_layout, SidebarLayout::default());
        assert_eq!(default_layout.order.len(), 10);

        let custom_layout = SidebarLayout {
            order: vec![
                "chats".to_string(),
                "models".to_string(),
                "settings".to_string(),
            ],
            hidden_ids: vec!["video".to_string()],
            collapsed: true,
        };
        set_sidebar_layout(&conn2, &custom_layout).expect("save sidebar layout");
        let loaded_layout = get_sidebar_layout(&conn2).expect("reload sidebar layout");
        assert_eq!(loaded_layout, custom_layout);

        let default_settings = get_app_settings(&conn2).expect("read default settings");
        assert_eq!(default_settings, AppSettings::default());

        let updated_settings = AppSettings {
            theme: "light".to_string(),
            compute_backend: "cuda".to_string(),
            vram_limit_gb: Some(12.5),
        };
        set_app_settings(&conn2, &updated_settings).expect("save app settings");
        let loaded_settings = get_app_settings(&conn2).expect("reload app settings");
        assert_eq!(loaded_settings, updated_settings);

        let invalid_settings = AppSettings {
            theme: "neon".to_string(),
            compute_backend: "cuda".to_string(),
            vram_limit_gb: Some(-1.0),
        };
        assert!(set_app_settings(&conn2, &invalid_settings).is_err());

        drop(conn2);

        let _ = fs::remove_dir_all(&temp_dir);
    }
}
