use rusqlite::Connection;
use tauri::{AppHandle, Emitter, State};

use crate::db::projects_repo;
use crate::error::AppResult;
use crate::models::dto::{
    ProjectDeleteResultDto, ProjectDetailDto, ProjectStatus, ProjectSummaryDto, EVENT_DATA_CHANGED,
};
use crate::state::AppState;

pub(crate) fn set_project_workspace_path_in_db(
    conn: &mut Connection,
    id: &str,
    workspace_path: Option<&str>,
) -> AppResult<ProjectSummaryDto> {
    projects_repo::set_project_workspace_path(conn, id, workspace_path)
}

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
pub fn project_set_workspace_path(
    app: AppHandle,
    state: State<'_, AppState>,
    id: String,
    workspace_path: Option<String>,
) -> AppResult<ProjectSummaryDto> {
    let updated = state
        .with_db(|conn| set_project_workspace_path_in_db(conn, &id, workspace_path.as_deref()))?;
    let _ = app.emit(EVENT_DATA_CHANGED, ());
    Ok(updated)
}

#[tauri::command]
pub fn project_delete(state: State<'_, AppState>, id: String) -> AppResult<ProjectDeleteResultDto> {
    state.with_db(|conn| projects_repo::delete_project(conn, &id))
}

#[tauri::command]
pub fn project_set_active(state: State<'_, AppState>, id: String) -> AppResult<ProjectDetailDto> {
    state.with_db(|conn| projects_repo::set_active_project(conn, &id))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::open_test_db;

    #[test]
    fn set_workspace_path_binds_unbinds_and_serializes_camel_case() {
        let mut conn = open_test_db();
        let project =
            projects_repo::create_project(&mut conn, "Workspace App", "#38BDF8").expect("project");
        assert_eq!(project.workspace_path, None);

        let bound =
            set_project_workspace_path_in_db(&mut conn, &project.id, Some(r"D:\Projects\App\"))
                .expect("bind workspace");
        assert!(bound.workspace_path.is_some());

        let json = serde_json::to_value(&bound).expect("serialize ProjectSummaryDto");
        assert!(json.get("workspacePath").is_some());
        assert!(json["workspacePath"].is_string());

        let unbound =
            set_project_workspace_path_in_db(&mut conn, &project.id, None).expect("unbind");
        assert_eq!(unbound.workspace_path, None);
        let unbound_json = serde_json::to_value(&unbound).expect("serialize unbound");
        assert!(unbound_json["workspacePath"].is_null());
    }
}
