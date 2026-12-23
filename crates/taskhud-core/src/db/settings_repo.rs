use rusqlite::{params, Connection, OptionalExtension};

use crate::db::now_ms;
use crate::error::{AppError, AppResult};
use crate::models::dto::{
    HudMode, HudSettingsDto, HUD_OPACITY_DEFAULT, HUD_OPACITY_MAX, HUD_OPACITY_MIN,
};

pub const KEY_ACTIVE_PROJECT_ID: &str = "active_project_id";
pub const KEY_HUD_MODE: &str = "hud_mode";
pub const KEY_OPACITY: &str = "opacity";
pub const KEY_ALWAYS_ON_TOP: &str = "always_on_top";
pub const KEY_WINDOW_X: &str = "window_x";
pub const KEY_WINDOW_Y: &str = "window_y";
pub const KEY_HOTKEY_TOGGLE: &str = "hotkey_toggle";
pub const KEY_HOTKEY_SWITCHER: &str = "hotkey_switcher";
pub const KEY_HOTKEY_GHOST: &str = "hotkey_ghost";
pub const KEY_HAS_SEEDED: &str = "has_seeded";
pub const KEY_OBSIDIAN_VAULT_DIR: &str = "obsidian_vault_dir";
pub const KEY_SHOW_IN_TASKBAR: &str = "show_in_taskbar";

/// Reads all key-value pairs from `app_settings` and maps them into `HudSettingsDto`
/// with safe defaults for any missing or malformed values.
pub fn get_all_settings(conn: &Connection) -> AppResult<HudSettingsDto> {
    let mut settings = HudSettingsDto::default();

    let mut stmt = conn.prepare("SELECT key, value FROM app_settings")?;
    let rows = stmt.query_map([], |row| {
        Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
    })?;

    for row in rows {
        let (key, value) = row?;
        match key.as_str() {
            KEY_ACTIVE_PROJECT_ID => {
                let trimmed = value.trim();
                settings.active_project_id = if trimmed.is_empty() {
                    None
                } else {
                    Some(trimmed.to_string())
                };
            }
            KEY_HUD_MODE => {
                settings.hud_mode = HudMode::try_from(value.as_str()).unwrap_or(HudMode::Expanded);
            }
            KEY_OPACITY => {
                settings.opacity = value
                    .trim()
                    .parse::<f64>()
                    .ok()
                    .filter(|v| v.is_finite())
                    .map(|v| v.clamp(HUD_OPACITY_MIN, HUD_OPACITY_MAX))
                    .unwrap_or(HUD_OPACITY_DEFAULT);
            }
            KEY_ALWAYS_ON_TOP => {
                settings.always_on_top = match value.trim().to_ascii_lowercase().as_str() {
                    "true" | "1" => true,
                    "false" | "0" => false,
                    _ => true,
                };
            }
            KEY_WINDOW_X => {
                settings.window_x = value.trim().parse::<f64>().ok().filter(|v| v.is_finite());
            }
            KEY_WINDOW_Y => {
                settings.window_y = value.trim().parse::<f64>().ok().filter(|v| v.is_finite());
            }
            KEY_HOTKEY_TOGGLE => {
                let trimmed = value.trim();
                if !trimmed.is_empty() {
                    settings.hotkey_toggle = trimmed.to_string();
                }
            }
            KEY_HOTKEY_SWITCHER => {
                let trimmed = value.trim();
                if !trimmed.is_empty() {
                    settings.hotkey_switcher = trimmed.to_string();
                }
            }
            KEY_HOTKEY_GHOST => {
                let trimmed = value.trim();
                if !trimmed.is_empty() {
                    settings.hotkey_ghost = trimmed.to_string();
                }
            }
            KEY_OBSIDIAN_VAULT_DIR => {
                let trimmed = value.trim();
                settings.obsidian_vault_dir = if trimmed.is_empty() {
                    None
                } else {
                    Some(trimmed.to_string())
                };
            }
            KEY_SHOW_IN_TASKBAR => {
                settings.show_in_taskbar = match value.trim().to_ascii_lowercase().as_str() {
                    "true" | "1" => true,
                    "false" | "0" => false,
                    _ => true,
                };
            }
            _ => {}
        }
    }

    Ok(settings)
}

