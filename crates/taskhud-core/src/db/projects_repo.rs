use std::fs;
use std::path::{Component, Path, PathBuf};

use rusqlite::{params, Connection, OptionalExtension, TransactionBehavior};
use uuid::Uuid;

use crate::db::now_ms;
use crate::db::settings_repo::{self, KEY_ACTIVE_PROJECT_ID, KEY_HAS_SEEDED};
use crate::db::tasks_repo;
use crate::error::{AppError, AppResult};
use crate::models::dto::{
    ProjectDeleteResultDto, ProjectDetailDto, ProjectStatus, ProjectSummaryDto,
    WORKSPACE_PATH_MAX_CHARS,
};

const MAX_PROJECT_NAME_CHARS: usize = 80;
const MAX_CONTEXT_NOTE_CHARS: usize = 500;

const QUICKSTART_PROJECT_NAME: &str = "TaskHUD Quickstart";
const QUICKSTART_PROJECT_COLOR: &str = "#10B981";
const QUICKSTART_CONTEXT_NOTE: &str =
    "docs/01-mvp-spec.md:1 — click Copy on the right to paste path:line into Ctrl+P";
const QUICKSTART_TASK_1: &str = "Try checking ✓ to complete this Next Action (4s Undo with Ctrl+Z)";
const QUICKSTART_TASK_2: &str =
    "Hover any task to ⚡ Pin Next, or press Ctrl+Alt+Space for Quick Switcher";

pub fn validate_project_name(name: &str) -> AppResult<String> {
    let trimmed = name.trim();
    let len = trimmed.chars().count();
    if len == 0 {
        return Err(AppError::ValidationError(
            "Project name cannot be empty".to_string(),
        ));
    }
    if len > MAX_PROJECT_NAME_CHARS {
        return Err(AppError::ValidationError(format!(
            "Project name cannot exceed {MAX_PROJECT_NAME_CHARS} characters"
        )));
    }
    Ok(trimmed.to_string())
}

pub fn validate_project_color(color: &str) -> AppResult<String> {
    let trimmed = color.trim();
    let bytes = trimmed.as_bytes();
    let valid_hex = (bytes.len() == 7 || bytes.len() == 4)
        && bytes.first() == Some(&b'#')
        && bytes[1..].iter().all(|b| b.is_ascii_hexdigit());

    if !valid_hex {
        return Err(AppError::ValidationError(format!(
            "Invalid project color '{trimmed}'. Expected hex format like #F59E0B"
        )));
    }
    Ok(trimmed.to_string())
}

pub fn validate_context_note(context_note: &str) -> AppResult<&str> {
    if context_note.chars().count() > MAX_CONTEXT_NOTE_CHARS {
        return Err(AppError::ValidationError(format!(
            "Context note cannot exceed {MAX_CONTEXT_NOTE_CHARS} characters"
        )));
    }
    Ok(context_note)
}

fn looks_like_windows_path(path: &str) -> bool {
    let bytes = path.as_bytes();
    (bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':')
        || path.starts_with(r"\\")
}

fn normalize_lexical_path(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for comp in path.components() {
        match comp {
            Component::CurDir => {}
            Component::ParentDir => {
                if !out.pop() {
                    out.push(comp.as_os_str());
                }
            }
            Component::Prefix(p) => out.push(p.as_os_str()),
            Component::RootDir => out.push(comp.as_os_str()),
            Component::Normal(seg) => out.push(seg),
        }
    }
    if out.as_os_str().is_empty() {
        path.to_path_buf()
    } else {
        out
    }
}

