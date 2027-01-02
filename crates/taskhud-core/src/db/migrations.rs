use std::io::ErrorKind;
use std::path::Path;

use rusqlite::{params, Connection, TransactionBehavior};
use uuid::Uuid;

use crate::error::{AppError, AppResult};

pub const LATEST_VERSION: i32 = 4;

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

const SCHEMA_V3_SQL: &str = r#"
CREATE TABLE IF NOT EXISTS obsidian_sync_state (
    vault_dir      TEXT NOT NULL,
    project_id     TEXT NOT NULL,
    file_name      TEXT NOT NULL,
    last_file_hash TEXT NOT NULL,
    last_db_hash   TEXT NOT NULL,
    last_task_ids  TEXT NOT NULL DEFAULT '[]',
    synced_at      INTEGER NOT NULL,
    PRIMARY KEY (vault_dir, project_id)
);

CREATE INDEX IF NOT EXISTS idx_obsidian_sync_state_vault_file
    ON obsidian_sync_state(vault_dir, file_name);
"#;

const SCHEMA_V4_PROJECTS_WORKSPACE_SQL: &str = r#"
ALTER TABLE projects
    ADD COLUMN workspace_path TEXT DEFAULT NULL
    CHECK (workspace_path IS NULL OR (length(trim(workspace_path)) > 0 AND length(workspace_path) <= 1024));
"#;

const SCHEMA_V4_TASKS_PARENT_SQL: &str = r#"
ALTER TABLE tasks
    ADD COLUMN parent_task_id TEXT DEFAULT NULL
    REFERENCES tasks(id) ON DELETE CASCADE
    CHECK (parent_task_id IS NULL OR (parent_task_id != id AND is_pinned_next = 0));
"#;

const SCHEMA_V4_TABLES_AND_INDEXES_SQL: &str = r#"
CREATE INDEX IF NOT EXISTS idx_projects_workspace_path
    ON projects(workspace_path)
    WHERE workspace_path IS NOT NULL;

CREATE INDEX IF NOT EXISTS idx_tasks_parent_task_id
    ON tasks(parent_task_id)
    WHERE parent_task_id IS NOT NULL;

