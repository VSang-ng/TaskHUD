//! Manual JSON snapshot & Markdown folder export/import with strict pre-write validation (S7-T02).

use std::collections::HashSet;
use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::thread;
use std::time::Duration;

use rusqlite::{params, Connection, OptionalExtension, Transaction, TransactionBehavior};
use uuid::Uuid;

use crate::db::{now_ms, projects_repo, settings_repo, tasks_repo};
use crate::error::{AppError, AppResult};
use crate::models::dto::{
    BackupSnapshotDto, ExportedProjectDto, SyncReportDto, BACKUP_SCHEMA_VERSION, HUD_OPACITY_MAX,
    HUD_OPACITY_MIN,
};
use crate::sync::markdown::{
    has_taskhud_frontmatter, parse_project_markdown, project_filename, serialize_project_markdown,
    ParsedMarkdownProject,
};

/// Exports the entire TaskHUD SQLite database (settings, projects, tasks) to a pretty JSON snapshot.
pub fn export_json_snapshot(conn: &Connection) -> AppResult<String> {
    let snapshot = build_backup_snapshot(conn)?;
    serde_json::to_string_pretty(&snapshot)
        .map_err(|e| AppError::DbError(format!("Failed to serialize JSON backup snapshot: {e}")))
}

/// Exports a full JSON backup snapshot to `path` (creating parent directories if needed).
pub fn export_json_to_file(conn: &Connection, path: &Path) -> AppResult<SyncReportDto> {
    let snapshot = build_backup_snapshot(conn)?;
    let projects_count = snapshot.projects.len();
    let tasks_count: usize = snapshot.projects.iter().map(|p| p.tasks.len()).sum();

    let json = serde_json::to_string_pretty(&snapshot)
        .map_err(|e| AppError::DbError(format!("Failed to serialize JSON backup snapshot: {e}")))?;

    write_utf8_file(path, &json)?;

    Ok(SyncReportDto {
        projects_count,
        tasks_count,
        files_written: 1,
        path: path.to_string_lossy().to_string(),
    })
}

/// Strictly validates a JSON backup snapshot BEFORE opening a transaction, then atomically
/// upserts all projects, tasks, and persisted settings inside `BEGIN IMMEDIATE`.
pub fn import_json_snapshot(conn: &mut Connection, json: &str) -> AppResult<SyncReportDto> {
    let snapshot: BackupSnapshotDto = serde_json::from_str(json).map_err(|e| {
        AppError::ValidationError(format!("Invalid JSON backup snapshot format: {e}"))
    })?;

    validate_backup_snapshot(&snapshot)?;

    let now = now_ms();
    let projects_count = snapshot.projects.len();
    let mut tasks_count: usize = 0;

    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;

    for entry in &snapshot.projects {
        let proj = &entry.project;
        let valid_name = projects_repo::validate_project_name(&proj.name)?;
        let valid_color = projects_repo::validate_project_color(&proj.color)?;
        let valid_note = projects_repo::validate_context_note(&proj.context_note)?;
        let updated_at = if proj.updated_at > 0 {
            proj.updated_at
        } else {
            now
        };

        tx.execute(
            "INSERT INTO projects (id, name, color, status, context_note, sort_order, created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?7)
             ON CONFLICT(id) DO UPDATE SET
                 name = excluded.name,
                 color = excluded.color,
                 status = excluded.status,
                 context_note = excluded.context_note,
                 sort_order = excluded.sort_order,
                 updated_at = excluded.updated_at",
            params![
                proj.id.trim(),
                valid_name,
                valid_color,
                proj.status.as_str(),
                valid_note,
                proj.sort_order,
                updated_at
            ],
        )?;

        // Clear existing pinned flags on this project first so switching pinned tasks
        // during upsert never violates `idx_one_pinned_next_per_project`.
        tx.execute(
            "UPDATE tasks SET is_pinned_next = 0 WHERE project_id = ?1 AND is_pinned_next = 1",
            params![proj.id.trim()],
        )?;

        for task in &entry.tasks {
            let valid_title = tasks_repo::validate_task_title(&task.title)?;
            let valid_description = tasks_repo::validate_task_description(&task.description)?;
            let created_at = if task.created_at > 0 {
                task.created_at
            } else {
                now
            };
            let task_updated_at = if task.updated_at > 0 {
                task.updated_at
            } else {
                now
            };
            let is_done_int = i64::from(task.is_done);
            let is_pinned_int = i64::from(!task.is_done && task.is_pinned_next);
            let completed_at = if task.is_done {
                Some(task.completed_at.unwrap_or(task_updated_at))
            } else {
                None
            };

            tx.execute(
                "INSERT INTO tasks (id, project_id, title, description, is_done, is_pinned_next, sort_order, created_at, updated_at, completed_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)
                 ON CONFLICT(id) DO UPDATE SET
                     project_id = excluded.project_id,
                     title = excluded.title,
                     description = excluded.description,
                     is_done = excluded.is_done,
                     is_pinned_next = excluded.is_pinned_next,
                     sort_order = excluded.sort_order,
                     updated_at = excluded.updated_at,
                     completed_at = excluded.completed_at",
                params![
                    task.id.trim(),
                    proj.id.trim(),
                    valid_title,
                    valid_description,
                    is_done_int,
                    is_pinned_int,
                    task.sort_order,
                    created_at,
                    task_updated_at,
                    completed_at
                ],
            )?;
            tasks_count += 1;
        }
    }

    // Persist settings from snapshot safely.
    let s = &snapshot.settings;
    let clamped_opacity = s.opacity.clamp(HUD_OPACITY_MIN, HUD_OPACITY_MAX);
    upsert_setting_tx(&tx, settings_repo::KEY_HUD_MODE, s.hud_mode.as_str(), now)?;
    upsert_setting_tx(
        &tx,
        settings_repo::KEY_OPACITY,
        &clamped_opacity.to_string(),
        now,
    )?;
    upsert_setting_tx(
        &tx,
        settings_repo::KEY_ALWAYS_ON_TOP,
        if s.always_on_top { "true" } else { "false" },
        now,
    )?;
    if let (Some(x), Some(y)) = (s.window_x, s.window_y) {
        upsert_setting_tx(&tx, settings_repo::KEY_WINDOW_X, &x.to_string(), now)?;
        upsert_setting_tx(&tx, settings_repo::KEY_WINDOW_Y, &y.to_string(), now)?;
    }
    upsert_setting_tx(
        &tx,
        settings_repo::KEY_HOTKEY_TOGGLE,
        s.hotkey_toggle.trim(),
        now,
    )?;
    upsert_setting_tx(
        &tx,
        settings_repo::KEY_HOTKEY_SWITCHER,
        s.hotkey_switcher.trim(),
        now,
    )?;
    upsert_setting_tx(
        &tx,
        settings_repo::KEY_HOTKEY_GHOST,
        s.hotkey_ghost.trim(),
        now,
    )?;
    if let Some(vault_dir) = s
        .obsidian_vault_dir
        .as_deref()
        .map(str::trim)
        .filter(|v| !v.is_empty())
    {
        upsert_setting_tx(&tx, settings_repo::KEY_OBSIDIAN_VAULT_DIR, vault_dir, now)?;
    }

    if projects_count > 0 {
        upsert_setting_tx(&tx, settings_repo::KEY_HAS_SEEDED, "true", now)?;
    }

    reconcile_active_project_tx(&tx, s.active_project_id.as_deref(), now)?;

    tx.commit()?;

    Ok(SyncReportDto {
        projects_count,
        tasks_count,
        files_written: 0,
        path: String::new(),
    })
}

