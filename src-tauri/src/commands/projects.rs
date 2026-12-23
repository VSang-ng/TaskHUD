use tauri::State;

use crate::db::projects_repo;
use crate::error::AppResult;
use crate::models::dto::{
    ProjectDeleteResultDto, ProjectDetailDto, ProjectStatus, ProjectSummaryDto,
};
use crate::state::AppState;

#[tauri::command]
pub fn project_create(
    state: State<'_, AppState>,
    name: String,
    color: String,
) -> AppResult<ProjectSummaryDto> {
    state.with_db(|conn| projects_repo::create_project(conn, &name, &color))
}

#[tauri::command]
pub fn project_update(
    state: State<'_, AppState>,
    id: String,
    name: Option<String>,
    color: Option<String>,
    status: Option<ProjectStatus>,
) -> AppResult<ProjectSummaryDto> {
    state.with_db(|conn| {
        projects_repo::update_project(conn, &id, name.as_deref(), color.as_deref(), status)
    })
}

#[tauri::command]
pub fn project_update_context(
    state: State<'_, AppState>,
    id: String,
    context_note: String,
) -> AppResult<ProjectSummaryDto> {
    state.with_db(|conn| projects_repo::update_project_context(conn, &id, &context_note))
}

#[tauri::command]
pub fn project_delete(state: State<'_, AppState>, id: String) -> AppResult<ProjectDeleteResultDto> {
    state.with_db(|conn| projects_repo::delete_project(conn, &id))
}

#[tauri::command]
pub fn project_set_active(state: State<'_, AppState>, id: String) -> AppResult<ProjectDetailDto> {
    state.with_db(|conn| projects_repo::set_active_project(conn, &id))
}
