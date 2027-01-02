//! Repository for Schema v4 `activity_logs` (AI IDE / CLI / system activity timeline).

use rusqlite::{params, Connection, OptionalExtension, Row, Transaction, TransactionBehavior};
use uuid::Uuid;

use crate::db::now_ms;
use crate::error::{AppError, AppResult};
use crate::models::dto::{
    ActivityLogDto, ACTIVITY_EVENT_TYPE_MAX_CHARS, ACTIVITY_SOURCE_MAX_CHARS,
    ACTIVITY_SUMMARY_MAX_CHARS,
};

pub const DEFAULT_ACTIVITY_LIMIT: usize = 50;
pub const MAX_ACTIVITY_LIMIT: usize = 500;
pub const DEFAULT_ACTIVITY_SOURCE: &str = "system";

pub fn validate_event_type(event_type: &str) -> AppResult<String> {
    let trimmed = event_type.trim();
    let len = trimmed.chars().count();
    if len == 0 {
        return Err(AppError::ValidationError(
            "Activity event_type cannot be empty".to_string(),
        ));
    }
    if len > ACTIVITY_EVENT_TYPE_MAX_CHARS {
        return Err(AppError::ValidationError(format!(
            "Activity event_type cannot exceed {ACTIVITY_EVENT_TYPE_MAX_CHARS} characters"
        )));
    }
    if trimmed.chars().any(char::is_control) {
        return Err(AppError::ValidationError(
            "Activity event_type cannot contain control characters".to_string(),
        ));
    }
    Ok(trimmed.to_string())
}

pub fn validate_source(source: &str) -> AppResult<String> {
    let trimmed = source.trim();
    let len = trimmed.chars().count();
    if len == 0 {
        return Err(AppError::ValidationError(
            "Activity source cannot be empty".to_string(),
        ));
    }
    if len > ACTIVITY_SOURCE_MAX_CHARS {
        return Err(AppError::ValidationError(format!(
            "Activity source cannot exceed {ACTIVITY_SOURCE_MAX_CHARS} characters"
        )));
    }
    if trimmed.chars().any(char::is_control) {
        return Err(AppError::ValidationError(
            "Activity source cannot contain control characters".to_string(),
        ));
    }
    Ok(trimmed.to_string())
}

pub fn validate_summary(summary: &str) -> AppResult<String> {
    let normalized = summary.replace("\r\n", "\n");
    let trimmed = normalized.trim();
    let len = trimmed.chars().count();
    if len == 0 {
        return Err(AppError::ValidationError(
            "Activity summary cannot be empty".to_string(),
        ));
    }
    if len > ACTIVITY_SUMMARY_MAX_CHARS {
        return Err(AppError::ValidationError(format!(
            "Activity summary cannot exceed {ACTIVITY_SUMMARY_MAX_CHARS} characters"
        )));
    }
    Ok(trimmed.to_string())
}

fn row_to_activity_log(row: &Row<'_>) -> rusqlite::Result<ActivityLogDto> {
    Ok(ActivityLogDto {
        id: row.get(0)?,
        project_id: row.get(1)?,
        task_id: row.get(2)?,
        event_type: row.get(3)?,
        source: row.get(4)?,
        summary: row.get(5)?,
        created_at: row.get(6)?,
    })
}

