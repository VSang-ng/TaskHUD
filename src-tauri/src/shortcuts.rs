//! Global hotkey registration (`Ctrl+Alt+H`, `Ctrl+Alt+Space`, `Ctrl+Alt+G`) with soft
//! conflict handling and live rebinding without restart.
//!
//! Spec reference: `docs/01-mvp-spec.md` §4 (Flow 4), `docs/02-technical-spec.md` §5.4,
//! and `docs/04-sprint-plan-and-backlog.md` (S4-T03, S5-T02, S5-T03).

use std::str::FromStr;

use tauri::{AppHandle, Emitter, Manager};
use tauri_plugin_global_shortcut::{GlobalShortcutExt, Shortcut, ShortcutState};

use crate::db::settings_repo;
use crate::error::{AppError, AppResult};
use crate::models::dto::{HotkeysDto, EVENT_HOTKEYS_UPDATED, EVENT_SHORTCUT_WARNING};
use crate::state::AppState;
use crate::window;

const LABEL_TOGGLE: &str = "Show / Hide HUD";
const LABEL_SWITCHER: &str = "Quick Switcher";
const LABEL_GHOST: &str = "Ghost Mode";

/// Registers the three global hotkeys (`toggle_hotkey`, `switcher_hotkey`, `ghost_hotkey`)
/// via `tauri-plugin-global-shortcut` v2, firing only on `ShortcutState::Pressed`.
///
/// Never panics on invalid hotkey strings or OS-level shortcut conflicts (e.g. EVKey,
/// PowerToys, Discord). Any failure is recorded in `AppState.warnings`, emitted over
/// `hud://shortcut-warning`, and returned in the `Vec<String>` warning list.
pub fn register_shortcuts(
    app: &AppHandle,
    toggle_hotkey: &str,
    switcher_hotkey: &str,
    ghost_hotkey: &str,
) -> Vec<String> {
    let mut warnings = Vec::new();
    let mut registered_toggle: Option<Shortcut> = None;
    let mut registered_switcher: Option<Shortcut> = None;

    // 1. Toggle HUD Visibility (`Ctrl+Alt+H`) — non-activating (`SW_SHOWNOACTIVATE`)
    match parse_hotkey(toggle_hotkey, LABEL_TOGGLE) {
        Ok(shortcut) => match register_toggle_handler(app, shortcut) {
            Ok(()) => {
                registered_toggle = Some(shortcut);
            }
            Err(err) => {
                let msg = format_conflict_warning(LABEL_TOGGLE, toggle_hotkey, &err);
                record_warning(app, &mut warnings, msg);
            }
        },
        Err(msg) => {
            record_warning(app, &mut warnings, msg);
        }
    }

    // 2. Quick Switcher & Quick Capture (`Ctrl+Alt+Space`) — focus capture & restore
    match parse_hotkey(switcher_hotkey, LABEL_SWITCHER) {
        Ok(shortcut) => {
            if registered_toggle == Some(shortcut) {
                let msg = format!(
                    "{LABEL_SWITCHER} shortcut '{}' conflicts with {LABEL_TOGGLE}. TaskHUD remains fully usable via mouse and the System Tray.",
                    switcher_hotkey.trim()
                );
                record_warning(app, &mut warnings, msg);
            } else {
                match register_switcher_handler(app, shortcut) {
                    Ok(()) => {
                        registered_switcher = Some(shortcut);
                    }
                    Err(err) => {
                        let msg = format_conflict_warning(LABEL_SWITCHER, switcher_hotkey, &err);
                        record_warning(app, &mut warnings, msg);
                    }
                }
            }
        }
        Err(msg) => {
            record_warning(app, &mut warnings, msg);
        }
    }

    // 3. Toggle Ghost Click-Through Mode (`Ctrl+Alt+G`)
    match parse_hotkey(ghost_hotkey, LABEL_GHOST) {
        Ok(shortcut) => {
            if registered_toggle == Some(shortcut) || registered_switcher == Some(shortcut) {
                let conflict_with = if registered_toggle == Some(shortcut) {
                    LABEL_TOGGLE
                } else {
                    LABEL_SWITCHER
                };
                let msg = format!(
                    "{LABEL_GHOST} shortcut '{}' conflicts with {conflict_with}. TaskHUD remains fully usable via mouse and the System Tray.",
                    ghost_hotkey.trim()
                );
                record_warning(app, &mut warnings, msg);
            } else if let Err(err) = register_ghost_handler(app, shortcut) {
                let msg = format_conflict_warning(LABEL_GHOST, ghost_hotkey, &err);
                record_warning(app, &mut warnings, msg);
            }
        }
        Err(msg) => {
            record_warning(app, &mut warnings, msg);
        }
    }

    warnings
}

