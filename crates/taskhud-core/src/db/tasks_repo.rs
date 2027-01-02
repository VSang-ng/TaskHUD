use std::collections::HashSet;

use rusqlite::{params, Connection, OptionalExtension, Row, TransactionBehavior};
use uuid::Uuid;

use crate::db::{activity_repo, now_ms, projects_repo};
use crate::error::{AppError, AppResult};
use crate::models::dto::{ProjectDetailUpdateDto, TaskDto, TASK_DESCRIPTION_MAX_CHARS};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SubtaskInput {
    pub title: String,
    pub description: Option<String>,
}

const MAX_TASK_TITLE_CHARS: usize = 240;

pub fn validate_task_title(title: &str) -> AppResult<String> {
    let trimmed = title.trim();
    let len = trimmed.chars().count();
    if len == 0 {
        return Err(AppError::ValidationError(
            "Task title cannot be empty".to_string(),
        ));
    }
    if len > MAX_TASK_TITLE_CHARS {
        return Err(AppError::ValidationError(format!(
            "Task title cannot exceed {MAX_TASK_TITLE_CHARS} characters"
        )));
    }
    Ok(trimmed.to_string())
}

pub fn validate_task_description(description: &str) -> AppResult<String> {
    let normalized = description.replace("\r\n", "\n");
    if normalized.chars().count() > TASK_DESCRIPTION_MAX_CHARS {
        return Err(AppError::ValidationError(format!(
            "Task description cannot exceed {TASK_DESCRIPTION_MAX_CHARS} characters"
        )));
    }
    Ok(normalized)
}

fn row_to_task(row: &Row<'_>) -> rusqlite::Result<TaskDto> {
    Ok(TaskDto {
        id: row.get(0)?,
        project_id: row.get(1)?,
        parent_task_id: row.get(2)?,
        title: row.get(3)?,
        description: row.get(4)?,
        is_done: row.get::<_, i64>(5)? != 0,
        is_pinned_next: row.get::<_, i64>(6)? != 0,
        sort_order: row.get(7)?,
        created_at: row.get(8)?,
        updated_at: row.get(9)?,
        completed_at: row.get(10)?,
    })
}

/// Fetches a single task by ID, returning `Ok(None)` if it does not exist.
pub fn get_task_by_id(conn: &Connection, id: &str) -> AppResult<Option<TaskDto>> {
    conn.query_row(
        "SELECT id, project_id, parent_task_id, title, description, is_done, is_pinned_next, sort_order,
                created_at, updated_at, completed_at
         FROM tasks
         WHERE id = ?1",
        params![id],
        row_to_task,
    )
    .optional()
    .map_err(AppError::from)
}

/// Returns the single Next Action for a project (`is_pinned_next DESC, sort_order ASC, created_at ASC`).
///
/// Strictly considers open **root** tasks (`parent_task_id IS NULL`) so subtasks never displace
/// their parent as the project's single Next Action.
pub fn get_next_action(conn: &Connection, project_id: &str) -> AppResult<Option<TaskDto>> {
    conn.query_row(
        "SELECT id, project_id, parent_task_id, title, description, is_done, is_pinned_next, sort_order,
                created_at, updated_at, completed_at
         FROM tasks
         WHERE project_id = ?1 AND is_done = 0 AND parent_task_id IS NULL
         ORDER BY is_pinned_next DESC, sort_order ASC, created_at ASC
         LIMIT 1",
        params![project_id],
        row_to_task,
    )
    .optional()
    .map_err(AppError::from)
}

/// Lists all tasks for a project: open tasks first (pinned -> sort_order -> created_at),
/// followed by completed tasks (most recently completed first).
pub fn list_tasks_for_project(conn: &Connection, project_id: &str) -> AppResult<Vec<TaskDto>> {
    let mut stmt = conn.prepare(
        "SELECT id, project_id, parent_task_id, title, description, is_done, is_pinned_next, sort_order,
                created_at, updated_at, completed_at
         FROM tasks
         WHERE project_id = ?1
         ORDER BY
             is_done ASC,
             CASE WHEN is_done = 0 THEN is_pinned_next ELSE 0 END DESC,
             CASE WHEN is_done = 0 THEN sort_order ELSE 0 END ASC,
             CASE WHEN is_done = 0 THEN created_at ELSE 0 END ASC,
             CASE WHEN is_done = 1 THEN COALESCE(completed_at, updated_at) ELSE 0 END DESC",
    )?;

    let rows = stmt.query_map(params![project_id], row_to_task)?;
    let mut tasks = Vec::new();
    for row in rows {
        tasks.push(row?);
    }
    Ok(tasks)
}

/// Lists direct subtasks of `parent_task_id`, ordered by open-first then `sort_order ASC, created_at ASC`.
pub fn list_subtasks_for_parent(
    conn: &Connection,
    parent_task_id: &str,
) -> AppResult<Vec<TaskDto>> {
    let mut stmt = conn.prepare(
        "SELECT id, project_id, parent_task_id, title, description, is_done, is_pinned_next, sort_order,
                created_at, updated_at, completed_at
         FROM tasks
         WHERE parent_task_id = ?1
         ORDER BY is_done ASC, sort_order ASC, created_at ASC",
    )?;
    let rows = stmt.query_map(params![parent_task_id], row_to_task)?;
    let mut subtasks = Vec::new();
    for row in rows {
        subtasks.push(row?);
    }
    Ok(subtasks)
}

pub fn create_task(conn: &mut Connection, project_id: &str, title: &str) -> AppResult<TaskDto> {
    create_task_with_parent_options(conn, project_id, title, None, false, None)
}

pub fn create_task_with_description(
    conn: &mut Connection,
    project_id: &str,
    title: &str,
    description: &str,
) -> AppResult<TaskDto> {
    create_task_with_parent_options(conn, project_id, title, Some(description), false, None)
}

/// Atomically creates a new open root task in `project_id`, optionally pinning it as the project's
/// Next Action (unpinning any previously pinned open task in the same `IMMEDIATE` transaction).
pub fn create_task_with_options(
    conn: &mut Connection,
    project_id: &str,
    title: &str,
    description: Option<&str>,
    pin_as_next: bool,
) -> AppResult<TaskDto> {
    create_task_with_parent_options(conn, project_id, title, description, pin_as_next, None)
}

