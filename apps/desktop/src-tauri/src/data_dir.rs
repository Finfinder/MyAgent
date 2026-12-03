use std::fs;
use std::path::{Path, PathBuf};

/// Subdirectories created inside `~/.myagent/` on startup.
const REQUIRED_SUBDIRS: &[&str] = &[
    "models",
    "memory",
    "memory/.dreams",
    "memory/.dreams/staging",
    "skills",
    "plugins",
    "projects",
    "trash-history",
    "logs",
];

/// Resolves the root MyAgent data directory (`MYAGENT_DATA_DIR` override or `~/.myagent`).
pub fn resolve_data_dir() -> Result<PathBuf, std::io::Error> {
    if let Ok(custom) = std::env::var("MYAGENT_DATA_DIR") {
        let trimmed = custom.trim();
        if !trimmed.is_empty() {
            return Ok(PathBuf::from(trimmed));
        }
    }

    let home = dirs::home_dir().ok_or_else(|| {
        std::io::Error::new(
            std::io::ErrorKind::NotFound,
            "Unable to resolve user home directory",
        )
    })?;
    Ok(home.join(".myagent"))
}

/// Ensures `~/.myagent/` and all required subdirectories exist.
pub fn ensure_data_dir_structure(root: &Path) -> Result<(), std::io::Error> {
    fs::create_dir_all(root)?;
    for rel in REQUIRED_SUBDIRS {
        fs::create_dir_all(root.join(rel))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn creates_required_subdirectories() {
        let temp_root =
            std::env::temp_dir().join(format!("myagent_test_datadir_{}", std::process::id()));
        let _ = fs::remove_dir_all(&temp_root);

        ensure_data_dir_structure(&temp_root).expect("should create data dir structure");

        for rel in REQUIRED_SUBDIRS {
            assert!(
                temp_root.join(rel).is_dir(),
                "missing expected directory: {rel}"
            );
        }

        let _ = fs::remove_dir_all(&temp_root);
    }
}