/// Reads a JSON backup file from disk and imports it atomically via `import_json_snapshot`.
pub fn import_json_from_file(conn: &mut Connection, path: &Path) -> AppResult<SyncReportDto> {
    let json = read_utf8_file(path)?;
    let mut report = import_json_snapshot(conn, &json)?;
    report.path = path.to_string_lossy().to_string();
    Ok(report)
}

/// Exports all projects and tasks as 1-file-per-project Markdown files into `dir`.
pub fn export_markdown_folder(conn: &Connection, dir: &Path) -> AppResult<SyncReportDto> {
    fs::create_dir_all(dir).map_err(|e| {
        AppError::DbError(format!(
            "Failed to create Markdown export directory '{}': {e}",
            dir.display()
        ))
    })?;

    let projects = projects_repo::list_project_summaries(conn)?;
    let mut tasks_count: usize = 0;
    let mut files_written: usize = 0;

    for project in &projects {
        let tasks = tasks_repo::list_tasks_for_project(conn, &project.id)?;
        tasks_count += tasks.len();
        let md = serialize_project_markdown(project, &tasks);
        let file_path = dir.join(project_filename(&project.name, &project.id));
        write_utf8_file(&file_path, &md)?;
        files_written += 1;
    }

    Ok(SyncReportDto {
        projects_count: projects.len(),
        tasks_count,
        files_written,
        path: dir.to_string_lossy().to_string(),
    })
}

/// Scans `dir` for `.md` files containing valid TaskHUD frontmatter (`id:`), validates all
/// matching files before touching SQLite, and upserts them atomically inside `BEGIN IMMEDIATE`.
///
/// Unrelated Obsidian `.md` notes without TaskHUD frontmatter are cleanly ignored.
pub fn import_markdown_folder(conn: &mut Connection, dir: &Path) -> AppResult<SyncReportDto> {
    if !dir.exists() {
        return Err(AppError::NotFound(format!(
            "Markdown folder '{}' does not exist",
            dir.display()
        )));
    }
    if !dir.is_dir() {
        return Err(AppError::ValidationError(format!(
            "Path '{}' is not a directory",
            dir.display()
        )));
    }

    let mut md_files: Vec<PathBuf> = Vec::new();
    let entries = fs::read_dir(dir).map_err(|e| {
        AppError::DbError(format!(
            "Failed to read Markdown directory '{}': {e}",
            dir.display()
        ))
    })?;

    for entry in entries {
        let entry = entry.map_err(|e| {
            AppError::DbError(format!(
                "Failed to read entry in directory '{}': {e}",
                dir.display()
            ))
        })?;
        let path = entry.path();
        if path.is_file() && is_markdown_path(&path) {
            md_files.push(path);
        }
    }
    md_files.sort();

    let mut parsed_projects: Vec<ParsedMarkdownProject> = Vec::new();
    let mut seen_project_ids: HashSet<String> = HashSet::new();

    for file_path in md_files {
        let bytes = fs::read(&file_path).map_err(|e| {
            if e.kind() == io::ErrorKind::NotFound {
                AppError::NotFound(format!("File '{}' not found", file_path.display()))
            } else {
                AppError::DbError(format!(
                    "Failed to read file '{}': {e}",
                    file_path.display()
                ))
            }
        })?;
        let Ok(content) = String::from_utf8(bytes) else {
            // Skip unrelated non-UTF-8 `.md` files cleanly instead of aborting the folder import.
            continue;
        };
        if !has_taskhud_frontmatter(&content) {
            continue;
        }
        let parsed = parse_project_markdown(&content).map_err(|e| {
            AppError::ValidationError(format!("Failed to parse '{}': {e}", file_path.display()))
        })?;
        if !seen_project_ids.insert(parsed.id.clone()) {
            return Err(AppError::ValidationError(format!(
                "Duplicate TaskHUD project id '{}' found in '{}'",
                parsed.id,
                file_path.display()
            )));
        }
        parsed_projects.push(parsed);
    }

    let now = now_ms();
    let projects_count = parsed_projects.len();
    let tasks_count: usize = parsed_projects.iter().map(|p| p.tasks.len()).sum();

    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;

    for parsed in &parsed_projects {
        upsert_parsed_markdown_project_tx(&tx, parsed, now)?;
    }

    if projects_count > 0 {
        upsert_setting_tx(&tx, settings_repo::KEY_HAS_SEEDED, "true", now)?;
    }
    reconcile_active_project_tx(&tx, None, now)?;

    tx.commit()?;

    Ok(SyncReportDto {
        projects_count,
        tasks_count,
        files_written: 0,
        path: dir.to_string_lossy().to_string(),
    })
}

