use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicU8, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::time::Duration;

use rusqlite::Connection;
use taskhud_core::sync::ObsidianMirror;
use tauri::menu::CheckMenuItem;
use tauri::Wry;
use tauri_plugin_global_shortcut::Shortcut;

use crate::error::{AppError, AppResult};
use crate::models::dto::{
    HudMode, ObsidianSyncStatusDto, HUD_EXPANDED_DEFAULT_HEIGHT, HUD_EXPANDED_MAX_HEIGHT,
    HUD_EXPANDED_MIN_HEIGHT,
};

const HUD_MODE_PILL: u8 = 0;
const HUD_MODE_EXPANDED: u8 = 1;

fn encode_hud_mode(mode: HudMode) -> u8 {
    match mode {
        HudMode::Pill => HUD_MODE_PILL,
        HudMode::Expanded => HUD_MODE_EXPANDED,
    }
}

fn decode_hud_mode(raw: u8) -> HudMode {
    if raw == HUD_MODE_PILL {
        HudMode::Pill
    } else {
        HudMode::Expanded
    }
}

/// Signals an active `ObsidianMirror` to stop and drops it. Callers MUST invoke this outside
/// any `AppState` mutex and off the Tauri UI thread (e.g. inside `spawn_blocking`) because
/// `ObsidianMirror::drop` joins its background watcher thread.
pub fn stop_and_drop_obsidian_mirror(previous: Option<Arc<ObsidianMirror>>) {
    if let Some(prev) = previous {
        prev.stop();
        drop(prev);
    }
}

/// Signals an active `ObsidianMirror` to stop and waits at most `timeout` for its worker thread
/// to finish joining so application shutdown remains both clean and strictly bounded.
pub fn stop_obsidian_mirror_bounded(previous: Option<Arc<ObsidianMirror>>, timeout: Duration) {
    let Some(prev) = previous else {
        return;
    };
    prev.stop();
    let (tx, rx) = mpsc::channel();
    let spawn_res = std::thread::Builder::new()
        .name("taskhud-mirror-stop".to_string())
        .spawn(move || {
            drop(prev);
            let _ = tx.send(());
        });

    if spawn_res.is_ok() {
        let _ = rx.recv_timeout(timeout);
    }
}

/// Cloneable `'static` handles extracted from `AppState` for `spawn_blocking` sync tasks.
#[derive(Clone)]
pub struct SyncHandles {
    pub db: Arc<Mutex<Connection>>,
    pub data_dir: PathBuf,
    pub obsidian_mirror: Arc<Mutex<Option<Arc<ObsidianMirror>>>>,
    pub obsidian_generation: Arc<AtomicU64>,
}

/// Acquires a SQLite connection mutex, recovering gracefully if a previous holder panicked.
///
/// If a panicking caller left an explicit SQLite transaction open (`!is_autocommit()`), issues
/// `ROLLBACK` before clearing poison. If `ROLLBACK` fails, poison is intentionally retained so
/// subsequent callers never run against a transaction-stuck connection.
fn with_db_mutex<T>(
    db: &Mutex<Connection>,
    f: impl FnOnce(&mut Connection) -> AppResult<T>,
) -> AppResult<T> {
    let mut conn = match db.lock() {
        Ok(guard) => guard,
        Err(poisoned) => {
            log::warn!("Database connection mutex was poisoned; attempting recovery");
            let guard = poisoned.into_inner();
            if !guard.is_autocommit() {
                match guard.execute_batch("ROLLBACK") {
                    Ok(()) => {
                        log::warn!(
                            "Rolled back uncommitted SQLite transaction during DB mutex poison recovery"
                        );
                    }
                    Err(err) => {
                        log::error!(
                            "Failed to roll back uncommitted SQLite transaction during DB mutex poison recovery: {err}"
                        );
                        return Err(AppError::DbError(format!(
                            "Database connection mutex poisoned and rollback failed: {err}"
                        )));
                    }
                }
            }
            db.clear_poison();
            guard
        }
    };
    f(&mut conn)
}

