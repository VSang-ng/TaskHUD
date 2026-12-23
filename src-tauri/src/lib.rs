pub mod commands;
pub mod db;
pub mod db_watcher;
pub mod error;
pub mod models;
pub mod shortcuts;
pub mod state;
pub mod tray;
pub mod window;

use tauri::Manager;
use tauri_plugin_autostart::ManagerExt;

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let result = tauri::Builder::default()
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
            if let Some(ref vault_dir) = initial_settings.obsidian_vault_dir {
                let trimmed = vault_dir.trim();
                if !trimmed.is_empty() {
                    let db_path = data_dir.join(db::DB_FILENAME);
                    match taskhud_core::sync::ObsidianMirror::start(
                        std::path::PathBuf::from(trimmed),
                        db_path,
                    ) {
                        Ok(mirror) => {
                            app_state.set_obsidian_mirror(Some(mirror));
                        }
                        Err(err) => {
                            app_state.push_warning(format!(
                                "Failed to start Obsidian Mirror for '{trimmed}': {err}"
                            ));
                        }
                    }
                }
            }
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

            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            commands::bootstrap::hud_bootstrap,
            commands::projects::project_create,
            commands::projects::project_update,
            commands::projects::project_update_context,
            commands::projects::project_delete,
            commands::projects::project_set_active,
            commands::tasks::task_create,
            commands::tasks::task_update_title,
            commands::tasks::task_update_details,
            commands::tasks::task_toggle_done,
            commands::tasks::task_pin_as_next,
            commands::tasks::task_delete,
            commands::tasks::task_reorder,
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
        eprintln!("TaskHUD failed to run: {err}");
    }
}
