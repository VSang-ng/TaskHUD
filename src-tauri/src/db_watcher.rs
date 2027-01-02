//! Lightweight background SQLite WAL watcher (`PRAGMA data_version` polling).
//!
//! Uses a dedicated read-only SQLite connection (`SQLITE_OPEN_READ_ONLY | SQLITE_OPEN_NO_MUTEX`)
//! so idle ticks never lock `AppState.db`, slows polling when the HUD is hidden, exits cleanly on
//! quit, logs failures via `log::warn!` with consecutive-duplicate suppression, and emits
//! `hud://data-changed` when external processes (`hud` CLI, `taskhud-mcp`) commit to `taskhud.db`.

use std::path::Path;
use std::time::Duration;

use rusqlite::{Connection, OpenFlags};
use tauri::{AppHandle, Emitter, Manager};

use crate::error::AppResult;
use crate::models::dto::EVENT_DATA_CHANGED;
use crate::state::AppState;

/// Poll interval while the HUD window is visible (preserves `< 500ms` refresh SLA).
pub const POLL_INTERVAL_VISIBLE: Duration = Duration::from_millis(300);

/// Slower poll interval while the HUD window is hidden to the System Tray.
pub const POLL_INTERVAL_HIDDEN: Duration = Duration::from_millis(2000);

/// Busy timeout matching `taskhud_core::db::configure_connection`.
const WATCHER_BUSY_TIMEOUT: Duration = Duration::from_millis(5000);

/// Maximum sleep slice between watcher polls so quit requests and hidden -> visible transitions
/// wake promptly without adding extra SQLite queries.
const SLEEP_SLICE: Duration = Duration::from_millis(100);

/// Returns the watcher poll interval corresponding to the HUD's current visibility.
pub fn poll_interval_for_visibility(visible: bool) -> Duration {
    if visible {
        POLL_INTERVAL_VISIBLE
    } else {
        POLL_INTERVAL_HIDDEN
    }
}

/// Opens a dedicated read-only SQLite connection for WAL `PRAGMA data_version` polling.
///
/// Intentionally performs no write PRAGMAs or schema migrations.
pub fn open_watcher_connection(db_path: &Path) -> AppResult<Connection> {
    let flags = OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX;
    let conn = Connection::open_with_flags(db_path, flags)?;
    conn.busy_timeout(WATCHER_BUSY_TIMEOUT)?;
    Ok(conn)
}

/// Checks `PRAGMA data_version` on `conn` against `last_version`.
///
/// - On the initial baseline call (`last_version` is `None`), records the current
///   version and returns `Ok(false)`.
/// - On subsequent calls, returns `Ok(true)` only when SQLite's `data_version`
///   changes (i.e. another connection/process committed to the WAL file).
pub fn poll_data_version(conn: &Connection, last_version: &mut Option<i64>) -> AppResult<bool> {
    let current_version = taskhud_core::db::get_data_version(conn)?;
    match *last_version {
        None => {
            *last_version = Some(current_version);
            Ok(false)
        }
        Some(prev) if current_version != prev => {
            *last_version = Some(current_version);
            Ok(true)
        }
        Some(_) => Ok(false),
    }
}

/// Two-stage WAL change tracker that avoids locking `AppState.db` on idle ticks while
/// preserving own-write suppression:
///
/// 1. Poll `PRAGMA data_version` on the dedicated read-only watcher connection. If unchanged,
///    return `Ok(false)` immediately with zero `AppState.db` mutex lock.
/// 2. Only when the read-only connection sees a commit (or on baseline/post-reconnect resync),
///    check `AppState.db`'s `PRAGMA data_version` via `read_desktop_version`. If unchanged, the
///    commit originated from `AppState.db` itself and is suppressed.
#[derive(Debug, Default)]
pub struct DbWatcherTracker {
    watcher_last_version: Option<i64>,
    desktop_last_version: Option<i64>,
    needs_resync_check: bool,
}