impl SyncHandles {
    pub fn with_db<T>(&self, f: impl FnOnce(&mut Connection) -> AppResult<T>) -> AppResult<T> {
        with_db_mutex(&self.db, f)
    }

    /// Clones the active `Arc<ObsidianMirror>` handle and releases the state mutex immediately.
    pub fn clone_obsidian_mirror(&self) -> Option<Arc<ObsidianMirror>> {
        self.obsidian_mirror
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clone()
    }

    /// Atomically bumps the mirror generation counter and swaps the active mirror handle,
    /// returning the previous handle so the caller can stop/drop it outside the mutex.
    pub fn swap_obsidian_mirror(
        &self,
        next: Option<Arc<ObsidianMirror>>,
    ) -> Option<Arc<ObsidianMirror>> {
        let mut guard = self
            .obsidian_mirror
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        self.obsidian_generation.fetch_add(1, Ordering::SeqCst);
        std::mem::replace(&mut *guard, next)
    }

    /// Returns a snapshot of the active Obsidian mirror status without holding the state mutex
    /// during any mirror query.
    pub fn get_obsidian_status(&self) -> ObsidianSyncStatusDto {
        match self.clone_obsidian_mirror() {
            Some(mirror) => mirror.status(),
            None => ObsidianSyncStatusDto {
                enabled: false,
                vault_dir: None,
                last_synced_at: None,
                synced_files: 0,
                last_error: None,
            },
        }
    }

    /// Triggers an immediate synchronization pass on the active mirror after releasing the
    /// `obsidian_mirror` state mutex so concurrent status checks never block on it.
    pub fn trigger_obsidian_sync_now(&self) -> AppResult<ObsidianSyncStatusDto> {
        let Some(mirror) = self.clone_obsidian_mirror() else {
            return Err(AppError::ValidationError(
                "Obsidian Mirror is not enabled. Select a Vault folder first.".to_string(),
            ));
        };
        mirror.sync_now()?;
        Ok(mirror.status())
    }
}

/// Shared backend application state managed by Tauri.
pub struct AppState {
    pub db: Arc<Mutex<Connection>>,
    pub prev_hwnd: Arc<Mutex<isize>>,
    pub warnings: Arc<Mutex<Vec<String>>>,
    pub data_dir: PathBuf,
    pub last_expanded_height: Arc<Mutex<f64>>,
    pub hud_mode: Arc<AtomicU8>,
    pub hud_visible: Arc<AtomicBool>,
    pub ghost_mode: Arc<AtomicBool>,
    pub ghost_suspended_for_switcher: Arc<AtomicBool>,
    pub tray_always_on_top_item: Arc<Mutex<Option<CheckMenuItem<Wry>>>>,
    pub tray_ghost_item: Arc<Mutex<Option<CheckMenuItem<Wry>>>>,
    pub tray_autostart_item: Arc<Mutex<Option<CheckMenuItem<Wry>>>>,
    pub registered_shortcuts: Arc<Mutex<[Option<Shortcut>; 3]>>,
    pub obsidian_mirror: Arc<Mutex<Option<Arc<ObsidianMirror>>>>,
    pub obsidian_generation: Arc<AtomicU64>,
    pub quit_in_progress: Arc<AtomicBool>,
}

impl AppState {
    pub fn new(conn: Connection, data_dir: PathBuf) -> Self {
        Self {
            db: Arc::new(Mutex::new(conn)),
            prev_hwnd: Arc::new(Mutex::new(0)),
            warnings: Arc::new(Mutex::new(Vec::new())),
            data_dir,
            last_expanded_height: Arc::new(Mutex::new(HUD_EXPANDED_DEFAULT_HEIGHT)),
            hud_mode: Arc::new(AtomicU8::new(HUD_MODE_EXPANDED)),
            hud_visible: Arc::new(AtomicBool::new(false)),
            ghost_mode: Arc::new(AtomicBool::new(false)),
            ghost_suspended_for_switcher: Arc::new(AtomicBool::new(false)),
            tray_always_on_top_item: Arc::new(Mutex::new(None)),
            tray_ghost_item: Arc::new(Mutex::new(None)),
            tray_autostart_item: Arc::new(Mutex::new(None)),
            registered_shortcuts: Arc::new(Mutex::new([None, None, None])),
            obsidian_mirror: Arc::new(Mutex::new(None)),
            obsidian_generation: Arc::new(AtomicU64::new(0)),
            quit_in_progress: Arc::new(AtomicBool::new(false)),
        }
    }