/// Inserts a validated activity log entry inside an existing SQLite write transaction.
///
/// Callers in atomic flows (`toggle_task_done`, `break_down_task`, etc.) use this helper so
/// activity recording succeeds or rolls back together with the primary mutation.
pub fn record_activity_tx(
    tx: &Transaction<'_>,
    project_id: &str,
    task_id: Option<&str>,
    event_type: &str,
    source: &str,
    summary: &str,
    created_at: i64,
) -> AppResult<ActivityLogDto> {
    let valid_event_type = validate_event_type(event_type)?;
    let valid_source = validate_source(source)?;
    let valid_summary = validate_summary(summary)?;

    let project_exists = tx
        .query_row(
            "SELECT 1 FROM projects WHERE id = ?1",
            params![project_id],
            |row| row.get::<_, i64>(0),
        )
        .optional()?
        .is_some();
    if !project_exists {
        return Err(AppError::NotFound(format!(
            "Project '{project_id}' not found"
        )));
    }

    let resolved_task_id = match task_id.map(str::trim).filter(|s| !s.is_empty()) {
        Some(tid) => {
            let task_proj: Option<String> = tx
                .query_row(
                    "SELECT project_id FROM tasks WHERE id = ?1",
                    params![tid],
                    |row| row.get(0),
                )
                .optional()?;
            match task_proj {
                None => return Err(AppError::NotFound(format!("Task '{tid}' not found"))),
                Some(owner) if owner != project_id => {
                    return Err(AppError::ValidationError(format!(
                        "Task '{tid}' belongs to project '{owner}', not '{project_id}'"
                    )));
                }
                Some(_) => Some(tid.to_string()),
            }
        }
        None => None,
    };

    let id = Uuid::new_v4().to_string();
    tx.execute(
        "INSERT INTO activity_logs (id, project_id, task_id, event_type, source, summary, created_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
        params![
            id,
            project_id,
            resolved_task_id,
            valid_event_type,
            valid_source,
            valid_summary,
            created_at,
        ],
    )?;

    Ok(ActivityLogDto {
        id,
        project_id: project_id.to_string(),
        task_id: resolved_task_id,
        event_type: valid_event_type,
        source: valid_source,
        summary: valid_summary,
        created_at,
    })
}

/// Standalone validated activity log write inside `TransactionBehavior::Immediate`.
pub fn log_activity(
    conn: &mut Connection,
    project_id: &str,
    task_id: Option<&str>,
    event_type: &str,
    source: &str,
    summary: &str,
) -> AppResult<ActivityLogDto> {
    let now = now_ms();
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let entry = record_activity_tx(&tx, project_id, task_id, event_type, source, summary, now)?;
    tx.commit()?;
    Ok(entry)
}

/// Queries recent activity logs for `project_id`, ordered newest-first (`created_at DESC, rowid DESC`).
pub fn list_activity_logs(
    conn: &Connection,
    project_id: &str,
    limit: usize,
    event_type: Option<&str>,
) -> AppResult<Vec<ActivityLogDto>> {
    let project_exists = conn
        .query_row(
            "SELECT 1 FROM projects WHERE id = ?1",
            params![project_id],
            |row| row.get::<_, i64>(0),
        )
        .optional()?
        .is_some();
    if !project_exists {
        return Err(AppError::NotFound(format!(
            "Project '{project_id}' not found"
        )));
    }

    let capped_limit = limit.clamp(1, MAX_ACTIVITY_LIMIT) as i64;
    let filter_type = match event_type.map(str::trim).filter(|s| !s.is_empty()) {
        Some(raw) => Some(validate_event_type(raw)?),
        None => None,
    };

    let mut logs = Vec::new();
    if let Some(ev) = filter_type {
        let mut stmt = conn.prepare(
            "SELECT id, project_id, task_id, event_type, source, summary, created_at
             FROM activity_logs
             WHERE project_id = ?1 AND event_type = ?2
             ORDER BY created_at DESC, rowid DESC
             LIMIT ?3",
        )?;
        let rows = stmt.query_map(params![project_id, ev, capped_limit], row_to_activity_log)?;
        for row in rows {
            logs.push(row?);
        }
    } else {
        let mut stmt = conn.prepare(
            "SELECT id, project_id, task_id, event_type, source, summary, created_at
             FROM activity_logs
             WHERE project_id = ?1
             ORDER BY created_at DESC, rowid DESC
             LIMIT ?2",
        )?;
        let rows = stmt.query_map(params![project_id, capped_limit], row_to_activity_log)?;
        for row in rows {
            logs.push(row?);
        }
    }

    Ok(logs)
}

/// Lists all activity logs across all projects (used for JSON Backup v2 export).
pub fn list_all_activity_logs(conn: &Connection) -> AppResult<Vec<ActivityLogDto>> {
    let mut stmt = conn.prepare(
        "SELECT id, project_id, task_id, event_type, source, summary, created_at
         FROM activity_logs
         ORDER BY created_at ASC, rowid ASC",
    )?;
    let rows = stmt.query_map([], row_to_activity_log)?;
    let mut logs = Vec::new();
    for row in rows {
        logs.push(row?);
    }
    Ok(logs)
}

