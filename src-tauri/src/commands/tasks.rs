use rusqlite::Connection;
use serde::Deserialize;
use tauri::{AppHandle, Emitter, State};

use crate::db::tasks_repo::{self, SubtaskInput};
use crate::error::{AppError, AppResult};
use crate::models::dto::{ProjectDetailUpdateDto, TaskDto, EVENT_DATA_CHANGED};
use crate::state::AppState;

const HUD_ACTIVITY_SOURCE: &str = "hud";

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SubtaskInputDto {
    pub title: String,
    #[serde(default)]
    pub description: Option<String>,
}

pub(crate) fn create_subtask_in_db(
    conn: &mut Connection,
    project_id: &str,
    parent_task_id: &str,
    title: &str,
    description: Option<&str>,
) -> AppResult<TaskDto> {
    let trimmed_parent = parent_task_id.trim();
    if trimmed_parent.is_empty() {
        return Err(AppError::ValidationError(
            "Parent task ID cannot be empty".to_string(),
        ));
    }
    tasks_repo::create_task_with_parent_options(
        conn,
        project_id,
        title,
        description,
        false,
        Some(trimmed_parent),
    )
}

pub(crate) fn break_down_task_in_db(
    conn: &mut Connection,
    parent_task_id: &str,
    subtasks: &[SubtaskInputDto],
) -> AppResult<Vec<TaskDto>> {
    let inputs: Vec<SubtaskInput> = subtasks
        .iter()
        .map(|item| SubtaskInput {
            title: item.title.clone(),
            description: item.description.clone(),
        })
        .collect();
    tasks_repo::break_down_task(conn, parent_task_id, &inputs, Some(HUD_ACTIVITY_SOURCE))
}

pub(crate) fn undo_auto_complete_in_db(
    conn: &mut Connection,
    subtask_id: &str,
    auto_completed_parent_id: &str,
    parent_previous_was_pinned: bool,
) -> AppResult<ProjectDetailUpdateDto> {
    tasks_repo::undo_subtask_auto_complete(
        conn,
        subtask_id,
        auto_completed_parent_id,
        parent_previous_was_pinned,
    )
}

#[tauri::command]
pub fn task_create(
    state: State<'_, AppState>,
    project_id: String,
    title: String,
    description: Option<String>,
) -> AppResult<TaskDto> {
    state.with_db(|conn| {
        tasks_repo::create_task_with_description(
            conn,
            &project_id,
            &title,
            description.as_deref().unwrap_or(""),
        )
    })
}

#[tauri::command]
pub fn task_create_subtask(
    app: AppHandle,
    state: State<'_, AppState>,
    project_id: String,
    parent_task_id: String,
    title: String,
    description: Option<String>,
) -> AppResult<TaskDto> {
    let created = state.with_db(|conn| {
        create_subtask_in_db(
            conn,
            &project_id,
            &parent_task_id,
            &title,
            description.as_deref(),
        )
    })?;
    let _ = app.emit(EVENT_DATA_CHANGED, ());
    Ok(created)
}

#[tauri::command]
pub fn task_break_down(
    app: AppHandle,
    state: State<'_, AppState>,
    parent_task_id: String,
    subtasks: Vec<SubtaskInputDto>,
) -> AppResult<Vec<TaskDto>> {
    let created = state.with_db(|conn| break_down_task_in_db(conn, &parent_task_id, &subtasks))?;
    let _ = app.emit(EVENT_DATA_CHANGED, ());
    Ok(created)
}

#[tauri::command]
pub fn task_update_title(
    state: State<'_, AppState>,
    id: String,
    title: String,
) -> AppResult<TaskDto> {
    state.with_db(|conn| tasks_repo::update_task_title(conn, &id, &title))
}

#[tauri::command]
pub fn task_update_details(
    state: State<'_, AppState>,
    id: String,
    title: Option<String>,
    description: Option<String>,
) -> AppResult<TaskDto> {
    state.with_db(|conn| {
        tasks_repo::update_task_details(conn, &id, title.as_deref(), description.as_deref())
    })
}

#[tauri::command]
pub fn task_toggle_done(
    state: State<'_, AppState>,
    id: String,
    is_done: bool,
    restore_pinned: Option<bool>,
) -> AppResult<ProjectDetailUpdateDto> {
    state.with_db(|conn| {
        tasks_repo::toggle_task_done_with_source(
            conn,
            &id,
            is_done,
            restore_pinned.unwrap_or(false),
            Some(HUD_ACTIVITY_SOURCE),
        )
    })
}

#[tauri::command]
pub fn task_undo_auto_complete(
    app: AppHandle,
    state: State<'_, AppState>,
    subtask_id: String,
    auto_completed_parent_id: String,
    parent_previous_was_pinned: bool,
) -> AppResult<ProjectDetailUpdateDto> {
    let updated = state.with_db(|conn| {
        undo_auto_complete_in_db(
            conn,
            &subtask_id,
            &auto_completed_parent_id,
            parent_previous_was_pinned,
        )
    })?;
    let _ = app.emit(EVENT_DATA_CHANGED, ());
    Ok(updated)
}

