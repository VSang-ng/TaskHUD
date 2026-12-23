//! Shared data-directory resolution and one-call database opener for Desktop, CLI, and MCP Server.

use std::path::PathBuf;

use rusqlite::Connection;

use crate::db;
use crate::error::{AppError, AppResult};

/// Tauri application identifier used to locate the shared per-user data directory.
pub const APP_IDENTIFIER: &str = "com.taskhud.desktop";

/// Optional environment variable override for portable mode and isolated integration tests.
pub const ENV_DATA_DIR: &str = "TASKHUD_DATA_DIR";

/// Resolves the shared TaskHUD data directory:
/// 1. `TASKHUD_DATA_DIR` environment variable if set and non-empty.
/// 2. `%APPDATA%\com.taskhud.desktop` on Windows.
/// 3. `$XDG_DATA_HOME/com.taskhud.desktop` or `$HOME/.local/share/com.taskhud.desktop` on Unix.
pub fn default_data_dir() -> AppResult<PathBuf> {
    if let Ok(override_dir) = std::env::var(ENV_DATA_DIR) {
        let trimmed = override_dir.trim();
        if !trimmed.is_empty() {
            return Ok(PathBuf::from(trimmed));
        }
    }

    #[cfg(target_os = "windows")]
    {
        let appdata = std::env::var("APPDATA").map_err(|_| {
            AppError::DbError(
                "Environment variable APPDATA is not set; set TASKHUD_DATA_DIR explicitly"
                    .to_string(),
            )
        })?;
        let trimmed = appdata.trim();
        if trimmed.is_empty() {
            return Err(AppError::DbError(
                "Environment variable APPDATA is empty; set TASKHUD_DATA_DIR explicitly"
                    .to_string(),
            ));
        }
        Ok(PathBuf::from(trimmed).join(APP_IDENTIFIER))
    }

    #[cfg(not(target_os = "windows"))]
    {
        if let Ok(xdg) = std::env::var("XDG_DATA_HOME") {
            let trimmed = xdg.trim();
            if !trimmed.is_empty() {
                return Ok(PathBuf::from(trimmed).join(APP_IDENTIFIER));
            }
        }
        let home = std::env::var("HOME").map_err(|_| {
            AppError::DbError(
                "Neither XDG_DATA_HOME nor HOME is set; set TASKHUD_DATA_DIR explicitly"
                    .to_string(),
            )
        })?;
        let trimmed = home.trim();
        if trimmed.is_empty() {
            return Err(AppError::DbError(
                "Environment variable HOME is empty; set TASKHUD_DATA_DIR explicitly".to_string(),
            ));
        }
        Ok(PathBuf::from(trimmed)
            .join(".local")
            .join("share")
            .join(APP_IDENTIFIER))
    }
}

/// Opens the shared WAL SQLite database in `default_data_dir()`, runs pending migrations,
/// and seeds `TaskHUD Quickstart` if the database is brand new.
///
/// Returns `(Connection, PathBuf)` where the `PathBuf` is the resolved data directory
/// containing `taskhud.db`.
pub fn open_default_database() -> AppResult<(Connection, PathBuf)> {
    let dir = default_data_dir()?;
    let mut conn = db::init_database(&dir)?;
    db::projects_repo::seed_quickstart_if_empty(&mut conn)?;
    Ok((conn, dir))
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use super::*;

    static ENV_LOCK: Mutex<()> = Mutex::new(());

    struct EnvVarGuard {
        key: &'static str,
        previous: Option<String>,
    }

    impl EnvVarGuard {
        fn set(key: &'static str, value: &str) -> Self {
            let previous = std::env::var(key).ok();
            std::env::set_var(key, value);
            Self { key, previous }
        }
    }

    impl Drop for EnvVarGuard {
        fn drop(&mut self) {
            match &self.previous {
                Some(val) => std::env::set_var(self.key, val),
                None => std::env::remove_var(self.key),
            }
        }
    }

    #[test]
    fn taskhud_data_dir_override_opens_shared_wal_db_and_tracks_data_version() {
        let _lock = ENV_LOCK
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());

        let temp_dir =
            std::env::temp_dir().join(format!("taskhud_paths_test_{}", uuid::Uuid::new_v4()));
        let temp_str = temp_dir.to_string_lossy().to_string();
        let _guard = EnvVarGuard::set(ENV_DATA_DIR, &temp_str);

        let resolved = default_data_dir().expect("resolve overridden data dir");
        assert_eq!(resolved, temp_dir);

        {
            let (conn1, returned_dir) = open_default_database().expect("open default db #1");
            assert_eq!(returned_dir, temp_dir);
            assert!(returned_dir.join(db::DB_FILENAME).exists());

            let initial_projects =
                db::projects_repo::list_project_summaries(&conn1).expect("list seeded projects");
            assert_eq!(initial_projects.len(), 1);
            assert_eq!(initial_projects[0].name, "TaskHUD Quickstart");

            let v1 = db::get_data_version(&conn1).expect("read initial data_version");

            let (mut conn2, _) = open_default_database().expect("open default db #2");
            db::tasks_repo::create_task(&mut conn2, &initial_projects[0].id, "Task added from CLI")
                .expect("write from second connection");

            let v2 = db::get_data_version(&conn1).expect("read data_version after second writer");
            assert!(
                v2 > v1,
                "Expected data_version to increment across connections: v1={v1}, v2={v2}"
            );
        }

        let _ = std::fs::remove_dir_all(&temp_dir);
    }
}
