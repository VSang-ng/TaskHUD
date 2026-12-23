//! System Tray icon, 9-item context menu, and data-directory explorer launcher.
//!
//! Spec reference: `docs/01-mvp-spec.md` §4 (Flow 5) and `docs/04-sprint-plan-and-backlog.md` (S4-T01).

use std::path::Path;
use std::process::Command;

use tauri::image::Image;
use tauri::menu::{CheckMenuItem, Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Emitter, Manager};
use tauri_plugin_autostart::ManagerExt;

use crate::db::settings_repo;
use crate::error::{AppError, AppResult, TauriResultExt};
use crate::models::dto::{HudMode, EVENT_ALWAYS_ON_TOP_CHANGED, EVENT_MODE_CHANGED};
use crate::state::AppState;
use crate::window;

const TRAY_ID: &str = "taskhud-tray";

const MENU_TOGGLE_VISIBILITY: &str = "tray_toggle_visibility";
const MENU_TOGGLE_PILL: &str = "tray_toggle_pill";
const MENU_QUICK_SWITCHER: &str = "tray_quick_switcher";
const MENU_ALWAYS_ON_TOP: &str = "tray_always_on_top";
const MENU_GHOST_MODE: &str = "tray_ghost_mode";
const MENU_AUTOSTART: &str = "tray_autostart";
const MENU_RESET_POSITION: &str = "tray_reset_position";
const MENU_OPEN_DATA_DIR: &str = "tray_open_data_dir";
const MENU_QUIT: &str = "tray_quit";

const TRAY_ICON_BYTES: &[u8] = include_bytes!("../icons/tray.png");

/// Builds and registers the Windows System Tray icon with the context menu actions
/// (including Ghost Mode & Autostart toggles) and left-click visibility toggle (non-activating).
pub fn setup_tray(
    app: &AppHandle,
    initial_always_on_top: bool,
    initial_autostart: bool,
) -> AppResult<()> {
    let toggle_visibility_item = MenuItem::with_id(
        app,
        MENU_TOGGLE_VISIBILITY,
        "Show / Hide TaskHUD",
        true,
        None::<&str>,
    )
    .map_tauri_err()?;
    let toggle_pill_item = MenuItem::with_id(
        app,
        MENU_TOGGLE_PILL,
        "Collapse to Mini Pill",
        true,
        None::<&str>,
    )
    .map_tauri_err()?;
    let quick_switcher_item = MenuItem::with_id(
        app,
        MENU_QUICK_SWITCHER,
        "Quick Switcher",
        true,
        None::<&str>,
    )
    .map_tauri_err()?;
    let sep_primary = PredefinedMenuItem::separator(app).map_tauri_err()?;
    let always_on_top_item = CheckMenuItem::with_id(
        app,
        MENU_ALWAYS_ON_TOP,
        "Always on Top",
        true,
        initial_always_on_top,
        None::<&str>,
    )
    .map_tauri_err()?;
    let ghost_mode_item = CheckMenuItem::with_id(
        app,
        MENU_GHOST_MODE,
        "Ghost Click-Through Mode",
        true,
        false,
        None::<&str>,
    )
    .map_tauri_err()?;
    let autostart_item = CheckMenuItem::with_id(
        app,
        MENU_AUTOSTART,
        "Start with Windows",
        true,
        initial_autostart,
        None::<&str>,
    )
    .map_tauri_err()?;
    let reset_position_item = MenuItem::with_id(
        app,
        MENU_RESET_POSITION,
        "Reset Window Position",
        true,
        None::<&str>,
    )
    .map_tauri_err()?;
    let open_data_dir_item = MenuItem::with_id(
        app,
        MENU_OPEN_DATA_DIR,
        "Open Data Folder",
        true,
        None::<&str>,
    )
    .map_tauri_err()?;
    let sep_quit = PredefinedMenuItem::separator(app).map_tauri_err()?;
    let quit_item =
        MenuItem::with_id(app, MENU_QUIT, "Quit TaskHUD", true, None::<&str>).map_tauri_err()?;

    let menu = Menu::with_items(
        app,
        &[
            &toggle_visibility_item,
            &toggle_pill_item,
            &quick_switcher_item,
            &sep_primary,
            &always_on_top_item,
            &ghost_mode_item,
            &autostart_item,
            &reset_position_item,
            &open_data_dir_item,
            &sep_quit,
            &quit_item,
        ],
    )
    .map_tauri_err()?;

    // Store CheckMenuItem handles so HUD UI / hotkey toggles keep Tray checkmarks synced.
    if let Some(state) = app.try_state::<AppState>() {
        {
            let mut guard = state
                .tray_always_on_top_item
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            *guard = Some(always_on_top_item);
        }
        {
            let mut guard = state
                .tray_ghost_item
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            *guard = Some(ghost_mode_item);
        }
        {
            let mut guard = state
                .tray_autostart_item
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            *guard = Some(autostart_item);
        }
    }

    let tray_icon: Option<Image<'static>> = Image::from_bytes(TRAY_ICON_BYTES)
        .map(Image::to_owned)
        .ok()
        .or_else(|| app.default_window_icon().map(|img| img.clone().to_owned()));

    let mut builder = TrayIconBuilder::with_id(TRAY_ID)
        .tooltip("TaskHUD")
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_tray_icon_event(|tray, event| {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = event
            {
                let _ = window::toggle_visibility_no_activate(tray.app_handle());
            }
        })
        .on_menu_event(|app, event| {
            handle_tray_menu_event(app, event.id().as_ref());
        });

    if let Some(icon) = tray_icon {
        builder = builder.icon(icon);
    }

    builder.build(app).map_tauri_err()?;
    Ok(())
}