impl DbWatcherTracker {
    /// Marks the dedicated watcher connection as lost so the next successful reconnect
    /// re-establishes its baseline and checks `AppState.db` for any writes committed
    /// during the outage.
    pub fn mark_connection_lost(&mut self) {
        self.watcher_last_version = None;
        self.needs_resync_check = true;
    }

    /// Evaluates whether an external connection committed to `taskhud.db`.
    ///
    /// If `read_desktop_version` fails, tracker versions are intentionally left unadvanced
    /// so the next poll retries cleanly.
    pub fn poll_external_change<F>(
        &mut self,
        watcher_conn: &Connection,
        read_desktop_version: F,
    ) -> AppResult<bool>
    where
        F: FnOnce() -> AppResult<i64>,
    {
        let watcher_version = taskhud_core::db::get_data_version(watcher_conn)?;
        let watcher_changed = self
            .watcher_last_version
            .is_some_and(|prev| watcher_version != prev);
        let must_check_desktop =
            self.desktop_last_version.is_none() || self.needs_resync_check || watcher_changed;

        if !must_check_desktop {
            self.watcher_last_version = Some(watcher_version);
            return Ok(false);
        }

        let desktop_version = read_desktop_version()?;
        let external_changed = self
            .desktop_last_version
            .is_some_and(|prev| desktop_version != prev);

        self.desktop_last_version = Some(desktop_version);
        self.watcher_last_version = Some(watcher_version);
        self.needs_resync_check = false;
        Ok(external_changed)
    }
}

/// Deduplicates consecutive identical watcher warnings so persistent SQLite errors do not
/// flood `tauri-plugin-log`, and logs recovery when polling succeeds again.
#[derive(Debug, Default)]
struct WatcherLogThrottle {
    last_warning: Option<String>,
}

impl WatcherLogThrottle {
    fn warn(&mut self, msg: String) -> bool {
        if self.last_warning.as_deref() != Some(msg.as_str()) {
            log::warn!("{msg}");
            self.last_warning = Some(msg);
            true
        } else {
            false
        }
    }

    fn clear_on_recovery(&mut self) -> bool {
        if self.last_warning.take().is_some() {
            log::info!("TaskHUD DB watcher recovered and resumed WAL polling");
            true
        } else {
            false
        }
    }
}

/// Sleeps until the next watcher poll is due in short interruptible slices (`SLEEP_SLICE`).
///
/// Returns `false` if `should_stop()` becomes `true` (prompt clean shutdown), or `true` once the
/// visibility-appropriate poll interval elapses or when the HUD transitions from hidden to visible
/// so external writes are noticed promptly upon re-showing.
fn wait_for_next_poll(
    was_visible: bool,
    mut should_stop: impl FnMut() -> bool,
    mut is_visible: impl FnMut() -> bool,
    mut sleep_fn: impl FnMut(Duration),
) -> bool {
    let target = poll_interval_for_visibility(was_visible);
    let mut elapsed = Duration::ZERO;

    while elapsed < target {
        if should_stop() {
            return false;
        }
        if !was_visible && is_visible() {
            return true;
        }
        let step = (target - elapsed).min(SLEEP_SLICE);
        sleep_fn(step);
        elapsed += step;
    }

    !should_stop()
}

fn wait_for_next_poll_app(app: &AppHandle, was_visible: bool) -> bool {
    wait_for_next_poll(
        was_visible,
        || match app.try_state::<AppState>() {
            Some(state) => state.is_quit_in_progress(),
            None => true,
        },
        || {
            app.try_state::<AppState>()
                .is_some_and(|state| state.is_hud_visible())
        },
        std::thread::sleep,
    )
}