/// Validates and normalizes a project `workspace_path` (trimmed, non-blank, no control chars,
/// `<= 1024` chars pre- and post-normalization; strips Windows `\\?\`/`UNC\` prefixes and
/// trailing separators while preserving clean readable casing).
pub fn validate_and_normalize_workspace_path(raw: &str) -> AppResult<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(AppError::ValidationError(
            "Workspace path cannot be empty".to_string(),
        ));
    }
    if trimmed.chars().count() > WORKSPACE_PATH_MAX_CHARS {
        return Err(AppError::ValidationError(format!(
            "Workspace path cannot exceed {WORKSPACE_PATH_MAX_CHARS} characters"
        )));
    }
    if trimmed.chars().any(char::is_control) {
        return Err(AppError::ValidationError(
            "Workspace path cannot contain control characters".to_string(),
        ));
    }

    let path = Path::new(trimmed);
    let resolved = if path.exists() {
        fs::canonicalize(path).unwrap_or_else(|_| normalize_lexical_path(path))
    } else {
        normalize_lexical_path(path)
    };

    let raw_resolved = resolved.to_string_lossy();
    let is_win = cfg!(target_os = "windows") || looks_like_windows_path(&raw_resolved);

    let normalized = if is_win {
        let stripped = raw_resolved.strip_prefix(r"\\?\").unwrap_or(&raw_resolved);
        let unc_fixed = if let Some(unc_rest) = stripped.strip_prefix(r"UNC\") {
            format!(r"\\{unc_rest}")
        } else {
            stripped.to_string()
        };
        let sep_fixed = unc_fixed.replace('/', "\\");
        let bytes = sep_fixed.as_bytes();
        // Keep `X:\` drive root intact; strip trailing `\` on deeper paths.
        if bytes.len() == 3 && bytes[1] == b':' && bytes[2] == b'\\' {
            sep_fixed
        } else {
            let trimmed_end = sep_fixed.trim_end_matches('\\');
            if trimmed_end.len() == 2 && trimmed_end.as_bytes()[1] == b':' {
                format!("{trimmed_end}\\")
            } else if trimmed_end.is_empty() {
                sep_fixed
            } else {
                trimmed_end.to_string()
            }
        }
    } else {
        let sep_fixed = raw_resolved.into_owned();
        if sep_fixed.len() > 1 {
            sep_fixed.trim_end_matches('/').to_string()
        } else {
            sep_fixed
        }
    };

    if normalized.trim().is_empty() {
        return Err(AppError::ValidationError(
            "Workspace path cannot be empty".to_string(),
        ));
    }
    if normalized.chars().count() > WORKSPACE_PATH_MAX_CHARS {
        return Err(AppError::ValidationError(format!(
            "Workspace path cannot exceed {WORKSPACE_PATH_MAX_CHARS} characters"
        )));
    }
    Ok(normalized)
}