fn handle_tray_menu_event(app: &AppHandle, menu_id: &str) {
    match menu_id {
        MENU_TOGGLE_VISIBILITY => {
            let _ = window::toggle_visibility_no_activate(app);
        }
        MENU_TOGGLE_PILL => {
            if let Some(state) = app.try_state::<AppState>() {
                let next_mode_result = state.with_db(|conn| {
                    let current = settings_repo::get_all_settings(conn)?.hud_mode;
                    let next = match current {
                        HudMode::Pill => HudMode::Expanded,
                        HudMode::Expanded => HudMode::Pill,
                    };
                    settings_repo::save_hud_mode(conn, next)?;
                    Ok(next)
                });

                if let Ok(next_mode) = next_mode_result {
                    let expanded_height = state.get_last_expanded_height();
                    if window::set_mode(app, next_mode, expanded_height).is_ok() {
                        let _ = window::show_no_activate_if_hidden(app);
                        let _ = app.emit(EVENT_MODE_CHANGED, next_mode);
                    }
                }
            }
        }
        MENU_QUICK_SWITCHER => {
            if let Some(state) = app.try_state::<AppState>() {
                let _ = window::open_for_switcher(app, &state);
            }
        }
        MENU_ALWAYS_ON_TOP => {
            if let Some(state) = app.try_state::<AppState>() {
                // Use SQLite as the authoritative source of truth so platform differences
                // in CheckMenuItem auto-toggle timing never desync the setting.
                let next_result = state.with_db(|conn| {
                    let current = settings_repo::get_all_settings(conn)?.always_on_top;
                    settings_repo::save_always_on_top(conn, !current)
                });

                if let Ok(enabled) = next_result {
                    let _ = window::set_always_on_top(app, enabled);
                    sync_always_on_top_check(&state, enabled);
                    let _ = app.emit(EVENT_ALWAYS_ON_TOP_CHANGED, enabled);
                }
            }
        }
        MENU_GHOST_MODE => {
            if let Some(state) = app.try_state::<AppState>() {
                if window::toggle_ghost_mode(app, &state).is_err() {
                    sync_ghost_check(&state, state.is_ghost_mode());
                }
            }
        }
        MENU_AUTOSTART => {
            let manager = app.autolaunch();
            let current = manager.is_enabled().unwrap_or(false);
            let target = !current;
            let applied = match if target {
                manager.enable()
            } else {
                manager.disable()
            } {
                Ok(()) => manager.is_enabled().unwrap_or(target),
                Err(_) => current,
            };
            if let Some(state) = app.try_state::<AppState>() {
                sync_autostart_check(&state, applied);
            }
        }
        MENU_RESET_POSITION => {
            if let Some(state) = app.try_state::<AppState>() {
                let _ = window::reset_position(app, &state);
            }
        }
        MENU_OPEN_DATA_DIR => {
            if let Some(state) = app.try_state::<AppState>() {
                let _ = open_data_dir(&state.data_dir);
            }
        }
        MENU_QUIT => {
            crate::request_quit_with_flush(app);
        }
        _ => {}
    }
}

/// Synchronizes the "Always on Top" Tray checkbox with the current always-on-top state.
pub fn sync_always_on_top_check(state: &AppState, enabled: bool) {
    let guard = state
        .tray_always_on_top_item
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    if let Some(item) = guard.as_ref() {
        let _ = item.set_checked(enabled);
    }
}

/// Synchronizes the "Ghost Click-Through Mode" Tray checkbox with the current state.
pub fn sync_ghost_check(state: &AppState, enabled: bool) {
    let guard = state
        .tray_ghost_item
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    if let Some(item) = guard.as_ref() {
        let _ = item.set_checked(enabled);
    }
}

/// Synchronizes the "Start with Windows" Tray checkbox with the current autostart state.
pub fn sync_autostart_check(state: &AppState, enabled: bool) {
    let guard = state
        .tray_autostart_item
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    if let Some(item) = guard.as_ref() {
        let _ = item.set_checked(enabled);
    }
}

/// Opens the local TaskHUD data directory (`%APPDATA%\com.taskhud.desktop\`) in the OS file manager.
pub fn open_data_dir(data_dir: &Path) -> AppResult<()> {
    if !data_dir.exists() {
        std::fs::create_dir_all(data_dir).map_err(|err| {
            AppError::WindowError(format!("Failed to create data directory: {err}"))
        })?;
    }

    #[cfg(target_os = "windows")]
    {
        Command::new("explorer.exe")
            .arg(data_dir)
            .spawn()
            .map_err(|err| {
                AppError::WindowError(format!("Failed to open Windows Explorer: {err}"))
            })?;
    }

    #[cfg(target_os = "macos")]
    {
        Command::new("open")
            .arg(data_dir)
            .spawn()
            .map_err(|err| AppError::WindowError(format!("Failed to open Finder: {err}")))?;
    }

    #[cfg(all(unix, not(target_os = "macos")))]
    {
        Command::new("xdg-open")
            .arg(data_dir)
            .spawn()
            .map_err(|err| {
                AppError::WindowError(format!("Failed to open data directory: {err}"))
            })?;
    }

    Ok(())
}