/// Spawns a single lightweight background thread polling `PRAGMA data_version` on a dedicated
/// read-only SQLite connection (300ms visible, 2000ms hidden) and emitting `EVENT_DATA_CHANGED`
/// when an external process writes to `taskhud.db`.
pub fn spawn_db_watcher(app: AppHandle) {
    let spawn_result = std::thread::Builder::new()
        .name("taskhud-db-watcher".to_string())
        .spawn(move || {
            let db_path = {
                let Some(state) = app.try_state::<AppState>() else {
                    return;
                };
                state.data_dir.join(crate::db::DB_FILENAME)
            };

            let mut watcher_conn: Option<Connection> = None;
            let mut tracker = DbWatcherTracker::default();
            let mut log_throttle = WatcherLogThrottle::default();

            loop {
                let hud_visible = {
                    let Some(state) = app.try_state::<AppState>() else {
                        break;
                    };
                    if state.is_quit_in_progress() {
                        break;
                    }
                    state.is_hud_visible()
                };

                if watcher_conn.is_none() {
                    match open_watcher_connection(&db_path) {
                        Ok(conn) => {
                            watcher_conn = Some(conn);
                        }
                        Err(err) => {
                            tracker.mark_connection_lost();
                            log_throttle.warn(format!(
                                "TaskHUD DB watcher failed to open read-only connection: {err}"
                            ));
                            if !wait_for_next_poll_app(&app, hud_visible) {
                                break;
                            }
                            continue;
                        }
                    }
                }

                let mut desktop_check_failed = false;
                let poll_result = {
                    let Some(state) = app.try_state::<AppState>() else {
                        break;
                    };
                    if state.is_quit_in_progress() {
                        break;
                    }
                    let conn = watcher_conn
                        .as_ref()
                        .expect("watcher connection initialized above");
                    tracker.poll_external_change(conn, || {
                        let res = state.with_db(|desktop_conn| {
                            taskhud_core::db::get_data_version(desktop_conn)
                        });
                        if res.is_err() {
                            desktop_check_failed = true;
                        }
                        res
                    })
                };

                match poll_result {
                    Ok(changed) => {
                        log_throttle.clear_on_recovery();
                        if changed {
                            if let Err(err) = app.emit(EVENT_DATA_CHANGED, ()) {
                                log::warn!(
                                    "TaskHUD DB watcher failed to emit {EVENT_DATA_CHANGED}: {err}"
                                );
                            }
                        }
                    }
                    Err(err) => {
                        if desktop_check_failed {
                            log_throttle.warn(format!(
                                "TaskHUD DB watcher failed to verify desktop data_version: {err}"
                            ));
                        } else {
                            watcher_conn = None;
                            tracker.mark_connection_lost();
                            log_throttle.warn(format!(
                                "TaskHUD DB watcher poll failed on read-only connection: {err}"
                            ));
                        }
                    }
                }

                let post_poll_visible = {
                    let Some(state) = app.try_state::<AppState>() else {
                        break;
                    };
                    if state.is_quit_in_progress() {
                        break;
                    }
                    state.is_hud_visible()
                };

                if !wait_for_next_poll_app(&app, post_poll_visible) {
                    break;
                }
            }
        });

    if let Err(err) = spawn_result {
        log::error!("TaskHUD failed to spawn DB watcher thread: {err}");
    }
}

#[cfg(test)]
mod tests {
    use std::time::{SystemTime, UNIX_EPOCH};

    use super::*;
    use crate::db::{init_database, projects_repo};