/// Rejects destructive task wipes during live mirror or base-diff imports before mutating SQLite.
///
/// Rejects when:
/// - `existing_count >= 2 && incoming_count == 0` (blank/truncated file wiping multiple tasks)
/// - `deletions >= 3 && deletions * 2 > existing_count` (deleting >50% of tasks with at least 3 deletions)
///
/// Single-task deletion (`1 -> 0`) is explicitly allowed.
pub fn check_mass_delete_guard(
    project_id: &str,
    existing_count: usize,
    incoming_count: usize,
    deletions: usize,
) -> AppResult<()> {
    if existing_count >= 2 && incoming_count == 0 {
        return Err(AppError::ValidationError(format!(
            "Mass-delete guard blocked sync for project '{project_id}': incoming Markdown has 0 tasks while database has {existing_count} tasks"
        )));
    }
    if deletions >= 3 && deletions.saturating_mul(2) > existing_count {
        return Err(AppError::ValidationError(format!(
            "Mass-delete guard blocked sync for project '{project_id}': would delete {deletions} of {existing_count} existing tasks"
        )));
    }
    Ok(())
}

/// Atomically upserts a single parsed Markdown project and synchronizes its checklist tasks
/// (inserting new tasks, updating existing ones, and removing tasks deleted from the `.md` file),
/// enforcing the mass-delete guard to prevent destructive wipes from live mirror writes.
pub(crate) fn upsert_parsed_markdown_project(
    conn: &mut Connection,
    parsed: &ParsedMarkdownProject,
) -> AppResult<()> {
    let now = now_ms();
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    upsert_parsed_markdown_project_tx_inner(&tx, parsed, now, true)?;
    upsert_setting_tx(&tx, settings_repo::KEY_HAS_SEEDED, "true", now)?;
    reconcile_active_project_tx(&tx, None, now)?;
    tx.commit()?;
    Ok(())
}

pub(crate) fn upsert_parsed_markdown_project_tx(
    tx: &Transaction<'_>,
    parsed: &ParsedMarkdownProject,
    now: i64,
) -> AppResult<()> {
    upsert_parsed_markdown_project_tx_inner(tx, parsed, now, false)
}

fn upsert_parsed_markdown_project_tx_inner(
    tx: &Transaction<'_>,
    parsed: &ParsedMarkdownProject,
    now: i64,
    enforce_mass_delete_guard: bool,
) -> AppResult<()> {
    let valid_name = projects_repo::validate_project_name(&parsed.name)?;
    let valid_color = projects_repo::validate_project_color(&parsed.color)?;
    let valid_note = projects_repo::validate_context_note(&parsed.context_note)?;

    let existing_task_ids: Vec<String> = {
        let mut stmt = tx.prepare("SELECT id FROM tasks WHERE project_id = ?1")?;
        let rows = stmt.query_map(params![parsed.id], |row| row.get::<_, String>(0))?;
        let mut ids = Vec::new();
        for row in rows {
            ids.push(row?);
        }
        ids
    };

    let incoming_ids: HashSet<&str> = parsed.tasks.iter().map(|t| t.id.as_str()).collect();
    let ids_to_delete: Vec<&str> = existing_task_ids
        .iter()
        .filter(|existing_id| !incoming_ids.contains(existing_id.as_str()))
        .map(String::as_str)
        .collect();

    if enforce_mass_delete_guard {
        check_mass_delete_guard(
            &parsed.id,
            existing_task_ids.len(),
            parsed.tasks.len(),
            ids_to_delete.len(),
        )?;
    }

    tx.execute(
        "INSERT INTO projects (id, name, color, status, context_note, sort_order, created_at, updated_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?7)
         ON CONFLICT(id) DO UPDATE SET
             name = excluded.name,
             color = excluded.color,
             status = excluded.status,
             context_note = excluded.context_note,
             sort_order = excluded.sort_order,
             updated_at = excluded.updated_at",
        params![
            parsed.id,
            valid_name,
            valid_color,
            parsed.status.as_str(),
            valid_note,
            parsed.sort_order,
            now
        ],
    )?;

    // Clear existing pinned flags first to prevent unique index collisions when pin moves.
    tx.execute(
        "UPDATE tasks SET is_pinned_next = 0 WHERE project_id = ?1 AND is_pinned_next = 1",
        params![parsed.id],
    )?;

    for task in &parsed.tasks {
        let valid_title = tasks_repo::validate_task_title(&task.title)?;
        let valid_description = tasks_repo::validate_task_description(&task.description)?;
        let is_done_int = i64::from(task.is_done);
        let is_pinned_int = i64::from(!task.is_done && task.is_pinned_next);

        let existing_completed_at: Option<Option<i64>> = tx
            .query_row(
                "SELECT completed_at FROM tasks WHERE id = ?1",
                params![task.id],
                |row| row.get(0),
            )
            .optional()?;

        let completed_at = if task.is_done {
            existing_completed_at.flatten().or(Some(now))
        } else {
            None
        };

        tx.execute(
            "INSERT INTO tasks (id, project_id, title, description, is_done, is_pinned_next, sort_order, created_at, updated_at, completed_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?8, ?9)
             ON CONFLICT(id) DO UPDATE SET
                 project_id = excluded.project_id,
                 title = excluded.title,
                 description = excluded.description,
                 is_done = excluded.is_done,
                 is_pinned_next = excluded.is_pinned_next,
                 sort_order = excluded.sort_order,
                 updated_at = excluded.updated_at,
                 completed_at = excluded.completed_at",
            params![
                task.id,
                parsed.id,
                valid_title,
                valid_description,
                is_done_int,
                is_pinned_int,
                task.sort_order,
                now,
                completed_at
            ],
        )?;
    }

    // Remove tasks that were deleted from the Markdown checklist for this project.
    for existing_id in ids_to_delete {
        tx.execute("DELETE FROM tasks WHERE id = ?1", params![existing_id])?;
    }

    Ok(())
}

