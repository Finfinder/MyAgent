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

    let already_applied: i64 = conn.query_row(
        "SELECT COUNT(*) FROM schema_migrations WHERE version = 1",
        [],
        |row| row.get(0),
    )?;

    if already_applied == 0 {
        conn.execute(
            "INSERT INTO schema_migrations (version) VALUES (?1)",
            [1_i64],
        )?;
    }

    Ok(())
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
        assert_eq!(count, 1);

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

        drop(conn2);

        let _ = fs::remove_dir_all(&temp_dir);
    }
}