    #[test]
    fn poll_data_version_ignores_baseline_and_own_writes_but_detects_external_writes() {
        let unique_suffix = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let temp_dir = std::env::temp_dir().join(format!(
            "taskhud_watcher_test_{}_{}",
            std::process::id(),
            unique_suffix
        ));

        {
            let mut conn_desktop = init_database(&temp_dir).expect("open desktop connection");
            let mut conn_external = init_database(&temp_dir).expect("open external connection");

            let mut last_version: Option<i64> = None;

            // 1. Baseline read initializes last_version without emitting.
            assert!(
                !poll_data_version(&conn_desktop, &mut last_version).expect("baseline poll"),
                "Initial baseline read must not report a change"
            );
            assert!(last_version.is_some());

            // 2. Repeated poll with no writes does not emit.
            assert!(
                !poll_data_version(&conn_desktop, &mut last_version).expect("idle poll"),
                "Idle poll must not report a change"
            );

            // 3. Own write on the desktop connection must NOT bump PRAGMA data_version.
            projects_repo::create_project(&mut conn_desktop, "Own Desktop Write", "#F59E0B")
                .expect("own write");
            assert!(
                !poll_data_version(&conn_desktop, &mut last_version).expect("post own-write poll"),
                "Own UI writes must not trigger external data-changed refresh"
            );

            // 4. External process/connection write MUST trigger a change once.
            projects_repo::create_project(&mut conn_external, "CLI External Write", "#10B981")
                .expect("external write");
            assert!(
                poll_data_version(&conn_desktop, &mut last_version)
                    .expect("post external-write poll"),
                "External WAL write must trigger data-changed refresh"
            );

            // 5. Subsequent poll with no new external writes returns false again.
            assert!(
                !poll_data_version(&conn_desktop, &mut last_version)
                    .expect("post-refresh idle poll"),
                "Second poll after detecting external write must return false"
            );
        }

        let _ = std::fs::remove_dir_all(&temp_dir);
    }

    fn unique_temp_dir(label: &str) -> std::path::PathBuf {
        let unique_suffix = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        std::env::temp_dir().join(format!(
            "taskhud_watcher_{label}_{}_{}",
            std::process::id(),
            unique_suffix
        ))
    }

    #[test]
    fn open_watcher_connection_is_strictly_read_only() {
        let temp_dir = unique_temp_dir("readonly");

        {
            let _desktop = init_database(&temp_dir).expect("init desktop db");
            let db_path = temp_dir.join(crate::db::DB_FILENAME);
            let watcher = open_watcher_connection(&db_path).expect("open read-only watcher");

            assert!(taskhud_core::db::get_data_version(&watcher).is_ok());

            let write_res = watcher.execute(
                "INSERT INTO app_settings (key, value, updated_at) VALUES ('ro_test', '1', 0)",
                [],
            );
            assert!(
                write_res.is_err(),
                "Read-only watcher connection must reject INSERT statements"
            );

            let ddl_res =
                watcher.execute_batch("CREATE TABLE should_fail (id INTEGER PRIMARY KEY)");
            assert!(
                ddl_res.is_err(),
                "Read-only watcher connection must reject DDL statements"
            );
        }

        let _ = std::fs::remove_dir_all(&temp_dir);
    }

