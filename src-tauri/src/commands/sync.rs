use std::path::{Path, PathBuf};

use taskhud_core::sync::{self, ObsidianMirror};
use tauri::{AppHandle, Emitter, State};

use crate::db::{settings_repo, DB_FILENAME};
use crate::error::{AppError, AppResult};
use crate::models::dto::{ObsidianSyncStatusDto, SyncReportDto, EVENT_DATA_CHANGED};
use crate::state::AppState;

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

/// Core state transition for `sync_set_obsidian_vault`, decoupled from `AppHandle` for unit tests.
///
/// Returns `(status, did_enable)` so the Tauri command knows when to emit `EVENT_DATA_CHANGED`.
fn apply_obsidian_vault_setting(
    state: &AppState,
    vault_dir: Option<String>,
) -> AppResult<(ObsidianSyncStatusDto, bool)> {
    let normalized = normalize_optional_dir(vault_dir);
    match normalized {
        None => {
            state.with_db(|conn| settings_repo::save_obsidian_vault_dir(conn, None))?;
            state.set_obsidian_mirror(None);
            Ok((state.get_obsidian_status(), false))
        }
        Some(dir) => {
            // Start mirror BEFORE persisting the setting so invalid/unwritable vault paths
            // fail cleanly without corrupting saved configuration or stopping an existing mirror.
            let db_path = state.data_dir.join(DB_FILENAME);
            let mirror = ObsidianMirror::start(PathBuf::from(&dir), db_path)?;
            state.with_db(|conn| settings_repo::save_obsidian_vault_dir(conn, Some(&dir)))?;
            state.set_obsidian_mirror(Some(mirror));
            Ok((state.get_obsidian_status(), true))
        }
    }
}

#[tauri::command]
pub fn sync_export_json(state: State<'_, AppState>, path: String) -> AppResult<SyncReportDto> {
    let trimmed = validate_non_empty_path(&path, "JSON file path")?;
    state.with_db(|conn| sync::export_json_to_file(conn, Path::new(trimmed)))
}

#[tauri::command]
pub fn sync_import_json(
    app: AppHandle,
    state: State<'_, AppState>,
    path: String,
) -> AppResult<SyncReportDto> {
    let trimmed = validate_non_empty_path(&path, "JSON file path")?;
    let report = state.with_db(|conn| sync::import_json_from_file(conn, Path::new(trimmed)))?;
    let _ = app.emit(EVENT_DATA_CHANGED, ());
    Ok(report)
}

#[tauri::command]
pub fn sync_export_markdown(state: State<'_, AppState>, dir: String) -> AppResult<SyncReportDto> {
    let trimmed = validate_non_empty_path(&dir, "Markdown folder path")?;
    state.with_db(|conn| sync::export_markdown_folder(conn, Path::new(trimmed)))
}

#[tauri::command]
pub fn sync_import_markdown(
    app: AppHandle,
    state: State<'_, AppState>,
    dir: String,
) -> AppResult<SyncReportDto> {
    let trimmed = validate_non_empty_path(&dir, "Markdown folder path")?;
    let report = state.with_db(|conn| sync::import_markdown_folder(conn, Path::new(trimmed)))?;
    let _ = app.emit(EVENT_DATA_CHANGED, ());
    Ok(report)
}

#[tauri::command]
pub fn sync_get_obsidian_status(state: State<'_, AppState>) -> AppResult<ObsidianSyncStatusDto> {
    Ok(state.get_obsidian_status())
}

#[tauri::command]
pub fn sync_set_obsidian_vault(
    app: AppHandle,
    state: State<'_, AppState>,
    vault_dir: Option<String>,
) -> AppResult<ObsidianSyncStatusDto> {
    let (status, did_enable) = apply_obsidian_vault_setting(state.inner(), vault_dir)?;
    if did_enable {
        let _ = app.emit(EVENT_DATA_CHANGED, ());
    }
    Ok(status)
}

#[tauri::command]
pub fn sync_trigger_now(
    app: AppHandle,
    state: State<'_, AppState>,
) -> AppResult<ObsidianSyncStatusDto> {
    let status = state.trigger_obsidian_sync_now()?;
    let _ = app.emit(EVENT_DATA_CHANGED, ());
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

            // Create a regular file so using it as a parent directory fails deterministically.
            fs::write(&blocker_file, b"file").expect("create blocker file");
            let invalid_vault = blocker_file.join("nested_vault");

            let invalid_res = apply_obsidian_vault_setting(
                &state,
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
                &state,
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

            // Disable with blank string -> persists None and stops mirror.
            let (disabled_status, did_enable_after_clear) =
                apply_obsidian_vault_setting(&state, Some("   ".to_string()))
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
