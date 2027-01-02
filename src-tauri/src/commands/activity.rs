use rusqlite::Connection;
use tauri::{AppHandle, Emitter, State};

use crate::db::activity_repo;
use crate::error::AppResult;
use crate::models::dto::{ActivityLogDto, EVENT_DATA_CHANGED};
use crate::state::AppState;

const DEFAULT_HUD_EVENT_TYPE: &str = "note";
const DEFAULT_HUD_ACTIVITY_SOURCE: &str = "hud";

pub(crate) fn list_activity_in_db(
    conn: &Connection,
    project_id: &str,
    limit: Option<usize>,
    event_type: Option<&str>,
) -> AppResult<Vec<ActivityLogDto>> {
    activity_repo::list_activity_logs(
        conn,
        project_id,
        limit.unwrap_or(activity_repo::DEFAULT_ACTIVITY_LIMIT),
        event_type,
    )
}

pub(crate) fn log_activity_in_db(
    conn: &mut Connection,
    project_id: &str,
    summary: &str,
    event_type: Option<&str>,
    source: Option<&str>,
    task_id: Option<&str>,
) -> AppResult<ActivityLogDto> {
    let resolved_event_type = event_type.unwrap_or(DEFAULT_HUD_EVENT_TYPE);
    let resolved_source = source.unwrap_or(DEFAULT_HUD_ACTIVITY_SOURCE);
    activity_repo::log_activity(
        conn,
        project_id,
        task_id,
        resolved_event_type,
        resolved_source,
        summary,
    )
}

#[tauri::command]
pub fn activity_list(
    state: State<'_, AppState>,
    project_id: String,
    limit: Option<usize>,
    event_type: Option<String>,
) -> AppResult<Vec<ActivityLogDto>> {
    state.with_db(|conn| list_activity_in_db(conn, &project_id, limit, event_type.as_deref()))
}

#[tauri::command]
pub fn activity_log(
    app: AppHandle,
    state: State<'_, AppState>,
    project_id: String,
    summary: String,
    event_type: Option<String>,
    source: Option<String>,
    task_id: Option<String>,
) -> AppResult<ActivityLogDto> {
    let entry = state.with_db(|conn| {
        log_activity_in_db(
            conn,
            &project_id,
            &summary,
            event_type.as_deref(),
            source.as_deref(),
            task_id.as_deref(),
        )
    })?;
    let _ = app.emit(EVENT_DATA_CHANGED, ());
    Ok(entry)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::{open_test_db, projects_repo, tasks_repo};

    #[test]
    fn activity_commands_log_list_filter_and_serialize_camel_case() {
        let mut conn = open_test_db();
        let project = projects_repo::create_project(&mut conn, "HUD", "#F59E0B").expect("proj");
        let task = tasks_repo::create_task(&mut conn, &project.id, "Wire logs").expect("task");

        let default_note = log_activity_in_db(
            &mut conn,
            &project.id,
            "Checked rollout plan",
            None,
            None,
            None,
        )
        .expect("default note");
        assert_eq!(default_note.event_type, "note");
        assert_eq!(default_note.source, "hud");
        assert_eq!(default_note.task_id, None);

        let custom = log_activity_in_db(
            &mut conn,
            &project.id,
            "Finished IPC wiring",
            Some("checkpoint"),
            Some("claude-code"),
            Some(&task.id),
        )
        .expect("custom entry");
        assert_eq!(custom.event_type, "checkpoint");
        assert_eq!(custom.source, "claude-code");
        assert_eq!(custom.task_id.as_deref(), Some(task.id.as_str()));

        let json = serde_json::to_value(&custom).expect("serialize ActivityLogDto");
        assert_eq!(json["projectId"], project.id);
        assert_eq!(json["taskId"], task.id);
        assert_eq!(json["eventType"], "checkpoint");
        assert_eq!(json["source"], "claude-code");
        assert_eq!(json["summary"], "Finished IPC wiring");
        assert!(json["createdAt"].is_i64());

        let all = list_activity_in_db(&conn, &project.id, Some(20), None).expect("list all");
        assert_eq!(all.len(), 2);
        assert_eq!(all[0].id, custom.id);

        let filtered = list_activity_in_db(&conn, &project.id, None, Some("checkpoint"))
            .expect("list filtered");
        assert_eq!(filtered.len(), 1);
        assert_eq!(filtered[0].id, custom.id);
    }
}
