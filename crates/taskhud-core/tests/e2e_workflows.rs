//! End-to-end Rust integration tests for `taskhud-core`:
//! - Multi-connection SQLite WAL concurrency & `PRAGMA data_version` change detection
//! - Real on-disk v1 -> v2 live schema migration with automatic `.bak.1` backup
//! - JSON & Markdown backup round-trips (Unicode Japanese + Vietnamese, malformed/oversized rejection)
//! - Obsidian Vault mirror echo-loop prevention & external edit detection

use std::collections::HashMap;
use std::fs::{self, OpenOptions};
use std::path::{Path, PathBuf};
use std::thread;
use std::time::{Duration, SystemTime};

use taskhud_core::db::{
    self, configure_connection, get_data_version, init_database, projects_repo, settings_repo,
    tasks_repo, DB_FILENAME,
};
use taskhud_core::error::AppError;
use taskhud_core::models::dto::{
    BackupSnapshotDto, HudMode, ProjectStatus, TASK_DESCRIPTION_MAX_CHARS,
};
use taskhud_core::rusqlite::Connection;
use taskhud_core::sync::{
    export_json_to_file, export_markdown_folder, import_json_from_file, import_json_snapshot,
    import_markdown_folder, project_filename, sync_db_to_vault_once, sync_file_to_db_once,
    ObsidianMirror, ARCHIVE_DIR_NAME,
};
use uuid::Uuid;

struct TempDirGuard {
    path: PathBuf,
}

impl TempDirGuard {
    fn new(label: &str) -> Self {
        let path =
            std::env::temp_dir().join(format!("taskhud_core_e2e_{label}_{}", Uuid::new_v4()));
        fs::create_dir_all(&path).expect("create isolated temp directory");
        Self { path }
    }

    fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for TempDirGuard {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

/// Exact v1 schema DDL (pre-v2, without `tasks.description` column).
const EXACT_V1_SCHEMA_SQL: &str = r#"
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

#[test]
fn multi_connection_sqlite_wal_e2e_tracks_data_version_and_reads_all_commits() {
    let dir = TempDirGuard::new("wal_multi_conn");

    let conn_a = init_database(dir.path()).expect("open reader connection A");
    let mut conn_b = init_database(dir.path()).expect("open writer connection B");

    let mode: String = conn_a
        .query_row("PRAGMA journal_mode", [], |row| row.get(0))
        .expect("query journal_mode");
    assert_eq!(mode.to_ascii_lowercase(), "wal");

    let v0 = get_data_version(&conn_a).expect("initial data_version on conn A");

    // Commit a full workflow via connection B: create project, add tasks with descriptions,
    // pin second task as Next Action, and update project context note.
    let project = projects_repo::create_project(&mut conn_b, "S3.06 受注 BE", "#38BDF8")
        .expect("create project via conn B");
    let t1 = tasks_repo::create_task_with_description(
        &mut conn_b,
        &project.id,
        "Implement POST /orders/confirm",
        "Line 1: validate order payload\nLine 2: write audit log ORD-01",
    )
    .expect("create t1 via conn B");
    let t2 = tasks_repo::create_task_with_description(
        &mut conn_b,
        &project.id,
        "Verify WAL cross-process sync",
        "Check PRAGMA data_version polling",
    )
    .expect("create t2 via conn B");
    tasks_repo::pin_task_as_next(&mut conn_b, &t2.id).expect("pin t2 via conn B");
    projects_repo::update_project_context(
        &mut conn_b,
        &project.id,
        "src/orders.rs:88 — ready for confirmation tests",
    )
    .expect("update context via conn B");

    // Connection A must observe PRAGMA data_version increment and see all committed rows.
    let v1 = get_data_version(&conn_a).expect("data_version after conn B writes");
    assert!(
        v1 > v0,
        "Expected conn A data_version to increment after conn B commits: v0={v0}, v1={v1}"
    );

    let summaries =
        projects_repo::list_project_summaries(&conn_a).expect("conn A list project summaries");
    let fetched_project = summaries
        .iter()
        .find(|p| p.id == project.id)
        .expect("conn A must see project committed by conn B");
    assert_eq!(fetched_project.name, "S3.06 受注 BE");
    assert_eq!(fetched_project.color, "#38BDF8");
    assert_eq!(
        fetched_project.context_note,
        "src/orders.rs:88 — ready for confirmation tests"
    );
    assert_eq!(fetched_project.open_task_count, 2);
    assert_eq!(fetched_project.done_task_count, 0);
    assert_eq!(
        fetched_project
            .next_action
            .as_ref()
            .map(|task| task.id.as_str()),
        Some(t2.id.as_str())
    );

    let fetched_tasks =
        tasks_repo::list_tasks_for_project(&conn_a, &project.id).expect("conn A list tasks");
    assert_eq!(fetched_tasks.len(), 2);
    assert_eq!(fetched_tasks[0].id, t2.id);
    assert!(fetched_tasks[0].is_pinned_next);
    assert_eq!(
        fetched_tasks[0].description,
        "Check PRAGMA data_version polling"
    );
    assert_eq!(fetched_tasks[1].id, t1.id);
    assert!(!fetched_tasks[1].is_pinned_next);
    assert_eq!(
        fetched_tasks[1].description,
        "Line 1: validate order payload\nLine 2: write audit log ORD-01"
    );

    // Second wave of mutations via conn B: complete pinned t2 & update t1 description.
    tasks_repo::toggle_task_done(&mut conn_b, &t2.id, true, false).expect("complete t2 via conn B");
    tasks_repo::update_task_details(
        &mut conn_b,
        &t1.id,
        None,
        Some("Updated via conn B:\n- Ready to deploy"),
    )
    .expect("update t1 description via conn B");

    let v2 = get_data_version(&conn_a).expect("data_version after second commit wave");
    assert!(
        v2 > v1,
        "Expected conn A data_version to increment again: v1={v1}, v2={v2}"
    );

    let updated_project =
        projects_repo::get_project_summary(&conn_a, &project.id).expect("conn A get summary");
    assert_eq!(updated_project.open_task_count, 1);
    assert_eq!(updated_project.done_task_count, 1);
    let promoted = updated_project
        .next_action
        .as_ref()
        .expect("t1 should be auto-promoted as Next Action");
    assert_eq!(promoted.id, t1.id);
    assert_eq!(
        promoted.description,
        "Updated via conn B:\n- Ready to deploy"
    );
}

#[test]
fn real_v1_to_v2_live_migration_e2e_backs_up_preserves_all_data_and_enables_descriptions() {
    let dir = TempDirGuard::new("v1_to_v2_migration");
    let db_path = dir.path().join(DB_FILENAME);

    // 1. Construct a realistic on-disk v1 database (exact v1 DDL without `description`).
    {
        let conn_v1 = Connection::open(&db_path).expect("create on-disk v1 db");
        configure_connection(&conn_v1).expect("configure v1 pragmas");
        conn_v1
            .execute_batch(EXACT_V1_SCHEMA_SQL)
            .expect("apply exact v1 DDL");
        conn_v1
            .execute_batch("PRAGMA user_version = 1;")
            .expect("set PRAGMA user_version = 1");

        let now = 1_700_000_000_000i64;

        // Projects across all three statuses: active, paused, done.
        conn_v1
            .execute(
                "INSERT INTO projects (id, name, color, status, context_note, sort_order, created_at, updated_at)
                 VALUES
                   ('p-active', 'Core Platform', '#F59E0B', 'active', 'crates/taskhud-core/src/db/migrations.rs:1', 0, ?1, ?1),
                   ('p-paused', 'Mobile Companion', '#38BDF8', 'paused', 'Waiting for API v2 freeze', 100, ?1, ?1),
                   ('p-done',   'Initial Prototype', '#10B981', 'done',   'Shipped v1.0', 200, ?1, ?1)",
                [now],
            )
            .expect("insert v1 projects");

        // Tasks: open regular, open pinned, and completed across projects.
        conn_v1
            .execute(
                "INSERT INTO tasks (id, project_id, title, is_done, is_pinned_next, sort_order, created_at, updated_at, completed_at)
                 VALUES
                   ('t-open-1',   'p-active', 'Regular open task', 0, 0, 100, ?1, ?1, NULL),
                   ('t-pinned-2', 'p-active', 'Pinned next task',  0, 1, 200, ?1, ?1, NULL),
                   ('t-done-3',   'p-active', 'Finished v1 task',  1, 0, 300, ?1, ?1, ?1),
                   ('t-paused-1', 'p-paused', 'Draft wireframes',  0, 1, 100, ?1, ?1, NULL),
                   ('t-done-4',   'p-done',   'Release v1.0 tag',  1, 0, 100, ?1, ?1, ?1)",
                [now],
            )
            .expect("insert v1 tasks");

        // Custom persisted app settings.
        conn_v1
            .execute(
                "INSERT INTO app_settings (key, value, updated_at)
                 VALUES
                   ('has_seeded',        'true',           ?1),
                   ('active_project_id', 'p-active',       ?1),
                   ('hud_mode',          'pill',           ?1),
                   ('opacity',           '0.84',           ?1),
                   ('always_on_top',     'false',          ?1),
                   ('show_in_taskbar',   'false',          ?1),
                   ('window_x',          '1440',           ?1),
                   ('window_y',          '96',             ?1),
                   ('hotkey_toggle',     'Ctrl+Shift+H',   ?1),
                   ('hotkey_switcher',   'Ctrl+Shift+P',   ?1),
                   ('hotkey_ghost',      'Ctrl+Shift+G',   ?1),
                   ('obsidian_vault_dir','D:\\Vault\\HUD', ?1)",
                [now],
            )
            .expect("insert v1 app_settings");
    }

    // 2. Run live startup entrypoint `init_database(&dir)`.
    let mut conn_v2 = init_database(dir.path()).expect("init_database migrates v1 -> v2");

    // 3. Verify automatic backup `taskhud.db.bak.1` exists on disk and is non-empty.
    let bak_path = dir.path().join("taskhud.db.bak.1");
    assert!(
        bak_path.is_file(),
        "Expected pre-migration backup file at {}",
        bak_path.display()
    );
    assert!(
        fs::metadata(&bak_path)
            .expect("stat taskhud.db.bak.1")
            .len()
            > 0,
        "Backup file taskhud.db.bak.1 must be non-empty"
    );

    // 4. Verify schema version upgraded to latest.
    let user_version: i32 = conn_v2
        .query_row("PRAGMA user_version", [], |row| row.get(0))
        .expect("read PRAGMA user_version");
    assert_eq!(user_version, db::migrations::LATEST_VERSION);

    // 5. Verify all projects preserved 100% (no duplicate Quickstart seed).
    let projects = projects_repo::list_project_summaries(&conn_v2).expect("list migrated projects");
    assert_eq!(projects.len(), 3);
    assert_eq!(projects[0].id, "p-active");
    assert_eq!(projects[0].status, ProjectStatus::Active);
    assert_eq!(projects[0].open_task_count, 2);
    assert_eq!(projects[0].done_task_count, 1);
    assert_eq!(
        projects[0].next_action.as_ref().map(|t| t.id.as_str()),
        Some("t-pinned-2")
    );
    assert_eq!(projects[1].id, "p-paused");
    assert_eq!(projects[1].status, ProjectStatus::Paused);
    assert_eq!(
        projects[1].next_action.as_ref().map(|t| t.id.as_str()),
        Some("t-paused-1")
    );
    assert_eq!(projects[2].id, "p-done");
    assert_eq!(projects[2].status, ProjectStatus::Done);
    assert_eq!(projects[2].done_task_count, 1);

    // 6. Verify all tasks preserved with `description == ""` and intact pin/done states.
    let active_tasks =
        tasks_repo::list_tasks_for_project(&conn_v2, "p-active").expect("list active tasks");
    assert_eq!(active_tasks.len(), 3);
    for task in &active_tasks {
        assert_eq!(task.description, "");
    }
    assert_eq!(active_tasks[0].id, "t-pinned-2");
    assert!(active_tasks[0].is_pinned_next);
    assert!(!active_tasks[0].is_done);
    assert_eq!(active_tasks[1].id, "t-open-1");
    assert!(!active_tasks[1].is_pinned_next);
    assert!(!active_tasks[1].is_done);
    assert_eq!(active_tasks[2].id, "t-done-3");
    assert!(active_tasks[2].is_done);
    assert!(active_tasks[2].completed_at.is_some());

    // 7. Verify all custom settings preserved 100%.
    let settings = settings_repo::get_all_settings(&conn_v2).expect("read migrated settings");
    assert_eq!(settings.active_project_id.as_deref(), Some("p-active"));
    assert_eq!(settings.hud_mode, HudMode::Pill);
    assert!((settings.opacity - 0.84).abs() < f64::EPSILON);
    assert!(!settings.always_on_top);
    assert!(!settings.show_in_taskbar);
    assert_eq!(settings.window_x, Some(1440.0));
    assert_eq!(settings.window_y, Some(96.0));
    assert_eq!(settings.hotkey_toggle, "Ctrl+Shift+H");
    assert_eq!(settings.hotkey_switcher, "Ctrl+Shift+P");
    assert_eq!(settings.hotkey_ghost, "Ctrl+Shift+G");
    assert_eq!(
        settings.obsidian_vault_dir.as_deref(),
        Some("D:\\Vault\\HUD")
    );

    // 8. Verify subsequent `update_task_details` persists multiline UTF-8 descriptions cleanly.
    let multiline_utf8 = "S3.06 受注登録:\n- Kiểm tra trạng thái xác nhận\n- Audit ORD-01";
    let updated =
        tasks_repo::update_task_details(&mut conn_v2, "t-pinned-2", None, Some(multiline_utf8))
            .expect("update description on migrated v2 database");
    assert_eq!(updated.description, multiline_utf8);
    drop(conn_v2);

    // Re-open via `init_database` (idempotent at v2) and verify persisted description survived.
    let reopened = init_database(dir.path()).expect("reopen migrated v2 db");
    let reloaded_tasks =
        tasks_repo::list_tasks_for_project(&reopened, "p-active").expect("reload active tasks");
    assert_eq!(reloaded_tasks[0].id, "t-pinned-2");
    assert_eq!(reloaded_tasks[0].description, multiline_utf8);
}

#[test]
fn backup_json_markdown_and_obsidian_mirror_e2e() {
    let dir = TempDirGuard::new("backup_obsidian_sync");
    let src_data_dir = dir.path().join("src_data");
    let dst_json_dir = dir.path().join("dst_json_data");
    let dst_md_dir = dir.path().join("dst_md_data");
    let json_backup_file = dir.path().join("backups").join("taskhud-snapshot.json");
    let md_export_dir = dir.path().join("obsidian_export");
    let mirror_vault_dir = dir.path().join("obsidian_live_vault");

    // 1. Populate source DB with Japanese + Vietnamese Unicode project, multiline descriptions,
    //    pinned task, completed task, and custom settings.
    let mut src_conn = db::open_in_memory_database().expect("open src in-memory db");
    let proj = projects_repo::create_project(&mut src_conn, "S3.06 受注 BE: 受注登録", "#F59E0B")
        .expect("create unicode project");
    projects_repo::update_project_context(
        &mut src_conn,
        &proj.id,
        "src/orders.rs:88 — đang kiểm tra 受注登録 với dữ liệu tiếng Việt",
    )
    .expect("set unicode context");

    let task_desc = "POST /orders/confirm\nKiểm tra mã đơn hàng 受注番号\n\nAudit ORD-01";
    let t_pinned = tasks_repo::create_task_with_description(
        &mut src_conn,
        &proj.id,
        "S3.06 受注 BE: 受注登録 API",
        task_desc,
    )
    .expect("create pinned task");
    let t_open = tasks_repo::create_task_with_description(
        &mut src_conn,
        &proj.id,
        "Viết unit test xác nhận đơn hàng",
        "Check rollback on invalid stock",
    )
    .expect("create second open task");
    let t_done = tasks_repo::create_task_with_description(
        &mut src_conn,
        &proj.id,
        "Khởi tạo migration v2",
        "Done and verified",
    )
    .expect("create done task");

    tasks_repo::pin_task_as_next(&mut src_conn, &t_pinned.id).expect("pin task");
    tasks_repo::toggle_task_done(&mut src_conn, &t_done.id, true, false).expect("complete task");
    settings_repo::save_hud_mode(&src_conn, HudMode::Pill).expect("save mode");
    settings_repo::save_opacity(&src_conn, 0.80).expect("save opacity");

    // 2. JSON export/import round-trip with Unicode Japanese + Vietnamese.
    let export_report =
        export_json_to_file(&src_conn, &json_backup_file).expect("export JSON to file");
    assert_eq!(export_report.projects_count, 1);
    assert_eq!(export_report.tasks_count, 3);
    assert_eq!(export_report.files_written, 1);
    assert!(json_backup_file.is_file());

    let mut dst_json_conn = db::open_in_memory_database().expect("open clean json dst db");
    let import_report =
        import_json_from_file(&mut dst_json_conn, &json_backup_file).expect("import valid JSON");
    assert_eq!(import_report.projects_count, 1);
    assert_eq!(import_report.tasks_count, 3);

    let restored_projects =
        projects_repo::list_project_summaries(&dst_json_conn).expect("list json restored");
    assert_eq!(restored_projects.len(), 1);
    assert_eq!(restored_projects[0].name, "S3.06 受注 BE: 受注登録");
    assert_eq!(
        restored_projects[0].context_note,
        "src/orders.rs:88 — đang kiểm tra 受注登録 với dữ liệu tiếng Việt"
    );
    assert_eq!(
        restored_projects[0]
            .next_action
            .as_ref()
            .map(|t| t.id.as_str()),
        Some(t_pinned.id.as_str())
    );

    let restored_tasks =
        tasks_repo::list_tasks_for_project(&dst_json_conn, &proj.id).expect("list restored tasks");
    assert_eq!(restored_tasks.len(), 3);
    assert_eq!(restored_tasks[0].description, task_desc);
    assert_eq!(restored_tasks[1].id, t_open.id);
    assert_eq!(restored_tasks[2].id, t_done.id);
    assert!(restored_tasks[2].is_done);

    // 3. Malformed AND oversized JSON imports must be rejected and leave existing DB 100% untouched.
    assert!(matches!(
        import_json_snapshot(&mut dst_json_conn, "{ malformed json payload"),
        Err(AppError::ValidationError(_))
    ));

    let valid_json = fs::read_to_string(&json_backup_file).expect("read exported json");
    let mut oversized_snapshot: BackupSnapshotDto =
        serde_json::from_str(&valid_json).expect("deserialize snapshot");
    oversized_snapshot.projects[0].project.name = "MUTATED SHOULD ROLL BACK".to_string();
    oversized_snapshot.projects[0].tasks[0].description =
        "あ".repeat(TASK_DESCRIPTION_MAX_CHARS + 1);
    let oversized_json =
        serde_json::to_string(&oversized_snapshot).expect("serialize oversized snapshot");
    assert!(matches!(
        import_json_snapshot(&mut dst_json_conn, &oversized_json),
        Err(AppError::ValidationError(_))
    ));

    let untouched_projects =
        projects_repo::list_project_summaries(&dst_json_conn).expect("verify db untouched");
    assert_eq!(untouched_projects.len(), 1);
    assert_eq!(untouched_projects[0].name, "S3.06 受注 BE: 受注登録");
    let untouched_tasks =
        tasks_repo::list_tasks_for_project(&dst_json_conn, &proj.id).expect("verify tasks intact");
    assert_eq!(untouched_tasks[0].description, task_desc);
    assert_eq!(untouched_tasks.len(), 3);

    // 4. Markdown folder export/import preserves unrelated `.md` notes and round-trips `  > ` descriptions.
    fs::create_dir_all(&md_export_dir).expect("create md export dir");
    let unrelated_note_path = md_export_dir.join("daily-journal.md");
    let unrelated_note_content =
        "# Daily Journal\n\n- [ ] Buy coffee\n> Regular top-level quote unrelated to TaskHUD\n";
    fs::write(&unrelated_note_path, unrelated_note_content).expect("write unrelated obsidian note");

    let md_export_report =
        export_markdown_folder(&src_conn, &md_export_dir).expect("export markdown folder");
    assert_eq!(md_export_report.projects_count, 1);
    assert_eq!(md_export_report.tasks_count, 3);
    assert_eq!(md_export_report.files_written, 1);

    let exported_md_path = md_export_dir.join(project_filename(&proj.name, &proj.id));
    let exported_md_text = fs::read_to_string(&exported_md_path).expect("read exported md");
    assert!(exported_md_text.contains("  > POST /orders/confirm\n"));
    assert!(exported_md_text.contains("  > Kiểm tra mã đơn hàng 受注番号\n"));
    assert!(exported_md_text.contains("  >\n"));
    assert!(exported_md_text.contains("  > Audit ORD-01\n"));

    let mut dst_md_conn = db::open_in_memory_database().expect("open clean md dst db");
    let md_import_report =
        import_markdown_folder(&mut dst_md_conn, &md_export_dir).expect("import markdown folder");
    assert_eq!(md_import_report.projects_count, 1);
    assert_eq!(md_import_report.tasks_count, 3);

    // Unrelated Obsidian note remains completely untouched on disk.
    assert_eq!(
        fs::read_to_string(&unrelated_note_path).expect("re-read unrelated note"),
        unrelated_note_content
    );

    let md_restored_tasks =
        tasks_repo::list_tasks_for_project(&dst_md_conn, &proj.id).expect("list md restored tasks");
    assert_eq!(md_restored_tasks.len(), 3);
    assert_eq!(md_restored_tasks[0].id, t_pinned.id);
    assert!(md_restored_tasks[0].is_pinned_next);
    assert_eq!(md_restored_tasks[0].description, task_desc);
    assert_eq!(md_restored_tasks[1].id, t_open.id);
    assert_eq!(
        md_restored_tasks[1].description,
        "Check rollback on invalid stock"
    );
    assert_eq!(md_restored_tasks[2].id, t_done.id);
    assert!(md_restored_tasks[2].is_done);
    assert_eq!(md_restored_tasks[2].description, "Done and verified");

    // 5. Obsidian echo-loop prevention & external edit detection (`sync_db_to_vault_once` + `sync_file_to_db_once`).
    let mut mirror_hashes = HashMap::new();
    let written = sync_db_to_vault_once(&src_conn, &mirror_vault_dir, &mut mirror_hashes)
        .expect("initial DB -> vault sync");
    assert_eq!(written, 1);

    let mirror_md_path = mirror_vault_dir.join(project_filename(&proj.name, &proj.id));
    assert!(mirror_md_path.is_file());

    // Reading back our own file immediately must be ignored as an echo (`Ok(false)`).
    let echo_result = sync_file_to_db_once(&mut src_conn, &mirror_md_path, &mut mirror_hashes)
        .expect("echo check");
    assert!(
        !echo_result,
        "sync_file_to_db_once must return Ok(false) for TaskHUD's own write"
    );

    // Unrelated note in the vault is also ignored (`Ok(false)`).
    let vault_unrelated = mirror_vault_dir.join("scratchpad.md");
    fs::write(&vault_unrelated, "# Scratchpad\nJust notes\n").expect("write vault scratchpad");
    assert!(
        !sync_file_to_db_once(&mut src_conn, &vault_unrelated, &mut mirror_hashes)
            .expect("ignore unrelated note")
    );

    // Simulate an external edit in Obsidian -> `sync_file_to_db_once` returns `Ok(true)` and updates DB.
    let current_md = fs::read_to_string(&mirror_md_path).expect("read mirror md");
    let edited_md = format!(
        "{current_md}- [ ] External Obsidian task 受注確認\n  > Added externally in Obsidian\n"
    );
    fs::write(&mirror_md_path, edited_md.as_bytes()).expect("write external edit");

    let external_result = sync_file_to_db_once(&mut src_conn, &mirror_md_path, &mut mirror_hashes)
        .expect("import external obsidian edit");
    assert!(
        external_result,
        "sync_file_to_db_once must return Ok(true) after external edit"
    );

    let after_external =
        tasks_repo::list_tasks_for_project(&src_conn, &proj.id).expect("list tasks after edit");
    let external_task = after_external
        .iter()
        .find(|t| t.title == "External Obsidian task 受注確認")
        .expect("external Obsidian task must be persisted in SQLite");
    assert_eq!(external_task.description, "Added externally in Obsidian");

    // Re-running without further edits returns `Ok(false)`.
    assert!(
        !sync_file_to_db_once(&mut src_conn, &mirror_md_path, &mut mirror_hashes)
            .expect("no-op repeat sync")
    );

    // 6. Verify `ObsidianMirror` live instance starts, reconciles an on-disk WAL DB, and stops cleanly.
    let _disk_conn = init_database(&src_data_dir).expect("init disk WAL db for live mirror");
    let _ = fs::create_dir_all(&dst_json_dir);
    let _ = fs::create_dir_all(&dst_md_dir);
    let live_vault = dir.path().join("live_mirror_vault");
    let mirror = ObsidianMirror::start(live_vault.clone(), src_data_dir.join(DB_FILENAME))
        .expect("start ObsidianMirror");
    let status = mirror.status();
    assert!(status.enabled);
    assert!(status.last_synced_at.is_some());
    assert!(status.synced_files >= 1);
    assert_eq!(mirror.sync_now().expect("sync_now with no diff"), 0);
    mirror.stop();
    assert!(!mirror.status().enabled);
}

#[test]
fn at02_live_and_offline_project_delete_archives_and_never_resurrects_e2e() {
    let dir = TempDirGuard::new("at02_archive_e2e");
    let data_dir = dir.path().join("data");
    let vault_dir = dir.path().join("vault");
    let db_path = data_dir.join(DB_FILENAME);

    let mut conn = init_database(&data_dir).expect("init wal db");
    let live_proj =
        projects_repo::create_project(&mut conn, "Live Delete Project", "#10B981").expect("live");
    tasks_repo::create_task(&mut conn, &live_proj.id, "Live task").expect("live task");

    let offline_proj =
        projects_repo::create_project(&mut conn, "Offline Delete Project", "#38BDF8")
            .expect("offline");
    tasks_repo::create_task(&mut conn, &offline_proj.id, "Offline task").expect("offline task");

    let conflict_proj = projects_repo::create_project(&mut conn, "Offline Edit Delete", "#F59E0B")
        .expect("conflict");
    tasks_repo::create_task(&mut conn, &conflict_proj.id, "Conflict base task")
        .expect("conflict task");

    let live_file_name = project_filename(&live_proj.name, &live_proj.id);
    let offline_file_name = project_filename(&offline_proj.name, &offline_proj.id);
    let conflict_file_name = project_filename(&conflict_proj.name, &conflict_proj.id);

    // 1. Start live mirror, verify all 3 files exported, then delete `live_proj` while running.
    {
        let mirror = ObsidianMirror::start(vault_dir.clone(), db_path.clone()).expect("start 1");
        assert!(vault_dir.join(&live_file_name).is_file());
        assert!(vault_dir.join(&offline_file_name).is_file());
        assert!(vault_dir.join(&conflict_file_name).is_file());

        projects_repo::delete_project(&mut conn, &live_proj.id).expect("delete live_proj");

        let archived_live = vault_dir.join(ARCHIVE_DIR_NAME).join(&live_file_name);
        let mut archived = false;
        for _ in 0..80 {
            if archived_live.is_file() && !vault_dir.join(&live_file_name).exists() {
                archived = true;
                break;
            }
            thread::sleep(Duration::from_millis(100));
        }
        assert!(
            archived,
            "Live mirror must archive deleted project to .taskhud-archive/"
        );
        assert!(
            projects_repo::get_project_summary(&conn, &live_proj.id).is_err(),
            "Live-deleted project must not resurrect"
        );
        mirror.stop();
    }

    // Verify obsidian_sync_state rows survived mirror stop for remaining projects.
    let remaining_sync_rows: i64 = conn
        .query_row("SELECT COUNT(*) FROM obsidian_sync_state", [], |row| {
            row.get(0)
        })
        .expect("count sync_state rows after stop");
    assert!(
        remaining_sync_rows >= 2,
        "Stopping mirror must NOT clear obsidian_sync_state"
    );

    // 2. While mirror is stopped: delete `offline_proj` cleanly AND edit + delete `conflict_proj`.
    projects_repo::delete_project(&mut conn, &offline_proj.id).expect("offline delete");

    let conflict_file_path = vault_dir.join(&conflict_file_name);
    let edited_conflict = format!(
        "{}- [ ] Edited offline before delete\n",
        fs::read_to_string(&conflict_file_path).expect("read conflict file")
    );
    fs::write(&conflict_file_path, edited_conflict.as_bytes()).expect("write offline edit");
    projects_repo::delete_project(&mut conn, &conflict_proj.id).expect("offline conflict delete");

    // 3. Restart mirror -> both deleted projects archive cleanly without resurrection.
    {
        let mirror = ObsidianMirror::start(vault_dir.clone(), db_path.clone()).expect("start 2");
        assert!(
            projects_repo::get_project_summary(&conn, &live_proj.id).is_err(),
            "Live-deleted project must stay deleted across restart"
        );
        assert!(
            projects_repo::get_project_summary(&conn, &offline_proj.id).is_err(),
            "Offline-deleted project must NOT resurrect on restart"
        );
        assert!(
            projects_repo::get_project_summary(&conn, &conflict_proj.id).is_err(),
            "Offline edit+delete project must NOT resurrect on restart"
        );

        assert!(!vault_dir.join(&offline_file_name).exists());
        assert!(!conflict_file_path.exists());

        let archive_dir = vault_dir.join(ARCHIVE_DIR_NAME);
        assert!(archive_dir.join(&offline_file_name).is_file());

        let conflict_stem = conflict_file_name.trim_end_matches(".md");
        let archived_conflict_files: Vec<PathBuf> = fs::read_dir(&archive_dir)
            .expect("read archive dir")
            .flatten()
            .map(|e| e.path())
            .filter(|p| {
                p.file_name()
                    .and_then(|n| n.to_str())
                    .map(|n| n.starts_with(&format!("{conflict_stem}.conflict-")))
                    .unwrap_or(false)
            })
            .collect();
        assert_eq!(archived_conflict_files.len(), 1);
        assert!(fs::read_to_string(&archived_conflict_files[0])
            .expect("read archived conflict")
            .contains("Edited offline before delete"));

        mirror.stop();
    }
}

#[test]
fn at03_mtime_bump_is_noop_and_offline_both_side_edits_preserve_conflict_e2e() {
    let dir = TempDirGuard::new("at03_mtime_and_conflict_e2e");
    let data_dir = dir.path().join("data");
    let vault_dir = dir.path().join("vault");
    let db_path = data_dir.join(DB_FILENAME);

    let mut conn = init_database(&data_dir).expect("init wal db");
    let proj =
        projects_repo::create_project(&mut conn, "Stable Sync", "#F59E0B").expect("create proj");
    let t1 = tasks_repo::create_task(&mut conn, &proj.id, "Task Alpha").expect("t1");
    let t2 = tasks_repo::create_task(&mut conn, &proj.id, "Task Beta").expect("t2");
    let file_name = project_filename(&proj.name, &proj.id);
    let file_path = vault_dir.join(&file_name);

    // 1. Initial sync via live ObsidianMirror, then stop.
    {
        let mirror = ObsidianMirror::start(vault_dir.clone(), db_path.clone()).expect("start 1");
        assert!(file_path.is_file());
        mirror.stop();
    }

    let proj_before = projects_repo::get_project_summary(&conn, &proj.id).expect("proj before");
    let tasks_before = tasks_repo::list_tasks_for_project(&conn, &proj.id).expect("tasks before");
    assert_eq!(tasks_before.len(), 2);

    // 2. Bump file mtime +10s with unchanged bytes and restart mirror -> strict 0-import no-op.
    {
        let file = OpenOptions::new()
            .write(true)
            .open(&file_path)
            .expect("open file for set_modified");
        file.set_modified(SystemTime::now() + Duration::from_secs(10))
            .expect("bump mtime +10s");
    }

    {
        let mirror = ObsidianMirror::start(vault_dir.clone(), db_path.clone()).expect("start 2");
        assert_eq!(mirror.sync_now().expect("sync_now after mtime bump"), 0);
        mirror.stop();
    }

    let proj_after = projects_repo::get_project_summary(&conn, &proj.id).expect("proj after");
    let tasks_after = tasks_repo::list_tasks_for_project(&conn, &proj.id).expect("tasks after");
    assert_eq!(
        proj_after.updated_at, proj_before.updated_at,
        "Bumping mtime with unchanged bytes must not trigger DB re-import"
    );
    assert_eq!(tasks_after[0].id, t1.id);
    assert_eq!(tasks_after[0].updated_at, tasks_before[0].updated_at);
    assert_eq!(tasks_after[0].sort_order, tasks_before[0].sort_order);
    assert_eq!(tasks_after[1].id, t2.id);
    assert_eq!(tasks_after[1].updated_at, tasks_before[1].updated_at);
    assert_eq!(tasks_after[1].sort_order, tasks_before[1].sort_order);

    // 3. Offline edits on BOTH sides while mirror is stopped, then restart -> conflict copy + both survive.
    let disk_before = fs::read_to_string(&file_path).expect("read md");
    let disk_edited = disk_before.replace("Task Alpha", "Task Alpha (Obsidian offline)")
        + "- [ ] Task Offline Obsidian\n";
    fs::write(&file_path, disk_edited.as_bytes()).expect("write offline obsidian edit");

    let t_db_offline = tasks_repo::create_task(&mut conn, &proj.id, "Task Offline SQLite")
        .expect("create offline db task");

    {
        let mirror = ObsidianMirror::start(vault_dir.clone(), db_path.clone()).expect("start 3");
        assert_eq!(mirror.sync_now().expect("post-conflict sync_now"), 0);
        mirror.stop();
    }

    let final_tasks = tasks_repo::list_tasks_for_project(&conn, &proj.id).expect("final tasks");
    assert_eq!(final_tasks.len(), 4);
    assert!(final_tasks
        .iter()
        .any(|t| t.id == t1.id && t.title == "Task Alpha (Obsidian offline)"));
    assert!(final_tasks.iter().any(|t| t.id == t2.id));
    assert!(final_tasks
        .iter()
        .any(|t| t.title == "Task Offline Obsidian"));
    assert!(final_tasks
        .iter()
        .any(|t| t.id == t_db_offline.id && t.title == "Task Offline SQLite"));

    let conflict_stem = file_name.trim_end_matches(".md");
    let conflict_path = vault_dir.join(format!("{conflict_stem}.conflict.md"));
    assert!(
        conflict_path.is_file(),
        "Offline two-sided conflict must produce <stem>.conflict.md"
    );
    let conflict_text = fs::read_to_string(&conflict_path).expect("read conflict copy");
    assert!(conflict_text.contains("Task Alpha"));
    assert!(conflict_text.contains("Task Offline SQLite"));
}

#[test]
fn at06_and_duplicate_id_guard_through_live_mirror_restart_e2e() {
    let dir = TempDirGuard::new("at06_and_dup_live_e2e");
    let data_dir = dir.path().join("data");
    let vault_dir = dir.path().join("vault");
    let db_path = data_dir.join(DB_FILENAME);

    let mut conn = init_database(&data_dir).expect("init wal db");
    let proj =
        projects_repo::create_project(&mut conn, "Four Task Project", "#10B981").expect("proj");
    for idx in 1..=4 {
        tasks_repo::create_task(&mut conn, &proj.id, &format!("Guarded task {idx}")).expect("task");
    }

    let file_path = vault_dir.join(project_filename(&proj.name, &proj.id));

    {
        let mirror = ObsidianMirror::start(vault_dir.clone(), db_path.clone()).expect("start 1");
        assert!(file_path.is_file());
        mirror.stop();
    }

    // Truncate synced `.md` to frontmatter-only (0 tasks) while mirror is stopped.
    let truncated = format!(
        "---\nid: \"{}\"\nname: \"Four Task Project\"\nstatus: active\ncolor: \"#10B981\"\nsort_order: 0\ncontext_note: \"\"\n---\n\n# Four Task Project\n",
        proj.id
    );
    fs::write(&file_path, truncated.as_bytes()).expect("truncate file");

    // Restart mirror -> refuses mass-delete, preserves all 4 DB tasks, does not overwrite disk.
    {
        let mirror = ObsidianMirror::start(vault_dir.clone(), db_path.clone()).expect("start 2");
        assert_eq!(
            tasks_repo::list_tasks_for_project(&conn, &proj.id)
                .expect("list tasks")
                .len(),
            4
        );
        assert_eq!(
            fs::read_to_string(&file_path).expect("read truncated file"),
            truncated
        );
        mirror.stop();
    }
}

#[test]
fn real_v3_to_v4_live_migration_and_obsidian_subtasks_preserve_workspace_e2e() {
    let dir = TempDirGuard::new("v3_to_v4_live");
    let data_dir = dir.path().join("data");
    let vault_dir = dir.path().join("vault");
    fs::create_dir_all(&data_dir).expect("create data_dir");
    let db_path = data_dir.join(DB_FILENAME);

    // 1. Seed a genuine v3 database on disk.
    {
        let conn = Connection::open(&db_path).expect("open v3 db");
        configure_connection(&conn).expect("configure");
        conn.execute_batch(EXACT_V1_SCHEMA_SQL).expect("v1");
        conn.execute_batch(
            "ALTER TABLE tasks ADD COLUMN description TEXT NOT NULL DEFAULT '' CHECK (length(description) <= 4000);
             CREATE TABLE IF NOT EXISTS obsidian_sync_state (
                 vault_dir TEXT NOT NULL, project_id TEXT NOT NULL, file_name TEXT NOT NULL,
                 last_file_hash TEXT NOT NULL, last_db_hash TEXT NOT NULL,
                 last_task_ids TEXT NOT NULL DEFAULT '[]', synced_at INTEGER NOT NULL,
                 PRIMARY KEY (vault_dir, project_id)
             );
             PRAGMA user_version = 3;",
        )
        .expect("v2+v3");
        let now = 1_700_000_000_000i64;
        conn.execute(
            "INSERT INTO projects (id, name, color, status, context_note, sort_order, created_at, updated_at)
             VALUES ('p-v3-e2e', 'TaskHUD Live', '#F59E0B', 'active', 'ready', 0, ?1, ?1)",
            [now],
        )
        .expect("insert v3 project");
        conn.execute(
            "INSERT INTO tasks (id, project_id, title, description, is_done, is_pinned_next, sort_order, created_at, updated_at)
             VALUES ('t-v3-root', 'p-v3-e2e', 'Upgrade backend', 'Schema v4', 0, 1, 100, ?1, ?1)",
            [now],
        )
        .expect("insert v3 task");
        conn.execute(
            "INSERT INTO app_settings (key, value, updated_at) VALUES ('has_seeded', 'true', ?1), ('active_project_id', 'p-v3-e2e', ?1)",
            [now],
        )
        .expect("settings");
    }

    // 2. Live startup migrates v3 -> v4 and creates `taskhud.db.bak.3`.
    let mut conn = init_database(&data_dir).expect("init_database v3->v4");
    assert!(data_dir.join("taskhud.db.bak.3").is_file());
    let ver: i32 = conn
        .query_row("PRAGMA user_version", [], |r| r.get(0))
        .expect("ver");
    assert_eq!(ver, 4);

    // 3. Bind workspace, break down root task, and sync via live ObsidianMirror.
    projects_repo::set_project_workspace_path(&mut conn, "p-v3-e2e", Some(r"D:\Projects\TaskHUD"))
        .expect("bind workspace");
    let subs = tasks_repo::break_down_task(
        &mut conn,
        "t-v3-root",
        &[
            tasks_repo::SubtaskInput {
                title: "Subtask 1".to_string(),
                description: Some("Detail A".to_string()),
            },
            tasks_repo::SubtaskInput {
                title: "Subtask 2".to_string(),
                description: None,
            },
        ],
        Some("e2e"),
    )
    .expect("break down");
    assert_eq!(subs.len(), 2);

    let file_path = vault_dir.join(project_filename("TaskHUD Live", "p-v3-e2e"));
    {
        let mirror = ObsidianMirror::start(vault_dir.clone(), db_path.clone()).expect("start");
        let md = fs::read_to_string(&file_path).expect("read md");
        assert!(!md.contains("workspace_path"));
        assert!(!md.contains("task_broken_down"));
        assert!(md.contains("  - [ ] Subtask 1"));
        assert!(md.contains("    > Detail A"));
        assert_eq!(mirror.sync_now().expect("no-op sync"), 0);
        mirror.stop();
    }

    // External edit in Obsidian checking off Subtask 1 must import cleanly and preserve workspace_path.
    let edited = fs::read_to_string(&file_path)
        .expect("read")
        .replace("  - [ ] Subtask 1", "  - [x] Subtask 1");
    fs::write(&file_path, edited.as_bytes()).expect("write external edit");

    {
        let mirror = ObsidianMirror::start(vault_dir.clone(), db_path.clone()).expect("restart");
        assert_eq!(mirror.sync_now().expect("post-edit sync"), 0);
        mirror.stop();
    }

    let proj_after = projects_repo::get_project_summary(&conn, "p-v3-e2e").expect("proj after");
    assert_eq!(
        proj_after.workspace_path.as_deref(),
        Some(r"D:\Projects\TaskHUD")
    );
    let sub1_after = tasks_repo::get_task_by_id(&conn, &subs[0].id)
        .expect("get sub1")
        .expect("sub1 exists");
    assert!(sub1_after.is_done);
    assert_eq!(sub1_after.parent_task_id.as_deref(), Some("t-v3-root"));
}