    #[test]
    fn tracker_skips_desktop_lock_when_idle_suppresses_own_writes_and_detects_external_and_concurrent_writes(
    ) {
        use std::cell::Cell;

        let temp_dir = unique_temp_dir("tracker");

        {
            let mut conn_desktop = init_database(&temp_dir).expect("open desktop connection");
            let mut conn_external = init_database(&temp_dir).expect("open external connection");
            let db_path = temp_dir.join(crate::db::DB_FILENAME);
            let conn_watcher = open_watcher_connection(&db_path).expect("open watcher connection");

            let mut tracker = DbWatcherTracker::default();
            let desktop_checks = Cell::new(0usize);

            // 1. Baseline tick initializes both trackers without emitting.
            assert!(!tracker
                .poll_external_change(&conn_watcher, || {
                    desktop_checks.set(desktop_checks.get() + 1);
                    taskhud_core::db::get_data_version(&conn_desktop)
                })
                .expect("baseline tick"));
            assert_eq!(desktop_checks.get(), 1);

            // 2. Idle ticks MUST NOT lock/query AppState.db.
            assert!(!tracker
                .poll_external_change(&conn_watcher, || {
                    desktop_checks.set(desktop_checks.get() + 1);
                    taskhud_core::db::get_data_version(&conn_desktop)
                })
                .expect("idle tick 1"));
            assert!(!tracker
                .poll_external_change(&conn_watcher, || {
                    desktop_checks.set(desktop_checks.get() + 1);
                    taskhud_core::db::get_data_version(&conn_desktop)
                })
                .expect("idle tick 2"));
            assert_eq!(desktop_checks.get(), 1);

            // 3. Own write on AppState.db is checked once and suppressed.
            projects_repo::create_project(&mut conn_desktop, "Own Write", "#F59E0B")
                .expect("own write");
            assert!(!tracker
                .poll_external_change(&conn_watcher, || {
                    desktop_checks.set(desktop_checks.get() + 1);
                    taskhud_core::db::get_data_version(&conn_desktop)
                })
                .expect("own-write tick"));
            assert_eq!(desktop_checks.get(), 2);

            // 4. External write is detected once.
            projects_repo::create_project(&mut conn_external, "External Write", "#10B981")
                .expect("external write");
            assert!(tracker
                .poll_external_change(&conn_watcher, || {
                    desktop_checks.set(desktop_checks.get() + 1);
                    taskhud_core::db::get_data_version(&conn_desktop)
                })
                .expect("external-write tick"));
            assert_eq!(desktop_checks.get(), 3);

            // 5. Idle tick after external write does not lock AppState.db.
            assert!(!tracker
                .poll_external_change(&conn_watcher, || {
                    desktop_checks.set(desktop_checks.get() + 1);
                    taskhud_core::db::get_data_version(&conn_desktop)
                })
                .expect("post-external idle tick"));
            assert_eq!(desktop_checks.get(), 3);

            // 6. Concurrent own + external writes still trigger refresh.
            projects_repo::create_project(&mut conn_desktop, "Concurrent Own", "#3B82F6")
                .expect("concurrent own write");
            projects_repo::create_project(&mut conn_external, "Concurrent External", "#8B5CF6")
                .expect("concurrent external write");
            assert!(tracker
                .poll_external_change(&conn_watcher, || {
                    desktop_checks.set(desktop_checks.get() + 1);
                    taskhud_core::db::get_data_version(&conn_desktop)
                })
                .expect("concurrent tick"));
            assert_eq!(desktop_checks.get(), 4);

            // 7. A failed desktop verification leaves state unadvanced so the next tick retries.
            projects_repo::create_project(&mut conn_external, "Retry After Error", "#EF4444")
                .expect("retry write");
            let err = tracker.poll_external_change(&conn_watcher, || {
                Err(crate::error::AppError::DbError(
                    "simulated desktop check error".to_string(),
                ))
            });
            assert!(err.is_err());
            assert!(tracker
                .poll_external_change(&conn_watcher, || {
                    desktop_checks.set(desktop_checks.get() + 1);
                    taskhud_core::db::get_data_version(&conn_desktop)
                })
                .expect("retry tick succeeds and detects external write"));
            assert_eq!(desktop_checks.get(), 5);
        }

        let _ = std::fs::remove_dir_all(&temp_dir);
    }

    #[test]
    fn poll_interval_for_visibility_slows_when_hidden() {
        assert_eq!(
            poll_interval_for_visibility(true),
            Duration::from_millis(300)
        );
        assert_eq!(
            poll_interval_for_visibility(false),
            Duration::from_millis(2000)
        );
        assert!(poll_interval_for_visibility(false) > poll_interval_for_visibility(true));
    }

