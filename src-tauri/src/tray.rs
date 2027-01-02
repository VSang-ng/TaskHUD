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
                let ops = TauriTrayToggleOps { app };
                toggle_pill_mode_with(&ops, &state);
            }
        }
        MENU_QUICK_SWITCHER => {
            if let Some(state) = app.try_state::<AppState>() {
                let _ = window::open_for_switcher(app, &state);
            }
        }
        MENU_ALWAYS_ON_TOP => {
            if let Some(state) = app.try_state::<AppState>() {
                let ops = TauriTrayToggleOps { app };
                toggle_always_on_top_with(&ops, &state);
            }
        }
        MENU_GHOST_MODE => {
            if let Some(state) = app.try_state::<AppState>() {
                if let Err(err) = window::toggle_ghost_mode(app, &state) {
                    log::warn!("Tray failed to toggle Ghost Mode: {err}");
                    sync_ghost_check(&state, state.is_ghost_mode());
                }
            }
        }
        MENU_AUTOSTART => {
            if let Some(state) = app.try_state::<AppState>() {
                let ops = TauriTrayToggleOps { app };
                toggle_autostart_with(&ops, &state);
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

/// Testable boundary abstracting runtime window, autostart, tray checkmark, and event operations
/// so tray toggle apply-then-persist and rollback semantics can be verified deterministically.
pub(crate) trait TrayToggleOps {
    fn apply_hud_mode(
        &self,
        state: &AppState,
        mode: HudMode,
        expanded_height: f64,
    ) -> AppResult<()>;
    fn show_no_activate_if_hidden(&self);
    fn emit_mode_changed(&self, mode: HudMode);
    fn apply_always_on_top(&self, enabled: bool) -> AppResult<()>;
    fn sync_always_on_top_check(&self, state: &AppState, enabled: bool);
    fn emit_always_on_top_changed(&self, enabled: bool);
    fn is_autostart_enabled(&self) -> AppResult<bool>;
    fn set_autostart_enabled(&self, enabled: bool) -> AppResult<()>;
    fn sync_autostart_check(&self, state: &AppState, enabled: bool);
}

struct TauriTrayToggleOps<'a> {
    app: &'a AppHandle,
}

impl TrayToggleOps for TauriTrayToggleOps<'_> {
    fn apply_hud_mode(
        &self,
        _state: &AppState,
        mode: HudMode,
        expanded_height: f64,
    ) -> AppResult<()> {
        window::set_mode(self.app, mode, expanded_height).map(|_| ())
    }

    fn show_no_activate_if_hidden(&self) {
        let _ = window::show_no_activate_if_hidden(self.app);
    }

    fn emit_mode_changed(&self, mode: HudMode) {
        let _ = self.app.emit(EVENT_MODE_CHANGED, mode);
    }

    fn apply_always_on_top(&self, enabled: bool) -> AppResult<()> {
        window::set_always_on_top(self.app, enabled).map(|_| ())
    }

    fn sync_always_on_top_check(&self, state: &AppState, enabled: bool) {
        sync_always_on_top_check(state, enabled);
    }

    fn emit_always_on_top_changed(&self, enabled: bool) {
        let _ = self.app.emit(EVENT_ALWAYS_ON_TOP_CHANGED, enabled);
    }

    fn is_autostart_enabled(&self) -> AppResult<bool> {
        self.app
            .autolaunch()
            .is_enabled()
            .map_err(|err| AppError::WindowError(format!("Failed to query autostart state: {err}")))
    }

    fn set_autostart_enabled(&self, enabled: bool) -> AppResult<()> {
        let manager = self.app.autolaunch();
        if enabled {
            manager.enable().map_err(|err| {
                AppError::WindowError(format!("Failed to enable Start with Windows: {err}"))
            })
        } else {
            manager.disable().map_err(|err| {
                AppError::WindowError(format!("Failed to disable Start with Windows: {err}"))
            })
        }
    }

    fn sync_autostart_check(&self, state: &AppState, enabled: bool) {
        sync_autostart_check(state, enabled);
    }
}