    pub fn sync_handles(&self) -> SyncHandles {
        SyncHandles {
            db: Arc::clone(&self.db),
            data_dir: self.data_dir.clone(),
            obsidian_mirror: Arc::clone(&self.obsidian_mirror),
            obsidian_generation: Arc::clone(&self.obsidian_generation),
        }
    }

    pub fn push_warning(&self, msg: String) {
        let mut guard = self
            .warnings
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if !guard.contains(&msg) {
            guard.push(msg);
        }
    }

    pub fn replace_warnings(&self, new_warnings: Vec<String>) {
        let mut guard = self
            .warnings
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        *guard = new_warnings;
    }

    pub fn get_warnings(&self) -> Vec<String> {
        self.warnings
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clone()
    }

    pub fn get_hud_mode_cache(&self) -> HudMode {
        decode_hud_mode(self.hud_mode.load(Ordering::SeqCst))
    }

    pub fn set_hud_mode_cache(&self, mode: HudMode) {
        self.hud_mode.store(encode_hud_mode(mode), Ordering::SeqCst);
    }

    pub fn is_hud_visible(&self) -> bool {
        self.hud_visible.load(Ordering::SeqCst)
    }

    pub fn set_hud_visible(&self, visible: bool) {
        self.hud_visible.store(visible, Ordering::SeqCst);
    }

