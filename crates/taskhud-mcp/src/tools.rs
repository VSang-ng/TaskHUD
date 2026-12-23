//! MCP tool definitions (JSON Schemas) and database-backed execution handlers.

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use taskhud_core::db::{projects_repo, settings_repo, tasks_repo};
use taskhud_core::models::dto::{ProjectStatus, ProjectSummaryDto, TaskDto};
use taskhud_core::rusqlite::Connection;

/// MCP tool descriptor returned by `tools/list`.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ToolDefinition {
    pub name: String,
    pub description: String,
    pub input_schema: Value,
}

/// Single content item inside an MCP `tools/call` result.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ToolContent {
    #[serde(rename = "type")]
    pub content_type: String,
    pub text: String,
}

/// Standard MCP `tools/call` response payload.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ToolCallResult {
    pub content: Vec<ToolContent>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub is_error: Option<bool>,
}

impl ToolCallResult {
    /// Creates a successful text tool result from any serializable payload.
    pub fn ok_json<T: Serialize>(payload: &T) -> Self {
        match serde_json::to_string_pretty(payload) {
            Ok(text) => Self {
                content: vec![ToolContent {
                    content_type: "text".to_string(),
                    text,
                }],
                is_error: None,
            },
            Err(err) => Self::error(format!("Failed to serialize tool response: {err}")),
        }
    }

    /// Creates an MCP tool execution error result (`isError: true`).
    pub fn error(message: impl Into<String>) -> Self {
        Self {
            content: vec![ToolContent {
                content_type: "text".to_string(),
                text: message.into(),
            }],
            is_error: Some(true),
        }
    }
}

/// Protocol-level dispatch error for `tools/call`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ToolDispatchError {
    UnknownTool(String),
}

/// Returns the safe MCP tool definitions exposed by `taskhud-mcp`.
pub fn list_tools() -> Vec<ToolDefinition> {
    vec![
        ToolDefinition {
            name: "list_projects".to_string(),
            description: "List TaskHUD projects with active project ID, status, context notes, task counts, and current Next Action.".to_string(),
            input_schema: json!({
                "type": "object",
                "properties": {
                    "status": {
                        "type": "string",
                        "enum": ["active", "paused", "done"],
                        "description": "Optional status filter: active, paused, or done."
                    }
                },
                "additionalProperties": false
            }),
        },
        ToolDefinition {
            name: "get_next_action".to_string(),
            description: "Get the project summary, current Next Action, context note, and open tasks list (including task descriptions) for the active project or a specific project.".to_string(),
            input_schema: json!({
                "type": "object",
                "properties": {
                    "project_id": {
                        "type": "string",
                        "description": "Optional project ID. Defaults to the currently active TaskHUD project."
                    }
                },
                "additionalProperties": false
            }),
        },
        ToolDefinition {
            name: "complete_task".to_string(),
            description: "Mark a task as completed and return the updated project and newly promoted Next Action. Defaults to the active project's current Next Action if task_id is omitted.".to_string(),
            input_schema: json!({
                "type": "object",
                "properties": {
                    "task_id": {
                        "type": "string",
                        "description": "Optional task ID to mark done. Defaults to the active project's current Next Action."
                    }
                },
                "additionalProperties": false
            }),
        },
        ToolDefinition {
            name: "add_task".to_string(),
            description: "Create a new open task in the active project (or a specific project) with an optional description and optionally pin it as the Next Action.".to_string(),
            input_schema: json!({
                "type": "object",
                "properties": {
                    "title": {
                        "type": "string",
                        "description": "Task title (1 to 240 characters)."
                    },
                    "description": {
                        "type": "string",
                        "description": "Optional task description/notes (up to 4000 characters)."
                    },
                    "project_id": {
                        "type": "string",
                        "description": "Optional project ID. Defaults to the currently active TaskHUD project."
                    },
                    "pin_as_next": {
                        "type": "boolean",
                        "description": "When true, pin the newly created task as the project's Next Action."
                    }
                },
                "required": ["title"],
                "additionalProperties": false
            }),
        },
        ToolDefinition {
            name: "update_task".to_string(),
            description: "Update a task's title and/or detailed description notes (up to 4000 characters).".to_string(),
            input_schema: json!({
                "type": "object",
                "properties": {
                    "task_id": {
                        "type": "string",
                        "description": "ID of the task to update."
                    },
                    "title": {
                        "type": "string",
                        "description": "Optional new task title (1 to 240 characters)."
                    },
                    "description": {
                        "type": "string",
                        "description": "Optional task description/notes (up to 4000 characters; empty string clears)."
                    }
                },
                "required": ["task_id"],
                "additionalProperties": false
            }),
        },
        ToolDefinition {
            name: "update_context".to_string(),
            description: "Update the context note (where you left off, e.g. file:line or blocker summary) for the active project or a specific project.".to_string(),
            input_schema: json!({
                "type": "object",
                "properties": {
                    "context_note": {
                        "type": "string",
                        "description": "Context note text (up to 500 characters; empty string clears the note)."
                    },
                    "project_id": {
                        "type": "string",
                        "description": "Optional project ID. Defaults to the currently active TaskHUD project."
                    }
                },
                "required": ["context_note"],
                "additionalProperties": false
            }),
        },
    ]
}

