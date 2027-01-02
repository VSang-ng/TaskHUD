pub mod commands;
pub mod db;
pub mod db_watcher;
pub mod error;
pub mod models;
pub mod shortcuts;
pub mod state;
pub mod tray;
pub mod window;

use std::fs::OpenOptions;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use tauri::{AppHandle, Emitter, Manager};
use tauri_plugin_autostart::ManagerExt;
use tauri_plugin_log::{Target, TargetKind};

use crate::models::dto::{EVENT_DATA_CHANGED, EVENT_SHORTCUT_WARNING};

/// Event emitted on tray quit so the frontend can flush debounced drafts before invoking `app_quit`.
pub const EVENT_FLUSH_BEFORE_QUIT: &str = "hud://flush-before-quit";

/// Watchdog deadline after emitting `EVENT_FLUSH_BEFORE_QUIT` before forcing clean shutdown.
pub const QUIT_WATCHDOG_TIMEOUT_MS: u64 = 1500;

/// Maximum time spent waiting for `ObsidianMirror` worker thread join during app quit.
pub const MIRROR_SHUTDOWN_BOUND_MS: u64 = 1000;

const APP_IDENTIFIER: &str = "com.taskhud.desktop";
const CRASH_LOG_FILENAME: &str = "taskhud-crash.log";

/// Initiates an idempotent flush-before-quit handshake from the System Tray:
/// 1. Atomically sets `quit_in_progress` (subsequent clicks while quitting are ignored).
/// 2. Emits `hud://flush-before-quit` so the WebView flushes any debounced drafts and calls `app_quit`.
/// 3. Spawns a `1500ms` watchdog thread that stops `ObsidianMirror` (bounded) and exits if the
///    WebView does not acknowledge in time.
pub fn request_quit_with_flush(app: &AppHandle) {
    if let Some(state) = app.try_state::<state::AppState>() {
        if !state.try_begin_quit() {
            return;
        }
    }

    if let Err(err) = app.emit(EVENT_FLUSH_BEFORE_QUIT, ()) {
        log::warn!("Failed to emit {EVENT_FLUSH_BEFORE_QUIT}; exiting directly: {err}");
        finalize_app_quit(app);
        return;
    }

    let watchdog_app = app.clone();
    let spawn_res = std::thread::Builder::new()
        .name("taskhud-quit-watchdog".to_string())
        .spawn(move || {
            std::thread::sleep(Duration::from_millis(QUIT_WATCHDOG_TIMEOUT_MS));
            log::warn!(
                "Quit flush watchdog expired after {QUIT_WATCHDOG_TIMEOUT_MS}ms; forcing clean exit"
            );
            finalize_app_quit(&watchdog_app);
        });

    if let Err(err) = spawn_res {
        log::error!("Failed to spawn quit watchdog thread: {err}");
        finalize_app_quit(app);
    }
}

/// Cleanly stops any active `ObsidianMirror` (within `MIRROR_SHUTDOWN_BOUND_MS`) and exits Tauri.
pub fn finalize_app_quit(app: &AppHandle) {
    if let Some(state) = app.try_state::<state::AppState>() {
        let mirror = state.take_obsidian_mirror();
        state::stop_obsidian_mirror_bounded(
            mirror,
            Duration::from_millis(MIRROR_SHUTDOWN_BOUND_MS),
        );
    }
    app.exit(0);
}

fn default_crash_log_path() -> PathBuf {
    #[cfg(target_os = "windows")]
    {
        if let Some(appdata) = std::env::var_os("APPDATA") {
            if !appdata.is_empty() {
                return PathBuf::from(appdata)
                    .join(APP_IDENTIFIER)
                    .join(CRASH_LOG_FILENAME);
            }
        }
    }
    std::env::temp_dir()
        .join(APP_IDENTIFIER)
        .join(CRASH_LOG_FILENAME)
}

fn append_crash_log_line(path: &Path, message: &str) -> std::io::Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let ts_secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let mut file = OpenOptions::new().create(true).append(true).open(path)?;
    writeln!(file, "[{ts_secs}] TaskHUD fatal error: {message}")
}

