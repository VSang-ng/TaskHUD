//! Manual JSON snapshot & Markdown folder export/import with strict pre-write validation (S7-T02).

use std::collections::{HashMap, HashSet};
use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::thread;
use std::time::Duration;

use rusqlite::{params, Connection, OptionalExtension, Transaction, TransactionBehavior};
use uuid::Uuid;

use crate::db::{activity_repo, now_ms, projects_repo, settings_repo, tasks_repo};
use crate::error::{AppError, AppResult};
use crate::models::dto::{
    BackupSnapshotDto, ExportedProjectDto, ProjectSummaryDto, SyncReportDto, TaskDto,
    BACKUP_SCHEMA_VERSION, BACKUP_SCHEMA_VERSION_V1, HUD_OPACITY_MAX, HUD_OPACITY_MIN,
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
        let valid_workspace = match proj.workspace_path.as_deref() {
            Some(raw) if !raw.trim().is_empty() => {
                Some(projects_repo::validate_and_normalize_workspace_path(raw)?)
            }
            _ => None,
        };
        let updated_at = if proj.updated_at > 0 {
            proj.updated_at
        } else {
            now
        };

        tx.execute(
            "INSERT INTO projects (id, name, color, status, context_note, workspace_path, sort_order, created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?8)
             ON CONFLICT(id) DO UPDATE SET
                 name = excluded.name,
                 color = excluded.color,
                 status = excluded.status,
                 context_note = excluded.context_note,
                 workspace_path = COALESCE(excluded.workspace_path, projects.workspace_path),
                 sort_order = excluded.sort_order,
                 updated_at = excluded.updated_at",
            params![
                proj.id.trim(),
                valid_name,
                valid_color,
                proj.status.as_str(),
                valid_note,
                valid_workspace,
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

        // Insert root tasks before subtasks so `PRAGMA foreign_keys = ON` always succeeds
        // regardless of JSON array ordering.
        let ordered_tasks: Vec<&TaskDto> = entry
            .tasks
            .iter()
            .filter(|t| {
                t.parent_task_id
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .is_none()
            })
            .chain(entry.tasks.iter().filter(|t| {
                t.parent_task_id
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .is_some()
            }))
            .collect();

        for task in ordered_tasks {
            let valid_title = tasks_repo::validate_task_title(&task.title)?;
            let valid_description = tasks_repo::validate_task_description(&task.description)?;
            let parent_task_id = task
                .parent_task_id
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty());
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
            let is_pinned_int =
                i64::from(!task.is_done && task.is_pinned_next && parent_task_id.is_none());
            let completed_at = if task.is_done {
                Some(task.completed_at.unwrap_or(task_updated_at))
            } else {
                None
            };

            tx.execute(
                "INSERT INTO tasks (id, project_id, parent_task_id, title, description, is_done, is_pinned_next, sort_order, created_at, updated_at, completed_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)
                 ON CONFLICT(id) DO UPDATE SET
                     project_id = excluded.project_id,
                     parent_task_id = excluded.parent_task_id,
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
                    parent_task_id,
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

    // Restore v2 activity logs atomically (idempotent upsert by id).
    for entry in &snapshot.activity_logs {
        let valid_event_type = activity_repo::validate_event_type(&entry.event_type)?;
        let valid_source = activity_repo::validate_source(&entry.source)?;
        let valid_summary = activity_repo::validate_summary(&entry.summary)?;
        let task_id = entry
            .task_id
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty());
        let created_at = if entry.created_at > 0 {
            entry.created_at
        } else {
            now
        };
        tx.execute(
            "INSERT INTO activity_logs (id, project_id, task_id, event_type, source, summary, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
             ON CONFLICT(id) DO UPDATE SET
                 project_id = excluded.project_id,
                 task_id = excluded.task_id,
                 event_type = excluded.event_type,
                 source = excluded.source,
                 summary = excluded.summary,
                 created_at = excluded.created_at",
            params![
                entry.id.trim(),
                entry.project_id.trim(),
                task_id,
                valid_event_type,
                valid_source,
                valid_summary,
                created_at,
            ],
        )?;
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
        // Only write `obsidian_vault_dir` when the local DB does not already have one configured,
        // preserving fresh-DB restores while protecting an existing local machine's vault path.
        let existing_vault_dir: Option<String> = tx
            .query_row(
                "SELECT value FROM app_settings WHERE key = ?1",
                params![settings_repo::KEY_OBSIDIAN_VAULT_DIR],
                |row| row.get::<_, String>(0),
            )
            .optional()?
            .map(|v| v.trim().to_string())
            .filter(|v| !v.is_empty());

        if existing_vault_dir.is_none() {
            upsert_setting_tx(&tx, settings_repo::KEY_OBSIDIAN_VAULT_DIR, vault_dir, now)?;
        }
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
///
/// Reads all projects and tasks inside a single `BEGIN DEFERRED` snapshot transaction before
/// writing files to disk so concurrent writes cannot produce a torn export.
pub fn export_markdown_folder(conn: &Connection, dir: &Path) -> AppResult<SyncReportDto> {
    fs::create_dir_all(dir).map_err(|e| {
        AppError::DbError(format!(
            "Failed to create Markdown export directory '{}': {e}",
            dir.display()
        ))
    })?;

    let project_entries: Vec<(ProjectSummaryDto, Vec<TaskDto>)> = {
        let tx = Transaction::new_unchecked(conn, TransactionBehavior::Deferred)?;
        let projects = projects_repo::list_project_summaries(&tx)?;
        let mut entries = Vec::with_capacity(projects.len());
        for project in projects {
            let tasks = tasks_repo::list_tasks_for_project(&tx, &project.id)?;
            entries.push((project, tasks));
        }
        tx.commit()?;
        entries
    };

    let mut tasks_count: usize = 0;
    let mut files_written: usize = 0;

    for (project, tasks) in &project_entries {
        tasks_count += tasks.len();
        let md = serialize_project_markdown(project, tasks);
        let file_path = dir.join(project_filename(&project.name, &project.id));
        write_utf8_file(&file_path, &md)?;
        files_written += 1;
    }

    Ok(SyncReportDto {
        projects_count: project_entries.len(),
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

/// Options controlling Markdown -> SQLite project upsert behavior.
#[derive(Debug, Clone, Default)]
pub struct MarkdownUpsertOptions<'a> {
    /// When `Some`, only DB tasks present in `base_task_ids` and absent from the incoming
    /// Markdown are deleted; tasks created in SQLite after the last sync survive.
    /// When `None`, any existing DB task absent from the incoming Markdown is deleted.
    pub base_task_ids: Option<&'a HashSet<String>>,
    /// When `true`, enforces `check_mass_delete_guard` before mutating SQLite.
    pub enforce_mass_delete_guard: bool,
}

struct ExistingTaskRow {
    project_id: String,
    parent_task_id: Option<String>,
    title: String,
    description: String,
    is_done: bool,
    is_pinned_next: bool,
    sort_order: i64,
    completed_at: Option<i64>,
}

struct ResolvedIncomingTask {
    id: String,
    parent_task_id: Option<String>,
    title: String,
    description: String,
    is_done: bool,
    is_pinned_next: bool,
    sort_order: i64,
    existing_in_same_project: Option<ExistingTaskRow>,
}

/// Atomically upserts a single parsed Markdown project using explicit sync options
/// (base-diff deletion set and mass-delete guard enforcement).
pub fn upsert_parsed_markdown_project_with_options(
    conn: &mut Connection,
    parsed: &ParsedMarkdownProject,
    options: &MarkdownUpsertOptions<'_>,
) -> AppResult<()> {
    let now = now_ms();
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    upsert_parsed_markdown_project_tx_with_options(&tx, parsed, now, options)?;
    upsert_setting_tx(&tx, settings_repo::KEY_HAS_SEEDED, "true", now)?;
    reconcile_active_project_tx(&tx, None, now)?;
    tx.commit()?;
    Ok(())
}

/// Atomically upserts a single parsed Markdown project and synchronizes its checklist tasks
/// (inserting new tasks, updating existing ones, and removing tasks deleted from the `.md` file),
/// enforcing the mass-delete guard to prevent destructive wipes from live mirror writes.
pub(crate) fn upsert_parsed_markdown_project(
    conn: &mut Connection,
    parsed: &ParsedMarkdownProject,
) -> AppResult<()> {
    upsert_parsed_markdown_project_with_options(
        conn,
        parsed,
        &MarkdownUpsertOptions {
            base_task_ids: None,
            enforce_mass_delete_guard: true,
        },
    )
}

pub(crate) fn upsert_parsed_markdown_project_tx(
    tx: &Transaction<'_>,
    parsed: &ParsedMarkdownProject,
    now: i64,
) -> AppResult<()> {
    upsert_parsed_markdown_project_tx_with_options(
        tx,
        parsed,
        now,
        &MarkdownUpsertOptions::default(),
    )
}

/// Upserts a parsed Markdown project inside an existing SQLite write transaction with
/// base-diff deletion, cross-project duplicate task ID protection, mass-delete guard,
/// and no-op `updated_at` preservation.
pub fn upsert_parsed_markdown_project_tx_with_options(
    tx: &Transaction<'_>,
    parsed: &ParsedMarkdownProject,
    now: i64,
    options: &MarkdownUpsertOptions<'_>,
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

    // Pre-validate all incoming tasks (roots first, then subtasks) and apply cross-project
    // duplicate task ID protection before mutating SQLite.
    let ordered_incoming: Vec<&crate::sync::markdown::ParsedMarkdownTask> = parsed
        .tasks
        .iter()
        .filter(|t| t.parent_task_id.is_none())
        .chain(parsed.tasks.iter().filter(|t| t.parent_task_id.is_some()))
        .collect();

    let mut effective_incoming_ids: HashSet<String> = HashSet::with_capacity(parsed.tasks.len());
    let mut id_remap: HashMap<String, String> = HashMap::new();
    let mut resolved_root_ids: HashSet<String> = HashSet::new();
    let mut resolved_tasks: Vec<ResolvedIncomingTask> = Vec::with_capacity(parsed.tasks.len());
    let mut assigned_pin = false;

    for task in ordered_incoming {
        let valid_title = tasks_repo::validate_task_title(&task.title)?;
        let valid_description = tasks_repo::validate_task_description(&task.description)?;

        let existing_row: Option<ExistingTaskRow> = tx
            .query_row(
                "SELECT project_id, parent_task_id, title, description, is_done, is_pinned_next, sort_order, completed_at
                 FROM tasks WHERE id = ?1",
                params![task.id],
                |row| {
                    Ok(ExistingTaskRow {
                        project_id: row.get(0)?,
                        parent_task_id: row.get(1)?,
                        title: row.get(2)?,
                        description: row.get(3)?,
                        is_done: row.get::<_, i64>(4)? != 0,
                        is_pinned_next: row.get::<_, i64>(5)? != 0,
                        sort_order: row.get(6)?,
                        completed_at: row.get(7)?,
                    })
                },
            )
            .optional()?;

        let belongs_to_other_project = existing_row
            .as_ref()
            .map(|row| row.project_id != parsed.id)
            .unwrap_or(false);
        let duplicate_in_batch = effective_incoming_ids.contains(&task.id);

        let (effective_id, existing_in_same_project) =
            if belongs_to_other_project || duplicate_in_batch {
                // Mint a fresh UUID so copy-pasted IDs from another project never steal/move tasks.
                let mut fresh_id = Uuid::new_v4().to_string();
                while effective_incoming_ids.contains(&fresh_id) {
                    fresh_id = Uuid::new_v4().to_string();
                }
                id_remap.insert(task.id.clone(), fresh_id.clone());
                (fresh_id, None)
            } else {
                (task.id.clone(), existing_row)
            };

        let resolved_parent_id = task.parent_task_id.as_ref().and_then(|raw_pid| {
            let mapped = id_remap.get(raw_pid).unwrap_or(raw_pid);
            if resolved_root_ids.contains(mapped) && mapped != &effective_id {
                Some(mapped.clone())
            } else {
                None
            }
        });

        if resolved_parent_id.is_none() {
            resolved_root_ids.insert(effective_id.clone());
        }

        let effective_is_pinned = if !task.is_done
            && resolved_parent_id.is_none()
            && task.is_pinned_next
            && !assigned_pin
        {
            assigned_pin = true;
            true
        } else {
            false
        };

        effective_incoming_ids.insert(effective_id.clone());
        resolved_tasks.push(ResolvedIncomingTask {
            id: effective_id,
            parent_task_id: resolved_parent_id,
            title: valid_title,
            description: valid_description,
            is_done: task.is_done,
            is_pinned_next: effective_is_pinned,
            sort_order: task.sort_order,
            existing_in_same_project,
        });
    }

    // Compute deletions: when `base_task_ids` is provided, only remove tasks that existed in the
    // base snapshot and were removed from Markdown, preserving newly created DB tasks.
    let ids_to_delete: Vec<&str> = existing_task_ids
        .iter()
        .filter(|existing_id| {
            let in_incoming = effective_incoming_ids.contains(existing_id.as_str());
            match options.base_task_ids {
                Some(base_ids) => base_ids.contains(existing_id.as_str()) && !in_incoming,
                None => !in_incoming,
            }
        })
        .map(String::as_str)
        .collect();

    if options.enforce_mass_delete_guard {
        check_mass_delete_guard(
            &parsed.id,
            existing_task_ids.len(),
            resolved_tasks.len(),
            ids_to_delete.len(),
        )?;
    }

    // Upsert project row without bumping `updated_at` unless fields or tasks actually change.
    let existing_project: Option<(String, String, String, String, i64)> = tx
        .query_row(
            "SELECT name, color, status, context_note, sort_order FROM projects WHERE id = ?1",
            params![parsed.id],
            |row| {
                Ok((
                    row.get(0)?,
                    row.get(1)?,
                    row.get(2)?,
                    row.get(3)?,
                    row.get(4)?,
                ))
            },
        )
        .optional()?;

    let mut project_updated = false;
    match existing_project {
        None => {
            tx.execute(
                "INSERT INTO projects (id, name, color, status, context_note, sort_order, created_at, updated_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?7)",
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
            project_updated = true;
        }
        Some((cur_name, cur_color, cur_status, cur_note, cur_order)) => {
            if cur_name != valid_name
                || cur_color != valid_color
                || cur_status != parsed.status.as_str()
                || cur_note != valid_note
                || cur_order != parsed.sort_order
            {
                tx.execute(
                    "UPDATE projects
                     SET name = ?1, color = ?2, status = ?3, context_note = ?4, sort_order = ?5, updated_at = ?6
                     WHERE id = ?7",
                    params![
                        valid_name,
                        valid_color,
                        parsed.status.as_str(),
                        valid_note,
                        parsed.sort_order,
                        now,
                        parsed.id
                    ],
                )?;
                project_updated = true;
            }
        }
    }

    let mut any_task_mutated = false;

    // If an incoming open task is pinned, clear `is_pinned_next` on any *other* task in this
    // project first so `idx_one_pinned_next_per_project` is never violated while keeping an
    // already-pinned unchanged task untouched.
    if let Some(target_pin_id) = resolved_tasks
        .iter()
        .find(|t| !t.is_done && t.is_pinned_next)
        .map(|t| t.id.as_str())
    {
        let cleared = tx.execute(
            "UPDATE tasks
             SET is_pinned_next = 0, updated_at = ?3
             WHERE project_id = ?1 AND is_pinned_next = 1 AND id != ?2",
            params![parsed.id, target_pin_id, now],
        )?;
        if cleared > 0 {
            any_task_mutated = true;
        }
    }

    for task in &resolved_tasks {
        let is_done_int = i64::from(task.is_done);
        let is_pinned_int = i64::from(task.is_pinned_next);

        match &task.existing_in_same_project {
            Some(existing) => {
                // Skip `UPDATE tasks` when all synced fields are unchanged to avoid gratuitous
                // `updated_at` bumps.
                if existing.parent_task_id == task.parent_task_id
                    && existing.title == task.title
                    && existing.description == task.description
                    && existing.is_done == task.is_done
                    && existing.is_pinned_next == task.is_pinned_next
                    && existing.sort_order == task.sort_order
                {
                    continue;
                }

                let completed_at = if task.is_done {
                    existing.completed_at.or(Some(now))
                } else {
                    None
                };

                tx.execute(
                    "UPDATE tasks
                     SET parent_task_id = ?1, title = ?2, description = ?3, is_done = ?4, is_pinned_next = ?5,
                         sort_order = ?6, updated_at = ?7, completed_at = ?8
                     WHERE id = ?9",
                    params![
                        task.parent_task_id,
                        task.title,
                        task.description,
                        is_done_int,
                        is_pinned_int,
                        task.sort_order,
                        now,
                        completed_at,
                        task.id
                    ],
                )?;
                any_task_mutated = true;
            }
            None => {
                let completed_at = if task.is_done { Some(now) } else { None };
                tx.execute(
                    "INSERT INTO tasks (id, project_id, parent_task_id, title, description, is_done, is_pinned_next, sort_order, created_at, updated_at, completed_at)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?9, ?10)",
                    params![
                        task.id,
                        parsed.id,
                        task.parent_task_id,
                        task.title,
                        task.description,
                        is_done_int,
                        is_pinned_int,
                        task.sort_order,
                        now,
                        completed_at
                    ],
                )?;
                any_task_mutated = true;
            }
        }
    }

    // Remove tasks that were deleted from the Markdown checklist for this project.
    for existing_id in ids_to_delete {
        tx.execute("DELETE FROM tasks WHERE id = ?1", params![existing_id])?;
        any_task_mutated = true;
    }

    if any_task_mutated && !project_updated {
        tx.execute(
            "UPDATE projects SET updated_at = ?1 WHERE id = ?2",
            params![now, parsed.id],
        )?;
    }

    Ok(())
}

fn build_backup_snapshot(conn: &Connection) -> AppResult<BackupSnapshotDto> {
    let tx = Transaction::new_unchecked(conn, TransactionBehavior::Deferred)?;
    let settings = settings_repo::get_all_settings(&tx)?;
    let summaries = projects_repo::list_project_summaries(&tx)?;
    let mut projects = Vec::with_capacity(summaries.len());

    for project in summaries {
        let tasks = tasks_repo::list_tasks_for_project(&tx, &project.id)?;
        projects.push(ExportedProjectDto { project, tasks });
    }
    let activity_logs = activity_repo::list_all_activity_logs(&tx)?;
    tx.commit()?;

    Ok(BackupSnapshotDto {
        schema_version: BACKUP_SCHEMA_VERSION,
        exported_at: now_ms(),
        settings,
        projects,
        activity_logs,
    })
}

fn validate_backup_snapshot(snapshot: &BackupSnapshotDto) -> AppResult<()> {
    if snapshot.schema_version != BACKUP_SCHEMA_VERSION
        && snapshot.schema_version != BACKUP_SCHEMA_VERSION_V1
    {
        return Err(AppError::ValidationError(format!(
            "Unsupported backup schemaVersion {}; expected {} or {}",
            snapshot.schema_version, BACKUP_SCHEMA_VERSION_V1, BACKUP_SCHEMA_VERSION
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
        if let Some(ws) = proj.workspace_path.as_deref() {
            if !ws.trim().is_empty() {
                projects_repo::validate_and_normalize_workspace_path(ws)?;
            }
        }

        let mut project_task_parents: HashMap<&str, Option<&str>> =
            HashMap::with_capacity(entry.tasks.len());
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

            let parent_id = task
                .parent_task_id
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty());
            if let Some(pid) = parent_id {
                if pid == task_id {
                    return Err(AppError::ValidationError(format!(
                        "Task '{task_id}' in project '{proj_id}' cannot reference itself as parentTaskId"
                    )));
                }
                if task.is_pinned_next {
                    return Err(AppError::ValidationError(format!(
                        "Subtask '{task_id}' in project '{proj_id}' cannot be pinned as Next Action"
                    )));
                }
            }
            project_task_parents.insert(task_id, parent_id);

            if task.is_done && task.is_pinned_next {
                return Err(AppError::ValidationError(format!(
                    "Completed task '{task_id}' in project '{proj_id}' cannot be pinned as Next Action"
                )));
            }
            if !task.is_done && task.is_pinned_next {
                open_pinned_count += 1;
            }
        }

        // Verify every subtask parent exists in the same project and is a root task (max 1 level).
        for (&task_id, &parent_opt) in &project_task_parents {
            if let Some(pid) = parent_opt {
                match project_task_parents.get(pid) {
                    None => {
                        return Err(AppError::ValidationError(format!(
                            "Subtask '{task_id}' in project '{proj_id}' references missing parentTaskId '{pid}'"
                        )));
                    }
                    Some(Some(_)) => {
                        return Err(AppError::ValidationError(format!(
                            "Subtask '{task_id}' in project '{proj_id}' exceeds max 1-level depth (parent '{pid}' is itself a subtask)"
                        )));
                    }
                    Some(None) => {}
                }
            }
        }

        if open_pinned_count > 1 {
            return Err(AppError::ValidationError(format!(
                "Project '{}' has {open_pinned_count} pinned open tasks (at most 1 allowed)",
                proj.name
            )));
        }
    }

    let mut seen_log_ids: HashSet<&str> = HashSet::with_capacity(snapshot.activity_logs.len());
    for log in &snapshot.activity_logs {
        let log_id = log.id.trim();
        if log_id.is_empty() {
            return Err(AppError::ValidationError(
                "Backup snapshot contains an activity log with an empty id".to_string(),
            ));
        }
        if !seen_log_ids.insert(log_id) {
            return Err(AppError::ValidationError(format!(
                "Backup snapshot contains duplicate activity log id '{log_id}'"
            )));
        }
        let log_proj_id = log.project_id.trim();
        if !seen_project_ids.contains(log_proj_id) {
            return Err(AppError::ValidationError(format!(
                "Activity log '{log_id}' references unknown projectId '{log_proj_id}'"
            )));
        }
        if let Some(tid) = log
            .task_id
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            if !seen_task_ids.contains(tid) {
                return Err(AppError::ValidationError(format!(
                    "Activity log '{log_id}' references unknown taskId '{tid}'"
                )));
            }
        }
        activity_repo::validate_event_type(&log.event_type)?;
        activity_repo::validate_source(&log.source)?;
        activity_repo::validate_summary(&log.summary)?;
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

    #[test]
    fn base_diff_upsert_preserves_new_db_tasks_and_skips_unchanged_updated_at() {
        use crate::sync::markdown::ParsedMarkdownTask;

        let mut conn = open_test_db();
        let proj =
            projects_repo::create_project(&mut conn, "Base Diff Project", "#F59E0B").expect("proj");
        let t1 = tasks_repo::create_task(&mut conn, &proj.id, "Keep unchanged").expect("t1");
        let t2 = tasks_repo::create_task(&mut conn, &proj.id, "Delete from Markdown").expect("t2");
        tasks_repo::pin_task_as_next(&mut conn, &t1.id).expect("pin t1");

        // Stamp an older `updated_at` on `t1` to verify no-op upsert does not bump it.
        let frozen_updated_at: i64 = 1_600_000_000_000;
        conn.execute(
            "UPDATE tasks SET updated_at = ?1 WHERE id = ?2",
            params![frozen_updated_at, t1.id],
        )
        .expect("freeze t1 updated_at");

        // Snapshot of IDs known to Obsidian before a concurrent DB task creation.
        let base_ids: HashSet<String> = [t1.id.clone(), t2.id.clone()].into_iter().collect();

        // A new task is created in SQLite (Desktop/CLI/MCP) after the last export.
        let t3_db_new =
            tasks_repo::create_task(&mut conn, &proj.id, "Created concurrently in DB").expect("t3");

        // Incoming Markdown deletes `t2`, leaves pinned `t1` identical, and adds `t4`.
        let parsed = ParsedMarkdownProject {
            id: proj.id.clone(),
            name: "Base Diff Project".to_string(),
            status: ProjectStatus::Active,
            color: "#F59E0B".to_string(),
            sort_order: proj.sort_order,
            context_note: String::new(),
            tasks: vec![
                ParsedMarkdownTask {
                    id: t1.id.clone(),
                    parent_task_id: None,
                    title: "Keep unchanged".to_string(),
                    description: String::new(),
                    is_done: false,
                    is_pinned_next: true,
                    sort_order: t1.sort_order,
                },
                ParsedMarkdownTask {
                    id: "t4-from-obsidian".to_string(),
                    parent_task_id: None,
                    title: "Added in Obsidian".to_string(),
                    description: String::new(),
                    is_done: false,
                    is_pinned_next: false,
                    sort_order: 400,
                },
            ],
        };

        upsert_parsed_markdown_project_with_options(
            &mut conn,
            &parsed,
            &MarkdownUpsertOptions {
                base_task_ids: Some(&base_ids),
                enforce_mass_delete_guard: true,
            },
        )
        .expect("base-diff upsert succeeds");

        let tasks = tasks_repo::list_tasks_for_project(&conn, &proj.id).expect("list tasks");
        assert_eq!(tasks.len(), 3);

        // `t2` was in `base_ids` and absent from incoming -> deleted.
        assert!(!tasks.iter().any(|t| t.id == t2.id));

        // `t3_db_new` was NOT in `base_ids` -> preserved!
        assert!(tasks
            .iter()
            .any(|t| t.id == t3_db_new.id && t.title == "Created concurrently in DB"));

        // `t4-from-obsidian` -> inserted.
        assert!(tasks
            .iter()
            .any(|t| t.id == "t4-from-obsidian" && t.title == "Added in Obsidian"));

        // `t1` was unchanged -> still pinned AND `updated_at` was NOT gratuitously bumped.
        let reloaded_t1 = tasks.iter().find(|t| t.id == t1.id).expect("find t1");
        assert!(reloaded_t1.is_pinned_next);
        assert_eq!(reloaded_t1.updated_at, frozen_updated_at);
    }

    #[test]
    fn cross_project_duplicate_task_id_mints_fresh_uuid_without_stealing_task() {
        use crate::sync::markdown::ParsedMarkdownTask;

        let mut conn = open_test_db();
        let proj_a = projects_repo::create_project(&mut conn, "Project A", "#F59E0B").expect("a");
        let proj_b = projects_repo::create_project(&mut conn, "Project B", "#38BDF8").expect("b");
        let task_a = tasks_repo::create_task(&mut conn, &proj_a.id, "Owned by A").expect("task a");
        let task_b = tasks_repo::create_task(&mut conn, &proj_b.id, "Owned by B").expect("task b");

        // Incoming Markdown for Project B contains a copy-pasted task line reusing `task_a.id`.
        let parsed_b = ParsedMarkdownProject {
            id: proj_b.id.clone(),
            name: "Project B".to_string(),
            status: ProjectStatus::Active,
            color: "#38BDF8".to_string(),
            sort_order: proj_b.sort_order,
            context_note: String::new(),
            tasks: vec![
                ParsedMarkdownTask {
                    id: task_b.id.clone(),
                    parent_task_id: None,
                    title: "Owned by B".to_string(),
                    description: String::new(),
                    is_done: false,
                    is_pinned_next: false,
                    sort_order: task_b.sort_order,
                },
                ParsedMarkdownTask {
                    id: task_a.id.clone(),
                    parent_task_id: None,
                    title: "Copied from A into B".to_string(),
                    description: "Duplicated in Obsidian".to_string(),
                    is_done: false,
                    is_pinned_next: false,
                    sort_order: 200,
                },
            ],
        };

        upsert_parsed_markdown_project_with_options(
            &mut conn,
            &parsed_b,
            &MarkdownUpsertOptions {
                base_task_ids: None,
                enforce_mass_delete_guard: true,
            },
        )
        .expect("upsert project B with cross-project duplicate id");

        // Project A's original task MUST remain untouched in Project A.
        let tasks_a = tasks_repo::list_tasks_for_project(&conn, &proj_a.id).expect("list A");
        assert_eq!(tasks_a.len(), 1);
        assert_eq!(tasks_a[0].id, task_a.id);
        assert_eq!(tasks_a[0].project_id, proj_a.id);
        assert_eq!(tasks_a[0].title, "Owned by A");

        // Project B must have both its original task and the copied task under a newly minted UUID.
        let tasks_b = tasks_repo::list_tasks_for_project(&conn, &proj_b.id).expect("list B");
        assert_eq!(tasks_b.len(), 2);
        let copied = tasks_b
            .iter()
            .find(|t| t.title == "Copied from A into B")
            .expect("copied task in B");
        assert_ne!(copied.id, task_a.id);
        assert!(Uuid::parse_str(&copied.id).is_ok());
        assert_eq!(copied.project_id, proj_b.id);
        assert_eq!(copied.description, "Duplicated in Obsidian");
    }

    #[test]
    fn json_import_preserves_existing_local_obsidian_vault_dir() {
        let mut src_conn = open_test_db();
        let proj = projects_repo::create_project(&mut src_conn, "Portable", "#10B981").expect("p");
        tasks_repo::create_task(&mut src_conn, &proj.id, "Sync task").expect("t");
        settings_repo::save_obsidian_vault_dir(&src_conn, Some("D:\\SourceMachine\\Vault"))
            .expect("save src vault");

        let json = export_json_snapshot(&src_conn).expect("export snapshot");

        // Destination DB already has its own local Obsidian vault configured -> must NOT be overwritten.
        let mut existing_dst = open_test_db();
        settings_repo::save_obsidian_vault_dir(&existing_dst, Some("C:\\LocalMachine\\Vault"))
            .expect("save local vault");
        import_json_snapshot(&mut existing_dst, &json).expect("import into configured db");

        let existing_settings =
            settings_repo::get_all_settings(&existing_dst).expect("read existing settings");
        assert_eq!(
            existing_settings.obsidian_vault_dir.as_deref(),
            Some("C:\\LocalMachine\\Vault")
        );

        // Importing a snapshot with `obsidian_vault_dir: None` must also preserve the local vault path.
        let mut without_vault: BackupSnapshotDto =
            serde_json::from_str(&json).expect("parse snapshot");
        without_vault.settings.obsidian_vault_dir = None;
        let without_vault_json =
            serde_json::to_string(&without_vault).expect("serialize snapshot without vault");
        import_json_snapshot(&mut existing_dst, &without_vault_json)
            .expect("import snapshot without vault");
        let after_none_import =
            settings_repo::get_all_settings(&existing_dst).expect("read settings after none");
        assert_eq!(
            after_none_import.obsidian_vault_dir.as_deref(),
            Some("C:\\LocalMachine\\Vault")
        );

        // Fresh DB with unset `obsidian_vault_dir` -> adopts the backup's vault path.
        let mut fresh_dst = open_test_db();
        import_json_snapshot(&mut fresh_dst, &json).expect("import into fresh db");
        let fresh_settings =
            settings_repo::get_all_settings(&fresh_dst).expect("read fresh settings");
        assert_eq!(
            fresh_settings.obsidian_vault_dir.as_deref(),
            Some("D:\\SourceMachine\\Vault")
        );
    }

    #[test]
    fn json_backup_v2_round_trips_subtasks_workspace_logs_and_accepts_v1() {
        let mut src_conn = open_test_db();
        let proj = projects_repo::create_project_with_workspace(
            &mut src_conn,
            "v1.6 Repo",
            "#F59E0B",
            Some(r"D:\Projects\TaskHUD"),
        )
        .expect("create bound project");
        let parent = tasks_repo::create_task_with_options(
            &mut src_conn,
            &proj.id,
            "Epic",
            Some("Parent notes"),
            true,
        )
        .expect("parent");
        let subs = tasks_repo::break_down_task(
            &mut src_conn,
            &parent.id,
            &[tasks_repo::SubtaskInput {
                title: "Child A".to_string(),
                description: Some("Child notes".to_string()),
            }],
            Some("claude-code"),
        )
        .expect("break down");

        let json_v2 = export_json_snapshot(&src_conn).expect("export v2");
        let mut snapshot: BackupSnapshotDto = serde_json::from_str(&json_v2).expect("parse v2");
        assert_eq!(snapshot.schema_version, BACKUP_SCHEMA_VERSION);
        assert_eq!(snapshot.activity_logs.len(), 1);
        // Reverse tasks so child precedes parent in JSON array -> import must still succeed under FK ON.
        snapshot.projects[0].tasks.reverse();
        let reversed_json = serde_json::to_string(&snapshot).expect("serialize reversed");

        let mut dst_conn = open_test_db();
        let report = import_json_snapshot(&mut dst_conn, &reversed_json).expect("import v2");
        assert_eq!(report.projects_count, 1);
        assert_eq!(report.tasks_count, 2);

        let restored_proj = projects_repo::get_project_summary(&dst_conn, &proj.id).expect("proj");
        assert_eq!(
            restored_proj.workspace_path.as_deref(),
            Some(r"D:\Projects\TaskHUD")
        );
        let restored_subs = tasks_repo::list_subtasks_for_parent(&dst_conn, &parent.id).expect("s");
        assert_eq!(restored_subs.len(), 1);
        assert_eq!(restored_subs[0].id, subs[0].id);

        let restored_logs =
            activity_repo::list_activity_logs(&dst_conn, &proj.id, 10, None).expect("logs");
        assert_eq!(restored_logs.len(), 1);
        assert_eq!(restored_logs[0].source, "claude-code");

        // Backward-compatibility: v1 JSON snapshot (without workspacePath/parentTaskId/activityLogs) imports cleanly.
        let mut v1_val: serde_json::Value = serde_json::from_str(&json_v2).expect("val");
        v1_val["schemaVersion"] = serde_json::json!(1);
        v1_val.as_object_mut().unwrap().remove("activityLogs");
        v1_val["projects"][0]["project"]
            .as_object_mut()
            .unwrap()
            .remove("workspacePath");
        v1_val["projects"][0]["tasks"] = serde_json::json!([v1_val["projects"][0]["tasks"][0]]);
        v1_val["projects"][0]["tasks"][0]
            .as_object_mut()
            .unwrap()
            .remove("parentTaskId");
        let mut v1_dst = open_test_db();
        import_json_snapshot(&mut v1_dst, &v1_val.to_string()).expect("import v1 compat");

        // Unknown schemaVersion 99 rejected.
        v1_val["schemaVersion"] = serde_json::json!(99);
        assert!(matches!(
            import_json_snapshot(&mut v1_dst, &v1_val.to_string()),
            Err(AppError::ValidationError(_))
        ));

        // Importing Markdown MUST NEVER wipe an existing bound project's workspace_path!
        let md = serialize_project_markdown(
            &restored_proj,
            &tasks_repo::list_tasks_for_project(&dst_conn, &proj.id).expect("tasks"),
        );
        assert!(!md.contains("workspace_path"));
        let parsed = parse_project_markdown(&md).expect("parse md");
        upsert_parsed_markdown_project(&mut dst_conn, &parsed).expect("upsert md");
        let after_md = projects_repo::get_project_summary(&dst_conn, &proj.id).expect("after md");
        assert_eq!(
            after_md.workspace_path.as_deref(),
            Some(r"D:\Projects\TaskHUD"),
            "Markdown import must preserve DB workspace_path"
        );
    }
}