pub(crate) fn opposite_hud_mode(mode: HudMode) -> HudMode {
    match mode {
        HudMode::Pill => HudMode::Expanded,
        HudMode::Expanded => HudMode::Pill,
    }
}

/// Toggles Pill <-> Expanded mode using strict apply-then-persist semantics:
/// applies the native window resize first, persists to SQLite only on success, and rolls back
/// the window mode if SQLite persistence fails.
pub(crate) fn toggle_pill_mode_with<O: TrayToggleOps>(ops: &O, state: &AppState) {
    let current = state.get_hud_mode_cache();
    let next = opposite_hud_mode(current);
    let expanded_height = state.get_last_expanded_height();

    if let Err(err) = ops.apply_hud_mode(state, next, expanded_height) {
        log::warn!("Tray failed to apply HUD mode {next:?}: {err}");
        return;
    }

    if let Err(db_err) = state.with_db(|conn| settings_repo::save_hud_mode(conn, next)) {
        log::warn!("Tray failed to persist HUD mode {next:?}; rolling back: {db_err}");
        if let Err(rb_err) = ops.apply_hud_mode(state, current, expanded_height) {
            log::warn!("Tray failed to roll back HUD mode to {current:?} after DB error: {rb_err}");
            // Live window remained in `next`; keep UI synchronized with the live window.
            ops.emit_mode_changed(next);
        }
        return;
    }

    ops.show_no_activate_if_hidden();
    ops.emit_mode_changed(next);
}

/// Toggles Always-on-Top using strict apply-then-persist semantics:
/// reads SQLite as authoritative state (immune to OS CheckMenuItem auto-toggle timing),
/// applies the native window flag first, persists only if applying succeeded, and rolls back
/// cleanly on persistence failure.
pub(crate) fn toggle_always_on_top_with<O: TrayToggleOps>(ops: &O, state: &AppState) {
    let current =
        match state.with_db(|conn| Ok(settings_repo::get_all_settings(conn)?.always_on_top)) {
            Ok(value) => value,
            Err(err) => {
                log::warn!("Tray failed to read always_on_top setting: {err}");
                return;
            }
        };
    let target = !current;

    if let Err(err) = ops.apply_always_on_top(target) {
        log::warn!("Tray failed to apply always_on_top={target}: {err}");
        ops.sync_always_on_top_check(state, current);
        return;
    }

    if let Err(db_err) = state.with_db(|conn| settings_repo::save_always_on_top(conn, target)) {
        log::warn!("Tray failed to persist always_on_top={target}; rolling back: {db_err}");
        match ops.apply_always_on_top(current) {
            Ok(()) => ops.sync_always_on_top_check(state, current),
            Err(rb_err) => {
                log::warn!(
                    "Tray failed to roll back always_on_top={current} after DB error: {rb_err}"
                );
                // Live window stayed at `target`; keep tray and UI aligned with the OS window.
                ops.sync_always_on_top_check(state, target);
                ops.emit_always_on_top_changed(target);
            }
        }
        return;
    }

    ops.sync_always_on_top_check(state, target);
    ops.emit_always_on_top_changed(target);
}