/// Formats a UTC millisecond timestamp as `YYYY-MM-DD HH:MM:SSZ` without external crates.
fn format_utc_datetime(created_at_ms: i64) -> String {
    let unix_secs = created_at_ms.div_euclid(1000);
    let secs_of_day = unix_secs.rem_euclid(86_400);
    let days = unix_secs.div_euclid(86_400);

    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let y = (yoe as i64) + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = if m <= 2 { y + 1 } else { y };

    let hour = secs_of_day / 3600;
    let minute = (secs_of_day % 3600) / 60;
    let second = secs_of_day % 60;

    format!("{year:04}-{m:02}-{d:02} {hour:02}:{minute:02}:{second:02}Z")
}

/// Renders activity logs into clean Markdown text for CLI/MCP display.
///
/// NOTE: Activity logs are strictly for CLI/MCP viewing and are NEVER embedded into
/// synced project `.md` files.
pub fn format_activity_markdown(project_name: &str, logs: &[ActivityLogDto]) -> String {
    let mut out = format!("# Activity Log — {project_name}\n");
    if logs.is_empty() {
        out.push_str("\n_No activity recorded yet._\n");
        return out;
    }

    out.push('\n');
    for entry in logs {
        let ts = format_utc_datetime(entry.created_at);
        let single_line = entry.summary.replace('\n', " ");
        match entry.task_id.as_deref() {
            Some(tid) => {
                let short_tid: String = tid.chars().take(8).collect();
                out.push_str(&format!(
                    "- `{ts}` **{}** (`{}` · task `{short_tid}`) — {single_line}\n",
                    entry.event_type, entry.source
                ));
            }
            None => {
                out.push_str(&format!(
                    "- `{ts}` **{}** (`{}`) — {single_line}\n",
                    entry.event_type, entry.source
                ));
            }
        }
    }
    out
}