#[cfg(target_os = "windows")]
fn show_fatal_error_dialog(message: &str) {
    use windows_sys::Win32::UI::WindowsAndMessaging::{MessageBoxW, MB_ICONERROR, MB_OK};

    let title_wide: Vec<u16> = "TaskHUD Startup Error"
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect();
    let body_wide: Vec<u16> = format!(
        "TaskHUD encountered a fatal error and could not start.\n\n{message}\n\nDetails were logged to %APPDATA%\\{APP_IDENTIFIER}\\{CRASH_LOG_FILENAME}."
    )
    .encode_utf16()
    .chain(std::iter::once(0))
    .collect();

    // SAFETY: Both pointers reference valid null-terminated UTF-16 buffers that outlive the call;
    // passing a null owner HWND displays a top-level modal system dialog safely.
    unsafe {
        MessageBoxW(
            std::ptr::null_mut(),
            body_wide.as_ptr(),
            title_wide.as_ptr(),
            MB_OK | MB_ICONERROR,
        );
    }
}

fn report_fatal_startup_error(detail: &str) {
    log::error!("TaskHUD failed to run: {detail}");
    let crash_path = default_crash_log_path();
    let _ = append_crash_log_line(&crash_path, detail);

    #[cfg(target_os = "windows")]
    show_fatal_error_dialog(detail);
}