/// Produces a deterministic comparison key for workspace matching (case-insensitive on Windows
/// or Windows drive/UNC paths; exact case on POSIX paths).
pub fn workspace_match_key(normalized_path: &str) -> String {
    let is_win = cfg!(target_os = "windows") || looks_like_windows_path(normalized_path);
    if is_win {
        let stripped = normalized_path
            .strip_prefix(r"\\?\")
            .unwrap_or(normalized_path);
        let unc_fixed = if let Some(unc_rest) = stripped.strip_prefix(r"UNC\") {
            format!(r"\\{unc_rest}")
        } else {
            stripped.to_string()
        };
        let sep_fixed = unc_fixed.replace('/', "\\");
        let bytes = sep_fixed.as_bytes();
        let trimmed = if bytes.len() == 3 && bytes[1] == b':' && bytes[2] == b'\\' {
            sep_fixed.as_str()
        } else {
            sep_fixed.trim_end_matches('\\')
        };
        if trimmed.len() == 2 && trimmed.as_bytes()[1] == b':' {
            format!("{}\\", trimmed.to_lowercase())
        } else {
            trimmed.to_lowercase()
        }
    } else if normalized_path.len() > 1 {
        normalized_path.trim_end_matches('/').to_string()
    } else {
        normalized_path.to_string()
    }
}

/// Builds component-safe match keys from exact path up to filesystem root (closest first).
fn workspace_ancestor_keys(normalized_path: &str) -> Vec<String> {
    let is_win = cfg!(target_os = "windows") || looks_like_windows_path(normalized_path);
    let mut keys = Vec::new();
    let mut current = workspace_match_key(normalized_path);
    if current.is_empty() {
        return keys;
    }
    keys.push(current.clone());

    if is_win {
        loop {
            // Stop at drive root (`c:\`) or UNC root (`\\server\share`).
            let bytes = current.as_bytes();
            if bytes.len() == 3 && bytes[1] == b':' && bytes[2] == b'\\' {
                break;
            }
            if let Some(unc_body) = current.strip_prefix(r"\\") {
                if !unc_body.contains('\\') || unc_body.matches('\\').count() == 1 {
                    break;
                }
            }
            let Some(slash_idx) = current.rfind('\\') else {
                break;
            };
            let parent = if slash_idx == 2 && bytes.len() >= 3 && bytes[1] == b':' {
                current[..=slash_idx].to_string()
            } else if slash_idx == 0 {
                break;
            } else {
                current[..slash_idx].to_string()
            };
            if parent == current || parent.is_empty() {
                break;
            }
            keys.push(parent.clone());
            current = parent;
        }
    } else {
        let mut p = PathBuf::from(&current);
        while let Some(parent) = p.parent() {
            let parent_str = parent.to_string_lossy().to_string();
            if parent_str.is_empty() || parent_str == current {
                break;
            }
            keys.push(parent_str.clone());
            current = parent_str;
            p = parent.to_path_buf();
        }
    }

    keys
}

/// Seeds the `TaskHUD Quickstart` project and 2 starter tasks inside a single transaction
/// ONLY when the `projects` table is empty and `has_seeded != 'true'`.
pub fn seed_quickstart_if_empty(conn: &mut Connection) -> AppResult<bool> {
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;

    let has_seeded: Option<String> = tx
        .query_row(
            "SELECT value FROM app_settings WHERE key = ?1",
            params![KEY_HAS_SEEDED],
            |row| row.get(0),
        )
        .optional()?;

    if has_seeded.as_deref() == Some("true") {
        tx.commit()?;
        return Ok(false);
    }

    let project_count: i64 = tx.query_row("SELECT COUNT(*) FROM projects", [], |row| row.get(0))?;

    let now = now_ms();
    if project_count > 0 {
        tx.execute(
            "INSERT INTO app_settings (key, value, updated_at)
             VALUES (?1, 'true', ?2)
             ON CONFLICT(key) DO UPDATE SET value = 'true', updated_at = excluded.updated_at",
            params![KEY_HAS_SEEDED, now],
        )?;
        tx.commit()?;
        return Ok(false);
    }

    let project_id = Uuid::new_v4().to_string();
    let task1_id = Uuid::new_v4().to_string();
    let task2_id = Uuid::new_v4().to_string();

    tx.execute(
        "INSERT INTO projects (id, name, color, status, context_note, sort_order, created_at, updated_at)
         VALUES (?1, ?2, ?3, 'active', ?4, 0, ?5, ?5)",
        params![
            project_id,
            QUICKSTART_PROJECT_NAME,
            QUICKSTART_PROJECT_COLOR,
            QUICKSTART_CONTEXT_NOTE,
            now
        ],
    )?;

    tx.execute(
        "INSERT INTO tasks (id, project_id, title, is_done, is_pinned_next, sort_order, created_at, updated_at, completed_at)
         VALUES (?1, ?2, ?3, 0, 0, 100, ?4, ?4, NULL)",
        params![task1_id, project_id, QUICKSTART_TASK_1, now],
    )?;

    tx.execute(
        "INSERT INTO tasks (id, project_id, title, is_done, is_pinned_next, sort_order, created_at, updated_at, completed_at)
         VALUES (?1, ?2, ?3, 0, 0, 200, ?4, ?4, NULL)",
        params![task2_id, project_id, QUICKSTART_TASK_2, now + 1],
    )?;

    tx.execute(
        "INSERT INTO app_settings (key, value, updated_at)
         VALUES (?1, 'true', ?4), (?2, ?3, ?4)
         ON CONFLICT(key) DO UPDATE SET value = excluded.value, updated_at = excluded.updated_at",
        params![KEY_HAS_SEEDED, KEY_ACTIVE_PROJECT_ID, project_id, now],
    )?;

    tx.commit()?;
    Ok(true)
}

pub fn list_project_summaries(conn: &Connection) -> AppResult<Vec<ProjectSummaryDto>> {
    let mut stmt = conn.prepare(
        "SELECT
             p.id,
             p.name,
             p.color,
             p.status,
             p.context_note,
             p.workspace_path,
             p.sort_order,
             p.updated_at,
             COALESCE(SUM(CASE WHEN t.is_done = 0 THEN 1 ELSE 0 END), 0) AS open_task_count,
             COALESCE(SUM(CASE WHEN t.is_done = 1 THEN 1 ELSE 0 END), 0) AS done_task_count
         FROM projects p
         LEFT JOIN tasks t ON t.project_id = p.id
         GROUP BY p.id
         ORDER BY
             CASE p.status
                 WHEN 'active' THEN 0
                 WHEN 'paused' THEN 1
                 ELSE 2
             END ASC,
             p.sort_order ASC,
             p.created_at ASC",
    )?;

    let raw_rows = stmt.query_map([], |row| {
        Ok((
            row.get::<_, String>(0)?,
            row.get::<_, String>(1)?,
            row.get::<_, String>(2)?,
            row.get::<_, String>(3)?,
            row.get::<_, String>(4)?,
            row.get::<_, Option<String>>(5)?,
            row.get::<_, i64>(6)?,
            row.get::<_, i64>(7)?,
            row.get::<_, i64>(8)?,
            row.get::<_, i64>(9)?,
        ))
    })?;

    let mut collected = Vec::new();
    for row in raw_rows {
        collected.push(row?);
    }
    drop(stmt);

    let mut summaries = Vec::with_capacity(collected.len());
    for (
        id,
        name,
        color,
        status_str,
        context_note,
        workspace_path,
        sort_order,
        updated_at,
        open_task_count,
        done_task_count,
    ) in collected
    {
        let status = ProjectStatus::try_from(status_str.as_str())?;
        let next_action = tasks_repo::get_next_action(conn, &id)?;

        summaries.push(ProjectSummaryDto {
            id,
            name,
            color,
            status,
            context_note,
            workspace_path,
            sort_order,
            open_task_count,
            done_task_count,
            next_action,
            updated_at,
        });
    }

    Ok(summaries)
}

pub fn get_project_summary(conn: &Connection, id: &str) -> AppResult<ProjectSummaryDto> {
    let row = conn
        .query_row(
            "SELECT
                 p.id,
                 p.name,
                 p.color,
                 p.status,
                 p.context_note,
                 p.workspace_path,
                 p.sort_order,
                 p.updated_at,
                 COALESCE(SUM(CASE WHEN t.is_done = 0 THEN 1 ELSE 0 END), 0) AS open_task_count,
                 COALESCE(SUM(CASE WHEN t.is_done = 1 THEN 1 ELSE 0 END), 0) AS done_task_count
             FROM projects p
             LEFT JOIN tasks t ON t.project_id = p.id
             WHERE p.id = ?1
             GROUP BY p.id",
            params![id],
            |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                    row.get::<_, String>(3)?,
                    row.get::<_, String>(4)?,
                    row.get::<_, Option<String>>(5)?,
                    row.get::<_, i64>(6)?,
                    row.get::<_, i64>(7)?,
                    row.get::<_, i64>(8)?,
                    row.get::<_, i64>(9)?,
                ))
            },
        )
        .optional()?;

    let Some((
        id,
        name,
        color,
        status_str,
        context_note,
        workspace_path,
        sort_order,
        updated_at,
        open_task_count,
        done_task_count,
    )) = row
    else {
        return Err(AppError::NotFound(format!("Project '{id}' not found")));
    };

    let status = ProjectStatus::try_from(status_str.as_str())?;
    let next_action = tasks_repo::get_next_action(conn, &id)?;

    Ok(ProjectSummaryDto {
        id,
        name,
        color,
        status,
        context_note,
        workspace_path,
        sort_order,
        open_task_count,
        done_task_count,
        next_action,
        updated_at,
    })
}