pub fn get_value(conn: &Connection, key: &str) -> AppResult<Option<String>> {
    conn.query_row(
        "SELECT value FROM app_settings WHERE key = ?1",
        params![key],
        |row| row.get::<_, String>(0),
    )
    .optional()
    .map_err(AppError::from)
}

pub fn set_value(conn: &Connection, key: &str, value: &str) -> AppResult<()> {
    let now = now_ms();
    conn.execute(
        "INSERT INTO app_settings (key, value, updated_at)
         VALUES (?1, ?2, ?3)
         ON CONFLICT(key) DO UPDATE SET
             value = excluded.value,
             updated_at = excluded.updated_at",
        params![key, value, now],
    )?;
    Ok(())
}

pub fn save_active_project_id(conn: &Connection, project_id: Option<&str>) -> AppResult<()> {
    set_value(conn, KEY_ACTIVE_PROJECT_ID, project_id.unwrap_or(""))
}

pub fn save_window_position(conn: &Connection, x: f64, y: f64) -> AppResult<()> {
    if !x.is_finite() || !y.is_finite() {
        return Err(AppError::ValidationError(
            "Window coordinates must be finite numbers".to_string(),
        ));
    }
    let now = now_ms();
    conn.execute(
        "INSERT INTO app_settings (key, value, updated_at)
         VALUES (?1, ?2, ?5), (?3, ?4, ?5)
         ON CONFLICT(key) DO UPDATE SET
             value = excluded.value,
             updated_at = excluded.updated_at",
        params![
            KEY_WINDOW_X,
            x.to_string(),
            KEY_WINDOW_Y,
            y.to_string(),
            now
        ],
    )?;
    Ok(())
}

pub fn save_hud_mode(conn: &Connection, mode: HudMode) -> AppResult<()> {
    set_value(conn, KEY_HUD_MODE, mode.as_str())
}

pub fn save_opacity(conn: &Connection, opacity: f64) -> AppResult<f64> {
    if !opacity.is_finite() {
        return Err(AppError::ValidationError(
            "Opacity must be a finite number".to_string(),
        ));
    }
    let clamped = opacity.clamp(HUD_OPACITY_MIN, HUD_OPACITY_MAX);
    set_value(conn, KEY_OPACITY, &clamped.to_string())?;
    Ok(clamped)
}

pub fn save_always_on_top(conn: &Connection, enabled: bool) -> AppResult<bool> {
    set_value(
        conn,
        KEY_ALWAYS_ON_TOP,
        if enabled { "true" } else { "false" },
    )?;
    Ok(enabled)
}

pub fn save_show_in_taskbar(conn: &Connection, enabled: bool) -> AppResult<bool> {
    set_value(
        conn,
        KEY_SHOW_IN_TASKBAR,
        if enabled { "true" } else { "false" },
    )?;
    Ok(enabled)
}

/// Persists (or clears when `None` or blank) the configured Obsidian Vault directory path.
pub fn save_obsidian_vault_dir(conn: &Connection, dir: Option<&str>) -> AppResult<Option<String>> {
    let normalized = dir
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);
    set_value(
        conn,
        KEY_OBSIDIAN_VAULT_DIR,
        normalized.as_deref().unwrap_or(""),
    )?;
    Ok(normalized)
}