    pub fn get_registered_shortcuts(&self) -> [Option<Shortcut>; 3] {
        *self
            .registered_shortcuts
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    pub fn set_registered_shortcuts(&self, snapshot: [Option<Shortcut>; 3]) {
        let mut guard = self
            .registered_shortcuts
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        *guard = snapshot;
    }

    /// Atomically transitions `quit_in_progress` from `false` -> `true`.
    /// Returns `true` for the first caller (which owns emitting flush + spawning the watchdog)
    /// and `false` for duplicate Quit requests.
    pub fn try_begin_quit(&self) -> bool {
        self.quit_in_progress
            .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
            .is_ok()
    }

    pub fn mark_quit_in_progress(&self) {
        self.quit_in_progress.store(true, Ordering::SeqCst);
    }

    pub fn is_quit_in_progress(&self) -> bool {
        self.quit_in_progress.load(Ordering::SeqCst)
    }

    pub fn is_ghost_mode(&self) -> bool {
        self.ghost_mode.load(Ordering::SeqCst)
    }

    pub fn set_ghost_mode_flag(&self, enabled: bool) {
        self.ghost_mode.store(enabled, Ordering::SeqCst);
    }

    pub fn set_ghost_suspended(&self, suspended: bool) {
        self.ghost_suspended_for_switcher
            .store(suspended, Ordering::SeqCst);
    }

    pub fn take_ghost_suspended(&self) -> bool {
        self.ghost_suspended_for_switcher
            .swap(false, Ordering::SeqCst)
    }

    pub fn set_prev_hwnd(&self, hwnd: isize) {
        let mut guard = self
            .prev_hwnd
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        *guard = hwnd;
    }

    pub fn take_prev_hwnd(&self) -> isize {
        let mut guard = self
            .prev_hwnd
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let hwnd = *guard;
        *guard = 0;
        hwnd
    }

    pub fn get_last_expanded_height(&self) -> f64 {
        *self
            .last_expanded_height
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    pub fn set_last_expanded_height(&self, h: f64) {
        if !h.is_finite() {
            return;
        }
        let clamped = h.clamp(HUD_EXPANDED_MIN_HEIGHT, HUD_EXPANDED_MAX_HEIGHT);
        let mut guard = self
            .last_expanded_height
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        *guard = clamped;
    }

    pub fn with_db<T>(&self, f: impl FnOnce(&mut Connection) -> AppResult<T>) -> AppResult<T> {
        with_db_mutex(&self.db, f)
    }

    pub fn current_obsidian_generation(&self) -> u64 {
        self.obsidian_generation.load(Ordering::SeqCst)
    }

    /// Swaps the active mirror handle out of `AppState` and returns any previous handle so the
    /// caller can stop/drop it off the UI thread.
    pub fn swap_obsidian_mirror(
        &self,
        next: Option<Arc<ObsidianMirror>>,
    ) -> Option<Arc<ObsidianMirror>> {
        self.sync_handles().swap_obsidian_mirror(next)
    }

    /// Removes and returns the active mirror (if any), bumping the generation counter so any
    /// in-flight startup task will not re-attach a stale mirror.
    pub fn take_obsidian_mirror(&self) -> Option<Arc<ObsidianMirror>> {
        self.swap_obsidian_mirror(None)
    }

    /// Attaches a background-initialized mirror ONLY if the generation counter still equals
    /// `expected_gen`. Returns `Err(mirror)` if a newer vault change already superseded it.
    pub fn install_obsidian_mirror_if_generation(
        &self,
        expected_gen: u64,
        mirror: Arc<ObsidianMirror>,
    ) -> Result<Option<Arc<ObsidianMirror>>, Arc<ObsidianMirror>> {
        let mut guard = self
            .obsidian_mirror
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if self.obsidian_generation.load(Ordering::SeqCst) != expected_gen {
            return Err(mirror);
        }
        self.obsidian_generation.fetch_add(1, Ordering::SeqCst);
        Ok(guard.replace(mirror))
    }

    /// Replaces the active Obsidian mirror, stopping and dropping any previous mirror
    /// outside the mutex lock.
    pub fn set_obsidian_mirror(&self, mirror: Option<ObsidianMirror>) {
        let previous = self.swap_obsidian_mirror(mirror.map(Arc::new));
        stop_and_drop_obsidian_mirror(previous);
    }

    /// Returns a snapshot of the active Obsidian mirror status, or a disabled status if unset.
    pub fn get_obsidian_status(&self) -> ObsidianSyncStatusDto {
        self.sync_handles().get_obsidian_status()
    }

    /// Triggers an immediate synchronization pass on the active mirror without holding the
    /// `AppState.obsidian_mirror` mutex during sync I/O.
    pub fn trigger_obsidian_sync_now(&self) -> AppResult<ObsidianSyncStatusDto> {
        self.sync_handles().trigger_obsidian_sync_now()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::open_test_db;

    #[test]
    fn ghost_mode_defaults_false_and_suspend_transitions_are_atomic() {
        let state = AppState::new(open_test_db(), PathBuf::from("."));

        // Always starts false so user is never stuck on launch.
        assert!(!state.is_ghost_mode());
        assert!(!state.take_ghost_suspended());

        // User enables ghost mode, then Quick Switcher suspends it.
        state.set_ghost_mode_flag(true);
        assert!(state.is_ghost_mode());

        state.set_ghost_suspended(true);
        state.set_ghost_mode_flag(false);
        assert!(!state.is_ghost_mode());

        // First take returns true (should re-enable ghost mode), second take returns false.
        assert!(state.take_ghost_suspended());
        assert!(!state.take_ghost_suspended());

        // Explicit user toggle while switcher is open clears suspension so user intent wins.
        state.set_ghost_suspended(true);
        state.set_ghost_suspended(false);
        assert!(!state.take_ghost_suspended());
    }

    #[test]
    fn hud_mode_cache_defaults_expanded_and_updates_atomically() {
        let state = AppState::new(open_test_db(), PathBuf::from("."));
        assert_eq!(state.get_hud_mode_cache(), HudMode::Expanded);

        state.set_hud_mode_cache(HudMode::Pill);
        assert_eq!(state.get_hud_mode_cache(), HudMode::Pill);

        state.set_hud_mode_cache(HudMode::Expanded);
        assert_eq!(state.get_hud_mode_cache(), HudMode::Expanded);
    }

    #[test]
    fn quit_in_progress_is_idempotent() {
        let state = AppState::new(open_test_db(), PathBuf::from("."));
        assert!(!state.is_quit_in_progress());
        assert!(state.try_begin_quit());
        assert!(state.is_quit_in_progress());
        assert!(!state.try_begin_quit());
        assert!(!state.try_begin_quit());
    }

    #[test]
    fn hud_visible_defaults_false_and_quit_flag_reflects_transitions() {
        let state = AppState::new(open_test_db(), PathBuf::from("."));
        assert!(!state.is_hud_visible());
        state.set_hud_visible(true);
        assert!(state.is_hud_visible());
        state.set_hud_visible(false);
        assert!(!state.is_hud_visible());

        assert!(!state.is_quit_in_progress());
        state.mark_quit_in_progress();
        assert!(state.is_quit_in_progress());
    }

    #[test]
    fn with_db_recovers_from_poisoned_mutex_and_clears_poison() {
        let state = Arc::new(AppState::new(open_test_db(), PathBuf::from(".")));
        let state_for_panic = Arc::clone(&state);

        let handle = std::thread::spawn(move || {
            let _ = state_for_panic.with_db(|_conn| -> AppResult<()> {
                panic!("simulated panic while holding AppState DB mutex");
            });
        });

        assert!(handle.join().is_err());
        assert!(state.db.is_poisoned());

        let result: i64 = state
            .with_db(|conn| Ok(conn.query_row("SELECT 1", [], |row| row.get(0))?))
            .expect("recover from poisoned AppState DB mutex");
        assert_eq!(result, 1);
        assert!(!state.db.is_poisoned());
    }

    #[test]
    fn sync_handles_with_db_rolls_back_uncommitted_transaction_on_poison() {
        let state = AppState::new(open_test_db(), PathBuf::from("."));
        let handles = state.sync_handles();
        let handles_for_panic = handles.clone();

        let thread = std::thread::spawn(move || {
            let _ = handles_for_panic.with_db(|conn| -> AppResult<()> {
                conn.execute_batch("BEGIN IMMEDIATE")?;
                crate::db::settings_repo::set_value(conn, "poison_tx_key", "uncommitted")?;
                panic!("simulated panic mid-transaction");
            });
        });

        assert!(thread.join().is_err());
        assert!(handles.db.is_poisoned());

        let recovered_val = handles
            .with_db(|conn| {
                assert!(
                    conn.is_autocommit(),
                    "Expected uncommitted transaction to be rolled back during poison recovery"
                );
                crate::db::settings_repo::get_value(conn, "poison_tx_key")
            })
            .expect("recover SyncHandles DB mutex after mid-tx panic");
        assert_eq!(recovered_val, None);
        assert!(!handles.db.is_poisoned());

        // Subsequent writes must work normally once poison is cleared and autocommit restored.
        handles
            .with_db(|conn| {
                crate::db::settings_repo::set_value(conn, "poison_tx_key", "committed_after")
            })
            .expect("write after recovery");
        let after_val = handles
            .with_db(|conn| crate::db::settings_repo::get_value(conn, "poison_tx_key"))
            .expect("read after recovery");
        assert_eq!(after_val.as_deref(), Some("committed_after"));
    }

    #[test]
    fn replace_warnings_overwrites_previous_warnings() {
        let state = AppState::new(open_test_db(), PathBuf::from("."));
        state.push_warning("old warning".to_string());
        assert_eq!(state.get_warnings(), vec!["old warning".to_string()]);

        state.replace_warnings(vec!["new warning".to_string()]);
        assert_eq!(state.get_warnings(), vec!["new warning".to_string()]);

        state.replace_warnings(Vec::new());
        assert!(state.get_warnings().is_empty());
    }

    #[test]
    fn obsidian_mirror_lifecycle_and_trigger_when_disabled() {
        use std::time::{SystemTime, UNIX_EPOCH};

        let unique = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let base_dir = std::env::temp_dir().join(format!(
            "taskhud_state_mirror_{}_{}",
            std::process::id(),
            unique
        ));
        let data_dir = base_dir.join("data");
        let vault_dir = base_dir.join("vault");

        {
            let conn = crate::db::init_database(&data_dir).expect("init test db");
            let state = AppState::new(conn, data_dir.clone());

            let initial = state.get_obsidian_status();
            assert!(!initial.enabled);
            assert_eq!(initial.vault_dir, None);
            assert_eq!(initial.synced_files, 0);
            assert!(state.trigger_obsidian_sync_now().is_err());

            let db_path = data_dir.join(crate::db::DB_FILENAME);
            let mirror =
                ObsidianMirror::start(vault_dir.clone(), db_path).expect("start obsidian mirror");
            state.set_obsidian_mirror(Some(mirror));

            let active = state.get_obsidian_status();
            assert!(active.enabled);
            assert_eq!(
                active.vault_dir.as_deref(),
                Some(vault_dir.to_string_lossy().as_ref())
            );
            assert!(active.last_synced_at.is_some());

            let after_sync = state
                .trigger_obsidian_sync_now()
                .expect("trigger manual sync");
            assert!(after_sync.enabled);

            state.set_obsidian_mirror(None);
            let stopped = state.get_obsidian_status();
            assert!(!stopped.enabled);
            assert_eq!(stopped.vault_dir, None);
        }

        let _ = std::fs::remove_dir_all(&base_dir);
    }

    #[test]
    fn obsidian_status_and_generation_guard_never_block_on_state_mutex() {
        use std::sync::Barrier;
        use std::time::{SystemTime, UNIX_EPOCH};

        let unique = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let base_dir = std::env::temp_dir().join(format!(
            "taskhud_state_concurrent_{}_{}",
            std::process::id(),
            unique
        ));
        let data_dir = base_dir.join("data");
        let vault_a = base_dir.join("vault_a");
        let vault_b = base_dir.join("vault_b");

        {
            let conn = crate::db::init_database(&data_dir).expect("init test db");
            let state = AppState::new(conn, data_dir.clone());
            let db_path = data_dir.join(crate::db::DB_FILENAME);

            let startup_gen = state.current_obsidian_generation();
            let mirror_a =
                ObsidianMirror::start(vault_a.clone(), db_path.clone()).expect("start mirror A");
            assert!(state
                .install_obsidian_mirror_if_generation(startup_gen, Arc::new(mirror_a))
                .is_ok());

            // A stale startup task carrying the old generation must NOT overwrite the active mirror.
            let mirror_b =
                ObsidianMirror::start(vault_b.clone(), db_path).expect("start stale mirror B");
            let stale_res =
                state.install_obsidian_mirror_if_generation(startup_gen, Arc::new(mirror_b));
            match stale_res {
                Err(rejected) => stop_and_drop_obsidian_mirror(Some(rejected)),
                Ok(_) => panic!("Expected stale generation install to be rejected"),
            }
            assert_eq!(
                state.get_obsidian_status().vault_dir.as_deref(),
                Some(vault_a.to_string_lossy().as_ref())
            );

            // Concurrent sync_now + get_obsidian_status threads must complete cleanly without
            // holding the AppState.obsidian_mirror mutex across sync I/O.
            let handles_sync = state.sync_handles();
            let handles_status = state.sync_handles();
            let barrier = Arc::new(Barrier::new(2));
            let b1 = Arc::clone(&barrier);
            let b2 = Arc::clone(&barrier);

            let t_sync = std::thread::spawn(move || {
                b1.wait();
                for _ in 0..5 {
                    let s = handles_sync
                        .trigger_obsidian_sync_now()
                        .expect("concurrent sync_now");
                    assert!(s.enabled);
                }
            });

            let t_status = std::thread::spawn(move || {
                b2.wait();
                for _ in 0..10 {
                    // The state mutex should remain immediately available (not held across sync).
                    let s = handles_status.get_obsidian_status();
                    assert!(s.enabled);
                }
            });

            t_sync.join().expect("sync thread joined");
            t_status.join().expect("status thread joined");

            let prev = state.take_obsidian_mirror();
            stop_and_drop_obsidian_mirror(prev);
        }

        let _ = std::fs::remove_dir_all(&base_dir);
    }
}