pub fn create_project(
    conn: &mut Connection,
    name: &str,
    color: &str,
) -> AppResult<ProjectSummaryDto> {
    create_project_with_workspace(conn, name, color, None)
}

pub fn create_project_with_workspace(
    conn: &mut Connection,
    name: &str,
    color: &str,
    workspace_path: Option<&str>,
) -> AppResult<ProjectSummaryDto> {
    let valid_name = validate_project_name(name)?;
    let valid_color = validate_project_color(color)?;
    let normalized_workspace = match workspace_path {
        Some(raw) => Some(validate_and_normalize_workspace_path(raw)?),
        None => None,
    };
    let id = Uuid::new_v4().to_string();
    let now = now_ms();

    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;

    if let Some(ref ws) = normalized_workspace {
        let target_key = workspace_match_key(ws);
        let mut stmt = tx.prepare(
            "SELECT id, name, workspace_path FROM projects WHERE workspace_path IS NOT NULL",
        )?;
        let rows = stmt.query_map([], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
            ))
        })?;
        for row in rows {
            let (other_id, other_name, other_ws) = row?;
            if workspace_match_key(&other_ws) == target_key {
                return Err(AppError::ValidationError(format!(
                    "Workspace path '{ws}' is already bound to project '{other_name}' ({other_id})"
                )));
            }
        }
    }

    let next_sort_order: i64 = tx.query_row(
        "SELECT COALESCE(MAX(sort_order), -100) + 100 FROM projects",
        [],
        |row| row.get(0),
    )?;

    tx.execute(
        "INSERT INTO projects (id, name, color, status, context_note, workspace_path, sort_order, created_at, updated_at)
         VALUES (?1, ?2, ?3, 'active', '', ?4, ?5, ?6, ?6)",
        params![
            id,
            valid_name,
            valid_color,
            normalized_workspace,
            next_sort_order,
            now
        ],
    )?;

    // Seed active_project_id automatically if none is currently set or the stored one no longer exists.
    let current_active: Option<String> = tx
        .query_row(
            "SELECT value FROM app_settings WHERE key = ?1",
            params![KEY_ACTIVE_PROJECT_ID],
            |row| row.get(0),
        )
        .optional()?;

    let active_exists = match current_active.as_deref().map(str::trim) {
        Some(active_id) if !active_id.is_empty() => tx
            .query_row(
                "SELECT 1 FROM projects WHERE id = ?1",
                params![active_id],
                |row| row.get::<_, i64>(0),
            )
            .optional()?
            .is_some(),
        _ => false,
    };

    if !active_exists {
        tx.execute(
            "INSERT INTO app_settings (key, value, updated_at)
             VALUES (?1, ?2, ?3)
             ON CONFLICT(key) DO UPDATE SET value = excluded.value, updated_at = excluded.updated_at",
            params![KEY_ACTIVE_PROJECT_ID, id, now],
        )?;
    }

    tx.commit()?;
    get_project_summary(conn, &id)
}