fn build_log_plugin() -> tauri::plugin::TauriPlugin<tauri::Wry> {
    let builder = tauri_plugin_log::Builder::new()
        .clear_targets()
        .target(Target::new(TargetKind::LogDir { file_name: None }));

    #[cfg(debug_assertions)]
    let builder = builder
        .target(Target::new(TargetKind::Stderr))
        .level(log::LevelFilter::Debug);

    #[cfg(not(debug_assertions))]
    let builder = builder.level(log::LevelFilter::Info);

    builder.build()
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let result = tauri::Builder::default()
        .plugin(build_log_plugin())
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
            let _ = window::show_and_focus_existing(app);
        }))
        .plugin(tauri_plugin_autostart::init(
            tauri_plugin_autostart::MacosLauncher::LaunchAgent,
            None,
        ))
        .plugin(tauri_plugin_global_shortcut::Builder::new().build())
        .setup(|app| {
            let data_dir = app.path().app_data_dir()?;
            let mut conn = db::init_database(&data_dir)?;
            db::projects_repo::seed_quickstart_if_empty(&mut conn)?;
            let initial_settings = db::settings_repo::get_all_settings(&conn)?;

            let app_state = state::AppState::new(conn, data_dir.clone());
            app_state.set_hud_mode_cache(initial_settings.hud_mode);
            let startup_obsidian_gen = app_state.current_obsidian_generation();
            app.manage(app_state);

            let handle = app.handle();
            let initial_autostart = handle.autolaunch().is_enabled().unwrap_or(false);
            window::init_window_from_settings(handle, &initial_settings)?;
            window::attach_window_events(handle)?;
            tray::setup_tray(handle, initial_settings.always_on_top, initial_autostart)?;
            let _ = shortcuts::register_shortcuts(
                handle,
                &initial_settings.hotkey_toggle,
                &initial_settings.hotkey_switcher,
                &initial_settings.hotkey_ghost,
            );
            db_watcher::spawn_db_watcher(handle.clone());

            if let Some(ref vault_dir) = initial_settings.obsidian_vault_dir {
                let trimmed = vault_dir.trim().to_string();
                if !trimmed.is_empty() {
                    let db_path = data_dir.join(db::DB_FILENAME);
                    let startup_handle = handle.clone();
                    tauri::async_runtime::spawn_blocking(move || {
                        match taskhud_core::sync::ObsidianMirror::start(
                            PathBuf::from(&trimmed),
                            db_path,
                        ) {
                            Ok(mirror) => {
                                if let Some(state) = startup_handle.try_state::<state::AppState>() {
                                    match state.install_obsidian_mirror_if_generation(
                                        startup_obsidian_gen,
                                        Arc::new(mirror),
                                    ) {
                                        Ok(previous) => {
                                            state::stop_and_drop_obsidian_mirror(previous);
                                            log::info!("Started Obsidian Mirror for '{trimmed}'");
                                            let _ = startup_handle.emit(EVENT_DATA_CHANGED, ());
                                        }
                                        Err(stale) => {
                                            state::stop_and_drop_obsidian_mirror(Some(stale));
                                        }
                                    }
                                } else {
                                    mirror.stop();
                                    drop(mirror);
                                }
                            }
                            Err(err) => {
                                log::warn!(
                                    "Failed to start Obsidian Mirror for '{trimmed}': {err}"
                                );
                                if let Some(state) = startup_handle.try_state::<state::AppState>() {
                                    if state.current_obsidian_generation() == startup_obsidian_gen {
                                        let msg = format!(
                                            "Failed to start Obsidian Mirror for '{trimmed}': {err}"
                                        );
                                        state.push_warning(msg.clone());
                                        let _ = startup_handle.emit(EVENT_SHORTCUT_WARNING, &msg);
                                    }
                                }
                            }
                        }
                    });
                }
            }

            log::info!("TaskHUD initialized successfully");
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            commands::bootstrap::hud_bootstrap,
            commands::projects::project_create,
            commands::projects::project_update,
            commands::projects::project_update_context,
            commands::projects::project_set_workspace_path,
            commands::projects::project_delete,
            commands::projects::project_set_active,
            commands::tasks::task_create,
            commands::tasks::task_create_subtask,
            commands::tasks::task_break_down,
            commands::tasks::task_update_title,
            commands::tasks::task_update_details,
            commands::tasks::task_toggle_done,
            commands::tasks::task_undo_auto_complete,
            commands::tasks::task_pin_as_next,
            commands::tasks::task_delete,
            commands::tasks::task_reorder,
            commands::activity::activity_list,
            commands::activity::activity_log,
            commands::window_settings::settings_update_opacity,
            commands::window_settings::window_set_mode,
            commands::window_settings::window_set_always_on_top,
            commands::window_settings::window_set_show_in_taskbar,
            commands::window_settings::window_set_ghost_mode,
            commands::window_settings::settings_set_autostart,
            commands::window_settings::settings_update_hotkeys,
            commands::window_settings::window_hide_to_tray,
            commands::window_settings::window_restore_prev_focus,
            commands::window_settings::window_reset_position,
            commands::window_settings::window_resize_expanded,
            commands::window_settings::app_open_data_dir,
            commands::window_settings::app_quit,
            commands::sync::sync_export_json,
            commands::sync::sync_import_json,
            commands::sync::sync_export_markdown,
            commands::sync::sync_import_markdown,
            commands::sync::sync_get_obsidian_status,
            commands::sync::sync_set_obsidian_vault,
            commands::sync::sync_trigger_now,
        ])
        .run(tauri::generate_context!());

    if let Err(err) = result {
        report_fatal_startup_error(&err.to_string());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn append_crash_log_creates_parent_dirs_and_appends_lines() {
        let unique = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let dir = std::env::temp_dir().join(format!(
            "taskhud_crash_log_test_{}_{}",
            std::process::id(),
            unique
        ));
        let log_file = dir.join("nested").join(CRASH_LOG_FILENAME);

        append_crash_log_line(&log_file, "first failure").expect("write first crash line");
        append_crash_log_line(&log_file, "second failure").expect("write second crash line");

        let contents = std::fs::read_to_string(&log_file).expect("read crash log");
        assert!(contents.contains("TaskHUD fatal error: first failure"));
        assert!(contents.contains("TaskHUD fatal error: second failure"));

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn tauri_conf_enforces_hidden_startup_hardened_csp_and_windows_bundle_targets() {
        let conf: serde_json::Value = serde_json::from_str(include_str!("../tauri.conf.json"))
            .expect("parse tauri.conf.json");

        let hud_window = conf["app"]["windows"]
            .as_array()
            .expect("windows array")
            .iter()
            .find(|w| w["label"] == "hud")
            .expect("hud window config");
        assert_eq!(
            hud_window["visible"],
            serde_json::Value::Bool(false),
            "HUD window must start hidden until safe physical position/size restoration completes"
        );

        let csp = conf["app"]["security"]["csp"]
            .as_str()
            .expect("security.csp string");
        for required in [
            "default-src 'self'",
            "script-src 'self'",
            "style-src 'self' 'unsafe-inline'",
            "connect-src 'self' ipc: http://ipc.localhost",
            "object-src 'none'",
            "base-uri 'none'",
            "form-action 'none'",
            "frame-src 'none'",
        ] {
            assert!(
                csp.contains(required),
                "Expected hardened CSP to contain `{required}`, got: {csp}"
            );
        }

        let targets: Vec<&str> = conf["bundle"]["targets"]
            .as_array()
            .expect("bundle.targets array")
            .iter()
            .filter_map(serde_json::Value::as_str)
            .collect();
        assert_eq!(targets, vec!["nsis", "msi"]);
    }
}