/// Validated and parsed hotkey trio ready for registration and persistence.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedHotkeys {
    pub toggle_str: String,
    pub toggle_shortcut: Shortcut,
    pub switcher_str: String,
    pub switcher_shortcut: Shortcut,
    pub ghost_str: String,
    pub ghost_shortcut: Shortcut,
}

/// Validates and parses all three hotkey strings before touching any active registrations.
/// Rejects empty, unparseable, or pairwise duplicate hotkeys (including modifier-order equivalents).
pub fn validate_and_parse_hotkeys(
    toggle: &str,
    switcher: &str,
    ghost: &str,
) -> AppResult<ParsedHotkeys> {
    let toggle_trimmed = toggle.trim();
    let switcher_trimmed = switcher.trim();
    let ghost_trimmed = ghost.trim();

    if toggle_trimmed.is_empty() || switcher_trimmed.is_empty() || ghost_trimmed.is_empty() {
        return Err(AppError::ValidationError(
            "Shortcut cannot be empty.".to_string(),
        ));
    }

    let toggle_sc = Shortcut::from_str(toggle_trimmed).map_err(|err| {
        AppError::ValidationError(format!(
            "Invalid {LABEL_TOGGLE} shortcut '{toggle_trimmed}': {err}"
        ))
    })?;
    let switcher_sc = Shortcut::from_str(switcher_trimmed).map_err(|err| {
        AppError::ValidationError(format!(
            "Invalid {LABEL_SWITCHER} shortcut '{switcher_trimmed}': {err}"
        ))
    })?;
    let ghost_sc = Shortcut::from_str(ghost_trimmed).map_err(|err| {
        AppError::ValidationError(format!(
            "Invalid {LABEL_GHOST} shortcut '{ghost_trimmed}': {err}"
        ))
    })?;

    if toggle_trimmed.eq_ignore_ascii_case(switcher_trimmed)
        || toggle_trimmed.eq_ignore_ascii_case(ghost_trimmed)
        || switcher_trimmed.eq_ignore_ascii_case(ghost_trimmed)
        || toggle_sc == switcher_sc
        || toggle_sc == ghost_sc
        || switcher_sc == ghost_sc
    {
        return Err(AppError::ValidationError(
            "All three shortcuts must be distinct.".to_string(),
        ));
    }

    Ok(ParsedHotkeys {
        toggle_str: toggle_trimmed.to_string(),
        toggle_shortcut: toggle_sc,
        switcher_str: switcher_trimmed.to_string(),
        switcher_shortcut: switcher_sc,
        ghost_str: ghost_trimmed.to_string(),
        ghost_shortcut: ghost_sc,
    })
}