/// Prunes old activity logs atomically by age (`older_than_ms` cutoff timestamp) and/or
/// per-project retention count (`keep_latest_per_project`).
///
/// Returns the total number of deleted rows.
pub fn prune_old_logs(
    conn: &mut Connection,
    project_id: Option<&str>,
    older_than_ms: Option<i64>,
    keep_latest_per_project: Option<usize>,
) -> AppResult<usize> {
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let mut deleted: usize = 0;

    if let Some(cutoff) = older_than_ms {
        deleted += match project_id {
            Some(pid) => tx.execute(
                "DELETE FROM activity_logs WHERE project_id = ?1 AND created_at < ?2",
                params![pid, cutoff],
            )?,
            None => tx.execute(
                "DELETE FROM activity_logs WHERE created_at < ?1",
                params![cutoff],
            )?,
        };
    }

    if let Some(keep) = keep_latest_per_project {
        let project_ids: Vec<String> = match project_id {
            Some(pid) => vec![pid.to_string()],
            None => {
                let mut stmt = tx.prepare("SELECT DISTINCT project_id FROM activity_logs")?;
                let rows = stmt.query_map([], |row| row.get::<_, String>(0))?;
                let mut ids = Vec::new();
                for r in rows {
                    ids.push(r?);
                }
                ids
            }
        };

        for pid in project_ids {
            deleted += tx.execute(
                "DELETE FROM activity_logs
                 WHERE project_id = ?1
                   AND id NOT IN (
                       SELECT id FROM activity_logs
                       WHERE project_id = ?1
                       ORDER BY created_at DESC, rowid DESC
                       LIMIT ?2
                   )",
                params![pid, keep as i64],
            )?;
        }
    }

    tx.commit()?;
    Ok(deleted)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::{open_test_db, projects_repo, tasks_repo};

    #[test]
    fn activity_repo_crud_markdown_and_pruning() {
        let mut conn = open_test_db();
        let proj = projects_repo::create_project(&mut conn, "Alpha", "#F59E0B").expect("proj");
        let task = tasks_repo::create_task(&mut conn, &proj.id, "Ship v1.6").expect("task");

        // Record inside explicit tx with controlled timestamps.
        {
            let tx = conn
                .transaction_with_behavior(TransactionBehavior::Immediate)
                .expect("begin tx");
            record_activity_tx(
                &tx,
                &proj.id,
                Some(&task.id),
                "work_started",
                "claude-code",
                "Started schema v4 work",
                1_700_000_000_000,
            )
            .expect("record 1");
            record_activity_tx(
                &tx,
                &proj.id,
                Some(&task.id),
                "checkpoint",
                "codex",
                "Finished migrations",
                1_700_000_100_000,
            )
            .expect("record 2");
            tx.commit().expect("commit");
        }

        let standalone = log_activity(
            &mut conn,
            &proj.id,
            None,
            "note",
            "antigravity",
            "Verified tests",
        )
        .expect("standalone log");
        assert_eq!(standalone.source, "antigravity");

        // Newest-first ordering & event_type filtering.
        let all = list_activity_logs(&conn, &proj.id, 10, None).expect("list all");
        assert_eq!(all.len(), 3);
        assert_eq!(all[0].event_type, "note");
        assert_eq!(all[1].event_type, "checkpoint");
        assert_eq!(all[2].event_type, "work_started");

        let only_checkpoint =
            list_activity_logs(&conn, &proj.id, 10, Some("checkpoint")).expect("filter");
        assert_eq!(only_checkpoint.len(), 1);
        assert_eq!(only_checkpoint[0].summary, "Finished migrations");

        // Markdown formatting.
        let md = format_activity_markdown(&proj.name, &all);
        assert!(md.contains("# Activity Log — Alpha"));
        assert!(md.contains("**note** (`antigravity`) — Verified tests"));
        assert!(md.contains("**checkpoint** (`codex` · task `"));

        // Deleting a task preserves historical log entries via ON DELETE SET NULL.
        tasks_repo::delete_task(&mut conn, &task.id).expect("delete task");
        let after_task_delete = list_activity_logs(&conn, &proj.id, 10, None).expect("list after");
        assert_eq!(after_task_delete.len(), 3);
        assert!(after_task_delete.iter().all(|e| e.task_id.is_none()));

        // Prune by age removes the oldest row (< 1_700_000_050_000).
        let pruned_age =
            prune_old_logs(&mut conn, Some(&proj.id), Some(1_700_000_050_000), None).expect("age");
        assert_eq!(pruned_age, 1);
        assert_eq!(
            list_activity_logs(&conn, &proj.id, 10, None)
                .expect("after age")
                .len(),
            2
        );

        // Prune by keep_latest_per_project keeps only the newest 1.
        let pruned_keep =
            prune_old_logs(&mut conn, Some(&proj.id), None, Some(1)).expect("keep latest");
        assert_eq!(pruned_keep, 1);
        let remaining = list_activity_logs(&conn, &proj.id, 10, None).expect("remaining");
        assert_eq!(remaining.len(), 1);
        assert_eq!(remaining[0].event_type, "note");

        // Deleting the project cascades deletion to activity_logs.
        projects_repo::delete_project(&mut conn, &proj.id).expect("delete project");
        assert!(list_all_activity_logs(&conn).expect("all logs").is_empty());
    }

    #[test]
    fn activity_repo_rejects_invalid_inputs_and_cross_project_task() {
        let mut conn = open_test_db();
        let p1 = projects_repo::create_project(&mut conn, "P1", "#F59E0B").expect("p1");
        let p2 = projects_repo::create_project(&mut conn, "P2", "#38BDF8").expect("p2");
        let t2 = tasks_repo::create_task(&mut conn, &p2.id, "P2 task").expect("t2");

        assert!(matches!(
            log_activity(&mut conn, &p1.id, None, "   ", "cli", "ok"),
            Err(AppError::ValidationError(_))
        ));
        assert!(matches!(
            log_activity(&mut conn, &p1.id, None, "note", "", "ok"),
            Err(AppError::ValidationError(_))
        ));
        assert!(matches!(
            log_activity(&mut conn, &p1.id, None, "note", "cli", "   "),
            Err(AppError::ValidationError(_))
        ));
        assert!(matches!(
            log_activity(
                &mut conn,
                &p1.id,
                Some(&t2.id),
                "note",
                "cli",
                "wrong owner"
            ),
            Err(AppError::ValidationError(_))
        ));
        assert!(matches!(
            log_activity(&mut conn, "missing-proj", None, "note", "cli", "ok"),
            Err(AppError::NotFound(_))
        ));
    }
}