/// Dispatches an MCP `tools/call` invocation to the matching handler.
pub fn call_tool(
    conn: &mut Connection,
    name: &str,
    arguments: Value,
) -> Result<ToolCallResult, ToolDispatchError> {
    match name {
        "list_projects" => Ok(handle_list_projects(conn, arguments)),
        "get_next_action" => Ok(handle_get_next_action(conn, arguments)),
        "complete_task" => Ok(handle_complete_task(conn, arguments)),
        "add_task" => Ok(handle_add_task(conn, arguments)),
        "update_task" => Ok(handle_update_task(conn, arguments)),
        "update_context" => Ok(handle_update_context(conn, arguments)),
        other => Err(ToolDispatchError::UnknownTool(other.to_string())),
    }
}

#[derive(Debug, Default, Deserialize)]
struct ListProjectsArgs {
    #[serde(default)]
    status: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct ListProjectsOutput {
    active_project_id: Option<String>,
    projects: Vec<ProjectSummaryDto>,
}

#[derive(Debug, Default, Deserialize)]
struct GetNextActionArgs {
    #[serde(default)]
    project_id: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct GetNextActionOutput {
    project: ProjectSummaryDto,
    next_action: Option<TaskDto>,
    context_note: String,
    open_tasks: Vec<TaskDto>,
}

#[derive(Debug, Default, Deserialize)]
struct CompleteTaskArgs {
    #[serde(default)]
    task_id: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct CompleteTaskOutput {
    completed_task_id: String,
    previous_was_pinned: bool,
    project: ProjectSummaryDto,
    next_action: Option<TaskDto>,
}

#[derive(Debug, Deserialize)]
struct AddTaskArgs {
    title: String,
    #[serde(default)]
    description: Option<String>,
    #[serde(default)]
    project_id: Option<String>,
    #[serde(default)]
    pin_as_next: bool,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct AddTaskOutput {
    task: TaskDto,
    project: ProjectSummaryDto,
    next_action: Option<TaskDto>,
}

#[derive(Debug, Deserialize)]
struct UpdateTaskArgs {
    task_id: String,
    #[serde(default)]
    title: Option<String>,
    #[serde(default)]
    description: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct UpdateTaskOutput {
    task: TaskDto,
    project: ProjectSummaryDto,
}

#[derive(Debug, Deserialize)]
struct UpdateContextArgs {
    context_note: String,
    #[serde(default)]
    project_id: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct UpdateContextOutput {
    project: ProjectSummaryDto,
    context_note: String,
}

fn resolve_project_id(conn: &Connection, explicit_id: Option<&str>) -> Result<String, String> {
    if let Some(raw) = explicit_id {
        let trimmed = raw.trim();
        if !trimmed.is_empty() {
            return Ok(trimmed.to_string());
        }
    }

    let settings = settings_repo::get_all_settings(conn)
        .map_err(|err| format!("Failed to read TaskHUD settings: {err}"))?;

    if let Some(active_id) = settings.active_project_id {
        if projects_repo::get_project_summary(conn, &active_id).is_ok() {
            return Ok(active_id);
        }
    }

    let projects = projects_repo::list_project_summaries(conn)
        .map_err(|err| format!("Failed to list TaskHUD projects: {err}"))?;

    projects
        .into_iter()
        .next()
        .map(|project| project.id)
        .ok_or_else(|| "No active project found in TaskHUD. Create a project first.".to_string())
}

fn handle_list_projects(conn: &Connection, arguments: Value) -> ToolCallResult {
    let args: ListProjectsArgs = match serde_json::from_value(arguments) {
        Ok(parsed) => parsed,
        Err(err) => {
            return ToolCallResult::error(format!("Invalid arguments for list_projects: {err}"))
        }
    };

    let status_filter = match args.status.as_deref().map(str::trim) {
        Some(raw) if !raw.is_empty() => match ProjectStatus::try_from(raw) {
            Ok(status) => Some(status),
            Err(err) => return ToolCallResult::error(err.to_string()),
        },
        _ => None,
    };

    let settings = match settings_repo::get_all_settings(conn) {
        Ok(s) => s,
        Err(err) => return ToolCallResult::error(format!("Failed to read settings: {err}")),
    };

    let mut projects = match projects_repo::list_project_summaries(conn) {
        Ok(list) => list,
        Err(err) => return ToolCallResult::error(format!("Failed to list projects: {err}")),
    };

    if let Some(filter) = status_filter {
        projects.retain(|project| project.status == filter);
    }

    ToolCallResult::ok_json(&ListProjectsOutput {
        active_project_id: settings.active_project_id,
        projects,
    })
}

fn handle_get_next_action(conn: &Connection, arguments: Value) -> ToolCallResult {
    let args: GetNextActionArgs = match serde_json::from_value(arguments) {
        Ok(parsed) => parsed,
        Err(err) => {
            return ToolCallResult::error(format!("Invalid arguments for get_next_action: {err}"));
        }
    };

    let project_id = match resolve_project_id(conn, args.project_id.as_deref()) {
        Ok(id) => id,
        Err(msg) => return ToolCallResult::error(msg),
    };

    let project = match projects_repo::get_project_summary(conn, &project_id) {
        Ok(summary) => summary,
        Err(err) => return ToolCallResult::error(err.to_string()),
    };

    let all_tasks = match tasks_repo::list_tasks_for_project(conn, &project_id) {
        Ok(list) => list,
        Err(err) => return ToolCallResult::error(err.to_string()),
    };

    let open_tasks: Vec<TaskDto> = all_tasks.into_iter().filter(|task| !task.is_done).collect();
    let next_action = project.next_action.clone();
    let context_note = project.context_note.clone();

    ToolCallResult::ok_json(&GetNextActionOutput {
        project,
        next_action,
        context_note,
        open_tasks,
    })
}

fn handle_complete_task(conn: &mut Connection, arguments: Value) -> ToolCallResult {
    let args: CompleteTaskArgs = match serde_json::from_value(arguments) {
        Ok(parsed) => parsed,
        Err(err) => {
            return ToolCallResult::error(format!("Invalid arguments for complete_task: {err}"));
        }
    };

    let target_task_id = match args.task_id.as_deref().map(str::trim) {
        Some(raw) if !raw.is_empty() => raw.to_string(),
        _ => {
            let project_id = match resolve_project_id(conn, None) {
                Ok(id) => id,
                Err(msg) => return ToolCallResult::error(msg),
            };
            match tasks_repo::get_next_action(conn, &project_id) {
                Ok(Some(task)) => task.id,
                Ok(None) => {
                    return ToolCallResult::error(
                        "Active project has no open Next Action task to complete.",
                    );
                }
                Err(err) => return ToolCallResult::error(err.to_string()),
            }
        }
    };

    let update = match tasks_repo::toggle_task_done(conn, &target_task_id, true, false) {
        Ok(res) => res,
        Err(err) => return ToolCallResult::error(err.to_string()),
    };

    let next_action = update.project.next_action.clone();

    ToolCallResult::ok_json(&CompleteTaskOutput {
        completed_task_id: target_task_id,
        previous_was_pinned: update.previous_was_pinned,
        project: update.project,
        next_action,
    })
}

fn handle_add_task(conn: &mut Connection, arguments: Value) -> ToolCallResult {
    let args: AddTaskArgs = match serde_json::from_value(arguments) {
        Ok(parsed) => parsed,
        Err(err) => return ToolCallResult::error(format!("Invalid arguments for add_task: {err}")),
    };

    let project_id = match resolve_project_id(conn, args.project_id.as_deref()) {
        Ok(id) => id,
        Err(msg) => return ToolCallResult::error(msg),
    };

    let mut task = match tasks_repo::create_task_with_description(
        conn,
        &project_id,
        &args.title,
        args.description.as_deref().unwrap_or(""),
    ) {
        Ok(created) => created,
        Err(err) => return ToolCallResult::error(err.to_string()),
    };

    if args.pin_as_next {
        match tasks_repo::pin_task_as_next(conn, &task.id) {
            Ok(updated_tasks) => {
                if let Some(pinned) = updated_tasks.into_iter().find(|t| t.id == task.id) {
                    task = pinned;
                }
            }
            Err(err) => return ToolCallResult::error(err.to_string()),
        }
    }

    let project = match projects_repo::get_project_summary(conn, &project_id) {
        Ok(summary) => summary,
        Err(err) => return ToolCallResult::error(err.to_string()),
    };

    let next_action = project.next_action.clone();

    ToolCallResult::ok_json(&AddTaskOutput {
        task,
        project,
        next_action,
    })
}

fn handle_update_task(conn: &mut Connection, arguments: Value) -> ToolCallResult {
    let args: UpdateTaskArgs = match serde_json::from_value(arguments) {
        Ok(parsed) => parsed,
        Err(err) => {
            return ToolCallResult::error(format!("Invalid arguments for update_task: {err}"));
        }
    };

    let task_id = args.task_id.trim();
    if task_id.is_empty() {
        return ToolCallResult::error("Field 'task_id' cannot be empty.");
    }
    if args.title.is_none() && args.description.is_none() {
        return ToolCallResult::error(
            "At least one of 'title' or 'description' must be provided to update_task.",
        );
    }

    let task = match tasks_repo::update_task_details(
        conn,
        task_id,
        args.title.as_deref(),
        args.description.as_deref(),
    ) {
        Ok(updated) => updated,
        Err(err) => return ToolCallResult::error(err.to_string()),
    };

    let project = match projects_repo::get_project_summary(conn, &task.project_id) {
        Ok(summary) => summary,
        Err(err) => return ToolCallResult::error(err.to_string()),
    };

    ToolCallResult::ok_json(&UpdateTaskOutput { task, project })
}

fn handle_update_context(conn: &mut Connection, arguments: Value) -> ToolCallResult {
    let args: UpdateContextArgs = match serde_json::from_value(arguments) {
        Ok(parsed) => parsed,
        Err(err) => {
            return ToolCallResult::error(format!("Invalid arguments for update_context: {err}"));
        }
    };

    let project_id = match resolve_project_id(conn, args.project_id.as_deref()) {
        Ok(id) => id,
        Err(msg) => return ToolCallResult::error(msg),
    };

    let project = match projects_repo::update_project_context(conn, &project_id, &args.context_note)
    {
        Ok(updated) => updated,
        Err(err) => return ToolCallResult::error(err.to_string()),
    };

    let context_note = project.context_note.clone();

    ToolCallResult::ok_json(&UpdateContextOutput {
        project,
        context_note,
    })
}