/// Toggles OS autostart (apply-first) and reconciles the Tray checkbox against the live OS state.
pub(crate) fn toggle_autostart_with<O: TrayToggleOps>(ops: &O, state: &AppState) {
    let current = ops.is_autostart_enabled().unwrap_or(false);
    let target = !current;
    let applied = match ops.set_autostart_enabled(target) {
        Ok(()) => ops.is_autostart_enabled().unwrap_or(target),
        Err(err) => {
            log::warn!("Tray failed to set autostart={target}: {err}");
            ops.is_autostart_enabled().unwrap_or(current)
        }
    };
    ops.sync_autostart_check(state, applied);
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

#[cfg(test)]
mod tests {
    use std::path::PathBuf;
    use std::sync::Mutex;

    use super::*;
    use crate::db::open_test_db;

    struct MockTrayToggleOps {
        events: Mutex<Vec<String>>,
        fail_apply_mode: bool,
        fail_apply_always_on_top: bool,
        autostart_enabled: Mutex<bool>,
        fail_set_autostart: bool,
    }

    impl MockTrayToggleOps {
        fn new() -> Self {
            Self {
                events: Mutex::new(Vec::new()),
                fail_apply_mode: false,
                fail_apply_always_on_top: false,
                autostart_enabled: Mutex::new(false),
                fail_set_autostart: false,
            }
        }

        fn push(&self, event: String) {
            self.events
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .push(event);
        }

        fn recorded(&self) -> Vec<String> {
            self.events
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .clone()
        }
    }

    impl TrayToggleOps for MockTrayToggleOps {
        fn apply_hud_mode(
            &self,
            state: &AppState,
            mode: HudMode,
            expanded_height: f64,
        ) -> AppResult<()> {
            if self.fail_apply_mode {
                self.push(format!("apply_mode:{}:err", mode.as_str()));
                return Err(AppError::WindowError("simulated mode failure".to_string()));
            }
            state.set_hud_mode_cache(mode);
            self.push(format!(
                "apply_mode:{}:{}",
                mode.as_str(),
                expanded_height as i64
            ));
            Ok(())
        }

        fn show_no_activate_if_hidden(&self) {
            self.push("show_no_activate".to_string());
        }

        fn emit_mode_changed(&self, mode: HudMode) {
            self.push(format!("emit_mode:{}", mode.as_str()));
        }

        fn apply_always_on_top(&self, enabled: bool) -> AppResult<()> {
            if self.fail_apply_always_on_top {
                self.push(format!("apply_aot:{enabled}:err"));
                return Err(AppError::WindowError("simulated aot failure".to_string()));
            }
            self.push(format!("apply_aot:{enabled}"));
            Ok(())
        }

        fn sync_always_on_top_check(&self, _state: &AppState, enabled: bool) {
            self.push(format!("tray_aot:{enabled}"));
        }

        fn emit_always_on_top_changed(&self, enabled: bool) {
            self.push(format!("emit_aot:{enabled}"));
        }

        fn is_autostart_enabled(&self) -> AppResult<bool> {
            Ok(*self
                .autostart_enabled
                .lock()
                .unwrap_or_else(|p| p.into_inner()))
        }

        fn set_autostart_enabled(&self, enabled: bool) -> AppResult<()> {
            if self.fail_set_autostart {
                self.push(format!("set_autostart:{enabled}:err"));
                return Err(AppError::WindowError(
                    "simulated autostart failure".to_string(),
                ));
            }
            *self
                .autostart_enabled
                .lock()
                .unwrap_or_else(|p| p.into_inner()) = enabled;
            self.push(format!("set_autostart:{enabled}"));
            Ok(())
        }

        fn sync_autostart_check(&self, _state: &AppState, enabled: bool) {
            self.push(format!("tray_autostart:{enabled}"));
        }
    }

    fn new_test_state() -> AppState {
        AppState::new(open_test_db(), PathBuf::from("."))
    }

    #[test]
    fn toggle_pill_mode_applies_before_persisting_and_skips_db_on_apply_failure() {
        let state = new_test_state();
        state.set_hud_mode_cache(HudMode::Expanded);

        // 1. Apply failure -> SQLite and cache remain Expanded, no event emitted.
        let mut failing_ops = MockTrayToggleOps::new();
        failing_ops.fail_apply_mode = true;
        toggle_pill_mode_with(&failing_ops, &state);
        assert_eq!(state.get_hud_mode_cache(), HudMode::Expanded);
        let persisted_after_err = state
            .with_db(|conn| settings_repo::get_all_settings(conn))
            .expect("read settings");
        assert_eq!(persisted_after_err.hud_mode, HudMode::Expanded);
        assert_eq!(failing_ops.recorded(), vec!["apply_mode:pill:err"]);

        // 2. Apply success -> persists Pill to SQLite, updates cache, shows & emits.
        let ops = MockTrayToggleOps::new();
        toggle_pill_mode_with(&ops, &state);
        assert_eq!(state.get_hud_mode_cache(), HudMode::Pill);
        let persisted = state
            .with_db(|conn| settings_repo::get_all_settings(conn))
            .expect("read settings");
        assert_eq!(persisted.hud_mode, HudMode::Pill);
        assert_eq!(
            ops.recorded(),
            vec!["apply_mode:pill:480", "show_no_activate", "emit_mode:pill"]
        );
    }

    #[test]
    fn toggle_pill_mode_rolls_back_window_and_cache_when_db_persist_fails() {
        let state = new_test_state();
        state.set_hud_mode_cache(HudMode::Expanded);
        // Drop `app_settings` so persisting `hud_mode` deterministically fails.
        state
            .with_db(|conn| {
                conn.execute_batch("DROP TABLE app_settings")?;
                Ok(())
            })
            .expect("drop app_settings");

        let ops = MockTrayToggleOps::new();
        toggle_pill_mode_with(&ops, &state);

        assert_eq!(state.get_hud_mode_cache(), HudMode::Expanded);
        assert_eq!(
            ops.recorded(),
            vec!["apply_mode:pill:480", "apply_mode:expanded:480"]
        );
    }

    #[test]
    fn toggle_always_on_top_applies_before_persisting_and_rolls_back_on_failure() {
        let state = new_test_state();
        // Default `always_on_top` is true.

        // 1. Apply failure -> SQLite stays true, tray check reverts to true, no event emitted.
        let mut failing_ops = MockTrayToggleOps::new();
        failing_ops.fail_apply_always_on_top = true;
        toggle_always_on_top_with(&failing_ops, &state);
        let persisted = state
            .with_db(|conn| settings_repo::get_all_settings(conn))
            .expect("read settings");
        assert!(persisted.always_on_top);
        assert_eq!(
            failing_ops.recorded(),
            vec!["apply_aot:false:err", "tray_aot:true"]
        );

        // 2. Apply success -> persists false, syncs tray check, emits event.
        let ops = MockTrayToggleOps::new();
        toggle_always_on_top_with(&ops, &state);
        let persisted = state
            .with_db(|conn| settings_repo::get_all_settings(conn))
            .expect("read settings");
        assert!(!persisted.always_on_top);
        assert_eq!(
            ops.recorded(),
            vec!["apply_aot:false", "tray_aot:false", "emit_aot:false"]
        );

        // 3. DB persist failure -> rolls back native window flag & tray check to false.
        state
            .with_db(|conn| {
                conn.execute_batch(
                    "CREATE TRIGGER block_aot_write BEFORE UPDATE ON app_settings
                     WHEN NEW.key = 'always_on_top'
                     BEGIN SELECT RAISE(ABORT, 'simulated db write failure'); END;",
                )?;
                Ok(())
            })
            .expect("install failing trigger");

        let rb_ops = MockTrayToggleOps::new();
        toggle_always_on_top_with(&rb_ops, &state);
        let still_false = state
            .with_db(|conn| settings_repo::get_all_settings(conn))
            .expect("read settings");
        assert!(!still_false.always_on_top);
        assert_eq!(
            rb_ops.recorded(),
            vec!["apply_aot:true", "apply_aot:false", "tray_aot:false"]
        );
    }

    #[test]
    fn toggle_autostart_applies_and_reconciles_tray_checkbox_on_success_and_failure() {
        let state = new_test_state();

        let ops = MockTrayToggleOps::new();
        toggle_autostart_with(&ops, &state);
        assert!(ops.is_autostart_enabled().expect("query autostart"));
        assert_eq!(
            ops.recorded(),
            vec!["set_autostart:true", "tray_autostart:true"]
        );

        let mut failing_ops = MockTrayToggleOps::new();
        *failing_ops.autostart_enabled.lock().unwrap() = true;
        failing_ops.fail_set_autostart = true;
        toggle_autostart_with(&failing_ops, &state);
        assert!(failing_ops.is_autostart_enabled().expect("query autostart"));
        assert_eq!(
            failing_ops.recorded(),
            vec!["set_autostart:false:err", "tray_autostart:true"]
        );
    }
}