/// Validates and persists all three global hotkey bindings atomically in a single transaction.
pub fn save_hotkeys(
    conn: &mut Connection,
    toggle: &str,
    switcher: &str,
    ghost: &str,
) -> AppResult<()> {
    let toggle_trimmed = toggle.trim();
    let switcher_trimmed = switcher.trim();
    let ghost_trimmed = ghost.trim();

    if toggle_trimmed.is_empty() || switcher_trimmed.is_empty() || ghost_trimmed.is_empty() {
        return Err(AppError::ValidationError(
            "Shortcut cannot be empty.".to_string(),
        ));
    }

    if toggle_trimmed.eq_ignore_ascii_case(switcher_trimmed)
        || toggle_trimmed.eq_ignore_ascii_case(ghost_trimmed)
        || switcher_trimmed.eq_ignore_ascii_case(ghost_trimmed)
    {
        return Err(AppError::ValidationError(
            "All three shortcuts must be distinct.".to_string(),
        ));
    }

    let now = now_ms();
    let tx = conn.transaction()?;
    tx.execute(
        "INSERT INTO app_settings (key, value, updated_at)
         VALUES (?1, ?2, ?7), (?3, ?4, ?7), (?5, ?6, ?7)
         ON CONFLICT(key) DO UPDATE SET
             value = excluded.value,
             updated_at = excluded.updated_at",
        params![
            KEY_HOTKEY_TOGGLE,
            toggle_trimmed,
            KEY_HOTKEY_SWITCHER,
            switcher_trimmed,
            KEY_HOTKEY_GHOST,
            ghost_trimmed,
            now
        ],
    )?;
    tx.commit()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::open_test_db;

    #[test]
    fn default_settings_returned_on_empty_table() {
        let conn = open_test_db();
        let settings = get_all_settings(&conn).expect("get default settings");
        assert_eq!(settings.active_project_id, None);
        assert_eq!(settings.hud_mode, HudMode::Expanded);
        assert!((settings.opacity - HUD_OPACITY_DEFAULT).abs() < f64::EPSILON);
        assert!(settings.always_on_top);
        assert_eq!(settings.window_x, None);
        assert_eq!(settings.window_y, None);
        assert_eq!(settings.hotkey_toggle, "Ctrl+Alt+H");
        assert_eq!(settings.hotkey_switcher, "Ctrl+Alt+Space");
        assert_eq!(settings.hotkey_ghost, "Ctrl+Alt+G");
        assert!(!settings.ghost_mode);
        assert!(!settings.autostart_enabled);
        assert_eq!(settings.obsidian_vault_dir, None);
        assert!(settings.show_in_taskbar);
    }

    #[test]
    fn save_show_in_taskbar_persists_and_defaults_safely() {
        let conn = open_test_db();

        assert!(
            get_all_settings(&conn)
                .expect("default settings")
                .show_in_taskbar
        );

        let disabled = save_show_in_taskbar(&conn, false).expect("disable show_in_taskbar");
        assert!(!disabled);
        assert!(
            !get_all_settings(&conn)
                .expect("reload disabled")
                .show_in_taskbar
        );

        let enabled = save_show_in_taskbar(&conn, true).expect("enable show_in_taskbar");
        assert!(enabled);
        assert!(
            get_all_settings(&conn)
                .expect("reload enabled")
                .show_in_taskbar
        );

        // Malformed stored values fall back safely to true.
        set_value(&conn, KEY_SHOW_IN_TASKBAR, "invalid").expect("set malformed value");
        assert!(
            get_all_settings(&conn)
                .expect("reload malformed")
                .show_in_taskbar
        );
    }

    #[test]
    fn save_obsidian_vault_dir_persists_trims_and_clears() {
        let conn = open_test_db();

        let saved =
            save_obsidian_vault_dir(&conn, Some("  D:\\Vault\\TaskHUD  ")).expect("save vault dir");
        assert_eq!(saved.as_deref(), Some("D:\\Vault\\TaskHUD"));

        let loaded = get_all_settings(&conn).expect("reload settings");
        assert_eq!(
            loaded.obsidian_vault_dir.as_deref(),
            Some("D:\\Vault\\TaskHUD")
        );

        let cleared_blank =
            save_obsidian_vault_dir(&conn, Some("   ")).expect("clear blank vault dir");
        assert_eq!(cleared_blank, None);
        assert_eq!(
            get_all_settings(&conn)
                .expect("reload cleared")
                .obsidian_vault_dir,
            None
        );

        save_obsidian_vault_dir(&conn, Some("C:\\Notes")).expect("set again");
        let cleared_none = save_obsidian_vault_dir(&conn, None).expect("clear none");
        assert_eq!(cleared_none, None);
        assert_eq!(
            get_all_settings(&conn)
                .expect("reload none")
                .obsidian_vault_dir,
            None
        );
    }

    #[test]
    fn save_opacity_clamps_to_valid_range_and_rejects_nan() {
        let conn = open_test_db();

        let low = save_opacity(&conn, 0.10).expect("clamp low opacity");
        assert!((low - HUD_OPACITY_MIN).abs() < f64::EPSILON);

        let high = save_opacity(&conn, 1.85).expect("clamp high opacity");
        assert!((high - HUD_OPACITY_MAX).abs() < f64::EPSILON);

        let mid = save_opacity(&conn, 0.72).expect("save valid opacity");
        assert!((mid - 0.72).abs() < f64::EPSILON);

        let loaded = get_all_settings(&conn).expect("reload settings");
        assert!((loaded.opacity - 0.72).abs() < f64::EPSILON);

        assert!(save_opacity(&conn, f64::NAN).is_err());
        assert!(save_opacity(&conn, f64::INFINITY).is_err());
    }

    #[test]
    fn save_and_reload_window_position_mode_and_always_on_top() {
        let conn = open_test_db();

        save_window_position(&conn, 1280.0, 64.0).expect("save position");
        save_hud_mode(&conn, HudMode::Pill).expect("save mode");
        let aot = save_always_on_top(&conn, false).expect("save always_on_top");
        assert!(!aot);

        let loaded = get_all_settings(&conn).expect("reload");
        assert_eq!(loaded.window_x, Some(1280.0));
        assert_eq!(loaded.window_y, Some(64.0));
        assert_eq!(loaded.hud_mode, HudMode::Pill);
        assert!(!loaded.always_on_top);
    }

    #[test]
    fn save_hotkeys_persists_all_three_and_rejects_empty_or_duplicates() {
        let mut conn = open_test_db();

        save_hotkeys(
            &mut conn,
            "  Ctrl+Shift+H ",
            "Ctrl+Shift+Space",
            "Ctrl+Shift+G",
        )
        .expect("save valid hotkeys");

        let loaded = get_all_settings(&conn).expect("reload settings");
        assert_eq!(loaded.hotkey_toggle, "Ctrl+Shift+H");
        assert_eq!(loaded.hotkey_switcher, "Ctrl+Shift+Space");
        assert_eq!(loaded.hotkey_ghost, "Ctrl+Shift+G");

        // Reject empty hotkey without overwriting persisted values.
        assert!(save_hotkeys(&mut conn, "   ", "Ctrl+Alt+Space", "Ctrl+Alt+G").is_err());
        assert!(save_hotkeys(&mut conn, "Ctrl+Alt+H", "", "Ctrl+Alt+G").is_err());
        assert!(save_hotkeys(&mut conn, "Ctrl+Alt+H", "Ctrl+Alt+Space", " ").is_err());

        // Reject duplicate hotkeys (case-insensitive).
        assert!(save_hotkeys(&mut conn, "Ctrl+Alt+H", "ctrl+alt+h", "Ctrl+Alt+G").is_err());
        assert!(save_hotkeys(&mut conn, "Ctrl+Alt+H", "Ctrl+Alt+Space", "Ctrl+Alt+H").is_err());
        assert!(save_hotkeys(&mut conn, "Ctrl+Alt+H", "Ctrl+Alt+G", "ctrl+alt+g").is_err());

        let unchanged = get_all_settings(&conn).expect("reload unchanged settings");
        assert_eq!(unchanged.hotkey_toggle, "Ctrl+Shift+H");
        assert_eq!(unchanged.hotkey_switcher, "Ctrl+Shift+Space");
        assert_eq!(unchanged.hotkey_ghost, "Ctrl+Shift+G");
    }
}
