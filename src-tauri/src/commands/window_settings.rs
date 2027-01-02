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

fn set_mode_and_persist_with<F>(
    state: &AppState,
    mode: HudMode,
    mut apply_mode: F,
) -> AppResult<HudMode>
where
    F: FnMut(HudMode, f64) -> AppResult<HudMode>,
{
    let prev_mode = state.get_hud_mode_cache();
    let expanded_height = state.get_last_expanded_height();
    let applied_mode = apply_mode(mode, expanded_height)?;
    if let Err(db_err) = state.with_db(|conn| settings_repo::save_hud_mode(conn, applied_mode)) {
        if applied_mode != prev_mode {
            if let Err(rb_err) = apply_mode(prev_mode, expanded_height) {
                log::warn!(
                    "Failed to roll back HUD mode to {prev_mode:?} after DB persist error: {rb_err}"
                );
            }
        }
        return Err(db_err);
    }
    Ok(applied_mode)
}

#[tauri::command]
pub fn window_set_mode(
    app: AppHandle,
    state: State<'_, AppState>,
    mode: HudMode,
) -> AppResult<HudMode> {
    set_mode_and_persist_with(state.inner(), mode, |target, height| {
        crate::window::set_mode(&app, target, height)
    })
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

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;
    use crate::db::open_test_db;

    #[test]
    fn set_mode_and_persist_keeps_cache_and_db_synced_and_rolls_back_on_db_error() {
        let state = AppState::new(open_test_db(), PathBuf::from("."));
        assert_eq!(state.get_hud_mode_cache(), HudMode::Expanded);

        // Normal transition applies first, updates cache, and persists to SQLite.
        let mut applied_log = Vec::new();
        let mode = set_mode_and_persist_with(&state, HudMode::Pill, |target, _h| {
            applied_log.push(target);
            state.set_hud_mode_cache(target);
            Ok(target)
        })
        .expect("switch to pill");
        assert_eq!(mode, HudMode::Pill);
        assert_eq!(applied_log, vec![HudMode::Pill]);
        assert_eq!(state.get_hud_mode_cache(), HudMode::Pill);
        assert_eq!(
            state
                .with_db(|conn| settings_repo::get_all_settings(conn))
                .expect("read settings")
                .hud_mode,
            HudMode::Pill
        );

        // DB failure rolls back both the window apply call and the hud_mode cache.
        state
            .with_db(|conn| {
                conn.execute_batch("DROP TABLE app_settings")?;
                Ok(())
            })
            .expect("drop app_settings");

        applied_log.clear();
        let err = set_mode_and_persist_with(&state, HudMode::Expanded, |target, _h| {
            applied_log.push(target);
            state.set_hud_mode_cache(target);
            Ok(target)
        });
        assert!(err.is_err());
        assert_eq!(applied_log, vec![HudMode::Expanded, HudMode::Pill]);
        assert_eq!(state.get_hud_mode_cache(), HudMode::Pill);
    }
}
