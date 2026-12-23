use std::path::Path;

use rusqlite::Connection;

use crate::error::{AppError, AppResult};

pub const LATEST_VERSION: i32 = 2;

const SCHEMA_V1_SQL: &str = r#"
CREATE TABLE IF NOT EXISTS projects (
    id            TEXT PRIMARY KEY,
    name          TEXT NOT NULL CHECK (length(trim(name)) > 0 AND length(name) <= 80),
    color         TEXT NOT NULL DEFAULT '#F59E0B',
    status        TEXT NOT NULL DEFAULT 'active'
                  CHECK (status IN ('active', 'paused', 'done')),
    context_note  TEXT NOT NULL DEFAULT '' CHECK (length(context_note) <= 500),
    sort_order    INTEGER NOT NULL DEFAULT 0,
    created_at    INTEGER NOT NULL,
    updated_at    INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS tasks (
    id             TEXT PRIMARY KEY,
    project_id     TEXT NOT NULL,
    title          TEXT NOT NULL CHECK (length(trim(title)) > 0 AND length(title) <= 240),
    is_done        INTEGER NOT NULL DEFAULT 0 CHECK (is_done IN (0, 1)),
    is_pinned_next INTEGER NOT NULL DEFAULT 0 CHECK (is_pinned_next IN (0, 1)),
    sort_order     INTEGER NOT NULL DEFAULT 0,
    created_at     INTEGER NOT NULL,
    updated_at     INTEGER NOT NULL,
    completed_at   INTEGER,
    FOREIGN KEY (project_id) REFERENCES projects(id) ON DELETE CASCADE
);

CREATE TABLE IF NOT EXISTS app_settings (
    key        TEXT PRIMARY KEY,
    value      TEXT NOT NULL,
    updated_at INTEGER NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_tasks_next_action
    ON tasks(project_id, is_done, is_pinned_next DESC, sort_order ASC, created_at ASC);

CREATE UNIQUE INDEX IF NOT EXISTS idx_one_pinned_next_per_project
    ON tasks(project_id)
    WHERE is_pinned_next = 1 AND is_done = 0;

CREATE INDEX IF NOT EXISTS idx_projects_status_order
    ON projects(status, sort_order ASC, created_at ASC);
"#;

const SCHEMA_V2_SQL: &str = r#"
ALTER TABLE tasks
    ADD COLUMN description TEXT NOT NULL DEFAULT '' CHECK (length(description) <= 4000);
"#;

fn table_has_column(conn: &Connection, table: &str, column: &str) -> AppResult<bool> {
    let mut stmt = conn.prepare(&format!("PRAGMA table_info({table})"))?;
    let rows = stmt.query_map([], |row| row.get::<_, String>(1))?;
    for row in rows {
        if row?.eq_ignore_ascii_case(column) {
            return Ok(true);
        }
    }
    Ok(false)
}

/// Checks `PRAGMA user_version`, backs up an existing on-disk DB before version upgrades,
/// and applies pending schema migrations atomically.
pub fn run_migrations(conn: &mut Connection, db_path: Option<&Path>) -> AppResult<()> {
    let current_ver: i32 = conn.query_row("PRAGMA user_version", [], |row| row.get(0))?;

    if current_ver > LATEST_VERSION {
        return Err(AppError::DbError(format!(
            "Database schema version {current_ver} is newer than supported version {LATEST_VERSION}"
        )));
    }

    if current_ver == LATEST_VERSION {
        return Ok(());
    }

    if current_ver > 0 && current_ver < LATEST_VERSION {
        if let Some(path) = db_path {
            backup_database_file(conn, path, current_ver)?;
        }
    }

    if current_ver < 1 {
        let tx = conn.transaction()?;
        tx.execute_batch(SCHEMA_V1_SQL)?;
        tx.execute_batch("PRAGMA user_version = 1;")?;
        tx.commit()?;
    }

    if current_ver < 2 {
        let tx = conn.transaction()?;
        if !table_has_column(&tx, "tasks", "description")? {
            tx.execute_batch(SCHEMA_V2_SQL)?;
        }
        tx.execute_batch("PRAGMA user_version = 2;")?;
        tx.commit()?;
    }

    Ok(())
}

fn backup_database_file(conn: &Connection, db_path: &Path, old_ver: i32) -> AppResult<()> {
    if !db_path.exists() {
        return Ok(());
    }

    // Flush WAL frames into the main DB file prior to copying when possible.
    let _ = conn.execute_batch("PRAGMA wal_checkpoint(TRUNCATE);");

    let file_name = db_path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("taskhud.db");
    let backup_path = db_path.with_file_name(format!("{file_name}.bak.{old_ver}"));

    std::fs::copy(db_path, &backup_path).map_err(|e| {
        AppError::DbError(format!(
            "Failed to backup database to '{}': {e}",
            backup_path.display()
        ))
    })?;

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::{configure_connection, open_test_db};

    #[test]
    fn migrations_set_user_version_and_are_idempotent() {
        let mut conn = open_test_db();
        let ver: i32 = conn
            .query_row("PRAGMA user_version", [], |row| row.get(0))
            .expect("read user_version");
        assert_eq!(ver, LATEST_VERSION);

        run_migrations(&mut conn, None).expect("re-running migrations is a no-op");
        let ver_after: i32 = conn
            .query_row("PRAGMA user_version", [], |row| row.get(0))
            .expect("read user_version after");
        assert_eq!(ver_after, LATEST_VERSION);
    }

    #[test]
    fn unique_index_blocks_two_open_pinned_tasks_in_same_project() {
        let conn = open_test_db();
        let now = 1_700_000_000_000i64;

        conn.execute(
            "INSERT INTO projects (id, name, color, status, context_note, sort_order, created_at, updated_at)
             VALUES ('p1', 'Alpha', '#F59E0B', 'active', '', 0, ?1, ?1)",
            [now],
        )
        .expect("insert project");

        conn.execute(
            "INSERT INTO tasks (id, project_id, title, is_done, is_pinned_next, sort_order, created_at, updated_at)
             VALUES ('t1', 'p1', 'Task 1', 0, 1, 100, ?1, ?1)",
            [now],
        )
        .expect("insert first pinned task");

        let second_pin = conn.execute(
            "INSERT INTO tasks (id, project_id, title, is_done, is_pinned_next, sort_order, created_at, updated_at)
             VALUES ('t2', 'p1', 'Task 2', 0, 1, 200, ?1, ?1)",
            [now],
        );

        assert!(
            second_pin.is_err(),
            "Partial unique index idx_one_pinned_next_per_project must reject a second pinned open task"
        );
    }

    #[test]
    fn backup_database_file_creates_versioned_bak_copy() {
        let temp_dir =
            std::env::temp_dir().join(format!("taskhud_mig_bak_{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&temp_dir).expect("create temp dir");
        let db_path = temp_dir.join("taskhud.db");

        let conn = Connection::open(&db_path).expect("open temp db");
        configure_connection(&conn).expect("configure");
        conn.execute_batch("CREATE TABLE dummy (id INTEGER PRIMARY KEY);")
            .expect("create dummy");

        backup_database_file(&conn, &db_path, 1).expect("create backup");
        let expected_bak = temp_dir.join("taskhud.db.bak.1");
        assert!(
            expected_bak.exists(),
            "Backup file taskhud.db.bak.1 must exist"
        );

        drop(conn);
        let _ = std::fs::remove_dir_all(&temp_dir);
    }

    #[test]
    fn migration_v1_to_v2_creates_backup_preserves_tasks_and_persists_description() {
        let temp_dir =
            std::env::temp_dir().join(format!("taskhud_mig_v1_v2_{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&temp_dir).expect("create temp dir");
        let db_path = temp_dir.join("taskhud.db");

        {
            let mut conn = Connection::open(&db_path).expect("open temp v1 db");
            configure_connection(&conn).expect("configure");
            conn.execute_batch(SCHEMA_V1_SQL)
                .expect("apply exact v1 schema");
            conn.execute_batch("PRAGMA user_version = 1;")
                .expect("set user_version = 1");

            let now = 1_700_000_000_000i64;
            conn.execute(
                "INSERT INTO projects (id, name, color, status, context_note, sort_order, created_at, updated_at)
                 VALUES ('p-live', 'Live Work', '#F59E0B', 'active', 'src/main.rs:10', 0, ?1, ?1)",
                [now],
            )
            .expect("insert v1 project");
            conn.execute(
                "INSERT INTO tasks (id, project_id, title, is_done, is_pinned_next, sort_order, created_at, updated_at, completed_at)
                 VALUES ('t-1', 'p-live', 'Existing open task', 0, 1, 100, ?1, ?1, NULL)",
                [now],
            )
            .expect("insert v1 open task");
            conn.execute(
                "INSERT INTO tasks (id, project_id, title, is_done, is_pinned_next, sort_order, created_at, updated_at, completed_at)
                 VALUES ('t-2', 'p-live', 'Existing done task', 1, 0, 200, ?1, ?1, ?1)",
                [now],
            )
            .expect("insert v1 done task");

            assert!(
                !table_has_column(&conn, "tasks", "description").expect("check column before"),
                "v1 tasks table must not have description column before migration"
            );

            run_migrations(&mut conn, Some(&db_path)).expect("run v1 -> v2 migration");

            let expected_bak = temp_dir.join("taskhud.db.bak.1");
            assert!(
                expected_bak.exists(),
                "Automatic backup taskhud.db.bak.1 must exist before v1 -> v2 migration"
            );

            let ver: i32 = conn
                .query_row("PRAGMA user_version", [], |row| row.get(0))
                .expect("read user_version after migration");
            assert_eq!(ver, 2);

            let tasks =
                crate::db::tasks_repo::list_tasks_for_project(&conn, "p-live").expect("list tasks");
            assert_eq!(tasks.len(), 2);
            assert_eq!(tasks[0].id, "t-1");
            assert_eq!(tasks[0].title, "Existing open task");
            assert!(tasks[0].is_pinned_next);
            assert_eq!(tasks[0].description, "");
            assert_eq!(tasks[1].id, "t-2");
            assert_eq!(tasks[1].title, "Existing done task");
            assert!(tasks[1].is_done);
            assert_eq!(tasks[1].description, "");

            let updated = crate::db::tasks_repo::update_task_details(
                &mut conn,
                "t-1",
                None,
                Some("Line 1\nLine 2 with details"),
            )
            .expect("persist description after v2 migration");
            assert_eq!(updated.description, "Line 1\nLine 2 with details");

            let reloaded =
                crate::db::tasks_repo::list_tasks_for_project(&conn, "p-live").expect("reload");
            assert_eq!(reloaded[0].description, "Line 1\nLine 2 with details");

            // Re-running migrations at v2 is a safe idempotent no-op.
            run_migrations(&mut conn, Some(&db_path)).expect("idempotent v2 rerun");
        }

        let _ = std::fs::remove_dir_all(&temp_dir);
    }
}
