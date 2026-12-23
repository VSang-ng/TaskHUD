use std::path::{Path, PathBuf};
use std::sync::Arc;

use taskhud_core::sync::{self, ObsidianMirror};
use tauri::{AppHandle, Emitter, State};

use crate::db::{settings_repo, DB_FILENAME};
use crate::error::{AppError, AppResult};
use crate::models::dto::{ObsidianSyncStatusDto, SyncReportDto, EVENT_DATA_CHANGED};
use crate::state::{stop_and_drop_obsidian_mirror, AppState, SyncHandles};

fn validate_non_empty_path<'a>(raw: &'a str, label: &str) -> AppResult<&'a str> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(AppError::ValidationError(format!(
            "{label} cannot be empty."
        )));
    }
    Ok(trimmed)
}

fn normalize_optional_dir(dir: Option<String>) -> Option<String> {
    dir.and_then(|raw| {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            None
        } else {
            Some(trimmed.to_string())
        }
    })
}

async fn run_blocking<T, F>(task: F) -> AppResult<T>
where
    T: Send + 'static,
    F: FnOnce() -> AppResult<T> + Send + 'static,
{
    tauri::async_runtime::spawn_blocking(task)
        .await
        .map_err(|err| AppError::WindowError(format!("Background sync task failed: {err}")))?
}

/// Core state transition for `sync_set_obsidian_vault`, decoupled from `AppHandle` for unit tests.
///
/// Must be called on a blocking worker thread (never the UI thread) because starting a new
/// mirror runs initial 3-way reconciliation and dropping the previous mirror joins its thread.
/// Returns `(status, did_enable)` so the Tauri command knows when to emit `EVENT_DATA_CHANGED`.
fn apply_obsidian_vault_setting(
    handles: &SyncHandles,
    vault_dir: Option<String>,
) -> AppResult<(ObsidianSyncStatusDto, bool)> {
    let normalized = normalize_optional_dir(vault_dir);
    match normalized {
        None => {
            handles.with_db(|conn| settings_repo::save_obsidian_vault_dir(conn, None))?;
            let previous = handles.swap_obsidian_mirror(None);
            stop_and_drop_obsidian_mirror(previous);
            Ok((handles.get_obsidian_status(), false))
        }
        Some(dir) => {
            // Validate and start the new mirror BEFORE persisting settings or tearing down any
            // existing mirror so an invalid/unwritable path leaves prior state completely intact.
            let db_path = handles.data_dir.join(DB_FILENAME);
            let mirror = Arc::new(ObsidianMirror::start(PathBuf::from(&dir), db_path)?);
            if let Err(err) =
                handles.with_db(|conn| settings_repo::save_obsidian_vault_dir(conn, Some(&dir)))
            {
                stop_and_drop_obsidian_mirror(Some(mirror));
                return Err(err);
            }
            let previous = handles.swap_obsidian_mirror(Some(mirror));
            stop_and_drop_obsidian_mirror(previous);
            Ok((handles.get_obsidian_status(), true))
        }
    }
}

#[tauri::command]
pub async fn sync_export_json(
    state: State<'_, AppState>,
    path: String,
) -> AppResult<SyncReportDto> {
    let trimmed = validate_non_empty_path(&path, "JSON file path")?.to_string();
    let handles = state.sync_handles();
    run_blocking(move || {
        handles.with_db(|conn| sync::export_json_to_file(conn, Path::new(&trimmed)))
    })
    .await
}

#[tauri::command]
pub async fn sync_import_json(
    app: AppHandle,
    state: State<'_, AppState>,
    path: String,
) -> AppResult<SyncReportDto> {
    let trimmed = validate_non_empty_path(&path, "JSON file path")?.to_string();
    let handles = state.sync_handles();
    let report = run_blocking(move || {
        handles.with_db(|conn| sync::import_json_from_file(conn, Path::new(&trimmed)))
    })
    .await?;
    let _ = app.emit(EVENT_DATA_CHANGED, ());
    Ok(report)
}

#[tauri::command]
pub async fn sync_export_markdown(
    state: State<'_, AppState>,
    dir: String,
) -> AppResult<SyncReportDto> {
    let trimmed = validate_non_empty_path(&dir, "Markdown folder path")?.to_string();
    let handles = state.sync_handles();
    run_blocking(move || {
        handles.with_db(|conn| sync::export_markdown_folder(conn, Path::new(&trimmed)))
    })
    .await
}

#[tauri::command]
pub async fn sync_import_markdown(
    app: AppHandle,
    state: State<'_, AppState>,
    dir: String,
) -> AppResult<SyncReportDto> {
    let trimmed = validate_non_empty_path(&dir, "Markdown folder path")?.to_string();
    let handles = state.sync_handles();
    let report = run_blocking(move || {
        handles.with_db(|conn| sync::import_markdown_folder(conn, Path::new(&trimmed)))
    })
    .await?;
    let _ = app.emit(EVENT_DATA_CHANGED, ());
    Ok(report)
}

#[tauri::command]
pub async fn sync_get_obsidian_status(
    state: State<'_, AppState>,
) -> AppResult<ObsidianSyncStatusDto> {
    let handles = state.sync_handles();
    run_blocking(move || Ok(handles.get_obsidian_status())).await
}

