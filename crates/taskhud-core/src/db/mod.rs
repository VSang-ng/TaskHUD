pub mod activity_repo;
pub mod migrations;
pub mod projects_repo;
pub mod settings_repo;
pub mod tasks_repo;

use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

use rusqlite::Connection;

use crate::error::{AppError, AppResult};

pub const DB_FILENAME: &str = "taskhud.db";

/// Current Unix timestamp in milliseconds.
pub fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

/// Applies mandatory SQLite PRAGMAs for durability, concurrency, and referential integrity.
pub fn configure_connection(conn: &Connection) -> AppResult<()> {
    conn.execute_batch(
        "PRAGMA journal_mode = WAL;
         PRAGMA synchronous = NORMAL;
         PRAGMA foreign_keys = ON;
         PRAGMA busy_timeout = 5000;",
    )?;
    Ok(())
}

/// Reads SQLite's per-connection `PRAGMA data_version` counter.
///
/// SQLite changes this value whenever another connection or external process
/// (e.g. `hud` CLI or `taskhud-mcp`) commits a write to the shared WAL database,
/// enabling lightweight cross-process live refresh without extra IPC sockets.
pub fn get_data_version(conn: &Connection) -> AppResult<i64> {
    let version: i64 = conn.query_row("PRAGMA data_version", [], |row| row.get(0))?;
    Ok(version)
}

/// Opens (or creates) `taskhud.db` inside `data_dir`, applies PRAGMAs, runs migrations,
/// and seeds the Quickstart sample project on first run.
pub fn init_database(data_dir: &Path) -> AppResult<Connection> {
    std::fs::create_dir_all(data_dir)
        .map_err(|e| AppError::DbError(format!("Failed to create app data directory: {e}")))?;

    let db_path = data_dir.join(DB_FILENAME);
    let mut conn = Connection::open(&db_path)?;

    configure_connection(&conn)?;
    migrations::run_migrations(&mut conn, Some(&db_path))?;
    projects_repo::seed_quickstart_if_empty(&mut conn)?;

    Ok(conn)
}

/// Opens a fresh in-memory SQLite database with all PRAGMAs and migrations applied.
/// Useful for unit and integration tests across Desktop, CLI, and MCP crates.
pub fn open_in_memory_database() -> AppResult<Connection> {
    let mut conn = Connection::open_in_memory()?;
    configure_connection(&conn)?;
    migrations::run_migrations(&mut conn, None)?;
    Ok(conn)
}

#[cfg(test)]
pub(crate) fn open_test_db() -> Connection {
    open_in_memory_database().expect("open in-memory SQLite test database")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn configure_connection_enables_foreign_keys_and_busy_timeout() {
        let conn = open_test_db();
        let fk: i64 = conn
            .query_row("PRAGMA foreign_keys", [], |row| row.get(0))
            .expect("query foreign_keys");
        let busy: i64 = conn
            .query_row("PRAGMA busy_timeout", [], |row| row.get(0))
            .expect("query busy_timeout");

        assert_eq!(fk, 1);
        assert_eq!(busy, 5000);
    }

    #[test]
    fn init_database_creates_wal_db_and_seeds_once() {
        let temp_dir =
            std::env::temp_dir().join(format!("taskhud_db_test_{}", uuid::Uuid::new_v4()));

        {
            let conn = init_database(&temp_dir).expect("init_database first open");
            let mode: String = conn
                .query_row("PRAGMA journal_mode", [], |row| row.get(0))
                .expect("query journal_mode");
            assert_eq!(mode.to_lowercase(), "wal");

            let projects = projects_repo::list_project_summaries(&conn).expect("list projects");
            assert_eq!(projects.len(), 1);
            assert_eq!(projects[0].name, "TaskHUD Quickstart");
        }

        // Re-opening should be idempotent and not duplicate seed data.
        {
            let conn = init_database(&temp_dir).expect("init_database second open");
            let projects = projects_repo::list_project_summaries(&conn).expect("list projects");
            assert_eq!(projects.len(), 1);
        }

        let _ = std::fs::remove_dir_all(&temp_dir);
    }

    #[test]
    fn get_data_version_increments_when_second_connection_writes_to_wal_db() {
        let temp_dir =
            std::env::temp_dir().join(format!("taskhud_dataver_test_{}", uuid::Uuid::new_v4()));

        {
            let conn_reader = init_database(&temp_dir).expect("open reader connection");
            let mut conn_writer = init_database(&temp_dir).expect("open writer connection");

            let version_before = get_data_version(&conn_reader).expect("initial data_version");

            // External write committed on a second connection against the same WAL file.
            projects_repo::create_project(&mut conn_writer, "CLI External Write", "#38BDF8")
                .expect("create project via second connection");

            let version_after =
                get_data_version(&conn_reader).expect("data_version after external write");

            assert!(
                version_after > version_before,
                "Expected PRAGMA data_version to increment after external WAL write: before={version_before}, after={version_after}"
            );
        }

        let _ = std::fs::remove_dir_all(&temp_dir);
    }
}
