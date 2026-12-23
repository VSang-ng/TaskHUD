use tauri::State;

use crate::db::tasks_repo;
use crate::error::AppResult;
use crate::models::dto::{ProjectDetailUpdateDto, TaskDto};
use crate::state::AppState;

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
        tasks_repo::toggle_task_done(conn, &id, is_done, restore_pinned.unwrap_or(false))
    })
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
