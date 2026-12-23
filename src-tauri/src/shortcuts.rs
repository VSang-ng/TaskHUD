//! Global hotkey registration (`Ctrl+Alt+H`, `Ctrl+Alt+Space`, `Ctrl+Alt+G`) with soft
//! conflict handling and transactional rollback-safe live rebinding without restart.
//!
//! Spec reference: `docs/01-mvp-spec.md` §4 (Flow 4), `docs/02-technical-spec.md` §5.4,
//! and `docs/04-sprint-plan-and-backlog.md` (S4-T03, S5-T02, S5-T03, A-T10).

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

/// Logical slot for each of TaskHUD's three global shortcuts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HotkeySlot {
    Toggle = 0,
    Switcher = 1,
    Ghost = 2,
}

impl HotkeySlot {
    pub const ALL: [Self; 3] = [Self::Toggle, Self::Switcher, Self::Ghost];

    pub fn index(self) -> usize {
        self as usize
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Toggle => LABEL_TOGGLE,
            Self::Switcher => LABEL_SWITCHER,
            Self::Ghost => LABEL_GHOST,
        }
    }
}

/// Abstraction over OS global shortcut registration so rebinding rollback can be verified
/// deterministically in unit tests without touching real OS hotkeys.
pub trait ShortcutBackend {
    fn register(&mut self, slot: HotkeySlot, shortcut: Shortcut) -> Result<(), String>;
    fn unregister(&mut self, shortcut: Shortcut) -> Result<(), String>;
}

struct TauriShortcutBackend<'a> {
    app: &'a AppHandle,
}

impl ShortcutBackend for TauriShortcutBackend<'_> {
    fn register(&mut self, slot: HotkeySlot, shortcut: Shortcut) -> Result<(), String> {
        match slot {
            HotkeySlot::Toggle => register_toggle_handler(self.app, shortcut),
            HotkeySlot::Switcher => register_switcher_handler(self.app, shortcut),
            HotkeySlot::Ghost => register_ghost_handler(self.app, shortcut),
        }
    }

    fn unregister(&mut self, shortcut: Shortcut) -> Result<(), String> {
        self.app
            .global_shortcut()
            .unregister(shortcut)
            .map_err(|err| err.to_string())
    }
}