CREATE TABLE IF NOT EXISTS activity_logs (
    id          TEXT PRIMARY KEY,
    project_id  TEXT NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
    task_id     TEXT DEFAULT NULL REFERENCES tasks(id) ON DELETE SET NULL,
    event_type  TEXT NOT NULL CHECK (length(trim(event_type)) > 0),
    source      TEXT NOT NULL CHECK (length(trim(source)) > 0),
    summary     TEXT NOT NULL CHECK (length(trim(summary)) > 0),
    created_at  INTEGER NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_activity_logs_project_created
    ON activity_logs(project_id, created_at DESC);

CREATE INDEX IF NOT EXISTS idx_activity_logs_task_id
    ON activity_logs(task_id)
    WHERE task_id IS NOT NULL;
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
/// and applies pending schema migrations atomically under an `IMMEDIATE` write transaction.
pub fn run_migrations(conn: &mut Connection, db_path: Option<&Path>) -> AppResult<()> {
    // Fast-path version check to avoid acquiring a write lock or taking backups when up to date.
    let current_ver: i32 = conn.query_row("PRAGMA user_version", [], |row| row.get(0))?;

    if current_ver > LATEST_VERSION {
        return Err(AppError::DbError(format!(
            "Database schema version {current_ver} is newer than supported version {LATEST_VERSION}"
        )));
    }

    if current_ver == LATEST_VERSION {
        return Ok(());
    }

    // Take pre-migration backup outside the transaction (SQLite forbids VACUUM INTO inside a tx).
    if current_ver > 0 && current_ver < LATEST_VERSION {
        if let Some(path) = db_path {
            backup_database_file(conn, path, current_ver)?;
        }
    }

    // Serialize upgrades across concurrent processes/threads with an IMMEDIATE write lock
    // and re-read PRAGMA user_version inside the transaction to avoid double-applying DDL.
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let tx_ver: i32 = tx.query_row("PRAGMA user_version", [], |row| row.get(0))?;

    if tx_ver > LATEST_VERSION {
        return Err(AppError::DbError(format!(
            "Database schema version {tx_ver} is newer than supported version {LATEST_VERSION}"
        )));
    }

    if tx_ver == LATEST_VERSION {
        tx.commit()?;
        return Ok(());
    }

    if tx_ver < 1 {
        tx.execute_batch(SCHEMA_V1_SQL)?;
        tx.execute_batch("PRAGMA user_version = 1;")?;
    }

    if tx_ver < 2 {
        if !table_has_column(&tx, "tasks", "description")? {
            tx.execute_batch(SCHEMA_V2_SQL)?;
        }
        tx.execute_batch("PRAGMA user_version = 2;")?;
    }

    if tx_ver < 3 {
        tx.execute_batch(SCHEMA_V3_SQL)?;
        tx.execute_batch("PRAGMA user_version = 3;")?;
    }

    if tx_ver < 4 {
        if !table_has_column(&tx, "projects", "workspace_path")? {
            tx.execute_batch(SCHEMA_V4_PROJECTS_WORKSPACE_SQL)?;
        }
        if !table_has_column(&tx, "tasks", "parent_task_id")? {
            tx.execute_batch(SCHEMA_V4_TASKS_PARENT_SQL)?;
        }
        tx.execute_batch(SCHEMA_V4_TABLES_AND_INDEXES_SQL)?;
        tx.execute_batch("PRAGMA user_version = 4;")?;
    }

    tx.commit()?;
    Ok(())
}

fn backup_database_file(conn: &Connection, db_path: &Path, old_ver: i32) -> AppResult<()> {
    if !db_path.exists() {
        return Ok(());
    }

    let file_name = db_path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("taskhud.db");
    let backup_path = db_path.with_file_name(format!("{file_name}.bak.{old_ver}"));

    // Avoid redundant VACUUM INTO and never overwrite an existing pre-migration backup.
    if backup_path.exists() {
        return Ok(());
    }

    let tmp_path =
        db_path.with_file_name(format!("{file_name}.bak.{old_ver}.tmp.{}", Uuid::new_v4()));
    let tmp_path_str = tmp_path.to_str().ok_or_else(|| {
        AppError::DbError(format!(
            "Failed to backup database: backup path '{}' is not valid UTF-8",
            tmp_path.display()
        ))
    })?;

    if let Err(err) = conn.execute("VACUUM INTO ?1", params![tmp_path_str]) {
        let _ = std::fs::remove_file(&tmp_path);
        return Err(AppError::DbError(format!(
            "Failed to backup database to '{}': {err}",
            backup_path.display()
        )));
    }

    promote_backup_if_absent(&tmp_path, &backup_path)
}

fn promote_backup_if_absent(tmp_path: &Path, backup_path: &Path) -> AppResult<()> {
    match std::fs::hard_link(tmp_path, backup_path) {
        Ok(()) => {
            let _ = std::fs::remove_file(tmp_path);
            Ok(())
        }
        Err(err) if err.kind() == ErrorKind::AlreadyExists => {
            // Another concurrent process already created the pre-migration backup;
            // keep it untouched and discard our temp file.
            let _ = std::fs::remove_file(tmp_path);
            Ok(())
        }
        Err(_) => {
            // Fallback for filesystems without hard-link support (e.g. FAT32/exFAT).
            if backup_path.exists() {
                let _ = std::fs::remove_file(tmp_path);
                return Ok(());
            }
            if let Err(rename_err) = std::fs::rename(tmp_path, backup_path) {
                let _ = std::fs::remove_file(tmp_path);
                if backup_path.exists() {
                    return Ok(());
                }
                return Err(AppError::DbError(format!(
                    "Failed to finalize database backup at '{}': {rename_err}",
                    backup_path.display()
                )));
            }
            Ok(())
        }
    }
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
        assert_eq!(ver, 4);
        assert_eq!(ver, LATEST_VERSION);

        let sync_table_exists: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM sqlite_master WHERE type = 'table' AND name = 'obsidian_sync_state'",
                [],
                |row| row.get(0),
            )
            .expect("check obsidian_sync_state table");
        assert_eq!(sync_table_exists, 1);

        let sync_index_exists: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM sqlite_master WHERE type = 'index' AND name = 'idx_obsidian_sync_state_vault_file'",
                [],
                |row| row.get(0),
            )
            .expect("check idx_obsidian_sync_state_vault_file index");
        assert_eq!(sync_index_exists, 1);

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
    fn backup_database_file_uses_vacuum_into_with_active_wal_reader_snapshot() {
        let temp_dir =
            std::env::temp_dir().join(format!("taskhud_mig_vacuum_{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&temp_dir).expect("create temp dir");
        let db_path = temp_dir.join("taskhud.db");

        {
            let conn_a = Connection::open(&db_path).expect("open conn A");
            configure_connection(&conn_a).expect("configure conn A");
            conn_a
                .execute_batch(
                    "CREATE TABLE items (id INTEGER PRIMARY KEY, label TEXT NOT NULL);
                     INSERT INTO items (id, label) VALUES (1, 'initial-row');",
                )
                .expect("seed items");

            // Connection B holds an open WAL read snapshot, blocking WAL checkpoint truncation.
            let conn_b = Connection::open(&db_path).expect("open conn B");
            configure_connection(&conn_b).expect("configure conn B");
            conn_b
                .execute_batch("BEGIN DEFERRED;")
                .expect("begin read tx");
            let snapshot_count: i64 = conn_b
                .query_row("SELECT COUNT(*) FROM items", [], |row| row.get(0))
                .expect("pin WAL read snapshot");
            assert_eq!(snapshot_count, 1);

            // Connection A commits a new row that lives strictly in the WAL while B holds its snapshot.
            conn_a
                .execute(
                    "INSERT INTO items (id, label) VALUES (2, 'committed-during-wal-snapshot')",
                    [],
                )
                .expect("commit row 2 on conn A");

            // Run backup while B still holds its read snapshot.
            backup_database_file(&conn_a, &db_path, 1).expect("VACUUM INTO backup must succeed");

            let expected_bak = temp_dir.join("taskhud.db.bak.1");
            assert!(expected_bak.is_file(), "backup file must exist");

            // No leftover .tmp.<uuid> files in temp_dir.
            let leftover_tmps: Vec<_> = std::fs::read_dir(&temp_dir)
                .expect("read temp dir")
                .filter_map(Result::ok)
                .filter(|entry| entry.file_name().to_string_lossy().contains(".tmp."))
                .collect();
            assert!(
                leftover_tmps.is_empty(),
                "Expected no leftover .tmp files, found: {leftover_tmps:?}"
            );

            // Open the standalone backup DB and verify integrity + latest committed row.
            let bak_conn = Connection::open(&expected_bak).expect("open backup db");
            let integrity: String = bak_conn
                .query_row("PRAGMA integrity_check", [], |row| row.get(0))
                .expect("run PRAGMA integrity_check on backup");
            assert_eq!(integrity, "ok");

            let latest_label: String = bak_conn
                .query_row("SELECT label FROM items WHERE id = 2", [], |row| row.get(0))
                .expect("latest committed row must be present in VACUUM INTO backup");
            assert_eq!(latest_label, "committed-during-wal-snapshot");
            drop(bak_conn);

            // Further writes + a second backup call for the same version must NOT overwrite the existing backup.
            conn_a
                .execute(
                    "INSERT INTO items (id, label) VALUES (3, 'post-backup-row')",
                    [],
                )
                .expect("insert row 3");
            backup_database_file(&conn_a, &db_path, 1)
                .expect("repeat backup call must preserve existing .bak");

            let bak_conn_after = Connection::open(&expected_bak).expect("re-open backup db");
            let row_count_after: i64 = bak_conn_after
                .query_row("SELECT COUNT(*) FROM items", [], |row| row.get(0))
                .expect("count backup rows");
            assert_eq!(
                row_count_after, 2,
                "Existing pre-migration backup must not be overwritten"
            );

            conn_b
                .execute_batch("COMMIT;")
                .expect("release conn B snapshot");
        }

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
            assert_eq!(ver, 4);
            assert_eq!(ver, LATEST_VERSION);

            let sync_table_exists: i64 = conn
                .query_row(
                    "SELECT COUNT(*) FROM sqlite_master WHERE type = 'table' AND name = 'obsidian_sync_state'",
                    [],
                    |row| row.get(0),
                )
                .expect("check obsidian_sync_state exists after v1 -> v3");
            assert_eq!(sync_table_exists, 1);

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

            // Re-running migrations at latest version is a safe idempotent no-op.
            run_migrations(&mut conn, Some(&db_path)).expect("idempotent latest rerun");
        }

        let _ = std::fs::remove_dir_all(&temp_dir);
    }

    #[test]
    fn migration_v2_to_v3_creates_backup_preserves_data_and_sync_state_survives_project_delete() {
        let temp_dir =
            std::env::temp_dir().join(format!("taskhud_mig_v2_v3_{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&temp_dir).expect("create temp dir");
        let db_path = temp_dir.join("taskhud.db");

        {
            let mut conn = Connection::open(&db_path).expect("open temp v2 db");
            configure_connection(&conn).expect("configure v2 db");
            conn.execute_batch(SCHEMA_V1_SQL).expect("apply v1 schema");
            conn.execute_batch(SCHEMA_V2_SQL).expect("apply v2 schema");
            conn.execute_batch("PRAGMA user_version = 2;")
                .expect("set user_version = 2");

            let now = 1_700_000_000_000i64;
            conn.execute(
                "INSERT INTO projects (id, name, color, status, context_note, sort_order, created_at, updated_at)
                 VALUES ('p-v2', 'Obsidian Synced', '#38BDF8', 'active', 'vault note', 0, ?1, ?1)",
                [now],
            )
            .expect("insert v2 project");
            conn.execute(
                "INSERT INTO tasks (id, project_id, title, description, is_done, is_pinned_next, sort_order, created_at, updated_at, completed_at)
                 VALUES ('t-v2', 'p-v2', 'Existing v2 task', 'Detailed v2 notes', 0, 1, 100, ?1, ?1, NULL)",
                [now],
            )
            .expect("insert v2 task");

            run_migrations(&mut conn, Some(&db_path)).expect("run v2 -> v3 migration");

            let expected_bak = temp_dir.join("taskhud.db.bak.2");
            assert!(
                expected_bak.is_file(),
                "Automatic backup taskhud.db.bak.2 must exist before v2 -> v3 migration"
            );
            let bak_conn = Connection::open(&expected_bak).expect("open v2 backup");
            let bak_integrity: String = bak_conn
                .query_row("PRAGMA integrity_check", [], |row| row.get(0))
                .expect("backup integrity check");
            assert_eq!(bak_integrity, "ok");
            let bak_ver: i32 = bak_conn
                .query_row("PRAGMA user_version", [], |row| row.get(0))
                .expect("read backup user_version");
            assert_eq!(bak_ver, 2);
            drop(bak_conn);

            let ver: i32 = conn
                .query_row("PRAGMA user_version", [], |row| row.get(0))
                .expect("read migrated user_version");
            assert_eq!(ver, 4);

            // Existing v2 data + description preserved.
            let tasks =
                crate::db::tasks_repo::list_tasks_for_project(&conn, "p-v2").expect("list tasks");
            assert_eq!(tasks.len(), 1);
            assert_eq!(tasks[0].title, "Existing v2 task");
            assert_eq!(tasks[0].description, "Detailed v2 notes");

            // obsidian_sync_state must NOT have a foreign key ON DELETE CASCADE on project_id.
            let fk_count: i64 = {
                let mut stmt = conn
                    .prepare("PRAGMA foreign_key_list(obsidian_sync_state)")
                    .expect("prepare foreign_key_list");
                stmt.query_map([], |_row| Ok(()))
                    .expect("query foreign_key_list")
                    .count() as i64
            };
            assert_eq!(
                fk_count, 0,
                "obsidian_sync_state must not declare foreign key constraints"
            );

            // Insert a sync state row relying on DEFAULT '[]' for last_task_ids.
            conn.execute(
                "INSERT INTO obsidian_sync_state (vault_dir, project_id, file_name, last_file_hash, last_db_hash, synced_at)
                 VALUES (?1, 'p-v2', 'Obsidian Synced.md', 'filehash1', 'dbhash1', ?2)",
                params!["D:\\Vault", now],
            )
            .expect("insert obsidian_sync_state row");

            let default_task_ids: String = conn
                .query_row(
                    "SELECT last_task_ids FROM obsidian_sync_state WHERE vault_dir = ?1 AND project_id = 'p-v2'",
                    params!["D:\\Vault"],
                    |row| row.get(0),
                )
                .expect("read default last_task_ids");
            assert_eq!(default_task_ids, "[]");

            // Deleting the project must leave obsidian_sync_state row intact so mirror sync can detect deletion.
            crate::db::projects_repo::delete_project(&mut conn, "p-v2").expect("delete project");

            let surviving_rows: i64 = conn
                .query_row(
                    "SELECT COUNT(*) FROM obsidian_sync_state WHERE vault_dir = ?1 AND project_id = 'p-v2'",
                    params!["D:\\Vault"],
                    |row| row.get(0),
                )
                .expect("count surviving sync state rows");
            assert_eq!(
                surviving_rows, 1,
                "obsidian_sync_state row must survive project deletion"
            );

            // Re-running migrations at v4 is a no-op and does not create .bak.4.
            run_migrations(&mut conn, Some(&db_path)).expect("idempotent v4 rerun");
            assert!(
                !temp_dir.join("taskhud.db.bak.4").exists(),
                "No unnecessary backup should be created when already at LATEST_VERSION"
            );
        }

        let _ = std::fs::remove_dir_all(&temp_dir);
    }

    #[test]
    fn concurrent_run_migrations_serializes_without_busy_snapshot() {
        let temp_dir =
            std::env::temp_dir().join(format!("taskhud_mig_race_{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&temp_dir).expect("create temp dir");
        let db_path = temp_dir.join("taskhud.db");

        // Prepare an on-disk v1 WAL database with realistic data.
        {
            let conn = Connection::open(&db_path).expect("open v1 db");
            configure_connection(&conn).expect("configure v1 db");
            conn.execute_batch(SCHEMA_V1_SQL).expect("apply v1 schema");
            conn.execute_batch("PRAGMA user_version = 1;")
                .expect("set user_version = 1");
            let now = 1_700_000_000_000i64;
            conn.execute(
                "INSERT INTO projects (id, name, color, status, context_note, sort_order, created_at, updated_at)
                 VALUES ('p-race', 'Concurrent Project', '#F59E0B', 'active', '', 0, ?1, ?1)",
                [now],
            )
            .expect("insert project");
            conn.execute(
                "INSERT INTO tasks (id, project_id, title, is_done, is_pinned_next, sort_order, created_at, updated_at, completed_at)
                 VALUES ('t-race', 'p-race', 'Concurrent task', 0, 1, 100, ?1, ?1, NULL)",
                [now],
            )
            .expect("insert task");
        }

        const THREAD_COUNT: usize = 4;
        let barrier = std::sync::Arc::new(std::sync::Barrier::new(THREAD_COUNT));
        let mut handles = Vec::with_capacity(THREAD_COUNT);

        for _ in 0..THREAD_COUNT {
            let path = db_path.clone();
            let bar = std::sync::Arc::clone(&barrier);
            handles.push(std::thread::spawn(move || -> AppResult<()> {
                let mut conn = Connection::open(&path)?;
                configure_connection(&conn)?;
                bar.wait();
                run_migrations(&mut conn, Some(&path))
            }));
        }

        for handle in handles {
            let res = handle.join().expect("migration thread must not panic");
            assert!(
                res.is_ok(),
                "Concurrent run_migrations must succeed without SQLITE_BUSY_SNAPSHOT, got: {res:?}"
            );
        }

        {
            let conn = Connection::open(&db_path).expect("open migrated db");
            configure_connection(&conn).expect("configure migrated db");
            let ver: i32 = conn
                .query_row("PRAGMA user_version", [], |row| row.get(0))
                .expect("read migrated user_version");
            assert_eq!(ver, 4);
            assert_eq!(ver, LATEST_VERSION);

            let tasks =
                crate::db::tasks_repo::list_tasks_for_project(&conn, "p-race").expect("list tasks");
            assert_eq!(tasks.len(), 1);
            assert_eq!(tasks[0].title, "Concurrent task");

            let expected_bak = temp_dir.join("taskhud.db.bak.1");
            assert!(
                expected_bak.is_file(),
                "Pre-migration backup taskhud.db.bak.1 must exist"
            );

            let bak_conn = Connection::open(&expected_bak).expect("open backup db");
            let integrity: String = bak_conn
                .query_row("PRAGMA integrity_check", [], |row| row.get(0))
                .expect("backup integrity_check");
            assert_eq!(integrity, "ok");
            let bak_ver: i32 = bak_conn
                .query_row("PRAGMA user_version", [], |row| row.get(0))
                .expect("read backup user_version");
            assert_eq!(
                bak_ver, 1,
                "Pre-migration backup must preserve original v1 schema and not be overwritten"
            );
        }

        let leftover_tmps: Vec<_> = std::fs::read_dir(&temp_dir)
            .expect("read temp dir")
            .filter_map(Result::ok)
            .filter(|entry| entry.file_name().to_string_lossy().contains(".tmp."))
            .collect();
        assert!(
            leftover_tmps.is_empty(),
            "Expected no leftover .tmp files, found: {leftover_tmps:?}"
        );

        let _ = std::fs::remove_dir_all(&temp_dir);
    }

    #[test]
    fn migration_v3_to_v4_creates_bak3_and_enforces_schema_v4_constraints() {
        let temp_dir =
            std::env::temp_dir().join(format!("taskhud_mig_v3_v4_{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&temp_dir).expect("create temp dir");
        let db_path = temp_dir.join("taskhud.db");

        {
            let mut conn = Connection::open(&db_path).expect("open temp v3 db");
            configure_connection(&conn).expect("configure v3 db");
            conn.execute_batch(SCHEMA_V1_SQL).expect("v1");
            conn.execute_batch(SCHEMA_V2_SQL).expect("v2");
            conn.execute_batch(SCHEMA_V3_SQL).expect("v3");
            conn.execute_batch("PRAGMA user_version = 3;")
                .expect("set v3");

            let now = 1_700_000_000_000i64;
            conn.execute(
                "INSERT INTO projects (id, name, color, status, context_note, sort_order, created_at, updated_at)
                 VALUES ('p-v3', 'Legacy v3', '#F59E0B', 'active', 'ctx', 0, ?1, ?1)",
                [now],
            )
            .expect("insert v3 project");
            conn.execute(
                "INSERT INTO tasks (id, project_id, title, description, is_done, is_pinned_next, sort_order, created_at, updated_at, completed_at)
                 VALUES ('t-root', 'p-v3', 'Root task', 'notes', 0, 1, 100, ?1, ?1, NULL)",
                [now],
            )
            .expect("insert v3 task");

            run_migrations(&mut conn, Some(&db_path)).expect("run v3 -> v4 migration");

            let expected_bak = temp_dir.join("taskhud.db.bak.3");
            assert!(expected_bak.is_file(), "taskhud.db.bak.3 must exist");
            let bak_conn = Connection::open(&expected_bak).expect("open bak.3");
            let integrity: String = bak_conn
                .query_row("PRAGMA integrity_check", [], |r| r.get(0))
                .expect("integrity");
            assert_eq!(integrity, "ok");
            let bak_ver: i32 = bak_conn
                .query_row("PRAGMA user_version", [], |r| r.get(0))
                .expect("bak ver");
            assert_eq!(bak_ver, 3);
            drop(bak_conn);

            assert!(table_has_column(&conn, "projects", "workspace_path").expect("col"));
            assert!(table_has_column(&conn, "tasks", "parent_task_id").expect("col"));

            // workspace_path CHECK rejects blank & >1024 chars.
            assert!(conn
                .execute(
                    "UPDATE projects SET workspace_path = '   ' WHERE id = 'p-v3'",
                    []
                )
                .is_err());
            assert!(conn
                .execute(
                    "UPDATE projects SET workspace_path = ?1 WHERE id = 'p-v3'",
                    params!["a".repeat(1025)]
                )
                .is_err());
            conn.execute(
                "UPDATE projects SET workspace_path = 'D:\\Projects\\TaskHUD' WHERE id = 'p-v3'",
                [],
            )
            .expect("valid workspace_path");

            // parent_task_id CHECK rejects self-ref and pinned subtask (`is_pinned_next = 1`).
            assert!(conn
                .execute(
                    "INSERT INTO tasks (id, project_id, parent_task_id, title, is_done, is_pinned_next, sort_order, created_at, updated_at)
                     VALUES ('t-self', 'p-v3', 't-self', 'Self', 0, 0, 200, ?1, ?1)",
                    [now],
                )
                .is_err());
            assert!(conn
                .execute(
                    "INSERT INTO tasks (id, project_id, parent_task_id, title, is_done, is_pinned_next, sort_order, created_at, updated_at)
                     VALUES ('t-pin-sub', 'p-v3', 't-root', 'Pinned sub', 0, 1, 200, ?1, ?1)",
                    [now],
                )
                .is_err());

            // Valid subtask + activity_logs FK checks.
            conn.execute(
                "INSERT INTO tasks (id, project_id, parent_task_id, title, is_done, is_pinned_next, sort_order, created_at, updated_at)
                 VALUES ('t-sub', 'p-v3', 't-root', 'Subtask 1', 0, 0, 200, ?1, ?1)",
                [now],
            )
            .expect("valid subtask");
            conn.execute(
                "INSERT INTO activity_logs (id, project_id, task_id, event_type, source, summary, created_at)
                 VALUES ('log-1', 'p-v3', 't-sub', 'note', 'cli', 'Worked on sub', ?1)",
                [now],
            )
            .expect("valid activity log");

            conn.execute("DELETE FROM tasks WHERE id = 't-root'", [])
                .expect("delete parent");
            let sub_count: i64 = conn
                .query_row("SELECT COUNT(*) FROM tasks WHERE id = 't-sub'", [], |r| {
                    r.get(0)
                })
                .expect("count sub");
            assert_eq!(sub_count, 0, "ON DELETE CASCADE must remove child subtask");

            let log_task_id: Option<String> = conn
                .query_row(
                    "SELECT task_id FROM activity_logs WHERE id = 'log-1'",
                    [],
                    |r| r.get(0),
                )
                .expect("read log task_id");
            assert_eq!(
                log_task_id, None,
                "activity_logs.task_id must become NULL on task delete"
            );

            conn.execute("DELETE FROM projects WHERE id = 'p-v3'", [])
                .expect("delete project");
            let log_count: i64 = conn
                .query_row("SELECT COUNT(*) FROM activity_logs", [], |r| r.get(0))
                .expect("count logs");
            assert_eq!(log_count, 0);
        }

        let _ = std::fs::remove_dir_all(&temp_dir);
    }
}