fn build_backup_snapshot(conn: &Connection) -> AppResult<BackupSnapshotDto> {
    let settings = settings_repo::get_all_settings(conn)?;
    let summaries = projects_repo::list_project_summaries(conn)?;
    let mut projects = Vec::with_capacity(summaries.len());

    for project in summaries {
        let tasks = tasks_repo::list_tasks_for_project(conn, &project.id)?;
        projects.push(ExportedProjectDto { project, tasks });
    }

    Ok(BackupSnapshotDto {
        schema_version: BACKUP_SCHEMA_VERSION,
        exported_at: now_ms(),
        settings,
        projects,
    })
}

fn validate_backup_snapshot(snapshot: &BackupSnapshotDto) -> AppResult<()> {
    if snapshot.schema_version != BACKUP_SCHEMA_VERSION {
        return Err(AppError::ValidationError(format!(
            "Unsupported backup schemaVersion {}; expected {}",
            snapshot.schema_version, BACKUP_SCHEMA_VERSION
        )));
    }

    let s = &snapshot.settings;
    if !s.opacity.is_finite() {
        return Err(AppError::ValidationError(
            "Invalid settings.opacity: must be a finite number".to_string(),
        ));
    }
    if let Some(x) = s.window_x {
        if !x.is_finite() {
            return Err(AppError::ValidationError(
                "Invalid settings.windowX: must be finite".to_string(),
            ));
        }
    }
    if let Some(y) = s.window_y {
        if !y.is_finite() {
            return Err(AppError::ValidationError(
                "Invalid settings.windowY: must be finite".to_string(),
            ));
        }
    }

    let hk_toggle = s.hotkey_toggle.trim();
    let hk_switcher = s.hotkey_switcher.trim();
    let hk_ghost = s.hotkey_ghost.trim();
    if hk_toggle.is_empty() || hk_switcher.is_empty() || hk_ghost.is_empty() {
        return Err(AppError::ValidationError(
            "Backup snapshot hotkeys cannot be empty".to_string(),
        ));
    }
    if hk_toggle.eq_ignore_ascii_case(hk_switcher)
        || hk_toggle.eq_ignore_ascii_case(hk_ghost)
        || hk_switcher.eq_ignore_ascii_case(hk_ghost)
    {
        return Err(AppError::ValidationError(
            "Backup snapshot hotkeys must be distinct".to_string(),
        ));
    }

    let mut seen_project_ids: HashSet<&str> = HashSet::with_capacity(snapshot.projects.len());
    let mut seen_task_ids: HashSet<&str> = HashSet::new();

    for entry in &snapshot.projects {
        let proj = &entry.project;
        let proj_id = proj.id.trim();
        if proj_id.is_empty() {
            return Err(AppError::ValidationError(
                "Backup snapshot contains a project with an empty id".to_string(),
            ));
        }
        if !seen_project_ids.insert(proj_id) {
            return Err(AppError::ValidationError(format!(
                "Backup snapshot contains duplicate project id '{proj_id}'"
            )));
        }

        projects_repo::validate_project_name(&proj.name)?;
        projects_repo::validate_project_color(&proj.color)?;
        projects_repo::validate_context_note(&proj.context_note)?;

        let mut open_pinned_count: usize = 0;
        for task in &entry.tasks {
            let task_id = task.id.trim();
            if task_id.is_empty() {
                return Err(AppError::ValidationError(format!(
                    "Project '{proj_id}' contains a task with an empty id"
                )));
            }
            if !seen_task_ids.insert(task_id) {
                return Err(AppError::ValidationError(format!(
                    "Backup snapshot contains duplicate task id '{task_id}'"
                )));
            }
            let task_proj_id = task.project_id.trim();
            if !task_proj_id.is_empty() && task_proj_id != proj_id {
                return Err(AppError::ValidationError(format!(
                    "Task '{task_id}' has mismatched projectId '{task_proj_id}' (expected '{proj_id}')"
                )));
            }

            tasks_repo::validate_task_title(&task.title)?;
            tasks_repo::validate_task_description(&task.description)?;

            if task.is_done && task.is_pinned_next {
                return Err(AppError::ValidationError(format!(
                    "Completed task '{task_id}' in project '{proj_id}' cannot be pinned as Next Action"
                )));
            }
            if !task.is_done && task.is_pinned_next {
                open_pinned_count += 1;
            }
        }

        if open_pinned_count > 1 {
            return Err(AppError::ValidationError(format!(
                "Project '{}' has {open_pinned_count} pinned open tasks (at most 1 allowed)",
                proj.name
            )));
        }
    }

    Ok(())
}

fn upsert_setting_tx(tx: &Transaction<'_>, key: &str, value: &str, now: i64) -> AppResult<()> {
    tx.execute(
        "INSERT INTO app_settings (key, value, updated_at)
         VALUES (?1, ?2, ?3)
         ON CONFLICT(key) DO UPDATE SET
             value = excluded.value,
             updated_at = excluded.updated_at",
        params![key, value, now],
    )?;
    Ok(())
}

