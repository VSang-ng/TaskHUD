use rusqlite::Connection;
use tauri::{AppHandle, State};
use tauri_plugin_autostart::ManagerExt;

use crate::db::{projects_repo, settings_repo, tasks_repo};
use crate::error::AppResult;
use crate::models::dto::HudBootstrapDto;
use crate::state::AppState;

/// Pure DB assembly helper for `hud_bootstrap`, shared with unit tests.
pub fn build_bootstrap_data(
    conn: &mut Connection,
    warnings: Vec<String>,
) -> AppResult<HudBootstrapDto> {
    let mut settings = settings_repo::get_all_settings(conn)?;
    let projects = projects_repo::list_project_summaries(conn)?;

    let stored_active_valid = settings
        .active_project_id
        .as_deref()
        .is_some_and(|active_id| projects.iter().any(|p| p.id == active_id));

    if !stored_active_valid {
        let fallback_id = projects.first().map(|p| p.id.clone());
        settings.active_project_id = fallback_id.clone();
        settings_repo::save_active_project_id(conn, fallback_id.as_deref())?;
    }

    let active_tasks = match settings.active_project_id.as_deref() {
        Some(active_id) => tasks_repo::list_tasks_for_project(conn, active_id)?,
        None => Vec::new(),
    };

    Ok(HudBootstrapDto {
        settings,
        projects,
        active_tasks,
        warnings,
    })
}

/// Loads all initial HUD settings, project summaries, active project tasks, and startup warnings
/// in a single IPC round-trip.
#[tauri::command]
pub fn hud_bootstrap(app: AppHandle, state: State<'_, AppState>) -> AppResult<HudBootstrapDto> {
    let warnings = state.get_warnings();
    let mut dto = state.with_db(|conn| build_bootstrap_data(conn, warnings))?;
    state.set_hud_mode_cache(dto.settings.hud_mode);
    dto.settings.ghost_mode = state.is_ghost_mode();
    dto.settings.autostart_enabled = app.autolaunch().is_enabled().unwrap_or(false);
    Ok(dto)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::open_test_db;

    #[test]
    fn bootstrap_resolves_dangling_active_project_id_and_loads_tasks() {
        let mut conn = open_test_db();
        projects_repo::seed_quickstart_if_empty(&mut conn).expect("seed");
        settings_repo::save_active_project_id(&conn, Some("non-existent-id"))
            .expect("set dangling active id");

        let dto =
            build_bootstrap_data(&mut conn, vec!["Hotkey warning".to_string()]).expect("bootstrap");

        assert_eq!(dto.projects.len(), 1);
        assert_eq!(
            dto.settings.active_project_id,
            Some(dto.projects[0].id.clone())
        );
        assert_eq!(dto.active_tasks.len(), 2);
        assert_eq!(dto.warnings, vec!["Hotkey warning".to_string()]);
    }
}