    #[test]
    fn missing_db_returns_error_and_reconnect_resyncs_outage_writes() {
        let missing_path = unique_temp_dir("missing").join(crate::db::DB_FILENAME);
        assert!(open_watcher_connection(&missing_path).is_err());

        let temp_dir = unique_temp_dir("resync");
        {
            let conn_desktop = init_database(&temp_dir).expect("open desktop connection");
            let mut conn_external = init_database(&temp_dir).expect("open external connection");
            let db_path = temp_dir.join(crate::db::DB_FILENAME);

            let mut tracker = DbWatcherTracker::default();
            let first_watcher = open_watcher_connection(&db_path).expect("open initial watcher");
            assert!(!tracker
                .poll_external_change(&first_watcher, || {
                    taskhud_core::db::get_data_version(&conn_desktop)
                })
                .expect("baseline poll"));

            // Simulate watcher connection loss followed by an external write during the outage.
            drop(first_watcher);
            tracker.mark_connection_lost();
            projects_repo::create_project(&mut conn_external, "Outage Write", "#14B8A6")
                .expect("write during outage");

            // Reconnecting with a fresh read-only connection must catch the outage commit.
            let reconnected = open_watcher_connection(&db_path).expect("reopen watcher");
            assert!(tracker
                .poll_external_change(&reconnected, || {
                    taskhud_core::db::get_data_version(&conn_desktop)
                })
                .expect("post-reconnect resync poll"));
            assert!(!tracker
                .poll_external_change(&reconnected, || {
                    taskhud_core::db::get_data_version(&conn_desktop)
                })
                .expect("idle after resync"));
        }

        let _ = std::fs::remove_dir_all(&temp_dir);
    }

    #[test]
    fn log_throttle_deduplicates_consecutive_warnings_and_resets_on_recovery() {
        let mut throttle = WatcherLogThrottle::default();
        assert!(throttle.warn("transient error".to_string()));
        assert!(!throttle.warn("transient error".to_string()));
        assert!(throttle.warn("different error".to_string()));
        assert!(!throttle.warn("different error".to_string()));
        assert!(throttle.clear_on_recovery());
        assert!(!throttle.clear_on_recovery());
        assert!(throttle.warn("different error".to_string()));
    }

    #[test]
    fn wait_for_next_poll_sleeps_full_interval_and_wakes_promptly_on_quit_or_show() {
        use std::cell::Cell;

        // 1. Full visible interval completes in short slices totaling 300ms.
        let mut visible_slept = Duration::ZERO;
        let mut visible_slices = 0usize;
        assert!(wait_for_next_poll(
            true,
            || false,
            || true,
            |d| {
                visible_slept += d;
                visible_slices += 1;
            },
        ));
        assert_eq!(visible_slept, POLL_INTERVAL_VISIBLE);
        assert_eq!(visible_slices, 3);

        // 2. Full hidden interval completes in short slices totaling 2000ms.
        let mut hidden_slept = Duration::ZERO;
        let mut hidden_slices = 0usize;
        assert!(wait_for_next_poll(
            false,
            || false,
            || false,
            |d| {
                hidden_slept += d;
                hidden_slices += 1;
            },
        ));
        assert_eq!(hidden_slept, POLL_INTERVAL_HIDDEN);
        assert_eq!(hidden_slices, 20);

        // 3. Quit signal during hidden wait aborts promptly without stalling 2000ms.
        let mut quit_slept = Duration::ZERO;
        let quit_ticks = Cell::new(0usize);
        assert!(!wait_for_next_poll(
            false,
            || quit_ticks.get() >= 2,
            || false,
            |d| {
                quit_slept += d;
                quit_ticks.set(quit_ticks.get() + 1);
            },
        ));
        assert_eq!(quit_slept, Duration::from_millis(200));

        // 4. Hidden -> visible transition wakes early so visible polling resumes immediately.
        let mut show_slept = Duration::ZERO;
        let show_ticks = Cell::new(0usize);
        assert!(wait_for_next_poll(
            false,
            || false,
            || show_ticks.get() >= 2,
            |d| {
                show_slept += d;
                show_ticks.set(show_ticks.get() + 1);
            },
        ));
        assert_eq!(show_slept, Duration::from_millis(200));
    }
}
