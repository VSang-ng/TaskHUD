//! Lightweight background SQLite WAL watcher (`PRAGMA data_version` polling).
//!
//! Detects commits from external processes (`hud` CLI, `taskhud-mcp`) against the
//! shared `taskhud.db` WAL database and emits `hud://data-changed` so the desktop
//! UI refreshes quietly in under 500ms without extra IPC sockets.

use std::time::Duration;

use rusqlite::Connection;
use tauri::{AppHandle, Emitter, Manager};

use crate::error::AppResult;
use crate::models::dto::EVENT_DATA_CHANGED;
use crate::state::AppState;

const POLL_INTERVAL: Duration = Duration::from_millis(300);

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

/// Spawns a single lightweight background thread polling `PRAGMA data_version`
/// every 300ms and emitting `EVENT_DATA_CHANGED` when an external process writes
/// to `taskhud.db`.
pub fn spawn_db_watcher(app: AppHandle) {
    let spawn_result = std::thread::Builder::new()
        .name("taskhud-db-watcher".to_string())
        .spawn(move || {
            let mut last_version: Option<i64> = None;

            loop {
                let changed = {
                    let Some(state) = app.try_state::<AppState>() else {
                        break;
                    };

                    state
                        .with_db(|conn| poll_data_version(conn, &mut last_version))
                        .unwrap_or(false)
                };

                if changed {
                    let _ = app.emit(EVENT_DATA_CHANGED, ());
                }

                std::thread::sleep(POLL_INTERVAL);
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
}