pub fn update_project(
    conn: &mut Connection,
    id: &str,
    name: Option<&str>,
    color: Option<&str>,
    status: Option<ProjectStatus>,
) -> AppResult<ProjectSummaryDto> {
    let valid_name = match name {
        Some(n) => Some(validate_project_name(n)?),
        None => None,
    };
    let valid_color = match color {
        Some(c) => Some(validate_project_color(c)?),
        None => None,
    };

    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;

    let existing: Option<(String, String, String)> = tx
        .query_row(
            "SELECT name, color, status FROM projects WHERE id = ?1",
            params![id],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .optional()?;

    let Some((cur_name, cur_color, cur_status)) = existing else {
        return Err(AppError::NotFound(format!("Project '{id}' not found")));
    };

    let next_name = valid_name.unwrap_or(cur_name);
    let next_color = valid_color.unwrap_or(cur_color);
    let next_status = status.map(|s| s.as_str().to_string()).unwrap_or(cur_status);
    let now = now_ms();

    tx.execute(
        "UPDATE projects
         SET name = ?1, color = ?2, status = ?3, updated_at = ?4
         WHERE id = ?5",
        params![next_name, next_color, next_status, now, id],
    )?;

    tx.commit()?;
    get_project_summary(conn, id)
}

pub fn update_project_context(
    conn: &mut Connection,
    id: &str,
    context_note: &str,
) -> AppResult<ProjectSummaryDto> {
    let valid_note = validate_context_note(context_note)?;
    let now = now_ms();

    let affected = conn.execute(
        "UPDATE projects SET context_note = ?1, updated_at = ?2 WHERE id = ?3",
        params![valid_note, now, id],
    )?;

    if affected == 0 {
        return Err(AppError::NotFound(format!("Project '{id}' not found")));
    }

    get_project_summary(conn, id)
}

pub fn delete_project(conn: &mut Connection, id: &str) -> AppResult<ProjectDeleteResultDto> {
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;

    let affected = tx.execute("DELETE FROM projects WHERE id = ?1", params![id])?;
    if affected == 0 {
        return Err(AppError::NotFound(format!("Project '{id}' not found")));
    }

    let current_active: Option<String> = tx
        .query_row(
            "SELECT value FROM app_settings WHERE key = ?1",
            params![KEY_ACTIVE_PROJECT_ID],
            |row| row.get::<_, String>(0),
        )
        .optional()?
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());

    let needs_fallback = match current_active.as_deref() {
        None => true,
        Some(active_id) if active_id == id => true,
        Some(active_id) => tx
            .query_row(
                "SELECT 1 FROM projects WHERE id = ?1",
                params![active_id],
                |row| row.get::<_, i64>(0),
            )
            .optional()?
            .is_none(),
    };

    let next_active_id = if needs_fallback {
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

        let now = now_ms();
        tx.execute(
            "INSERT INTO app_settings (key, value, updated_at)
             VALUES (?1, ?2, ?3)
             ON CONFLICT(key) DO UPDATE SET value = excluded.value, updated_at = excluded.updated_at",
            params![
                KEY_ACTIVE_PROJECT_ID,
                fallback.as_deref().unwrap_or(""),
                now
            ],
        )?;

        fallback
    } else {
        current_active
    };

    tx.commit()?;
    Ok(ProjectDeleteResultDto { next_active_id })
}