#[tauri::command]
pub async fn sync_set_obsidian_vault(
    app: AppHandle,
    state: State<'_, AppState>,
    vault_dir: Option<String>,
) -> AppResult<ObsidianSyncStatusDto> {
    let handles = state.sync_handles();
    let (status, did_enable) =
        run_blocking(move || apply_obsidian_vault_setting(&handles, vault_dir)).await?;
    if did_enable {
        let _ = app.emit(EVENT_DATA_CHANGED, ());
    }
    Ok(status)
}

#[tauri::command]
pub async fn sync_trigger_now(
    app: AppHandle,
    state: State<'_, AppState>,
) -> AppResult<ObsidianSyncStatusDto> {
    let handles = state.sync_handles();
    let (status, db_changed) = run_blocking(move || {
        let version_before = handles
            .with_db(|conn| taskhud_core::db::get_data_version(conn))
            .ok();
        let status = handles.trigger_obsidian_sync_now()?;
        let version_after = handles
            .with_db(|conn| taskhud_core::db::get_data_version(conn))
            .ok();
        let db_changed = match (version_before, version_after) {
            (Some(before), Some(after)) => before != after,
            _ => true,
        };
        Ok((status, db_changed))
    })
    .await?;

    // Only emit `hud://data-changed` when 3-way reconcile actually imported disk edits into SQLite;
    // pure DB -> Vault exports leave `PRAGMA data_version` unchanged and need no redundant reload.
    if db_changed {
        let _ = app.emit(EVENT_DATA_CHANGED, ());
    }
    Ok(status)
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::time::{SystemTime, UNIX_EPOCH};

    use super::*;
    use crate::db::init_database;

    #[test]
    fn validate_path_and_normalize_optional_dir_handle_blanks() {
        assert!(validate_non_empty_path("   ", "Path").is_err());
        assert_eq!(
            validate_non_empty_path("  D:\\backup.json  ", "Path").expect("trimmed path"),
            "D:\\backup.json"
        );
        assert_eq!(normalize_optional_dir(None), None);
        assert_eq!(normalize_optional_dir(Some("   ".to_string())), None);
        assert_eq!(
            normalize_optional_dir(Some("  D:\\Vault  ".to_string())),
            Some("D:\\Vault".to_string())
        );
    }

    #[test]
    fn apply_obsidian_vault_setting_validates_before_persisting_and_clears_cleanly() {
        let unique = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let base_dir = std::env::temp_dir().join(format!(
            "taskhud_cmd_sync_{}_{}",
            std::process::id(),
            unique
        ));
        let data_dir = base_dir.join("data");
        let valid_vault = base_dir.join("vault");
        let blocker_file = base_dir.join("not_a_dir");

        {
            let conn = init_database(&data_dir).expect("init test db");
            let state = AppState::new(conn, data_dir.clone());
            let handles = state.sync_handles();

            // Create a regular file so using it as a parent directory fails deterministically.
            fs::write(&blocker_file, b"file").expect("create blocker file");
            let invalid_vault = blocker_file.join("nested_vault");

            let invalid_res = apply_obsidian_vault_setting(
                &handles,
                Some(invalid_vault.to_string_lossy().to_string()),
            );
            assert!(invalid_res.is_err());

            // Settings must remain untouched (None) after failed start.
            let persisted_after_err = state
                .with_db(|c| settings_repo::get_all_settings(c))
                .expect("read settings");
            assert_eq!(persisted_after_err.obsidian_vault_dir, None);
            assert!(!state.get_obsidian_status().enabled);

            // Enable with a valid vault directory.
            let (enabled_status, did_enable) = apply_obsidian_vault_setting(
                &handles,
                Some(format!("  {}  ", valid_vault.to_string_lossy())),
            )
            .expect("enable valid vault");
            assert!(did_enable);
            assert!(enabled_status.enabled);
            assert_eq!(
                enabled_status.vault_dir.as_deref(),
                Some(valid_vault.to_string_lossy().as_ref())
            );

            let persisted_after_enable = state
                .with_db(|c| settings_repo::get_all_settings(c))
                .expect("read settings after enable");
            assert_eq!(
                persisted_after_enable.obsidian_vault_dir.as_deref(),
                Some(valid_vault.to_string_lossy().as_ref())
            );

            // Attempting to switch to an invalid vault must preserve the active mirror & DB setting.
            let switch_err = apply_obsidian_vault_setting(
                &handles,
                Some(invalid_vault.to_string_lossy().to_string()),
            );
            assert!(switch_err.is_err());
            let still_active = state.get_obsidian_status();
            assert!(still_active.enabled);
            assert_eq!(
                still_active.vault_dir.as_deref(),
                Some(valid_vault.to_string_lossy().as_ref())
            );
            let persisted_after_bad_switch = state
                .with_db(|c| settings_repo::get_all_settings(c))
                .expect("read settings after bad switch");
            assert_eq!(
                persisted_after_bad_switch.obsidian_vault_dir.as_deref(),
                Some(valid_vault.to_string_lossy().as_ref())
            );

            // Disable with blank string -> persists None and stops mirror.
            let (disabled_status, did_enable_after_clear) =
                apply_obsidian_vault_setting(&handles, Some("   ".to_string()))
                    .expect("disable vault");
            assert!(!did_enable_after_clear);
            assert!(!disabled_status.enabled);
            assert_eq!(disabled_status.vault_dir, None);

            let persisted_after_disable = state
                .with_db(|c| settings_repo::get_all_settings(c))
                .expect("read settings after disable");
            assert_eq!(persisted_after_disable.obsidian_vault_dir, None);
        }

        let _ = fs::remove_dir_all(&base_dir);
    }
}