fn reconcile_active_project_tx(
    tx: &Transaction<'_>,
    preferred: Option<&str>,
    now: i64,
) -> AppResult<()> {
    if let Some(pref) = preferred.map(str::trim).filter(|s| !s.is_empty()) {
        let exists = tx
            .query_row(
                "SELECT 1 FROM projects WHERE id = ?1",
                params![pref],
                |row| row.get::<_, i64>(0),
            )
            .optional()?
            .is_some();
        if exists {
            upsert_setting_tx(tx, settings_repo::KEY_ACTIVE_PROJECT_ID, pref, now)?;
            return Ok(());
        }
    }

    let current_active: Option<String> = tx
        .query_row(
            "SELECT value FROM app_settings WHERE key = ?1",
            params![settings_repo::KEY_ACTIVE_PROJECT_ID],
            |row| row.get::<_, String>(0),
        )
        .optional()?
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());

    let current_valid = match current_active.as_deref() {
        Some(active_id) => tx
            .query_row(
                "SELECT 1 FROM projects WHERE id = ?1",
                params![active_id],
                |row| row.get::<_, i64>(0),
            )
            .optional()?
            .is_some(),
        None => false,
    };

    if !current_valid {
        let fallback: Option<String> = tx
            .query_row(
                "SELECT id FROM projects
                 ORDER BY
                     CASE status
                         WHEN 'active' THEN 0
                         WHEN 'paused' THEN 1
                         ELSE 2
                     END ASC,
                     sort_order ASC,
                     created_at ASC
                 LIMIT 1",
                [],
                |row| row.get(0),
            )
            .optional()?;
        if let Some(id) = fallback {
            upsert_setting_tx(tx, settings_repo::KEY_ACTIVE_PROJECT_ID, &id, now)?;
        }
    }

    Ok(())
}

pub(crate) fn is_markdown_path(path: &Path) -> bool {
    path.extension()
        .and_then(|ext| ext.to_str())
        .map(|ext| ext.eq_ignore_ascii_case("md"))
        .unwrap_or(false)
}

const ATOMIC_RENAME_MAX_ATTEMPTS: usize = 5;
const ATOMIC_RENAME_RETRY_DELAY_MS: u64 = 25;

fn is_transient_rename_error(err: &io::Error) -> bool {
    if matches!(
        err.kind(),
        io::ErrorKind::PermissionDenied | io::ErrorKind::WouldBlock
    ) {
        return true;
    }
    #[cfg(windows)]
    {
        // ERROR_ACCESS_DENIED (5), ERROR_SHARING_VIOLATION (32), ERROR_LOCK_VIOLATION (33)
        if matches!(err.raw_os_error(), Some(5 | 32 | 33)) {
            return true;
        }
    }
    false
}

/// Atomically writes UTF-8 content to `path` via a sibling temp file, `File::sync_all()`,
/// and `fs::rename` (with short retries for transient Windows sharing violations).
pub(crate) fn write_utf8_file(path: &Path, content: &str) -> AppResult<()> {
    let parent_dir = match path.parent() {
        Some(parent) if !parent.as_os_str().is_empty() => {
            fs::create_dir_all(parent).map_err(|e| {
                AppError::DbError(format!(
                    "Failed to create directory '{}': {e}",
                    parent.display()
                ))
            })?;
            parent
        }
        _ => Path::new("."),
    };

    let filename = path
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .filter(|name| !name.is_empty())
        .unwrap_or_else(|| "taskhud".to_string());

    let temp_path = parent_dir.join(format!(".{filename}.{}.tmp", Uuid::new_v4()));

    let write_and_sync_result = (|| -> io::Result<()> {
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&temp_path)?;
        file.write_all(content.as_bytes())?;
        file.sync_all()?;
        // Explicitly close the handle before renaming (required on Windows).
        drop(file);
        Ok(())
    })();

    if let Err(err) = write_and_sync_result {
        let _ = fs::remove_file(&temp_path);
        return Err(AppError::DbError(format!(
            "Failed to write temporary file '{}' for '{}': {err}",
            temp_path.display(),
            path.display()
        )));
    }

    let mut last_rename_err: Option<io::Error> = None;
    for attempt in 1..=ATOMIC_RENAME_MAX_ATTEMPTS {
        match fs::rename(&temp_path, path) {
            Ok(()) => return Ok(()),
            Err(err) => {
                let should_retry =
                    attempt < ATOMIC_RENAME_MAX_ATTEMPTS && is_transient_rename_error(&err);
                last_rename_err = Some(err);
                if should_retry {
                    thread::sleep(Duration::from_millis(ATOMIC_RENAME_RETRY_DELAY_MS));
                } else {
                    break;
                }
            }
        }
    }

    let _ = fs::remove_file(&temp_path);
    let err = last_rename_err.expect("rename loop failed without recording error");
    Err(AppError::DbError(format!(
        "Failed to atomically replace file '{}': {err}",
        path.display()
    )))
}