pub fn set_active_project(conn: &mut Connection, id: &str) -> AppResult<ProjectDetailDto> {
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let project = get_project_summary(&tx, id)?;
    settings_repo::save_active_project_id(&tx, Some(id))?;
    let tasks = tasks_repo::list_tasks_for_project(&tx, id)?;
    tx.commit()?;
    Ok(ProjectDetailDto { project, tasks })
}

/// Explicitly binds (or clears with `None`) a project's `workspace_path` inside an `IMMEDIATE`
/// transaction, rejecting duplicate exact bindings across different projects.
pub fn set_project_workspace_path(
    conn: &mut Connection,
    project_id: &str,
    workspace_path: Option<&str>,
) -> AppResult<ProjectSummaryDto> {
    let normalized = match workspace_path {
        Some(raw) => Some(validate_and_normalize_workspace_path(raw)?),
        None => None,
    };
    let now = now_ms();
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;

    let exists = tx
        .query_row(
            "SELECT 1 FROM projects WHERE id = ?1",
            params![project_id],
            |row| row.get::<_, i64>(0),
        )
        .optional()?
        .is_some();
    if !exists {
        return Err(AppError::NotFound(format!(
            "Project '{project_id}' not found"
        )));
    }

    if let Some(ref ws) = normalized {
        let target_key = workspace_match_key(ws);
        let mut stmt = tx.prepare(
            "SELECT id, name, workspace_path
             FROM projects
             WHERE workspace_path IS NOT NULL AND id != ?1",
        )?;
        let rows = stmt.query_map(params![project_id], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
            ))
        })?;
        for row in rows {
            let (other_id, other_name, other_ws) = row?;
            if workspace_match_key(&other_ws) == target_key {
                return Err(AppError::ValidationError(format!(
                    "Workspace path '{ws}' is already bound to project '{other_name}' ({other_id})"
                )));
            }
        }
    }

    tx.execute(
        "UPDATE projects SET workspace_path = ?1, updated_at = ?2 WHERE id = ?3",
        params![normalized, now, project_id],
    )?;

    tx.commit()?;
    get_project_summary(conn, project_id)
}