/// Validates, rebinds, and persists all three global shortcuts immediately without restarting.
///
/// Validation runs BEFORE unregistering existing shortcuts so invalid input never drops
/// working hotkeys. OS-level conflicts on registration are returned as soft warnings.
pub fn rebind_shortcuts(
    app: &AppHandle,
    state: &AppState,
    toggle: &str,
    switcher: &str,
    ghost: &str,
) -> AppResult<Vec<String>> {
    let parsed = validate_and_parse_hotkeys(toggle, switcher, ghost)?;

    app.global_shortcut().unregister_all().map_err(|err| {
        AppError::ShortcutConflict(format!("Failed to unregister previous shortcuts: {err}"))
    })?;

    let mut warnings = Vec::new();

    if let Err(err) = register_toggle_handler(app, parsed.toggle_shortcut) {
        warnings.push(format_conflict_warning(
            LABEL_TOGGLE,
            &parsed.toggle_str,
            &err,
        ));
    }
    if let Err(err) = register_switcher_handler(app, parsed.switcher_shortcut) {
        warnings.push(format_conflict_warning(
            LABEL_SWITCHER,
            &parsed.switcher_str,
            &err,
        ));
    }
    if let Err(err) = register_ghost_handler(app, parsed.ghost_shortcut) {
        warnings.push(format_conflict_warning(
            LABEL_GHOST,
            &parsed.ghost_str,
            &err,
        ));
    }

    state.with_db(|conn| {
        settings_repo::save_hotkeys(
            conn,
            &parsed.toggle_str,
            &parsed.switcher_str,
            &parsed.ghost_str,
        )
    })?;
    state.replace_warnings(warnings.clone());

    let updated_payload = HotkeysDto {
        hotkey_toggle: parsed.toggle_str,
        hotkey_switcher: parsed.switcher_str,
        hotkey_ghost: parsed.ghost_str,
    };
    let _ = app.emit(EVENT_HOTKEYS_UPDATED, &updated_payload);

    for warning in &warnings {
        let _ = app.emit(EVENT_SHORTCUT_WARNING, warning);
    }

    Ok(warnings)
}

fn register_toggle_handler(app: &AppHandle, shortcut: Shortcut) -> Result<(), String> {
    app.global_shortcut()
        .on_shortcut(shortcut, |app, _shortcut, event| {
            if event.state() == ShortcutState::Pressed {
                let _ = window::toggle_visibility_no_activate(app);
            }
        })
        .map_err(|err| err.to_string())
}

fn register_switcher_handler(app: &AppHandle, shortcut: Shortcut) -> Result<(), String> {
    app.global_shortcut()
        .on_shortcut(shortcut, |app, _shortcut, event| {
            if event.state() == ShortcutState::Pressed {
                if let Some(state) = app.try_state::<AppState>() {
                    let _ = window::open_for_switcher(app, &state);
                }
            }
        })
        .map_err(|err| err.to_string())
}

fn register_ghost_handler(app: &AppHandle, shortcut: Shortcut) -> Result<(), String> {
    app.global_shortcut()
        .on_shortcut(shortcut, |app, _shortcut, event| {
            if event.state() == ShortcutState::Pressed {
                if let Some(state) = app.try_state::<AppState>() {
                    let _ = window::toggle_ghost_mode(app, &state);
                }
            }
        })
        .map_err(|err| err.to_string())
}

fn parse_hotkey(raw: &str, label: &str) -> Result<Shortcut, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(format!(
            "{label} shortcut is not configured. TaskHUD remains fully usable via mouse and the System Tray."
        ));
    }

    Shortcut::from_str(trimmed).map_err(|err| {
        format!(
            "Invalid {label} shortcut '{trimmed}' ({err}). TaskHUD remains fully usable via mouse and the System Tray."
        )
    })
}

fn format_conflict_warning(label: &str, raw: &str, err_detail: &str) -> String {
    format!(
        "Could not register global shortcut '{}' for {label} (may be in use by another app: {err_detail}). TaskHUD remains fully usable via mouse and the System Tray.",
        raw.trim()
    )
}