#[tauri::command]
pub fn task_pin_as_next(state: State<'_, AppState>, id: String) -> AppResult<Vec<TaskDto>> {
    state.with_db(|conn| tasks_repo::pin_task_as_next(conn, &id))
}

#[tauri::command]
pub fn task_delete(state: State<'_, AppState>, id: String) -> AppResult<Vec<TaskDto>> {
    state.with_db(|conn| tasks_repo::delete_task(conn, &id))
}

#[tauri::command]
pub fn task_reorder(
    state: State<'_, AppState>,
    project_id: String,
    ordered_ids: Vec<String>,
) -> AppResult<Vec<TaskDto>> {
    state.with_db(|conn| tasks_repo::reorder_tasks(conn, &project_id, &ordered_ids))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::{activity_repo, open_test_db, projects_repo};

    #[test]
    fn create_subtask_rejects_blank_parent_and_nested_subtask() {
        let mut conn = open_test_db();
        let project = projects_repo::create_project(&mut conn, "Core", "#F59E0B").expect("proj");
        let root = tasks_repo::create_task(&mut conn, &project.id, "Parent").expect("root");

        assert!(matches!(
            create_subtask_in_db(&mut conn, &project.id, "   ", "Invalid", None),
            Err(AppError::ValidationError(_))
        ));

        let sub = create_subtask_in_db(&mut conn, &project.id, &root.id, "Child step", None)
            .expect("create subtask");
        assert_eq!(sub.parent_task_id.as_deref(), Some(root.id.as_str()));

        let json = serde_json::to_value(&sub).expect("serialize TaskDto");
        assert_eq!(json["parentTaskId"], root.id);

        assert!(matches!(
            create_subtask_in_db(&mut conn, &project.id, &sub.id, "Grandchild", None),
            Err(AppError::ValidationError(_))
        ));
    }

    #[test]
    fn break_down_auto_complete_and_atomic_undo_restore_pinned_parent() {
        let mut conn = open_test_db();
        let project = projects_repo::create_project(&mut conn, "Core", "#10B981").expect("proj");
        let root = tasks_repo::create_task(&mut conn, &project.id, "Ship v1.6").expect("root");
        tasks_repo::pin_task_as_next(&mut conn, &root.id).expect("pin root");

        let created = break_down_task_in_db(
            &mut conn,
            &root.id,
            &[
                SubtaskInputDto {
                    title: "Wire IPC".to_string(),
                    description: None,
                },
                SubtaskInputDto {
                    title: "Add HUD tests".to_string(),
                    description: Some("Vitest + Cargo".to_string()),
                },
            ],
        )
        .expect("break down");
        assert_eq!(created.len(), 2);

        // First subtask completes without auto-completing parent.
        let first = tasks_repo::toggle_task_done_with_source(
            &mut conn,
            &created[0].id,
            true,
            false,
            Some(HUD_ACTIVITY_SOURCE),
        )
        .expect("complete first");
        assert_eq!(first.auto_completed_parent_id, None);
        assert!(!first.parent_previous_was_pinned);

        // Second (last) subtask auto-completes the pinned parent.
        let second = tasks_repo::toggle_task_done_with_source(
            &mut conn,
            &created[1].id,
            true,
            false,
            Some(HUD_ACTIVITY_SOURCE),
        )
        .expect("complete second");
        assert_eq!(
            second.auto_completed_parent_id.as_deref(),
            Some(root.id.as_str())
        );
        assert!(second.parent_previous_was_pinned);

        let update_json = serde_json::to_value(&second).expect("serialize update dto");
        assert_eq!(update_json["autoCompletedParentId"], root.id);
        assert_eq!(update_json["parentPreviousWasPinned"], true);

        let logs =
            activity_repo::list_activity_logs(&conn, &project.id, 10, None).expect("list logs");
        assert!(logs
            .iter()
            .any(|l| l.event_type == "task_broken_down" && l.source == HUD_ACTIVITY_SOURCE));
        assert!(logs
            .iter()
            .any(|l| l.event_type == "parent_auto_completed" && l.source == HUD_ACTIVITY_SOURCE));

        // Atomic undo reopens both subtask and pinned parent.
        let undone = undo_auto_complete_in_db(
            &mut conn,
            &created[1].id,
            &root.id,
            second.parent_previous_was_pinned,
        )
        .expect("undo auto complete");
        let restored_parent = undone
            .tasks
            .iter()
            .find(|t| t.id == root.id)
            .expect("parent");
        let restored_sub = undone
            .tasks
            .iter()
            .find(|t| t.id == created[1].id)
            .expect("subtask");
        assert!(!restored_parent.is_done);
        assert!(restored_parent.is_pinned_next);
        assert!(!restored_sub.is_done);
        assert!(!restored_sub.is_pinned_next);
    }
}