/// Pure read-only lookup for a bound project matching `workspace_path`.
///
/// Matches Windows case-insensitively with exact path first, then longest component-safe
/// ancestor directory (never matching sibling prefixes like `D:\Projects\Task` vs
/// `D:\Projects\TaskHUD`). Never mutates SQLite.
pub fn find_project_by_workspace_path(
    conn: &Connection,
    workspace_path: &str,
) -> AppResult<Option<ProjectSummaryDto>> {
    let normalized = validate_and_normalize_workspace_path(workspace_path)?;
    let ancestors = workspace_ancestor_keys(&normalized);
    if ancestors.is_empty() {
        return Ok(None);
    }

    let mut stmt = conn.prepare(
        "SELECT id, workspace_path, status, sort_order, created_at
         FROM projects
         WHERE workspace_path IS NOT NULL
         ORDER BY
             CASE status
                 WHEN 'active' THEN 0
                 WHEN 'paused' THEN 1
                 ELSE 2
             END ASC,
             sort_order ASC,
             created_at ASC",
    )?;

    let bound_rows = stmt.query_map([], |row| {
        Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
    })?;

    let mut bound_entries: Vec<(String, String)> = Vec::new();
    for row in bound_rows {
        let (id, ws) = row?;
        bound_entries.push((id, workspace_match_key(&ws)));
    }
    drop(stmt);

    // Walk from exact match (depth 0) up to broadest ancestor; first hit is most specific.
    // `bound_entries` is already ordered by status tier -> sort_order -> created_at.
    for candidate_key in &ancestors {
        if let Some((matched_id, _)) = bound_entries
            .iter()
            .find(|(_, bound_key)| bound_key == candidate_key)
        {
            return get_project_summary(conn, matched_id).map(Some);
        }
    }

    Ok(None)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::open_test_db;

    #[test]
    fn first_run_seed_is_idempotent_and_not_reseeded_after_deletion() {
        let mut conn = open_test_db();

        let seeded_first = seed_quickstart_if_empty(&mut conn).expect("first seed");
        assert!(seeded_first);

        let projects = list_project_summaries(&conn).expect("list seeded projects");
        assert_eq!(projects.len(), 1);
        assert_eq!(projects[0].name, QUICKSTART_PROJECT_NAME);
        assert_eq!(projects[0].color, QUICKSTART_PROJECT_COLOR);
        assert_eq!(projects[0].status, ProjectStatus::Active);
        assert_eq!(projects[0].context_note, QUICKSTART_CONTEXT_NOTE);
        assert_eq!(projects[0].open_task_count, 2);
        assert_eq!(projects[0].done_task_count, 0);
        assert!(projects[0].next_action.is_some());

        let settings = settings_repo::get_all_settings(&conn).expect("read settings");
        assert_eq!(settings.active_project_id, Some(projects[0].id.clone()));

        // Calling seed again is a no-op.
        let seeded_second = seed_quickstart_if_empty(&mut conn).expect("second seed");
        assert!(!seeded_second);

        // Deleting the seeded project should NOT trigger re-seeding because has_seeded == 'true'.
        let del = delete_project(&mut conn, &projects[0].id).expect("delete seeded project");
        assert_eq!(del.next_active_id, None);

        let seeded_after_delete =
            seed_quickstart_if_empty(&mut conn).expect("seed after user deleted all");
        assert!(!seeded_after_delete);
        assert!(list_project_summaries(&conn).expect("list").is_empty());
    }

    #[test]
    fn delete_project_cascades_tasks_and_falls_back_active_project_id() {
        let mut conn = open_test_db();

        let p1 = create_project(&mut conn, "Backend API", "#F59E0B").expect("create p1");
        let p2 = create_project(&mut conn, "Desktop UI", "#38BDF8").expect("create p2");

        // p1 became active automatically as first project.
        let settings = settings_repo::get_all_settings(&conn).expect("settings");
        assert_eq!(settings.active_project_id, Some(p1.id.clone()));

        // Add tasks to p1.
        tasks_repo::create_task(&mut conn, &p1.id, "Implement WAL").expect("t1");
        tasks_repo::create_task(&mut conn, &p1.id, "Add migrations").expect("t2");

        // Delete active project p1 -> tasks must cascade delete and active_project_id must switch to p2.
        let result = delete_project(&mut conn, &p1.id).expect("delete p1");
        assert_eq!(result.next_active_id, Some(p2.id.clone()));

        let remaining_p1_tasks: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM tasks WHERE project_id = ?1",
                params![p1.id],
                |row| row.get(0),
            )
            .expect("count p1 tasks");
        assert_eq!(
            remaining_p1_tasks, 0,
            "ON DELETE CASCADE must remove child tasks"
        );

        let settings_after = settings_repo::get_all_settings(&conn).expect("settings after");
        assert_eq!(settings_after.active_project_id, Some(p2.id.clone()));

        // Delete last remaining project -> active_project_id becomes None.
        let last_del = delete_project(&mut conn, &p2.id).expect("delete p2");
        assert_eq!(last_del.next_active_id, None);

        let settings_empty = settings_repo::get_all_settings(&conn).expect("settings empty");
        assert_eq!(settings_empty.active_project_id, None);
    }

    #[test]
    fn project_validation_rejects_empty_long_name_and_long_context() {
        let mut conn = open_test_db();

        assert!(create_project(&mut conn, "   ", "#F59E0B").is_err());
        assert!(create_project(&mut conn, &"a".repeat(81), "#F59E0B").is_err());
        assert!(create_project(&mut conn, "Valid", "not-a-color").is_err());

        let created = create_project(&mut conn, "  Trimmed Name  ", "#10B981").expect("create");
        assert_eq!(created.name, "Trimmed Name");

        assert!(update_project_context(&mut conn, &created.id, &"x".repeat(501)).is_err());

        let updated =
            update_project_context(&mut conn, &created.id, "src/lib.rs:42").expect("valid context");
        assert_eq!(updated.context_note, "src/lib.rs:42");
    }

    #[test]
    fn set_active_project_updates_atomically_and_rejects_missing_project() {
        let mut conn = open_test_db();

        let p1 = create_project(&mut conn, "Alpha", "#F59E0B").expect("create p1");
        let p2 = create_project(&mut conn, "Beta", "#38BDF8").expect("create p2");
        let task = tasks_repo::create_task(&mut conn, &p2.id, "Ship v3").expect("create task");

        let detail = set_active_project(&mut conn, &p2.id).expect("set p2 active");
        assert_eq!(detail.project.id, p2.id);
        assert_eq!(detail.tasks.len(), 1);
        assert_eq!(detail.tasks[0].id, task.id);

        let settings = settings_repo::get_all_settings(&conn).expect("read settings");
        assert_eq!(settings.active_project_id.as_deref(), Some(p2.id.as_str()));

        // Setting a nonexistent project must return NotFound and leave active_project_id untouched.
        let err = set_active_project(&mut conn, "missing-project-id")
            .expect_err("nonexistent project must fail");
        assert!(
            matches!(err, AppError::NotFound(_)),
            "expected AppError::NotFound, got: {err:?}"
        );

        let settings_after = settings_repo::get_all_settings(&conn).expect("read settings after");
        assert_eq!(
            settings_after.active_project_id.as_deref(),
            Some(p2.id.as_str()),
            "active_project_id must remain unchanged after failed set_active_project"
        );
        assert_ne!(p1.id, p2.id);
    }

    #[test]
    fn workspace_path_binding_and_case_insensitive_ancestor_lookup() {
        let mut conn = open_test_db();
        let root_proj = create_project(&mut conn, "Root Workspace", "#F59E0B").expect("root");
        let sub_proj = create_project(&mut conn, "TaskHUD", "#38BDF8").expect("sub");

        let bound_root = set_project_workspace_path(&mut conn, &root_proj.id, Some("D:/Projects/"))
            .expect("bind root");
        assert_eq!(bound_root.workspace_path.as_deref(), Some(r"D:\Projects"));

        let bound_sub =
            set_project_workspace_path(&mut conn, &sub_proj.id, Some(r"D:\Projects\TaskHUD\"))
                .expect("bind sub");
        assert_eq!(
            bound_sub.workspace_path.as_deref(),
            Some(r"D:\Projects\TaskHUD")
        );

        // Duplicate binding to a different project must fail.
        assert!(matches!(
            set_project_workspace_path(&mut conn, &root_proj.id, Some(r"d:\projects\taskhud")),
            Err(AppError::ValidationError(_))
        ));

        // Case-insensitive exact match.
        let exact = find_project_by_workspace_path(&conn, "d:/projects/taskhud")
            .expect("exact lookup")
            .expect("found exact");
        assert_eq!(exact.id, sub_proj.id);

        // Longest ancestor match wins over shallower ancestor.
        let nested =
            find_project_by_workspace_path(&conn, r"D:\Projects\TASKHUD\crates\taskhud-core\src")
                .expect("nested lookup")
                .expect("found nested");
        assert_eq!(nested.id, sub_proj.id);

        // Sibling prefix (`TaskHUD-Extra`) must NOT match `TaskHUD`, falls back to `D:\Projects`.
        let sibling = find_project_by_workspace_path(&conn, r"D:\Projects\TaskHUD-Extra")
            .expect("sibling lookup")
            .expect("falls back to parent");
        assert_eq!(sibling.id, root_proj.id);

        // Completely unrelated path returns None (never mutates DB).
        assert!(find_project_by_workspace_path(&conn, r"C:\Unrelated\Repo")
            .expect("unrelated lookup")
            .is_none());

        // Clearing workspace_path unbinds cleanly.
        let cleared = set_project_workspace_path(&mut conn, &sub_proj.id, None).expect("clear");
        assert_eq!(cleared.workspace_path, None);
    }
}