fn read_utf8_file(path: &Path) -> AppResult<String> {
    fs::read_to_string(path).map_err(|e| {
        if e.kind() == std::io::ErrorKind::NotFound {
            AppError::NotFound(format!("File '{}' not found", path.display()))
        } else {
            AppError::DbError(format!("Failed to read file '{}': {e}", path.display()))
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::open_test_db;
    use crate::models::dto::{HudMode, ProjectStatus};

    #[test]
    fn json_export_import_round_trip_and_invalid_input_leaves_db_untouched() {
        let mut src_conn = open_test_db();
        let p1 = projects_repo::create_project(&mut src_conn, "Backend Core", "#F59E0B")
            .expect("create p1");
        projects_repo::update_project_context(
            &mut src_conn,
            &p1.id,
            "Đang làm dở: src/sync.rs:12 — \"quotes\"",
        )
        .expect("update context");
        let t1 = tasks_repo::create_task(&mut src_conn, &p1.id, "Implement backup").expect("t1");
        let t2 = tasks_repo::create_task(&mut src_conn, &p1.id, "Verify restore").expect("t2");
        tasks_repo::pin_task_as_next(&mut src_conn, &t2.id).expect("pin t2");
        tasks_repo::toggle_task_done(&mut src_conn, &t1.id, true, false).expect("complete t1");

        settings_repo::save_hud_mode(&src_conn, HudMode::Pill).expect("save mode");
        settings_repo::save_opacity(&src_conn, 0.78).expect("save opacity");
        settings_repo::save_obsidian_vault_dir(&src_conn, Some("D:\\Obsidian\\TaskHUD"))
            .expect("save vault");

        let json = export_json_snapshot(&src_conn).expect("export snapshot");

        // Import into a clean destination DB.
        let mut dst_conn = open_test_db();
        let report = import_json_snapshot(&mut dst_conn, &json).expect("import valid snapshot");
        assert_eq!(report.projects_count, 1);
        assert_eq!(report.tasks_count, 2);

        let restored_projects =
            projects_repo::list_project_summaries(&dst_conn).expect("list restored projects");
        assert_eq!(restored_projects.len(), 1);
        assert_eq!(restored_projects[0].id, p1.id);
        assert_eq!(restored_projects[0].name, "Backend Core");
        assert_eq!(
            restored_projects[0].context_note,
            "Đang làm dở: src/sync.rs:12 — \"quotes\""
        );
        assert_eq!(
            restored_projects[0]
                .next_action
                .as_ref()
                .map(|t| t.id.as_str()),
            Some(t2.id.as_str())
        );

        let restored_settings =
            settings_repo::get_all_settings(&dst_conn).expect("restored settings");
        assert_eq!(restored_settings.hud_mode, HudMode::Pill);
        assert!((restored_settings.opacity - 0.78).abs() < f64::EPSILON);
        assert_eq!(
            restored_settings.obsidian_vault_dir.as_deref(),
            Some("D:\\Obsidian\\TaskHUD")
        );

        // 1. Reject invalid JSON -> existing DB must remain completely untouched.
        assert!(matches!(
            import_json_snapshot(&mut dst_conn, "{ not valid json"),
            Err(AppError::ValidationError(_))
        ));

        // 2. Reject wrong schema_version -> DB untouched.
        let mut bad_ver: BackupSnapshotDto =
            serde_json::from_str(&json).expect("parse snapshot for mutation");
        bad_ver.schema_version = 99;
        let bad_ver_json = serde_json::to_string(&bad_ver).expect("serialize bad ver");
        assert!(matches!(
            import_json_snapshot(&mut dst_conn, &bad_ver_json),
            Err(AppError::ValidationError(_))
        ));

        // 3. Reject duplicate pinned open tasks in a project -> DB untouched.
        let mut dup_pin: BackupSnapshotDto =
            serde_json::from_str(&json).expect("parse snapshot for dup pin");
        dup_pin.projects[0].project.name = "Should Not Be Written".to_string();
        for task in &mut dup_pin.projects[0].tasks {
            task.is_done = false;
            task.is_pinned_next = true;
            task.completed_at = None;
        }
        let dup_pin_json = serde_json::to_string(&dup_pin).expect("serialize dup pin");
        assert!(matches!(
            import_json_snapshot(&mut dst_conn, &dup_pin_json),
            Err(AppError::ValidationError(_))
        ));

        // Verify original DB state was never mutated by any rejected import.
        let after_reject =
            projects_repo::list_project_summaries(&dst_conn).expect("list after rejected imports");
        assert_eq!(after_reject.len(), 1);
        assert_eq!(after_reject[0].name, "Backend Core");
        assert_eq!(after_reject[0].open_task_count, 1);
        assert_eq!(after_reject[0].done_task_count, 1);
    }

    #[test]
    fn markdown_folder_export_import_ignores_unrelated_obsidian_notes() {
        let temp_dir =
            std::env::temp_dir().join(format!("taskhud_md_folder_test_{}", uuid::Uuid::new_v4()));

        let mut src_conn = open_test_db();
        let p = projects_repo::create_project(&mut src_conn, "Dự án Alpha", "#10B981")
            .expect("create project");
        projects_repo::update_project(
            &mut src_conn,
            &p.id,
            None,
            None,
            Some(ProjectStatus::Paused),
        )
        .expect("pause project");
        projects_repo::update_project_context(&mut src_conn, &p.id, "src/main.rs:88")
            .expect("set context");
        let t1 = tasks_repo::create_task(&mut src_conn, &p.id, "Task một").expect("t1");
        let t2 = tasks_repo::create_task(&mut src_conn, &p.id, "Task hai").expect("t2");
        tasks_repo::pin_task_as_next(&mut src_conn, &t2.id).expect("pin t2");

        let exp = export_markdown_folder(&src_conn, &temp_dir).expect("export markdown folder");
        assert_eq!(exp.projects_count, 1);
        assert_eq!(exp.tasks_count, 2);
        assert_eq!(exp.files_written, 1);

        // Drop two unrelated Obsidian notes in the exact same vault folder.
        fs::write(
            temp_dir.join("Daily Note 2026-12-23.md"),
            "# Daily Note\n\n- [ ] Random personal reminder\n",
        )
        .expect("write unrelated plain note");
        fs::write(
            temp_dir.join("Architecture.md"),
            "---\ntitle: Architecture\ntags: [design]\n---\n\n# Notes\n",
        )
        .expect("write unrelated frontmatter note");

        // Import into a brand new SQLite DB: only the TaskHUD project file should be imported.
        let mut dst_conn = open_test_db();
        let imp = import_markdown_folder(&mut dst_conn, &temp_dir).expect("import markdown folder");
        assert_eq!(imp.projects_count, 1);
        assert_eq!(imp.tasks_count, 2);

        let projects =
            projects_repo::list_project_summaries(&dst_conn).expect("list imported projects");
        assert_eq!(projects.len(), 1);
        assert_eq!(projects[0].id, p.id);
        assert_eq!(projects[0].name, "Dự án Alpha");
        assert_eq!(projects[0].status, ProjectStatus::Paused);
        assert_eq!(projects[0].context_note, "src/main.rs:88");
        assert_eq!(
            projects[0].next_action.as_ref().map(|t| t.id.as_str()),
            Some(t2.id.as_str())
        );

        let tasks = tasks_repo::list_tasks_for_project(&dst_conn, &p.id).expect("list tasks");
        assert_eq!(tasks.len(), 2);
        assert!(tasks.iter().any(|t| t.id == t1.id));
        assert!(tasks.iter().any(|t| t.id == t2.id && t.is_pinned_next));

        let _ = fs::remove_dir_all(&temp_dir);
    }

    #[test]
    fn json_file_export_and_import_round_trip() {
        let temp_dir =
            std::env::temp_dir().join(format!("taskhud_json_file_test_{}", uuid::Uuid::new_v4()));
        let backup_path = temp_dir.join("backups").join("snapshot.json");

        let mut src_conn = open_test_db();
        let p = projects_repo::create_project(&mut src_conn, "Portable Backup", "#38BDF8")
            .expect("create project");
        tasks_repo::create_task(&mut src_conn, &p.id, "Export to disk").expect("create task");

        let exp = export_json_to_file(&src_conn, &backup_path).expect("export json file");
        assert_eq!(exp.projects_count, 1);
        assert_eq!(exp.tasks_count, 1);
        assert_eq!(exp.files_written, 1);
        assert!(backup_path.exists());

        let mut dst_conn = open_test_db();
        let imp = import_json_from_file(&mut dst_conn, &backup_path).expect("import json file");
        assert_eq!(imp.projects_count, 1);
        assert_eq!(imp.tasks_count, 1);
        assert_eq!(imp.path, backup_path.to_string_lossy());

        let restored = projects_repo::list_project_summaries(&dst_conn).expect("list restored");
        assert_eq!(restored.len(), 1);
        assert_eq!(restored[0].name, "Portable Backup");

        let _ = fs::remove_dir_all(&temp_dir);
    }

    #[test]
    fn json_backup_preserves_description_supports_legacy_and_rejects_oversized() {
        let mut src_conn = open_test_db();
        let p = projects_repo::create_project(&mut src_conn, "Specs", "#F59E0B").expect("proj");
        let t = tasks_repo::create_task_with_description(
            &mut src_conn,
            &p.id,
            "Write migration",
            "Check PRAGMA user_version\nKeep backup .bak.1",
        )
        .expect("task");

        let exported_json = export_json_snapshot(&src_conn).expect("export");

        // 1. Round-trip preserves multiline description.
        let mut dst_conn = open_test_db();
        import_json_snapshot(&mut dst_conn, &exported_json).expect("import with description");
        let tasks = tasks_repo::list_tasks_for_project(&dst_conn, &p.id).expect("list tasks");
        assert_eq!(tasks.len(), 1);
        assert_eq!(tasks[0].id, t.id);
        assert_eq!(
            tasks[0].description,
            "Check PRAGMA user_version\nKeep backup .bak.1"
        );

        // 2. Legacy JSON backup without `description` field defaults to "".
        let mut legacy_val: serde_json::Value =
            serde_json::from_str(&exported_json).expect("parse json value");
        if let Some(obj) = legacy_val["projects"][0]["tasks"][0].as_object_mut() {
            obj.remove("description");
        }
        if let Some(obj) = legacy_val["projects"][0]["project"]["nextAction"].as_object_mut() {
            obj.remove("description");
        }
        let legacy_json = serde_json::to_string(&legacy_val).expect("serialize legacy json");

        let mut legacy_dst = open_test_db();
        import_json_snapshot(&mut legacy_dst, &legacy_json).expect("import legacy json");
        let legacy_tasks =
            tasks_repo::list_tasks_for_project(&legacy_dst, &p.id).expect("list legacy tasks");
        assert_eq!(legacy_tasks.len(), 1);
        assert_eq!(legacy_tasks[0].description, "");

        // 3. Oversized description (> 4000 chars) is rejected before touching SQLite.
        let mut oversized: BackupSnapshotDto =
            serde_json::from_str(&exported_json).expect("parse snapshot");
        oversized.projects[0].tasks[0].description =
            "x".repeat(crate::models::dto::TASK_DESCRIPTION_MAX_CHARS + 1);
        let oversized_json = serde_json::to_string(&oversized).expect("serialize oversized");
        assert!(matches!(
            import_json_snapshot(&mut dst_conn, &oversized_json),
            Err(AppError::ValidationError(_))
        ));
    }

    #[test]
    fn markdown_folder_round_trip_preserves_multiline_task_descriptions() {
        let temp_dir = std::env::temp_dir().join(format!(
            "taskhud_md_desc_folder_test_{}",
            uuid::Uuid::new_v4()
        ));

        let mut src_conn = open_test_db();
        let p = projects_repo::create_project(&mut src_conn, "Notes Sync", "#38BDF8")
            .expect("create project");
        let t = tasks_repo::create_task_with_description(
            &mut src_conn,
            &p.id,
            "Sync task details",
            "Dòng 1: chi tiết task\nDòng 2: kiểm tra Obsidian",
        )
        .expect("create task with description");

        export_markdown_folder(&src_conn, &temp_dir).expect("export markdown");

        let mut dst_conn = open_test_db();
        import_markdown_folder(&mut dst_conn, &temp_dir).expect("import markdown");

        let restored_tasks =
            tasks_repo::list_tasks_for_project(&dst_conn, &p.id).expect("list restored tasks");
        assert_eq!(restored_tasks.len(), 1);
        assert_eq!(restored_tasks[0].id, t.id);
        assert_eq!(
            restored_tasks[0].description,
            "Dòng 1: chi tiết task\nDòng 2: kiểm tra Obsidian"
        );

        let _ = fs::remove_dir_all(&temp_dir);
    }

    #[test]
    fn atomic_write_utf8_file_replaces_cleanly_with_no_leftover_tmp_files() {
        let temp_dir = std::env::temp_dir().join(format!(
            "taskhud_atomic_write_test_{}",
            uuid::Uuid::new_v4()
        ));
        let target_path = temp_dir.join("project-12345678.md");

        write_utf8_file(&target_path, "first version — tiếng Việt").expect("initial atomic write");
        assert_eq!(
            fs::read_to_string(&target_path).expect("read initial"),
            "first version — tiếng Việt"
        );

        write_utf8_file(&target_path, "second version — updated").expect("overwrite atomic write");
        assert_eq!(
            fs::read_to_string(&target_path).expect("read updated"),
            "second version — updated"
        );

        // Verify no `.tmp` sibling files remain in the target directory.
        let entries: Vec<String> = fs::read_dir(&temp_dir)
            .expect("read temp_dir")
            .filter_map(|entry| entry.ok())
            .map(|entry| entry.file_name().to_string_lossy().into_owned())
            .collect();
        assert_eq!(entries, vec!["project-12345678.md".to_string()]);

        // Verify failed rename (target path is an existing directory) also cleans up its `.tmp`.
        let dir_target = temp_dir.join("already-a-dir");
        fs::create_dir_all(&dir_target).expect("create dir target");
        assert!(write_utf8_file(&dir_target, "should fail").is_err());

        let leftovers: Vec<String> = fs::read_dir(&temp_dir)
            .expect("re-read temp_dir")
            .filter_map(|entry| entry.ok())
            .map(|entry| entry.file_name().to_string_lossy().into_owned())
            .filter(|name| name.ends_with(".tmp"))
            .collect();
        assert!(
            leftovers.is_empty(),
            "Expected zero leftover .tmp files, found: {leftovers:?}"
        );

        let _ = fs::remove_dir_all(&temp_dir);
    }

    #[test]
    fn mass_delete_guard_rejects_wipes_and_allows_single_task_deletion() {
        // Direct guard checks:
        assert!(check_mass_delete_guard("p1", 1, 0, 1).is_ok()); // 1 -> 0 allowed
        assert!(check_mass_delete_guard("p1", 4, 2, 2).is_ok()); // 2 deletions (< 3) allowed
        assert!(check_mass_delete_guard("p1", 6, 3, 3).is_ok()); // 50% exactly allowed
        assert!(matches!(
            check_mass_delete_guard("p1", 2, 0, 2),
            Err(AppError::ValidationError(_))
        ));
        assert!(matches!(
            check_mass_delete_guard("p1", 4, 0, 4),
            Err(AppError::ValidationError(_))
        ));
        assert!(matches!(
            check_mass_delete_guard("p1", 5, 2, 3),
            Err(AppError::ValidationError(_))
        ));

        // End-to-end DB check: 4 -> 0 rejected without modifying DB.
        let mut conn = open_test_db();
        let proj =
            projects_repo::create_project(&mut conn, "Guarded Project", "#F59E0B").expect("proj");
        for idx in 1..=4 {
            tasks_repo::create_task(&mut conn, &proj.id, &format!("Task {idx}")).expect("task");
        }

        let wipe_parsed = ParsedMarkdownProject {
            id: proj.id.clone(),
            name: "Should Not Mutate".to_string(),
            status: ProjectStatus::Active,
            color: "#F59E0B".to_string(),
            sort_order: 0,
            context_note: String::new(),
            tasks: Vec::new(),
        };
        assert!(matches!(
            upsert_parsed_markdown_project(&mut conn, &wipe_parsed),
            Err(AppError::ValidationError(_))
        ));

        let summary_after_reject =
            projects_repo::get_project_summary(&conn, &proj.id).expect("summary");
        assert_eq!(summary_after_reject.name, "Guarded Project");
        assert_eq!(
            tasks_repo::list_tasks_for_project(&conn, &proj.id)
                .expect("list")
                .len(),
            4
        );

        // Single-task project: 1 -> 0 MUST be allowed.
        let single_proj =
            projects_repo::create_project(&mut conn, "Single Task Project", "#10B981")
                .expect("single proj");
        tasks_repo::create_task(&mut conn, &single_proj.id, "Only task").expect("only task");
        let clear_single = ParsedMarkdownProject {
            id: single_proj.id.clone(),
            name: "Single Task Project".to_string(),
            status: ProjectStatus::Active,
            color: "#10B981".to_string(),
            sort_order: 100,
            context_note: String::new(),
            tasks: Vec::new(),
        };
        upsert_parsed_markdown_project(&mut conn, &clear_single)
            .expect("single-task deletion 1 -> 0 must be allowed");
        assert!(tasks_repo::list_tasks_for_project(&conn, &single_proj.id)
            .expect("list single")
            .is_empty());
    }

    #[test]
    fn import_markdown_folder_skips_unrelated_non_utf8_md_files() {
        let temp_dir =
            std::env::temp_dir().join(format!("taskhud_md_non_utf8_test_{}", uuid::Uuid::new_v4()));

        let mut src_conn = open_test_db();
        let proj =
            projects_repo::create_project(&mut src_conn, "Valid Project", "#F59E0B").expect("proj");
        tasks_repo::create_task(&mut src_conn, &proj.id, "Valid UTF-8 task").expect("task");

        export_markdown_folder(&src_conn, &temp_dir).expect("export valid project");

        // Write an unrelated non-UTF-8 `.md` file (invalid UTF-8 byte sequence) in the same folder.
        fs::write(
            temp_dir.join("legacy-non-utf8.md"),
            [0xFF, 0xFE, 0x00, 0x80, b'#', b' ', b'B', b'a', b'd'],
        )
        .expect("write non-utf8 file");

        let mut dst_conn = open_test_db();
        let report = import_markdown_folder(&mut dst_conn, &temp_dir)
            .expect("import must skip non-UTF-8 .md file cleanly");
        assert_eq!(report.projects_count, 1);
        assert_eq!(report.tasks_count, 1);

        let restored = projects_repo::list_project_summaries(&dst_conn).expect("list projects");
        assert_eq!(restored.len(), 1);
        assert_eq!(restored[0].id, proj.id);

        let _ = fs::remove_dir_all(&temp_dir);
    }
}
