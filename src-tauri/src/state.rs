use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use rusqlite::Connection;
use taskhud_core::sync::ObsidianMirror;
use tauri::menu::CheckMenuItem;
use tauri::Wry;

use crate::error::{AppError, AppResult};
use crate::models::dto::{
    ObsidianSyncStatusDto, HUD_EXPANDED_DEFAULT_HEIGHT, HUD_EXPANDED_MAX_HEIGHT,
    HUD_EXPANDED_MIN_HEIGHT,
};

/// Shared backend application state managed by Tauri.
pub struct AppState {
    pub db: Arc<Mutex<Connection>>,
    pub prev_hwnd: Arc<Mutex<isize>>,
    pub warnings: Arc<Mutex<Vec<String>>>,
    pub data_dir: PathBuf,
    pub last_expanded_height: Arc<Mutex<f64>>,
    pub ghost_mode: Arc<AtomicBool>,
    pub ghost_suspended_for_switcher: Arc<AtomicBool>,
    pub tray_always_on_top_item: Arc<Mutex<Option<CheckMenuItem<Wry>>>>,
    pub tray_ghost_item: Arc<Mutex<Option<CheckMenuItem<Wry>>>>,
    pub tray_autostart_item: Arc<Mutex<Option<CheckMenuItem<Wry>>>>,
    pub obsidian_mirror: Arc<Mutex<Option<ObsidianMirror>>>,
}

impl AppState {
    pub fn new(conn: Connection, data_dir: PathBuf) -> Self {
        Self {
            db: Arc::new(Mutex::new(conn)),
            prev_hwnd: Arc::new(Mutex::new(0)),
            warnings: Arc::new(Mutex::new(Vec::new())),
            data_dir,
            last_expanded_height: Arc::new(Mutex::new(HUD_EXPANDED_DEFAULT_HEIGHT)),
            ghost_mode: Arc::new(AtomicBool::new(false)),
            ghost_suspended_for_switcher: Arc::new(AtomicBool::new(false)),
            tray_always_on_top_item: Arc::new(Mutex::new(None)),
            tray_ghost_item: Arc::new(Mutex::new(None)),
            tray_autostart_item: Arc::new(Mutex::new(None)),
            obsidian_mirror: Arc::new(Mutex::new(None)),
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
        let mut conn = self
            .db
            .lock()
            .map_err(|_| AppError::DbError("Database connection mutex poisoned".to_string()))?;
        f(&mut conn)
    }

    /// Replaces the active Obsidian mirror, stopping and dropping any previous mirror
    /// outside the mutex lock before storing the new instance.
    pub fn set_obsidian_mirror(&self, mirror: Option<ObsidianMirror>) {
        let previous = {
            let mut guard = self
                .obsidian_mirror
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            guard.take()
        };
        if let Some(prev) = previous {
            prev.stop();
            drop(prev);
        }
        if let Some(next) = mirror {
            let mut guard = self
                .obsidian_mirror
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            *guard = Some(next);
        }
    }

    /// Returns a snapshot of the active Obsidian mirror status, or a disabled status if unset.
    pub fn get_obsidian_status(&self) -> ObsidianSyncStatusDto {
        let guard = self
            .obsidian_mirror
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        match guard.as_ref() {
            Some(mirror) => mirror.status(),
            None => ObsidianSyncStatusDto {
                enabled: false,
                vault_dir: None,
                last_synced_at: None,
                synced_files: 0,
            },
        }
    }

    /// Triggers an immediate DB -> Vault synchronization pass on the active mirror.
    pub fn trigger_obsidian_sync_now(&self) -> AppResult<ObsidianSyncStatusDto> {
        let guard = self
            .obsidian_mirror
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let Some(mirror) = guard.as_ref() else {
            return Err(AppError::ValidationError(
                "Obsidian Mirror is not enabled. Select a Vault folder first.".to_string(),
            ));
        };
        mirror.sync_now()?;
        Ok(mirror.status())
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
}
