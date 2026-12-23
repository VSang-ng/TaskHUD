use tauri::{AppHandle, State};
use tauri_plugin_autostart::ManagerExt;

use crate::db::settings_repo;
use crate::error::{AppError, AppResult};
use crate::models::dto::{HudMode, WindowPositionDto};
use crate::state::AppState;

#[tauri::command]
pub fn settings_update_opacity(state: State<'_, AppState>, opacity: f64) -> AppResult<f64> {
    state.with_db(|conn| settings_repo::save_opacity(conn, opacity))
}

#[tauri::command]
pub fn window_set_mode(
    app: AppHandle,
    state: State<'_, AppState>,
    mode: HudMode,
) -> AppResult<HudMode> {
    let expanded_height = state.get_last_expanded_height();
    let applied_mode = crate::window::set_mode(&app, mode, expanded_height)?;
    state.with_db(|conn| settings_repo::save_hud_mode(conn, applied_mode))?;
    Ok(applied_mode)
}

#[tauri::command]
pub fn window_set_always_on_top(
    app: AppHandle,
    state: State<'_, AppState>,
    enabled: bool,
) -> AppResult<bool> {
    let applied = crate::window::set_always_on_top(&app, enabled)?;
    state.with_db(|conn| settings_repo::save_always_on_top(conn, applied))?;
    crate::tray::sync_always_on_top_check(state.inner(), applied);
    Ok(applied)
}

#[tauri::command]
pub fn window_set_show_in_taskbar(
    app: AppHandle,
    state: State<'_, AppState>,
    enabled: bool,
) -> AppResult<bool> {
    let applied = crate::window::set_show_in_taskbar(&app, enabled)?;
    state.with_db(|conn| settings_repo::save_show_in_taskbar(conn, applied))?;
    Ok(applied)
}

#[tauri::command]
pub fn window_hide_to_tray(app: AppHandle, state: State<'_, AppState>) -> AppResult<()> {
    crate::window::hide_to_tray(&app, state.inner())
}

#[tauri::command]
pub fn window_restore_prev_focus(app: AppHandle, state: State<'_, AppState>) -> AppResult<()> {
    crate::window::restore_prev_focus(&app, state.inner())
}

#[tauri::command]
pub fn window_set_ghost_mode(
    app: AppHandle,
    state: State<'_, AppState>,
    enabled: bool,
) -> AppResult<bool> {
    crate::window::set_ghost_mode(&app, state.inner(), enabled)
}

#[tauri::command]
pub fn settings_set_autostart(
    app: AppHandle,
    state: State<'_, AppState>,
    enabled: bool,
) -> AppResult<bool> {
    let manager = app.autolaunch();
    if enabled {
        manager.enable().map_err(|err| {
            AppError::WindowError(format!("Failed to enable Start with Windows: {err}"))
        })?;
    } else {
        manager.disable().map_err(|err| {
            AppError::WindowError(format!("Failed to disable Start with Windows: {err}"))
        })?;
    }
    let applied = manager.is_enabled().unwrap_or(enabled);
    crate::tray::sync_autostart_check(state.inner(), applied);
    Ok(applied)
}

#[tauri::command]
pub fn settings_update_hotkeys(
    app: AppHandle,
    state: State<'_, AppState>,
    hotkey_toggle: String,
    hotkey_switcher: String,
    hotkey_ghost: String,
) -> AppResult<Vec<String>> {
    crate::shortcuts::rebind_shortcuts(
        &app,
        state.inner(),
        &hotkey_toggle,
        &hotkey_switcher,
        &hotkey_ghost,
    )
}

#[tauri::command]
pub fn window_reset_position(
    app: AppHandle,
    state: State<'_, AppState>,
) -> AppResult<WindowPositionDto> {
    crate::window::reset_position(&app, state.inner())
}

#[tauri::command]
pub fn window_resize_expanded(app: AppHandle, height: f64) -> AppResult<()> {
    if !height.is_finite() {
        return Err(AppError::ValidationError(
            "Expanded height must be a finite number".to_string(),
        ));
    }
    crate::window::resize_expanded(&app, height)
}

#[tauri::command]
pub fn app_open_data_dir(state: State<'_, AppState>) -> AppResult<()> {
    crate::tray::open_data_dir(&state.data_dir)
}

#[tauri::command]
pub async fn app_quit(app: AppHandle, state: State<'_, AppState>) -> AppResult<()> {
    state.mark_quit_in_progress();
    let mirror = state.take_obsidian_mirror();
    let _ = tauri::async_runtime::spawn_blocking(move || {
        crate::state::stop_obsidian_mirror_bounded(
            mirror,
            std::time::Duration::from_millis(crate::MIRROR_SHUTDOWN_BOUND_MS),
        );
    })
    .await;
    app.exit(0);
    Ok(())
}