/// Registers the three global hotkeys (`toggle_hotkey`, `switcher_hotkey`, `ghost_hotkey`)
/// via `tauri-plugin-global-shortcut` v2, firing only on `ShortcutState::Pressed`.
///
/// Never panics on invalid hotkey strings or OS-level shortcut conflicts (e.g. EVKey,
/// PowerToys, Discord). Any failure is recorded in `AppState.warnings`, emitted over
/// `hud://shortcut-warning`, and returned in the `Vec<String>` warning list. Successfully
/// registered bindings are recorded in `AppState.registered_shortcuts` for rollback-safe rebinds.
pub fn register_shortcuts(
    app: &AppHandle,
    toggle_hotkey: &str,
    switcher_hotkey: &str,
    ghost_hotkey: &str,
) -> Vec<String> {
    let mut warnings = Vec::new();
    let mut snapshot: [Option<Shortcut>; 3] = [None, None, None];

    // 1. Toggle HUD Visibility (`Ctrl+Alt+H`) — non-activating (`SW_SHOWNOACTIVATE`)
    match parse_hotkey(toggle_hotkey, LABEL_TOGGLE) {
        Ok(shortcut) => match register_toggle_handler(app, shortcut) {
            Ok(()) => {
                snapshot[HotkeySlot::Toggle.index()] = Some(shortcut);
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
            if snapshot[HotkeySlot::Toggle.index()] == Some(shortcut) {
                let msg = format!(
                    "{LABEL_SWITCHER} shortcut '{}' conflicts with {LABEL_TOGGLE}. TaskHUD remains fully usable via mouse and the System Tray.",
                    switcher_hotkey.trim()
                );
                record_warning(app, &mut warnings, msg);
            } else {
                match register_switcher_handler(app, shortcut) {
                    Ok(()) => {
                        snapshot[HotkeySlot::Switcher.index()] = Some(shortcut);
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
            if snapshot[HotkeySlot::Toggle.index()] == Some(shortcut)
                || snapshot[HotkeySlot::Switcher.index()] == Some(shortcut)
            {
                let conflict_with = if snapshot[HotkeySlot::Toggle.index()] == Some(shortcut) {
                    LABEL_TOGGLE
                } else {
                    LABEL_SWITCHER
                };
                let msg = format!(
                    "{LABEL_GHOST} shortcut '{}' conflicts with {conflict_with}. TaskHUD remains fully usable via mouse and the System Tray.",
                    ghost_hotkey.trim()
                );
                record_warning(app, &mut warnings, msg);
            } else {
                match register_ghost_handler(app, shortcut) {
                    Ok(()) => {
                        snapshot[HotkeySlot::Ghost.index()] = Some(shortcut);
                    }
                    Err(err) => {
                        let msg = format_conflict_warning(LABEL_GHOST, ghost_hotkey, &err);
                        record_warning(app, &mut warnings, msg);
                    }
                }
            }
        }
        Err(msg) => {
            record_warning(app, &mut warnings, msg);
        }
    }

    if let Some(state) = app.try_state::<AppState>() {
        state.set_registered_shortcuts(snapshot);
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

fn rollback_shortcuts(
    backend: &mut impl ShortcutBackend,
    newly_registered: &[(HotkeySlot, Shortcut)],
    unregistered_prev: &[(HotkeySlot, Shortcut)],
    live_snapshot: &mut [Option<Shortcut>; 3],
) {
    for &(slot, added_sc) in newly_registered {
        let _ = backend.unregister(added_sc);
        live_snapshot[slot.index()] = None;
    }

    for &(slot, prev_sc) in unregistered_prev {
        if backend.register(slot, prev_sc).is_ok() {
            live_snapshot[slot.index()] = Some(prev_sc);
        }
    }
}

/// Core transactional rebind logic decoupled from `AppHandle` for deterministic unit testing.
///
/// 1. Validates and parses all 3 shortcuts before touching any live binding.
/// 2. Unregisters ONLY slots whose shortcut actually changed (avoiding self-collision on
///    unchanged slots and cleanly supporting cross-slot swaps).
/// 3. Registers new shortcuts for changed slots.
/// 4. On ANY failure (registration conflict or DB error), unregisters newly added shortcuts,
///    restores the previous snapshot, skips DB persistence, and returns
///    `Err(AppError::ShortcutConflict(_))` (or the DB error).
pub fn rebind_shortcuts_with_backend(
    backend: &mut impl ShortcutBackend,
    state: &AppState,
    toggle: &str,
    switcher: &str,
    ghost: &str,
) -> AppResult<HotkeysDto> {
    let parsed = validate_and_parse_hotkeys(toggle, switcher, ghost)?;
    let prev_snapshot = state.get_registered_shortcuts();
    let next_shortcuts = [
        parsed.toggle_shortcut,
        parsed.switcher_shortcut,
        parsed.ghost_shortcut,
    ];
    let next_labels = [
        parsed.toggle_str.as_str(),
        parsed.switcher_str.as_str(),
        parsed.ghost_str.as_str(),
    ];

    let changed_slots: Vec<HotkeySlot> = HotkeySlot::ALL
        .into_iter()
        .filter(|slot| prev_snapshot[slot.index()] != Some(next_shortcuts[slot.index()]))
        .collect();

    let mut live_snapshot = prev_snapshot;
    let mut unregistered_prev: Vec<(HotkeySlot, Shortcut)> = Vec::new();
    let mut newly_registered: Vec<(HotkeySlot, Shortcut)> = Vec::new();

    // Unregister all changed previous bindings BEFORE registering any replacement bindings so
    // swapping shortcuts across slots (e.g. Toggle <-> Switcher) never self-collides.
    for &slot in &changed_slots {
        if let Some(old_sc) = prev_snapshot[slot.index()] {
            if let Err(err) = backend.unregister(old_sc) {
                rollback_shortcuts(backend, &[], &unregistered_prev, &mut live_snapshot);
                state.set_registered_shortcuts(live_snapshot);
                return Err(AppError::ShortcutConflict(format!(
                    "Failed to unregister previous {} shortcut: {err}",
                    slot.label()
                )));
            }
            live_snapshot[slot.index()] = None;
            unregistered_prev.push((slot, old_sc));
        }
    }

    for &slot in &changed_slots {
        let new_sc = next_shortcuts[slot.index()];
        if let Err(err) = backend.register(slot, new_sc) {
            rollback_shortcuts(
                backend,
                &newly_registered,
                &unregistered_prev,
                &mut live_snapshot,
            );
            state.set_registered_shortcuts(live_snapshot);
            return Err(AppError::ShortcutConflict(format_conflict_warning(
                slot.label(),
                next_labels[slot.index()],
                &err,
            )));
        }
        live_snapshot[slot.index()] = Some(new_sc);
        newly_registered.push((slot, new_sc));
    }

    if let Err(db_err) = state.with_db(|conn| {
        settings_repo::save_hotkeys(
            conn,
            &parsed.toggle_str,
            &parsed.switcher_str,
            &parsed.ghost_str,
        )
    }) {
        rollback_shortcuts(
            backend,
            &newly_registered,
            &unregistered_prev,
            &mut live_snapshot,
        );
        state.set_registered_shortcuts(live_snapshot);
        return Err(db_err);
    }

    state.set_registered_shortcuts(live_snapshot);
    state.replace_warnings(Vec::new());

    Ok(HotkeysDto {
        hotkey_toggle: parsed.toggle_str,
        hotkey_switcher: parsed.switcher_str,
        hotkey_ghost: parsed.ghost_str,
    })
}

/// Validates, transactionally rebinds, and persists all three global shortcuts immediately
/// without restarting. On any OS registration failure, previously active shortcuts are restored
/// and DB settings remain unchanged.
pub fn rebind_shortcuts(
    app: &AppHandle,
    state: &AppState,
    toggle: &str,
    switcher: &str,
    ghost: &str,
) -> AppResult<Vec<String>> {
    let mut backend = TauriShortcutBackend { app };
    let updated_payload =
        rebind_shortcuts_with_backend(&mut backend, state, toggle, switcher, ghost)?;
    let _ = app.emit(EVENT_HOTKEYS_UPDATED, &updated_payload);
    Ok(Vec::new())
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
    use std::collections::{HashMap, HashSet};
    use std::path::PathBuf;

    use super::*;
    use crate::db::open_test_db;
    use crate::models::dto::{
        DEFAULT_HOTKEY_GHOST, DEFAULT_HOTKEY_SWITCHER, DEFAULT_HOTKEY_TOGGLE,
    };

    #[derive(Debug, Clone, PartialEq, Eq)]
    enum Op {
        Register(HotkeySlot, Shortcut),
        Unregister(Shortcut),
    }

    struct MockShortcutBackend {
        active: HashMap<Shortcut, HotkeySlot>,
        blocked: HashSet<Shortcut>,
        ops: Vec<Op>,
    }

    impl MockShortcutBackend {
        fn with_initial(initial: &[(HotkeySlot, Shortcut)]) -> Self {
            let mut active = HashMap::new();
            for &(slot, sc) in initial {
                active.insert(sc, slot);
            }
            Self {
                active,
                blocked: HashSet::new(),
                ops: Vec::new(),
            }
        }
    }

    impl ShortcutBackend for MockShortcutBackend {
        fn register(&mut self, slot: HotkeySlot, shortcut: Shortcut) -> Result<(), String> {
            self.ops.push(Op::Register(slot, shortcut));
            if self.blocked.contains(&shortcut) {
                return Err("in use by another application".to_string());
            }
            if self.active.contains_key(&shortcut) {
                return Err("already registered (self-collision)".to_string());
            }
            self.active.insert(shortcut, slot);
            Ok(())
        }

        fn unregister(&mut self, shortcut: Shortcut) -> Result<(), String> {
            self.ops.push(Op::Unregister(shortcut));
            self.active
                .remove(&shortcut)
                .map(|_| ())
                .ok_or_else(|| "shortcut not currently registered".to_string())
        }
    }

    fn sc(raw: &str) -> Shortcut {
        Shortcut::from_str(raw).expect("valid test shortcut")
    }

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

    #[test]
    fn rebind_keeps_unchanged_slots_intact_and_persists_changed_slot() {
        let state = AppState::new(open_test_db(), PathBuf::from("."));
        let h = sc(DEFAULT_HOTKEY_TOGGLE);
        let space = sc(DEFAULT_HOTKEY_SWITCHER);
        let g = sc(DEFAULT_HOTKEY_GHOST);
        let k = sc("Ctrl+Alt+K");

        state.set_registered_shortcuts([Some(h), Some(space), Some(g)]);
        let mut backend = MockShortcutBackend::with_initial(&[
            (HotkeySlot::Toggle, h),
            (HotkeySlot::Switcher, space),
            (HotkeySlot::Ghost, g),
        ]);

        let updated = rebind_shortcuts_with_backend(
            &mut backend,
            &state,
            DEFAULT_HOTKEY_TOGGLE,
            DEFAULT_HOTKEY_SWITCHER,
            "Ctrl+Alt+K",
        )
        .expect("rebind ghost slot");

        assert_eq!(updated.hotkey_ghost, "Ctrl+Alt+K");
        // Unchanged Toggle and Switcher slots must NEVER be unregistered or re-registered.
        assert_eq!(
            backend.ops,
            vec![Op::Unregister(g), Op::Register(HotkeySlot::Ghost, k)]
        );
        assert_eq!(
            state.get_registered_shortcuts(),
            [Some(h), Some(space), Some(k)]
        );

        let persisted = state
            .with_db(|conn| settings_repo::get_all_settings(conn))
            .expect("read persisted hotkeys");
        assert_eq!(persisted.hotkey_toggle, DEFAULT_HOTKEY_TOGGLE);
        assert_eq!(persisted.hotkey_switcher, DEFAULT_HOTKEY_SWITCHER);
        assert_eq!(persisted.hotkey_ghost, "Ctrl+Alt+K");
    }

    #[test]
    fn rebind_swaps_two_slots_without_self_collision() {
        let state = AppState::new(open_test_db(), PathBuf::from("."));
        let h = sc(DEFAULT_HOTKEY_TOGGLE);
        let space = sc(DEFAULT_HOTKEY_SWITCHER);
        let g = sc(DEFAULT_HOTKEY_GHOST);

        state.set_registered_shortcuts([Some(h), Some(space), Some(g)]);
        let mut backend = MockShortcutBackend::with_initial(&[
            (HotkeySlot::Toggle, h),
            (HotkeySlot::Switcher, space),
            (HotkeySlot::Ghost, g),
        ]);

        let updated = rebind_shortcuts_with_backend(
            &mut backend,
            &state,
            DEFAULT_HOTKEY_SWITCHER,
            DEFAULT_HOTKEY_TOGGLE,
            DEFAULT_HOTKEY_GHOST,
        )
        .expect("swap toggle and switcher");

        assert_eq!(updated.hotkey_toggle, DEFAULT_HOTKEY_SWITCHER);
        assert_eq!(updated.hotkey_switcher, DEFAULT_HOTKEY_TOGGLE);
        assert_eq!(
            state.get_registered_shortcuts(),
            [Some(space), Some(h), Some(g)]
        );
        // Ghost slot stayed untouched.
        assert!(!backend.ops.contains(&Op::Unregister(g)));
        assert_eq!(backend.active.get(&space), Some(&HotkeySlot::Toggle));
        assert_eq!(backend.active.get(&h), Some(&HotkeySlot::Switcher));
        assert_eq!(backend.active.get(&g), Some(&HotkeySlot::Ghost));
    }

    #[test]
    fn rebind_rolls_back_on_conflict_and_leaves_db_and_prior_bindings_unchanged() {
        let state = AppState::new(open_test_db(), PathBuf::from("."));
        let h = sc(DEFAULT_HOTKEY_TOGGLE);
        let space = sc(DEFAULT_HOTKEY_SWITCHER);
        let g = sc(DEFAULT_HOTKEY_GHOST);
        let new_h = sc("Ctrl+Shift+H");
        let conflicting = sc("Ctrl+Alt+X");

        state.set_registered_shortcuts([Some(h), Some(space), Some(g)]);
        let mut backend = MockShortcutBackend::with_initial(&[
            (HotkeySlot::Toggle, h),
            (HotkeySlot::Switcher, space),
            (HotkeySlot::Ghost, g),
        ]);
        backend.blocked.insert(conflicting);

        let err = rebind_shortcuts_with_backend(
            &mut backend,
            &state,
            "Ctrl+Shift+H",
            "Ctrl+Alt+X",
            DEFAULT_HOTKEY_GHOST,
        )
        .expect_err("expected conflict error");

        assert!(matches!(err, AppError::ShortcutConflict(_)));

        // Newly registered `Ctrl+Shift+H` must be rolled back, previous `h` & `space` restored,
        // and unchanged `g` never touched.
        assert_eq!(
            state.get_registered_shortcuts(),
            [Some(h), Some(space), Some(g)]
        );
        assert!(!backend.active.contains_key(&new_h));
        assert!(!backend.active.contains_key(&conflicting));
        assert_eq!(backend.active.get(&h), Some(&HotkeySlot::Toggle));
        assert_eq!(backend.active.get(&space), Some(&HotkeySlot::Switcher));
        assert_eq!(backend.active.get(&g), Some(&HotkeySlot::Ghost));
        assert!(!backend.ops.contains(&Op::Unregister(g)));

        // Persisted DB hotkeys must remain at their original defaults.
        let persisted = state
            .with_db(|conn| settings_repo::get_all_settings(conn))
            .expect("read persisted hotkeys");
        assert_eq!(persisted.hotkey_toggle, DEFAULT_HOTKEY_TOGGLE);
        assert_eq!(persisted.hotkey_switcher, DEFAULT_HOTKEY_SWITCHER);
        assert_eq!(persisted.hotkey_ghost, DEFAULT_HOTKEY_GHOST);
    }
}