/// Atomically creates a root task or 1-level subtask in `project_id`.
///
/// Enforces:
/// - Subtasks MUST reference an existing root task (`parent.parent_task_id IS NULL`) in the same project.
/// - Subtasks MUST NEVER be pinned (`pin_as_next == true` is rejected when `parent_task_id.is_some()`).
pub fn create_task_with_parent_options(
    conn: &mut Connection,
    project_id: &str,
    title: &str,
    description: Option<&str>,
    pin_as_next: bool,
    parent_task_id: Option<&str>,
) -> AppResult<TaskDto> {
    let valid_title = validate_task_title(title)?;
    let valid_description = validate_task_description(description.unwrap_or(""))?;
    let trimmed_parent = parent_task_id.map(str::trim).filter(|s| !s.is_empty());

    if trimmed_parent.is_some() && pin_as_next {
        return Err(AppError::ValidationError(
            "Subtasks cannot be pinned as Next Action".to_string(),
        ));
    }

    let id = Uuid::new_v4().to_string();
    let now = now_ms();

    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;

    let project_exists = tx
        .query_row(
            "SELECT 1 FROM projects WHERE id = ?1",
            params![project_id],
            |row| row.get::<_, i64>(0),
        )
        .optional()?
        .is_some();

    if !project_exists {
        return Err(AppError::NotFound(format!(
            "Project '{project_id}' not found"
        )));
    }

    let resolved_parent_id = if let Some(pid) = trimmed_parent {
        let parent_row: Option<(String, Option<String>)> = tx
            .query_row(
                "SELECT project_id, parent_task_id FROM tasks WHERE id = ?1",
                params![pid],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()?;
        let Some((parent_proj, parent_of_parent)) = parent_row else {
            return Err(AppError::NotFound(format!("Parent task '{pid}' not found")));
        };
        if parent_proj != project_id {
            return Err(AppError::ValidationError(format!(
                "Parent task '{pid}' belongs to project '{parent_proj}', not '{project_id}'"
            )));
        }
        if parent_of_parent.is_some() {
            return Err(AppError::ValidationError(
                "Maximum 1-level subtask depth exceeded: cannot add a subtask under another subtask"
                    .to_string(),
            ));
        }
        Some(pid.to_string())
    } else {
        None
    };

    let sort_order: i64 = if let Some(ref pid) = resolved_parent_id {
        tx.query_row(
            "SELECT COALESCE(MAX(sort_order), 0) + 100
             FROM tasks
             WHERE parent_task_id = ?1",
            params![pid],
            |row| row.get(0),
        )?
    } else {
        tx.query_row(
            "SELECT COALESCE(MAX(sort_order), 0) + 100
             FROM tasks
             WHERE project_id = ?1 AND is_done = 0 AND parent_task_id IS NULL",
            params![project_id],
            |row| row.get(0),
        )?
    };

    if pin_as_next {
        tx.execute(
            "UPDATE tasks
             SET is_pinned_next = 0, updated_at = ?2
             WHERE project_id = ?1 AND is_done = 0 AND is_pinned_next = 1",
            params![project_id, now],
        )?;
    }

    let pinned_flag: i64 = if pin_as_next { 1 } else { 0 };

    tx.execute(
        "INSERT INTO tasks (id, project_id, parent_task_id, title, description, is_done, is_pinned_next, sort_order, created_at, updated_at, completed_at)
         VALUES (?1, ?2, ?3, ?4, ?5, 0, ?6, ?7, ?8, ?8, NULL)",
        params![
            id,
            project_id,
            resolved_parent_id,
            valid_title,
            valid_description,
            pinned_flag,
            sort_order,
            now
        ],
    )?;

    tx.execute(
        "UPDATE projects SET updated_at = ?1 WHERE id = ?2",
        params![now, project_id],
    )?;

    tx.commit()?;

    Ok(TaskDto {
        id,
        project_id: project_id.to_string(),
        parent_task_id: resolved_parent_id,
        title: valid_title,
        description: valid_description,
        is_done: false,
        is_pinned_next: pin_as_next,
        sort_order,
        created_at: now,
        updated_at: now,
        completed_at: None,
    })
}

/// Atomically breaks down an existing root task into 1-level subtasks inside a single
/// `TransactionBehavior::Immediate` transaction (rolling back cleanly on any validation error)
/// and records a `task_broken_down` activity log entry.
pub fn break_down_task(
    conn: &mut Connection,
    parent_task_id: &str,
    items: &[SubtaskInput],
    source: Option<&str>,
) -> AppResult<Vec<TaskDto>> {
    let pid = parent_task_id.trim();
    if pid.is_empty() {
        return Err(AppError::ValidationError(
            "Parent task ID cannot be empty".to_string(),
        ));
    }
    if items.is_empty() {
        return Err(AppError::ValidationError(
            "At least one subtask is required for break_down_task".to_string(),
        ));
    }

    // Pre-validate every item before acquiring a write lock.
    let mut validated_items: Vec<(String, String)> = Vec::with_capacity(items.len());
    for item in items {
        let valid_title = validate_task_title(&item.title)?;
        let valid_desc = validate_task_description(item.description.as_deref().unwrap_or(""))?;
        validated_items.push((valid_title, valid_desc));
    }

    let now = now_ms();
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;

    let parent_row: Option<(String, Option<String>, String)> = tx
        .query_row(
            "SELECT project_id, parent_task_id, title FROM tasks WHERE id = ?1",
            params![pid],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .optional()?;

    let Some((project_id, parent_of_parent, parent_title)) = parent_row else {
        return Err(AppError::NotFound(format!("Parent task '{pid}' not found")));
    };

    if parent_of_parent.is_some() {
        return Err(AppError::ValidationError(
            "Maximum 1-level subtask depth exceeded: cannot break down a subtask".to_string(),
        ));
    }

    let mut next_sort_order: i64 = tx.query_row(
        "SELECT COALESCE(MAX(sort_order), 0) + 100 FROM tasks WHERE parent_task_id = ?1",
        params![pid],
        |row| row.get(0),
    )?;

    let mut created = Vec::with_capacity(validated_items.len());
    for (idx, (title, description)) in validated_items.into_iter().enumerate() {
        let id = Uuid::new_v4().to_string();
        let ts = now + idx as i64;
        let sort_order = next_sort_order;
        next_sort_order = next_sort_order.saturating_add(100);

        tx.execute(
            "INSERT INTO tasks (id, project_id, parent_task_id, title, description, is_done, is_pinned_next, sort_order, created_at, updated_at, completed_at)
             VALUES (?1, ?2, ?3, ?4, ?5, 0, 0, ?6, ?7, ?7, NULL)",
            params![id, project_id, pid, title, description, sort_order, ts],
        )?;

        created.push(TaskDto {
            id,
            project_id: project_id.clone(),
            parent_task_id: Some(pid.to_string()),
            title,
            description,
            is_done: false,
            is_pinned_next: false,
            sort_order,
            created_at: ts,
            updated_at: ts,
            completed_at: None,
        });
    }

    let activity_source = source
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(activity_repo::DEFAULT_ACTIVITY_SOURCE);
    let summary = format!(
        "Broke down '{}' into {} subtask(s)",
        parent_title,
        created.len()
    );
    activity_repo::record_activity_tx(
        &tx,
        &project_id,
        Some(pid),
        "task_broken_down",
        activity_source,
        &summary,
        now,
    )?;

    tx.execute(
        "UPDATE projects SET updated_at = ?1 WHERE id = ?2",
        params![now, project_id],
    )?;

    tx.commit()?;
    Ok(created)
}

pub fn update_task_title(conn: &mut Connection, id: &str, title: &str) -> AppResult<TaskDto> {
    update_task_details(conn, id, Some(title), None)
}

pub fn update_task_details(
    conn: &mut Connection,
    id: &str,
    title: Option<&str>,
    description: Option<&str>,
) -> AppResult<TaskDto> {
    let valid_title = match title {
        Some(raw) => Some(validate_task_title(raw)?),
        None => None,
    };
    let valid_description = match description {
        Some(raw) => Some(validate_task_description(raw)?),
        None => None,
    };

    let now = now_ms();
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;

    let existing: Option<(String, String, String)> = tx
        .query_row(
            "SELECT title, description, project_id FROM tasks WHERE id = ?1",
            params![id],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .optional()?;

    let Some((cur_title, cur_description, project_id)) = existing else {
        return Err(AppError::NotFound(format!("Task '{id}' not found")));
    };

    let next_title = valid_title.unwrap_or(cur_title);
    let next_description = valid_description.unwrap_or(cur_description);

    tx.execute(
        "UPDATE tasks SET title = ?1, description = ?2, updated_at = ?3 WHERE id = ?4",
        params![next_title, next_description, now, id],
    )?;

    let task = tx.query_row(
        "SELECT id, project_id, parent_task_id, title, description, is_done, is_pinned_next, sort_order,
                created_at, updated_at, completed_at
         FROM tasks
         WHERE id = ?1",
        params![id],
        row_to_task,
    )?;

    tx.execute(
        "UPDATE projects SET updated_at = ?1 WHERE id = ?2",
        params![now, project_id],
    )?;

    tx.commit()?;
    Ok(task)
}

/// Atomically pins an open task as Next Action, unpinning any previously pinned task
/// in the same project to uphold `idx_one_pinned_next_per_project`.
pub fn pin_task_as_next(conn: &mut Connection, id: &str) -> AppResult<Vec<TaskDto>> {
    let now = now_ms();
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;

    let target: Option<(String, i64, Option<String>)> = tx
        .query_row(
            "SELECT project_id, is_done, parent_task_id FROM tasks WHERE id = ?1",
            params![id],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .optional()?;

    let Some((project_id, is_done, parent_task_id)) = target else {
        return Err(AppError::NotFound(format!("Task '{id}' not found")));
    };

    if parent_task_id.is_some() {
        return Err(AppError::ValidationError(
            "Cannot pin a subtask as Next Action".to_string(),
        ));
    }

    if is_done != 0 {
        return Err(AppError::ValidationError(
            "Cannot pin a completed task as Next Action".to_string(),
        ));
    }

    tx.execute(
        "UPDATE tasks
         SET is_pinned_next = 0, updated_at = ?2
         WHERE project_id = ?1 AND is_pinned_next = 1",
        params![project_id, now],
    )?;

    tx.execute(
        "UPDATE tasks
         SET is_pinned_next = 1, updated_at = ?2
         WHERE id = ?1",
        params![id, now],
    )?;

    tx.execute(
        "UPDATE projects SET updated_at = ?1 WHERE id = ?2",
        params![now, project_id],
    )?;

    tx.commit()?;
    list_tasks_for_project(conn, &project_id)
}

/// Atomically toggles a task's completion status.
/// - `false -> true`: clears `is_pinned_next`, sets `completed_at = now_ms`, returns `previous_was_pinned`.
///   When completing a subtask (`parent_task_id IS NOT NULL`) and **zero open subtasks remain** under
///   an open parent, automatically completes the parent in the same transaction, records a
///   `parent_auto_completed` activity log entry, and returns `auto_completed_parent_id` +
///   `parent_previous_was_pinned`.
/// - `true -> false`: clears `completed_at`; when `restore_pinned == true`, clears any other pinned task
///   in the project and restores `is_pinned_next = 1` on this root task (rejected for subtasks).
pub fn toggle_task_done(
    conn: &mut Connection,
    id: &str,
    is_done: bool,
    restore_pinned: bool,
) -> AppResult<ProjectDetailUpdateDto> {
    toggle_task_done_with_source(conn, id, is_done, restore_pinned, None)
}

/// Like [`toggle_task_done`], allowing callers (MCP/CLI) to pass an explicit activity `source`
/// for `parent_auto_completed` attribution.
pub fn toggle_task_done_with_source(
    conn: &mut Connection,
    id: &str,
    is_done: bool,
    restore_pinned: bool,
    source: Option<&str>,
) -> AppResult<ProjectDetailUpdateDto> {
    let now = now_ms();
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;

    let existing: Option<(String, Option<String>, i64, i64)> = tx
        .query_row(
            "SELECT project_id, parent_task_id, is_done, is_pinned_next FROM tasks WHERE id = ?1",
            params![id],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
        )
        .optional()?;

    let Some((project_id, parent_task_id, cur_done, cur_pinned)) = existing else {
        return Err(AppError::NotFound(format!("Task '{id}' not found")));
    };

    if !is_done && restore_pinned && parent_task_id.is_some() {
        return Err(AppError::ValidationError(
            "Cannot restore pinned state on a subtask".to_string(),
        ));
    }

    let previous_was_pinned = cur_pinned != 0;

    // Idempotency guard: avoid mutating completed_at/updated_at when retrying a no-op transition.
    if (is_done && cur_done != 0)
        || (!is_done && cur_done == 0 && (!restore_pinned || cur_pinned != 0))
    {
        let project = projects_repo::get_project_summary(&tx, &project_id)?;
        let tasks = list_tasks_for_project(&tx, &project_id)?;
        tx.commit()?;

        return Ok(ProjectDetailUpdateDto {
            project,
            tasks,
            previous_was_pinned,
            auto_completed_parent_id: None,
            parent_previous_was_pinned: false,
        });
    }

    let mut auto_completed_parent_id: Option<String> = None;
    let mut parent_previous_was_pinned = false;

    if is_done {
        tx.execute(
            "UPDATE tasks
             SET is_done = 1,
                 is_pinned_next = 0,
                 completed_at = ?2,
                 updated_at = ?2
             WHERE id = ?1",
            params![id, now],
        )?;

        // Subtask -> Parent auto-complete when the last open subtask finishes.
        if let Some(ref pid) = parent_task_id {
            let remaining_open: i64 = tx.query_row(
                "SELECT COUNT(*) FROM tasks WHERE parent_task_id = ?1 AND is_done = 0",
                params![pid],
                |row| row.get(0),
            )?;

            if remaining_open == 0 {
                let parent_state: Option<(i64, i64, String)> = tx
                    .query_row(
                        "SELECT is_done, is_pinned_next, title FROM tasks WHERE id = ?1",
                        params![pid],
                        |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
                    )
                    .optional()?;

                if let Some((parent_done, parent_pinned, parent_title)) = parent_state {
                    if parent_done == 0 {
                        parent_previous_was_pinned = parent_pinned != 0;
                        tx.execute(
                            "UPDATE tasks
                             SET is_done = 1,
                                 is_pinned_next = 0,
                                 completed_at = ?2,
                                 updated_at = ?2
                             WHERE id = ?1",
                            params![pid, now],
                        )?;

                        let activity_source = source
                            .map(str::trim)
                            .filter(|s| !s.is_empty())
                            .unwrap_or(activity_repo::DEFAULT_ACTIVITY_SOURCE);
                        let summary = format!(
                            "Auto-completed parent '{}' after finishing last subtask",
                            parent_title
                        );
                        activity_repo::record_activity_tx(
                            &tx,
                            &project_id,
                            Some(pid),
                            "parent_auto_completed",
                            activity_source,
                            &summary,
                            now,
                        )?;
                        auto_completed_parent_id = Some(pid.clone());
                    }
                }
            }
        }
    } else if restore_pinned {
        tx.execute(
            "UPDATE tasks
             SET is_pinned_next = 0, updated_at = ?2
             WHERE project_id = ?1 AND is_pinned_next = 1",
            params![project_id, now],
        )?;
        tx.execute(
            "UPDATE tasks
             SET is_done = 0,
                 is_pinned_next = 1,
                 completed_at = NULL,
                 updated_at = ?2
             WHERE id = ?1",
            params![id, now],
        )?;
    } else {
        tx.execute(
            "UPDATE tasks
             SET is_done = 0,
                 is_pinned_next = 0,
                 completed_at = NULL,
                 updated_at = ?2
             WHERE id = ?1",
            params![id, now],
        )?;
    }

    tx.execute(
        "UPDATE projects SET updated_at = ?1 WHERE id = ?2",
        params![now, project_id],
    )?;

    tx.commit()?;

    let project = projects_repo::get_project_summary(conn, &project_id)?;
    let tasks = list_tasks_for_project(conn, &project_id)?;

    Ok(ProjectDetailUpdateDto {
        project,
        tasks,
        previous_was_pinned,
        auto_completed_parent_id,
        parent_previous_was_pinned,
    })
}

/// Atomically undoes a subtask completion that triggered parent auto-complete (4s Undo):
/// reopens both `subtask_id` and `auto_completed_parent_id`, restoring the parent's
/// `is_pinned_next = 1` flag when `parent_previous_was_pinned == true`, inside one `IMMEDIATE` tx.
pub fn undo_subtask_auto_complete(
    conn: &mut Connection,
    subtask_id: &str,
    auto_completed_parent_id: &str,
    parent_previous_was_pinned: bool,
) -> AppResult<ProjectDetailUpdateDto> {
    let now = now_ms();
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;

    let sub_row: Option<(String, Option<String>)> = tx
        .query_row(
            "SELECT project_id, parent_task_id FROM tasks WHERE id = ?1",
            params![subtask_id],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()?;
    let Some((project_id, actual_parent)) = sub_row else {
        return Err(AppError::NotFound(format!(
            "Subtask '{subtask_id}' not found"
        )));
    };
    if actual_parent.as_deref() != Some(auto_completed_parent_id) {
        return Err(AppError::ValidationError(format!(
            "Task '{subtask_id}' is not a direct subtask of '{auto_completed_parent_id}'"
        )));
    }

    let parent_exists = tx
        .query_row(
            "SELECT 1 FROM tasks WHERE id = ?1 AND project_id = ?2 AND parent_task_id IS NULL",
            params![auto_completed_parent_id, project_id],
            |row| row.get::<_, i64>(0),
        )
        .optional()?
        .is_some();
    if !parent_exists {
        return Err(AppError::NotFound(format!(
            "Parent task '{auto_completed_parent_id}' not found"
        )));
    }

    // Reopen child subtask (never pinned).
    tx.execute(
        "UPDATE tasks
         SET is_done = 0, is_pinned_next = 0, completed_at = NULL, updated_at = ?2
         WHERE id = ?1",
        params![subtask_id, now],
    )?;

    // Reopen parent and restore pin state if requested.
    if parent_previous_was_pinned {
        tx.execute(
            "UPDATE tasks
             SET is_pinned_next = 0, updated_at = ?2
             WHERE project_id = ?1 AND is_pinned_next = 1",
            params![project_id, now],
        )?;
        tx.execute(
            "UPDATE tasks
             SET is_done = 0, is_pinned_next = 1, completed_at = NULL, updated_at = ?2
             WHERE id = ?1",
            params![auto_completed_parent_id, now],
        )?;
    } else {
        tx.execute(
            "UPDATE tasks
             SET is_done = 0, is_pinned_next = 0, completed_at = NULL, updated_at = ?2
             WHERE id = ?1",
            params![auto_completed_parent_id, now],
        )?;
    }

    tx.execute(
        "UPDATE projects SET updated_at = ?1 WHERE id = ?2",
        params![now, project_id],
    )?;

    tx.commit()?;

    let project = projects_repo::get_project_summary(conn, &project_id)?;
    let tasks = list_tasks_for_project(conn, &project_id)?;
    Ok(ProjectDetailUpdateDto {
        project,
        tasks,
        previous_was_pinned: false,
        auto_completed_parent_id: None,
        parent_previous_was_pinned: false,
    })
}

pub fn delete_task(conn: &mut Connection, id: &str) -> AppResult<Vec<TaskDto>> {
    let now = now_ms();
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;

    let project_id: Option<String> = tx
        .query_row(
            "SELECT project_id FROM tasks WHERE id = ?1",
            params![id],
            |row| row.get(0),
        )
        .optional()?;

    let Some(project_id) = project_id else {
        return Err(AppError::NotFound(format!("Task '{id}' not found")));
    };

    tx.execute("DELETE FROM tasks WHERE id = ?1", params![id])?;

    tx.execute(
        "UPDATE projects SET updated_at = ?1 WHERE id = ?2",
        params![now, project_id],
    )?;

    tx.commit()?;
    list_tasks_for_project(conn, &project_id)
}

/// Reorders open tasks within `project_id` in a single transaction, setting `sort_order = index * 100`.
/// Any open tasks belonging to `project_id` not present in `ordered_ids` are preserved in their
/// existing relative order right after the explicitly ordered items.
pub fn reorder_tasks(
    conn: &mut Connection,
    project_id: &str,
    ordered_ids: &[String],
) -> AppResult<Vec<TaskDto>> {
    let mut seen = HashSet::with_capacity(ordered_ids.len());
    for id in ordered_ids {
        if !seen.insert(id.as_str()) {
            return Err(AppError::ValidationError(format!(
                "Duplicate task id '{id}' in reorder list"
            )));
        }
    }

    let now = now_ms();
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;

    let project_exists = tx
        .query_row(
            "SELECT 1 FROM projects WHERE id = ?1",
            params![project_id],
            |row| row.get::<_, i64>(0),
        )
        .optional()?
        .is_some();

    if !project_exists {
        return Err(AppError::NotFound(format!(
            "Project '{project_id}' not found"
        )));
    }

    let mut next_index: i64 = 0;
    {
        let mut update_stmt = tx.prepare(
            "UPDATE tasks
             SET sort_order = ?1, updated_at = ?2
             WHERE id = ?3 AND project_id = ?4 AND is_done = 0",
        )?;

        for task_id in ordered_ids {
            let sort_order = next_index * 100;
            let affected = update_stmt.execute(params![sort_order, now, task_id, project_id])?;
            if affected > 0 {
                next_index += 1;
            }
        }
    }

    // Preserve relative order of any remaining open tasks not included in `ordered_ids`.
    let remaining_ids: Vec<String> = {
        let mut stmt = tx.prepare(
            "SELECT id FROM tasks
             WHERE project_id = ?1 AND is_done = 0
             ORDER BY sort_order ASC, created_at ASC",
        )?;
        let rows = stmt.query_map(params![project_id], |row| row.get::<_, String>(0))?;
        let mut ids = Vec::new();
        for row in rows {
            let id = row?;
            if !seen.contains(&id.as_str()) {
                ids.push(id);
            }
        }
        ids
    };

    if !remaining_ids.is_empty() {
        let mut update_stmt = tx.prepare(
            "UPDATE tasks
             SET sort_order = ?1, updated_at = ?2
             WHERE id = ?3 AND project_id = ?4 AND is_done = 0",
        )?;
        for task_id in remaining_ids {
            let sort_order = next_index * 100;
            update_stmt.execute(params![sort_order, now, task_id, project_id])?;
            next_index += 1;
        }
    }

    tx.execute(
        "UPDATE projects SET updated_at = ?1 WHERE id = ?2",
        params![now, project_id],
    )?;

    tx.commit()?;
    list_tasks_for_project(conn, project_id)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::open_test_db;

    #[test]
    fn pin_task_as_next_atomically_swaps_pinned_flag() {
        let mut conn = open_test_db();
        let project = projects_repo::create_project(&mut conn, "Core", "#F59E0B").expect("project");

        let t1 = create_task(&mut conn, &project.id, "First").expect("t1");
        let t2 = create_task(&mut conn, &project.id, "Second").expect("t2");
        let t3 = create_task(&mut conn, &project.id, "Third").expect("t3");

        // Pin t2 -> t2 becomes Next Action.
        let after_pin_t2 = pin_task_as_next(&mut conn, &t2.id).expect("pin t2");
        assert_eq!(after_pin_t2[0].id, t2.id);
        assert!(after_pin_t2[0].is_pinned_next);
        assert_eq!(after_pin_t2.iter().filter(|t| t.is_pinned_next).count(), 1);

        // Pin t3 -> atomically unpins t2 and pins t3.
        let after_pin_t3 = pin_task_as_next(&mut conn, &t3.id).expect("pin t3");
        assert_eq!(after_pin_t3[0].id, t3.id);
        assert!(after_pin_t3[0].is_pinned_next);
        assert!(
            !after_pin_t3
                .iter()
                .find(|t| t.id == t2.id)
                .expect("find t2")
                .is_pinned_next
        );
        assert_eq!(after_pin_t3.iter().filter(|t| t.is_pinned_next).count(), 1);

        // Completing t1 and trying to pin a completed task must return ValidationError.
        toggle_task_done(&mut conn, &t1.id, true, false).expect("complete t1");
        let pin_done_err = pin_task_as_next(&mut conn, &t1.id);
        assert!(matches!(pin_done_err, Err(AppError::ValidationError(_))));
    }

    #[test]
    fn toggle_task_done_auto_promotes_next_and_undo_restores_pinned() {
        let mut conn = open_test_db();
        let project = projects_repo::create_project(&mut conn, "HUD", "#10B981").expect("project");

        let t1 = create_task(&mut conn, &project.id, "Top #1").expect("t1");
        let t2 = create_task(&mut conn, &project.id, "Pinned Special").expect("t2");
        let t3 = create_task(&mut conn, &project.id, "Up Next #3").expect("t3");

        pin_task_as_next(&mut conn, &t2.id).expect("pin t2");

        // Complete pinned t2 -> auto-promotes t1 (Top #1 by sort_order) and reports previous_was_pinned = true.
        let done_res = toggle_task_done(&mut conn, &t2.id, true, false).expect("complete t2");
        assert!(done_res.previous_was_pinned);
        assert_eq!(
            done_res.project.next_action.as_ref().map(|t| t.id.as_str()),
            Some(t1.id.as_str())
        );
        assert_eq!(done_res.project.open_task_count, 2);
        assert_eq!(done_res.project.done_task_count, 1);

        let completed_t2 = done_res
            .tasks
            .iter()
            .find(|t| t.id == t2.id)
            .expect("find t2");
        assert!(completed_t2.is_done);
        assert!(!completed_t2.is_pinned_next);
        assert!(completed_t2.completed_at.is_some());

        // Suppose user pinned t3 before hitting Undo within 4s.
        pin_task_as_next(&mut conn, &t3.id).expect("pin t3 before undo");

        // Undo t2 with restore_pinned = true -> safely unpins t3 and restores t2 as pinned Next Action!
        let undo_res = toggle_task_done(&mut conn, &t2.id, false, true).expect("undo t2");
        assert_eq!(
            undo_res.project.next_action.as_ref().map(|t| t.id.as_str()),
            Some(t2.id.as_str())
        );
        let restored_t2 = undo_res
            .tasks
            .iter()
            .find(|t| t.id == t2.id)
            .expect("find restored t2");
        assert!(!restored_t2.is_done);
        assert!(restored_t2.is_pinned_next);
        assert_eq!(restored_t2.completed_at, None);
        assert_eq!(
            undo_res.tasks.iter().filter(|t| t.is_pinned_next).count(),
            1
        );
    }

    #[test]
    fn reorder_tasks_persists_sort_order_and_updates_auto_next_action() {
        let mut conn = open_test_db();
        let project = projects_repo::create_project(&mut conn, "Queue", "#38BDF8").expect("proj");

        let t1 = create_task(&mut conn, &project.id, "Alpha").expect("t1");
        let t2 = create_task(&mut conn, &project.id, "Beta").expect("t2");
        let t3 = create_task(&mut conn, &project.id, "Gamma").expect("t3");

        let reordered = reorder_tasks(
            &mut conn,
            &project.id,
            &[t3.id.clone(), t1.id.clone(), t2.id.clone()],
        )
        .expect("reorder");

        let ids: Vec<&str> = reordered.iter().map(|t| t.id.as_str()).collect();
        assert_eq!(ids, vec![t3.id.as_str(), t1.id.as_str(), t2.id.as_str()]);
        assert_eq!(reordered[0].sort_order, 0);
        assert_eq!(reordered[1].sort_order, 100);
        assert_eq!(reordered[2].sort_order, 200);

        // Reloading from DB preserves exact order and auto Next Action is now t3.
        let reloaded = list_tasks_for_project(&conn, &project.id).expect("reload");
        let reloaded_ids: Vec<&str> = reloaded.iter().map(|t| t.id.as_str()).collect();
        assert_eq!(reloaded_ids, ids);

        let next = get_next_action(&conn, &project.id)
            .expect("next action")
            .expect("has next");
        assert_eq!(next.id, t3.id);
    }

    #[test]
    fn task_title_validation_trims_and_enforces_bounds() {
        let mut conn = open_test_db();
        let project = projects_repo::create_project(&mut conn, "Val", "#A855F7").expect("proj");

        assert!(create_task(&mut conn, &project.id, "   ").is_err());
        assert!(create_task(&mut conn, &project.id, &"x".repeat(241)).is_err());

        let t = create_task(&mut conn, &project.id, "  Fix focus bug  ").expect("create");
        assert_eq!(t.title, "Fix focus bug");

        let updated = update_task_title(&mut conn, &t.id, "  Updated title  ").expect("update");
        assert_eq!(updated.title, "Updated title");
        assert!(update_task_title(&mut conn, &t.id, "").is_err());
    }

    #[test]
    fn task_details_validation_and_persistence() {
        let mut conn = open_test_db();
        let project = projects_repo::create_project(&mut conn, "Details", "#F59E0B").expect("proj");

        let created = create_task_with_description(
            &mut conn,
            &project.id,
            "Build detail editor",
            "Step 1: migrate schema\r\nStep 2: wire IPC",
        )
        .expect("create with description");
        assert_eq!(
            created.description,
            "Step 1: migrate schema\nStep 2: wire IPC"
        );

        // Update only description -> preserves title.
        let desc_only = update_task_details(
            &mut conn,
            &created.id,
            None,
            Some("Updated notes with tiếng Việt"),
        )
        .expect("update description only");
        assert_eq!(desc_only.title, "Build detail editor");
        assert_eq!(desc_only.description, "Updated notes with tiếng Việt");

        // Update both title and description.
        let both = update_task_details(
            &mut conn,
            &created.id,
            Some("  Ship detail drawer  "),
            Some("Final checklist\n- [ ] Verify tests"),
        )
        .expect("update both");
        assert_eq!(both.title, "Ship detail drawer");
        assert_eq!(both.description, "Final checklist\n- [ ] Verify tests");

        // Exact max boundary (4000 chars) succeeds; 4001 fails with ValidationError.
        let exact_max = "a".repeat(TASK_DESCRIPTION_MAX_CHARS);
        let at_limit = update_task_details(&mut conn, &created.id, None, Some(&exact_max))
            .expect("4000 chars allowed");
        assert_eq!(
            at_limit.description.chars().count(),
            TASK_DESCRIPTION_MAX_CHARS
        );

        let over_limit = "a".repeat(TASK_DESCRIPTION_MAX_CHARS + 1);
        assert!(matches!(
            update_task_details(&mut conn, &created.id, None, Some(&over_limit)),
            Err(AppError::ValidationError(_))
        ));
        assert!(matches!(
            update_task_details(&mut conn, &created.id, Some("   "), None),
            Err(AppError::ValidationError(_))
        ));
        assert!(matches!(
            update_task_details(&mut conn, "missing-task-id", None, Some("notes")),
            Err(AppError::NotFound(_))
        ));
    }

    #[test]
    fn create_task_with_options_pins_atomically_and_rolls_back_on_missing_project() {
        let mut conn = open_test_db();
        let project = projects_repo::create_project(&mut conn, "Atomic", "#F59E0B").expect("proj");

        let t1 = create_task_with_options(&mut conn, &project.id, "Initial pinned", None, true)
            .expect("create first pinned task");
        assert!(t1.is_pinned_next);
        assert_eq!(t1.description, "");

        let t2 = create_task_with_options(
            &mut conn,
            &project.id,
            "Urgent replacement",
            Some("Line 1\r\nLine 2"),
            true,
        )
        .expect("create second pinned task");
        assert!(t2.is_pinned_next);
        assert_eq!(t2.description, "Line 1\nLine 2");

        let tasks = list_tasks_for_project(&conn, &project.id).expect("list tasks");
        assert_eq!(tasks.len(), 2);
        assert_eq!(tasks.iter().filter(|t| t.is_pinned_next).count(), 1);
        assert_eq!(tasks[0].id, t2.id);
        assert!(tasks[0].is_pinned_next);
        assert!(
            !tasks
                .iter()
                .find(|t| t.id == t1.id)
                .expect("find t1")
                .is_pinned_next
        );

        let next = get_next_action(&conn, &project.id)
            .expect("next action")
            .expect("some next");
        assert_eq!(next.id, t2.id);

        // Nonexistent project fails cleanly without leaving partial state or mutating existing pins.
        let err =
            create_task_with_options(&mut conn, "nonexistent-project", "Orphan", Some("x"), true);
        assert!(matches!(err, Err(AppError::NotFound(_))));

        let tasks_after = list_tasks_for_project(&conn, &project.id).expect("list tasks after");
        assert_eq!(tasks_after.len(), 2);
        assert_eq!(tasks_after[0].id, t2.id);
        assert!(tasks_after[0].is_pinned_next);
    }

    #[test]
    fn toggle_task_done_is_idempotent_and_preserves_timestamps() {
        let mut conn = open_test_db();
        let project = projects_repo::create_project(&mut conn, "Idem", "#10B981").expect("proj");

        let t1 = create_task(&mut conn, &project.id, "Complete once").expect("t1");
        let t2 = create_task(&mut conn, &project.id, "Stay open").expect("t2");

        let first_done = toggle_task_done(&mut conn, &t1.id, true, false).expect("first complete");
        let done_t1 = first_done
            .tasks
            .iter()
            .find(|t| t.id == t1.id)
            .expect("done t1");
        let orig_completed_at = done_t1.completed_at.expect("completed_at set");
        let orig_task_updated_at = done_t1.updated_at;
        let orig_project_updated_at = first_done.project.updated_at;

        std::thread::sleep(std::time::Duration::from_millis(10));

        // Retrying toggle_task_done(true) is a no-op and preserves original timestamps.
        let second_done =
            toggle_task_done(&mut conn, &t1.id, true, false).expect("second complete");
        let done_t1_again = second_done
            .tasks
            .iter()
            .find(|t| t.id == t1.id)
            .expect("done t1 again");
        assert_eq!(done_t1_again.completed_at, Some(orig_completed_at));
        assert_eq!(done_t1_again.updated_at, orig_task_updated_at);
        assert_eq!(second_done.project.updated_at, orig_project_updated_at);

        // Calling toggle_task_done(false, false) on an already-open task is also a no-op.
        let orig_t2_updated = t2.updated_at;
        std::thread::sleep(std::time::Duration::from_millis(10));
        let reopen_noop =
            toggle_task_done(&mut conn, &t2.id, false, false).expect("reopen already open");
        let t2_after = reopen_noop
            .tasks
            .iter()
            .find(|t| t.id == t2.id)
            .expect("t2 after");
        assert!(!t2_after.is_done);
        assert_eq!(t2_after.updated_at, orig_t2_updated);

        // Calling toggle_task_done(false, true) on an already-open and already-pinned task is a strict no-op.
        pin_task_as_next(&mut conn, &t2.id).expect("pin t2");
        let pinned_t2 = get_task_by_id(&conn, &t2.id)
            .expect("get pinned t2")
            .expect("t2 exists");
        let pinned_proj_updated = projects_repo::get_project_summary(&conn, &project.id)
            .expect("proj after pin")
            .updated_at;
        std::thread::sleep(std::time::Duration::from_millis(10));
        let reopen_pinned_noop =
            toggle_task_done(&mut conn, &t2.id, false, true).expect("reopen already open pinned");
        let t2_pinned_after = reopen_pinned_noop
            .tasks
            .iter()
            .find(|t| t.id == t2.id)
            .expect("t2 pinned after");
        assert!(!t2_pinned_after.is_done);
        assert!(t2_pinned_after.is_pinned_next);
        assert!(reopen_pinned_noop.previous_was_pinned);
        assert_eq!(t2_pinned_after.updated_at, pinned_t2.updated_at);
        assert_eq!(reopen_pinned_noop.project.updated_at, pinned_proj_updated);

        // Retrying toggle_task_done(true) on an already-done subtask is a strict no-op and does not re-log.
        let subs = break_down_task(
            &mut conn,
            &t2.id,
            &[SubtaskInput {
                title: "Only child".to_string(),
                description: None,
            }],
            Some("test"),
        )
        .expect("break down t2");
        let first_sub_done =
            toggle_task_done_with_source(&mut conn, &subs[0].id, true, false, Some("test"))
                .expect("complete subtask");
        assert_eq!(
            first_sub_done.auto_completed_parent_id.as_deref(),
            Some(t2.id.as_str())
        );
        let done_sub = first_sub_done
            .tasks
            .iter()
            .find(|t| t.id == subs[0].id)
            .expect("done sub");
        std::thread::sleep(std::time::Duration::from_millis(10));
        let second_sub_done =
            toggle_task_done_with_source(&mut conn, &subs[0].id, true, false, Some("test"))
                .expect("retry complete subtask");
        assert_eq!(second_sub_done.auto_completed_parent_id, None);
        let done_sub_again = second_sub_done
            .tasks
            .iter()
            .find(|t| t.id == subs[0].id)
            .expect("done sub again");
        assert_eq!(done_sub_again.completed_at, done_sub.completed_at);
        assert_eq!(done_sub_again.updated_at, done_sub.updated_at);
        let auto_logs = activity_repo::list_activity_logs(
            &conn,
            &project.id,
            10,
            Some("parent_auto_completed"),
        )
        .expect("list auto complete logs");
        assert_eq!(auto_logs.len(), 1);
    }

    #[test]
    fn subtasks_enforce_one_level_depth_never_pinned_and_root_next_action() {
        let mut conn = open_test_db();
        let p1 = projects_repo::create_project(&mut conn, "Alpha", "#F59E0B").expect("p1");
        let p2 = projects_repo::create_project(&mut conn, "Beta", "#38BDF8").expect("p2");

        let root = create_task(&mut conn, &p1.id, "Parent epic").expect("root");
        let sub = create_task_with_parent_options(
            &mut conn,
            &p1.id,
            "Child step 1",
            Some("details"),
            false,
            Some(&root.id),
        )
        .expect("create subtask");
        assert_eq!(sub.parent_task_id.as_deref(), Some(root.id.as_str()));
        assert!(!sub.is_pinned_next);

        // Grandchild rejected.
        assert!(matches!(
            create_task_with_parent_options(
                &mut conn,
                &p1.id,
                "Grandchild",
                None,
                false,
                Some(&sub.id)
            ),
            Err(AppError::ValidationError(_))
        ));

        // Cross-project parent rejected.
        assert!(matches!(
            create_task_with_parent_options(
                &mut conn,
                &p2.id,
                "Wrong proj",
                None,
                false,
                Some(&root.id)
            ),
            Err(AppError::ValidationError(_))
        ));

        // Pinning a subtask (on create or via pin_task_as_next) rejected.
        assert!(matches!(
            create_task_with_parent_options(
                &mut conn,
                &p1.id,
                "Pinned sub",
                None,
                true,
                Some(&root.id)
            ),
            Err(AppError::ValidationError(_))
        ));
        assert!(matches!(
            pin_task_as_next(&mut conn, &sub.id),
            Err(AppError::ValidationError(_))
        ));

        // Parent remains Next Action even when root is completed (subtask cannot become Next Action).
        let next = get_next_action(&conn, &p1.id).expect("next").expect("some");
        assert_eq!(next.id, root.id);
    }

    #[test]
    fn break_down_task_is_atomic_and_subtask_auto_completes_parent_with_undo() {
        let mut conn = open_test_db();
        let proj = projects_repo::create_project(&mut conn, "Core", "#10B981").expect("proj");
        let parent =
            create_task_with_options(&mut conn, &proj.id, "Ship v1.6", None, true).expect("parent");
        let other = create_task(&mut conn, &proj.id, "Next epic").expect("other");

        // Invalid second item rolls back entire break_down_task atomically.
        assert!(matches!(
            break_down_task(
                &mut conn,
                &parent.id,
                &[
                    SubtaskInput {
                        title: "Valid step".to_string(),
                        description: None
                    },
                    SubtaskInput {
                        title: "   ".to_string(),
                        description: None
                    }
                ],
                Some("claude-code")
            ),
            Err(AppError::ValidationError(_))
        ));
        assert!(list_subtasks_for_parent(&conn, &parent.id)
            .expect("list")
            .is_empty());

        // Valid atomic break_down_task creates 2 subtasks + activity log.
        let subs = break_down_task(
            &mut conn,
            &parent.id,
            &[
                SubtaskInput {
                    title: "Step 1".to_string(),
                    description: Some("First".to_string()),
                },
                SubtaskInput {
                    title: "Step 2".to_string(),
                    description: None,
                },
            ],
            Some("claude-code"),
        )
        .expect("break_down_task");
        assert_eq!(subs.len(), 2);

        // Completing first subtask leaves parent open.
        let res1 = toggle_task_done_with_source(&mut conn, &subs[0].id, true, false, Some("codex"))
            .expect("done sub 1");
        assert_eq!(res1.auto_completed_parent_id, None);
        assert!(!res1.parent_previous_was_pinned);
        assert_eq!(
            res1.project.next_action.as_ref().map(|t| t.id.as_str()),
            Some(parent.id.as_str())
        );

        // Completing last open subtask auto-completes pinned parent + logs `parent_auto_completed`.
        let res2 = toggle_task_done_with_source(&mut conn, &subs[1].id, true, false, Some("codex"))
            .expect("done sub 2");
        assert_eq!(
            res2.auto_completed_parent_id.as_deref(),
            Some(parent.id.as_str())
        );
        assert!(res2.parent_previous_was_pinned);
        assert_eq!(
            res2.project.next_action.as_ref().map(|t| t.id.as_str()),
            Some(other.id.as_str())
        );
        let parent_done = res2
            .tasks
            .iter()
            .find(|t| t.id == parent.id)
            .expect("parent in tasks");
        assert!(parent_done.is_done);
        assert!(!parent_done.is_pinned_next);

        let logs =
            activity_repo::list_activity_logs(&conn, &proj.id, 10, Some("parent_auto_completed"))
                .expect("logs");
        assert_eq!(logs.len(), 1);
        assert_eq!(logs[0].source, "codex");
        assert_eq!(logs[0].task_id.as_deref(), Some(parent.id.as_str()));

        // Pin `other` before undo to verify atomic undo unpins `other` and restores parent pin.
        pin_task_as_next(&mut conn, &other.id).expect("pin other");
        let undone = undo_subtask_auto_complete(
            &mut conn,
            &subs[1].id,
            &parent.id,
            res2.parent_previous_was_pinned,
        )
        .expect("undo auto complete");
        assert_eq!(
            undone.project.next_action.as_ref().map(|t| t.id.as_str()),
            Some(parent.id.as_str())
        );
        let restored_parent = undone
            .tasks
            .iter()
            .find(|t| t.id == parent.id)
            .expect("restored parent");
        assert!(!restored_parent.is_done);
        assert!(restored_parent.is_pinned_next);
        let restored_sub = undone
            .tasks
            .iter()
            .find(|t| t.id == subs[1].id)
            .expect("restored sub");
        assert!(!restored_sub.is_done);
        assert!(!restored_sub.is_pinned_next);
    }
}