fn record_warning(app: &AppHandle, warnings: &mut Vec<String>, message: String) {
    if let Some(state) = app.try_state::<AppState>() {
        state.push_warning(message.clone());
    }
    let _ = app.emit(EVENT_SHORTCUT_WARNING, &message);
    warnings.push(message);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::dto::{
        DEFAULT_HOTKEY_GHOST, DEFAULT_HOTKEY_SWITCHER, DEFAULT_HOTKEY_TOGGLE,
    };

    #[test]
    fn default_hotkeys_parse_successfully_and_are_distinct() {
        let parsed = validate_and_parse_hotkeys(
            DEFAULT_HOTKEY_TOGGLE,
            DEFAULT_HOTKEY_SWITCHER,
            DEFAULT_HOTKEY_GHOST,
        );
        assert!(
            parsed.is_ok(),
            "Expected default hotkeys to parse: {parsed:?}"
        );
        let hotkeys = parsed.expect("parsed defaults");
        assert_eq!(hotkeys.toggle_str, "Ctrl+Alt+H");
        assert_eq!(hotkeys.switcher_str, "Ctrl+Alt+Space");
        assert_eq!(hotkeys.ghost_str, "Ctrl+Alt+G");
        assert_ne!(hotkeys.toggle_shortcut, hotkeys.switcher_shortcut);
        assert_ne!(hotkeys.toggle_shortcut, hotkeys.ghost_shortcut);
        assert_ne!(hotkeys.switcher_shortcut, hotkeys.ghost_shortcut);
    }

    #[test]
    fn invalid_or_empty_hotkeys_return_warning_without_panic() {
        let empty = parse_hotkey("   ", LABEL_TOGGLE);
        assert!(empty.is_err());

        let invalid = parse_hotkey("Ctrl+Alt+NotARealKey123", LABEL_SWITCHER);
        assert!(invalid.is_err());
    }

    #[test]
    fn validate_and_parse_hotkeys_rejects_empty_invalid_and_duplicates() {
        // Empty input rejected
        assert!(validate_and_parse_hotkeys("  ", "Ctrl+Alt+Space", "Ctrl+Alt+G").is_err());
        assert!(validate_and_parse_hotkeys("Ctrl+Alt+H", "", "Ctrl+Alt+G").is_err());
        assert!(validate_and_parse_hotkeys("Ctrl+Alt+H", "Ctrl+Alt+Space", " ").is_err());

        // Invalid key name rejected
        assert!(
            validate_and_parse_hotkeys("Ctrl+Alt+NotAKey", "Ctrl+Alt+Space", "Ctrl+Alt+G").is_err()
        );
        assert!(
            validate_and_parse_hotkeys("Ctrl+Alt+H", "Ctrl+Alt+Space", "Invalid+Key999").is_err()
        );

        // Exact & case-insensitive duplicates rejected
        assert!(validate_and_parse_hotkeys("Ctrl+Alt+H", "ctrl+alt+h", "Ctrl+Alt+G").is_err());
        assert!(validate_and_parse_hotkeys("Ctrl+Alt+H", "Ctrl+Alt+Space", "Ctrl+Alt+H").is_err());
        assert!(validate_and_parse_hotkeys("Ctrl+Alt+H", "Ctrl+Alt+G", "Ctrl+Alt+G").is_err());

        // Modifier-order equivalent duplicates rejected via parsed Shortcut equality
        assert!(validate_and_parse_hotkeys("Ctrl+Alt+H", "Alt+Ctrl+H", "Ctrl+Alt+G").is_err());

        // Valid custom bindings with surrounding whitespace succeed and trim cleanly
        let custom =
            validate_and_parse_hotkeys(" Ctrl+Shift+H ", "Ctrl+Shift+Space", "  Ctrl+Shift+G")
                .expect("custom distinct bindings");
        assert_eq!(custom.toggle_str, "Ctrl+Shift+H");
        assert_eq!(custom.switcher_str, "Ctrl+Shift+Space");
        assert_eq!(custom.ghost_str, "Ctrl+Shift+G");
    }
}
