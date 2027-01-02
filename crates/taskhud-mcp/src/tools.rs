//! MCP tool definitions (JSON Schemas) and database-backed execution handlers (12 tools, v1.6).

use std::collections::HashMap;
use std::path::Path;

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use taskhud_core::db::{activity_repo, projects_repo, settings_repo, tasks_repo};
use taskhud_core::models::dto::{
    ActivityLogDto, ProjectStatus, ProjectSummaryDto, TaskDto, ACTIVITY_EVENT_TYPE_MAX_CHARS,
    ACTIVITY_SOURCE_MAX_CHARS, ACTIVITY_SUMMARY_MAX_CHARS, WORKSPACE_PATH_MAX_CHARS,
};
use taskhud_core::rusqlite::Connection;

use crate::protocol::SessionContext;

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

/// Returns all 12 MCP tool definitions exposed by `taskhud-mcp`.
pub fn list_tools() -> Vec<ToolDefinition> {
    vec![
        ToolDefinition {
            name: "list_projects".to_string(),
            description: "List TaskHUD projects with active project ID, status, workspacePath, context notes, task counts, and current Next Action. Passing workspace_path filters read-only to the bound project (rejecting unbound paths safely).".to_string(),
            input_schema: json!({
                "type": "object",
                "properties": {
                    "status": {
                        "type": "string",
                        "enum": ["active", "paused", "done"],
                        "description": "Optional status filter: active, paused, or done."
                    },
                    "workspace_path": {
                        "type": "string",
                        "minLength": 1,
                        "maxLength": WORKSPACE_PATH_MAX_CHARS,
                        "description": "Optional workspace path to resolve a bound project read-only."
                    }
                },
                "additionalProperties": false
            }),
        },
        ToolDefinition {
            name: "get_next_action".to_string(),
            description: "Get the project summary, current Next Action, context note, and open tasks list (including task descriptions) for the bound workspace, explicit project, or active project.".to_string(),
            input_schema: json!({
                "type": "object",
                "properties": {
                    "project_id": {
                        "type": "string",
                        "minLength": 1,
                        "description": "Optional project ID. Defaults to workspace_path or the currently active TaskHUD project."
                    },
                    "workspace_path": {
                        "type": "string",
                        "minLength": 1,
                        "maxLength": WORKSPACE_PATH_MAX_CHARS,
                        "description": "Optional bound workspace directory path (exact or nested subdirectory). Rejected safely if unbound."
                    }
                },
                "additionalProperties": false
            }),
        },
        ToolDefinition {
            name: "complete_task".to_string(),
            description: "Mark a task or subtask as completed and return the updated project, newly promoted Next Action, and any auto-completed parent task ID (when the last open subtask finishes).".to_string(),
            input_schema: json!({
                "type": "object",
                "properties": {
                    "task_id": {
                        "type": "string",
                        "minLength": 1,
                        "description": "Optional task or subtask ID to mark done. Defaults to the target project's current Next Action."
                    },
                    "project_id": {
                        "type": "string",
                        "minLength": 1,
                        "description": "Optional project ID (recommended). Targets that project's Next Action when task_id is omitted, or validates task ownership."
                    },
                    "workspace_path": {
                        "type": "string",
                        "minLength": 1,
                        "maxLength": WORKSPACE_PATH_MAX_CHARS,
                        "description": "Optional bound workspace directory path. Rejected safely if unbound."
                    },
                    "expected_project_id": {
                        "type": "string",
                        "minLength": 1,
                        "description": "Optional safety guard. Rejects the mutation if the resolved target task/project does not match this project ID."
                    }
                },
                "additionalProperties": false
            }),
        },
        ToolDefinition {
            name: "add_task".to_string(),
            description: "Create a new open root task or 1-level subtask in the target project with an optional description. Subtasks cannot be pinned as Next Action.".to_string(),
            input_schema: json!({
                "type": "object",
                "properties": {
                    "title": {
                        "type": "string",
                        "minLength": 1,
                        "maxLength": 240,
                        "description": "Task title (1 to 240 characters)."
                    },
                    "description": {
                        "type": "string",
                        "minLength": 0,
                        "maxLength": 4000,
                        "description": "Optional task description/notes (up to 4000 characters)."
                    },
                    "project_id": {
                        "type": "string",
                        "minLength": 1,
                        "description": "Optional project ID (recommended). Defaults to workspace_path or active project."
                    },
                    "workspace_path": {
                        "type": "string",
                        "minLength": 1,
                        "maxLength": WORKSPACE_PATH_MAX_CHARS,
                        "description": "Optional bound workspace directory path. Rejected safely if unbound."
                    },
                    "parent_task_id": {
                        "type": "string",
                        "minLength": 1,
                        "description": "Optional parent root task ID to create a 1-level subtask (cannot be combined with pin_as_next: true)."
                    },
                    "pin_as_next": {
                        "type": "boolean",
                        "description": "When true, atomically pin the newly created root task as the project's Next Action."
                    },
                    "expected_project_id": {
                        "type": "string",
                        "minLength": 1,
                        "description": "Optional safety guard. Rejects the mutation if the resolved target project does not match this project ID."
                    }
                },
                "required": ["title"],
                "additionalProperties": false
            }),
        },
        ToolDefinition {
            name: "update_task".to_string(),
            description: "Update a task's title and/or detailed description notes (up to 4000 characters). Pass workspace_path or expected_project_id to guard against cross-project edits.".to_string(),
            input_schema: json!({
                "type": "object",
                "properties": {
                    "task_id": {
                        "type": "string",
                        "minLength": 1,
                        "description": "ID of the task to update."
                    },
                    "title": {
                        "type": "string",
                        "minLength": 1,
                        "maxLength": 240,
                        "description": "Optional new task title (1 to 240 characters)."
                    },
                    "description": {
                        "type": "string",
                        "minLength": 0,
                        "maxLength": 4000,
                        "description": "Optional task description/notes (up to 4000 characters; empty string clears)."
                    },
                    "workspace_path": {
                        "type": "string",
                        "minLength": 1,
                        "maxLength": WORKSPACE_PATH_MAX_CHARS,
                        "description": "Optional bound workspace guard. Rejects if unbound or if task belongs to a different project."
                    },
                    "expected_project_id": {
                        "type": "string",
                        "minLength": 1,
                        "description": "Optional safety guard. Rejects the mutation if the target task does not belong to this project ID."
                    }
                },
                "required": ["task_id"],
                "additionalProperties": false
            }),
        },
        ToolDefinition {
            name: "update_context".to_string(),
            description: "Update the context note (where you left off, e.g. file:line or blocker summary) for the bound workspace, explicit project, or active project.".to_string(),
            input_schema: json!({
                "type": "object",
                "properties": {
                    "context_note": {
                        "type": "string",
                        "minLength": 0,
                        "maxLength": 500,
                        "description": "Context note text (up to 500 characters; empty string clears the note)."
                    },
                    "project_id": {
                        "type": "string",
                        "minLength": 1,
                        "description": "Optional project ID (recommended). Defaults to workspace_path or active project."
                    },
                    "workspace_path": {
                        "type": "string",
                        "minLength": 1,
                        "maxLength": WORKSPACE_PATH_MAX_CHARS,
                        "description": "Optional bound workspace directory path. Rejected safely if unbound."
                    },
                    "expected_project_id": {
                        "type": "string",
                        "minLength": 1,
                        "description": "Optional safety guard. Rejects the mutation if the resolved target project does not match this project ID."
                    }
                },
                "required": ["context_note"],
                "additionalProperties": false
            }),
        },
        ToolDefinition {
            name: "ensure_project".to_string(),
            description: "Idempotently resolve the project bound to workspace_path, or create and bind a new project for workspace_path if none is bound yet.".to_string(),
            input_schema: json!({
                "type": "object",
                "properties": {
                    "workspace_path": {
                        "type": "string",
                        "minLength": 1,
                        "maxLength": WORKSPACE_PATH_MAX_CHARS,
                        "description": "Repository or workspace directory path to resolve or bind."
                    },
                    "name": {
                        "type": "string",
                        "minLength": 1,
                        "maxLength": 80,
                        "description": "Optional project name used only when creating a new project (defaults to workspace folder name)."
                    },
                    "color": {
                        "type": "string",
                        "minLength": 4,
                        "maxLength": 7,
                        "description": "Optional hex color (#RGB or #RRGGBB) used only when creating a new project (defaults to #F59E0B)."
                    }
                },
                "required": ["workspace_path"],
                "additionalProperties": false
            }),
        },
        ToolDefinition {
            name: "get_project_tasks".to_string(),
            description: "Read-only overview of a bound workspace or project: returns contextNote, nextAction, all open tasks with nested 1-level subtasks and descriptions, plus optional completed tasks and recent activity logs.".to_string(),
            input_schema: json!({
                "type": "object",
                "properties": {
                    "project_id": {
                        "type": "string",
                        "minLength": 1,
                        "description": "Optional project ID. Defaults to workspace_path or active project."
                    },
                    "workspace_path": {
                        "type": "string",
                        "minLength": 1,
                        "maxLength": WORKSPACE_PATH_MAX_CHARS,
                        "description": "Optional bound workspace directory path. Rejected safely if unbound."
                    },
                    "include_done": {
                        "type": "boolean",
                        "description": "When true, also include completed root tasks and their subtasks."
                    },
                    "include_logs": {
                        "type": "boolean",
                        "description": "When true, also include recent activity_logs entries."
                    },
                    "log_limit": {
                        "type": "integer",
                        "minimum": 1,
                        "maximum": 500,
                        "description": "Maximum number of recent activity logs to return when include_logs is true (default 20)."
                    }
                },
                "additionalProperties": false
            }),
        },
        ToolDefinition {
            name: "bind_project_workspace".to_string(),
            description: "Explicitly bind a workspace directory path to an existing TaskHUD project, or clear the binding by passing workspace_path: null.".to_string(),
            input_schema: json!({
                "type": "object",
                "properties": {
                    "project_id": {
                        "type": "string",
                        "minLength": 1,
                        "description": "ID of the project to bind or unbind."
                    },
                    "workspace_path": {
                        "type": ["string", "null"],
                        "minLength": 1,
                        "maxLength": WORKSPACE_PATH_MAX_CHARS,
                        "description": "Workspace directory path to bind, or null to clear the existing binding."
                    }
                },
                "required": ["project_id"],
                "additionalProperties": false
            }),
        },
        ToolDefinition {
            name: "break_down_task".to_string(),
            description: "Atomically break down an existing root task into 1-level subtasks inside a single transaction and record an activity log entry.".to_string(),
            input_schema: json!({
                "type": "object",
                "properties": {
                    "task_id": {
                        "type": "string",
                        "minLength": 1,
                        "description": "ID of the existing root task to break down."
                    },
                    "subtasks": {
                        "type": "array",
                        "minItems": 1,
                        "items": {
                            "type": "object",
                            "properties": {
                                "title": {
                                    "type": "string",
                                    "minLength": 1,
                                    "maxLength": 240
                                },
                                "description": {
                                    "type": "string",
                                    "minLength": 0,
                                    "maxLength": 4000
                                }
                            },
                            "required": ["title"],
                            "additionalProperties": false
                        },
                        "description": "Ordered list of 1-level subtasks to create atomically."
                    },
                    "workspace_path": {
                        "type": "string",
                        "minLength": 1,
                        "maxLength": WORKSPACE_PATH_MAX_CHARS,
                        "description": "Optional bound workspace guard. Rejects if unbound or if task belongs to a different project."
                    },
                    "expected_project_id": {
                        "type": "string",
                        "minLength": 1,
                        "description": "Optional safety guard. Rejects if the parent task belongs to a different project."
                    }
                },
                "required": ["task_id", "subtasks"],
                "additionalProperties": false
            }),
        },
        ToolDefinition {
            name: "log_activity".to_string(),
            description: "Record an activity log entry for a project (automatically attributing source from MCP clientInfo.name when source is omitted).".to_string(),
            input_schema: json!({
                "type": "object",
                "properties": {
                    "summary": {
                        "type": "string",
                        "minLength": 1,
                        "maxLength": ACTIVITY_SUMMARY_MAX_CHARS,
                        "description": "Concise activity summary (1 to 500 characters)."
                    },
                    "event_type": {
                        "type": "string",
                        "minLength": 1,
                        "maxLength": ACTIVITY_EVENT_TYPE_MAX_CHARS,
                        "description": "Optional event type (default: 'note')."
                    },
                    "source": {
                        "type": "string",
                        "minLength": 1,
                        "maxLength": ACTIVITY_SOURCE_MAX_CHARS,
                        "description": "Optional source override (defaults to MCP clientInfo.name or 'mcp')."
                    },
                    "project_id": {
                        "type": "string",
                        "minLength": 1,
                        "description": "Optional project ID. Defaults to workspace_path or active project."
                    },
                    "workspace_path": {
                        "type": "string",
                        "minLength": 1,
                        "maxLength": WORKSPACE_PATH_MAX_CHARS,
                        "description": "Optional bound workspace directory path. Rejected safely if unbound."
                    },
                    "task_id": {
                        "type": "string",
                        "minLength": 1,
                        "description": "Optional task ID within the same project."
                    },
                    "expected_project_id": {
                        "type": "string",
                        "minLength": 1,
                        "description": "Optional safety guard."
                    }
                },
                "required": ["summary"],
                "additionalProperties": false
            }),
        },
        ToolDefinition {
            name: "get_project_log".to_string(),
            description: "Read-only query of recent activity_logs for a bound workspace or project, returning both structured entries and formatted Markdown.".to_string(),
            input_schema: json!({
                "type": "object",
                "properties": {
                    "project_id": {
                        "type": "string",
                        "minLength": 1,
                        "description": "Optional project ID. Defaults to workspace_path or active project."
                    },
                    "workspace_path": {
                        "type": "string",
                        "minLength": 1,
                        "maxLength": WORKSPACE_PATH_MAX_CHARS,
                        "description": "Optional bound workspace directory path. Rejected safely if unbound."
                    },
                    "limit": {
                        "type": "integer",
                        "minimum": 1,
                        "maximum": 500,
                        "description": "Maximum number of entries to return (default 20)."
                    },
                    "event_type": {
                        "type": "string",
                        "minLength": 1,
                        "maxLength": ACTIVITY_EVENT_TYPE_MAX_CHARS,
                        "description": "Optional event_type filter."
                    }
                },
                "additionalProperties": false
            }),
        },
    ]
}

/// Dispatches an MCP `tools/call` invocation with a default [`SessionContext`].
pub fn call_tool(
    conn: &mut Connection,
    name: &str,
    arguments: Value,
) -> Result<ToolCallResult, ToolDispatchError> {
    let session = SessionContext::default();
    call_tool_with_session(conn, name, arguments, &session)
}

/// Dispatches an MCP `tools/call` invocation with persistent [`SessionContext`].
pub fn call_tool_with_session(
    conn: &mut Connection,
    name: &str,
    arguments: Value,
    session: &SessionContext,
) -> Result<ToolCallResult, ToolDispatchError> {
    match name {
        "list_projects" => Ok(handle_list_projects(conn, arguments)),
        "get_next_action" => Ok(handle_get_next_action(conn, arguments)),
        "complete_task" => Ok(handle_complete_task(conn, arguments, session)),
        "add_task" => Ok(handle_add_task(conn, arguments)),
        "update_task" => Ok(handle_update_task(conn, arguments)),
        "update_context" => Ok(handle_update_context(conn, arguments)),
        "ensure_project" => Ok(handle_ensure_project(conn, arguments, session)),
        "get_project_tasks" => Ok(handle_get_project_tasks(conn, arguments)),
        "bind_project_workspace" => Ok(handle_bind_project_workspace(conn, arguments, session)),
        "break_down_task" => Ok(handle_break_down_task(conn, arguments, session)),
        "log_activity" => Ok(handle_log_activity(conn, arguments, session)),
        "get_project_log" => Ok(handle_get_project_log(conn, arguments)),
        other => Err(ToolDispatchError::UnknownTool(other.to_string())),
    }
}

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct ListProjectsArgs {
    #[serde(default)]
    status: Option<String>,
    #[serde(default)]
    workspace_path: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct ListProjectsOutput {
    active_project_id: Option<String>,
    projects: Vec<ProjectSummaryDto>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct GetNextActionArgs {
    #[serde(default)]
    project_id: Option<String>,
    #[serde(default)]
    workspace_path: Option<String>,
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
#[serde(deny_unknown_fields)]
struct CompleteTaskArgs {
    #[serde(default)]
    task_id: Option<String>,
    #[serde(default)]
    project_id: Option<String>,
    #[serde(default)]
    workspace_path: Option<String>,
    #[serde(default)]
    expected_project_id: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct CompleteTaskOutput {
    completed_task_id: String,
    previous_was_pinned: bool,
    auto_completed_parent_id: Option<String>,
    parent_previous_was_pinned: bool,
    project: ProjectSummaryDto,
    next_action: Option<TaskDto>,
    target_project_id: String,
    project_source: &'static str,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct AddTaskArgs {
    title: String,
    #[serde(default)]
    description: Option<String>,
    #[serde(default)]
    project_id: Option<String>,
    #[serde(default)]
    workspace_path: Option<String>,
    #[serde(default)]
    parent_task_id: Option<String>,
    #[serde(default)]
    pin_as_next: bool,
    #[serde(default)]
    expected_project_id: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct AddTaskOutput {
    task: TaskDto,
    project: ProjectSummaryDto,
    next_action: Option<TaskDto>,
    target_project_id: String,
    project_source: &'static str,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct UpdateTaskArgs {
    task_id: String,
    #[serde(default)]
    title: Option<String>,
    #[serde(default)]
    description: Option<String>,
    #[serde(default)]
    workspace_path: Option<String>,
    #[serde(default)]
    expected_project_id: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct UpdateTaskOutput {
    task: TaskDto,
    project: ProjectSummaryDto,
    target_project_id: String,
    project_source: &'static str,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct UpdateContextArgs {
    context_note: String,
    #[serde(default)]
    project_id: Option<String>,
    #[serde(default)]
    workspace_path: Option<String>,
    #[serde(default)]
    expected_project_id: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct UpdateContextOutput {
    project: ProjectSummaryDto,
    context_note: String,
    target_project_id: String,
    project_source: &'static str,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct EnsureProjectArgs {
    workspace_path: String,
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    color: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct EnsureProjectOutput {
    project: ProjectSummaryDto,
    created: bool,
}

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct GetProjectTasksArgs {
    #[serde(default)]
    project_id: Option<String>,
    #[serde(default)]
    workspace_path: Option<String>,
    #[serde(default)]
    include_done: bool,
    #[serde(default)]
    include_logs: bool,
    #[serde(default)]
    log_limit: Option<usize>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct TaskWithSubtasks {
    #[serde(flatten)]
    task: TaskDto,
    subtasks: Vec<TaskDto>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct GetProjectTasksOutput {
    project: ProjectSummaryDto,
    context_note: String,
    next_action: Option<TaskDto>,
    open_tasks: Vec<TaskWithSubtasks>,
    #[serde(skip_serializing_if = "Option::is_none")]
    done_tasks: Option<Vec<TaskWithSubtasks>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    recent_logs: Option<Vec<ActivityLogDto>>,
    target_project_id: String,
    project_source: &'static str,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct BindProjectWorkspaceArgs {
    project_id: String,
    #[serde(default)]
    workspace_path: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct BindProjectWorkspaceOutput {
    project: ProjectSummaryDto,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct SubtaskArg {
    title: String,
    #[serde(default)]
    description: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct BreakDownTaskArgs {
    task_id: String,
    subtasks: Vec<SubtaskArg>,
    #[serde(default)]
    workspace_path: Option<String>,
    #[serde(default)]
    expected_project_id: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct BreakDownTaskOutput {
    parent_task_id: String,
    subtasks: Vec<TaskDto>,
    project: ProjectSummaryDto,
    target_project_id: String,
    project_source: &'static str,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct LogActivityArgs {
    summary: String,
    #[serde(default)]
    event_type: Option<String>,
    #[serde(default)]
    source: Option<String>,
    #[serde(default)]
    project_id: Option<String>,
    #[serde(default)]
    workspace_path: Option<String>,
    #[serde(default)]
    task_id: Option<String>,
    #[serde(default)]
    expected_project_id: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct LogActivityOutput {
    entry: ActivityLogDto,
    target_project_id: String,
    project_source: &'static str,
}

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct GetProjectLogArgs {
    #[serde(default)]
    project_id: Option<String>,
    #[serde(default)]
    workspace_path: Option<String>,
    #[serde(default)]
    limit: Option<usize>,
    #[serde(default)]
    event_type: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct GetProjectLogOutput {
    project: ProjectSummaryDto,
    logs: Vec<ActivityLogDto>,
    markdown: String,
    target_project_id: String,
    project_source: &'static str,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ProjectSource {
    Explicit,
    Workspace,
    Active,
}

impl ProjectSource {
    fn as_str(self) -> &'static str {
        match self {
            Self::Explicit => "explicit",
            Self::Workspace => "workspace",
            Self::Active => "active",
        }
    }
}

fn unbound_workspace_error(raw_path: &str) -> String {
    format!(
        "No TaskHUD project is bound to workspace_path '{raw_path}'. Call `bind_project_workspace` to bind an existing project or `ensure_project` to create and bind one."
    )
}

/// Pure read-only target project resolver.
///
/// Safety rule: when `workspace_path` is provided and no bound project matches, ALWAYS reject
/// with an actionable error — never silently fall back to `active_project_id` and never mutate DB.
fn resolve_target_project(
    conn: &Connection,
    explicit_id: Option<&str>,
    workspace_path: Option<&str>,
    allow_first_fallback: bool,
) -> Result<(String, ProjectSource), String> {
    let explicit = match explicit_id {
        Some(raw) => {
            let trimmed = raw.trim();
            if trimmed.is_empty() {
                return Err("Field 'project_id' cannot be empty.".to_string());
            }
            Some(trimmed)
        }
        None => None,
    };

    let workspace = match workspace_path {
        Some(raw) => {
            let trimmed = raw.trim();
            if trimmed.is_empty() {
                return Err("Field 'workspace_path' cannot be empty.".to_string());
            }
            Some(trimmed)
        }
        None => None,
    };

    if let Some(ws) = workspace {
        let matched = projects_repo::find_project_by_workspace_path(conn, ws)
            .map_err(|err| err.to_string())?
            .ok_or_else(|| unbound_workspace_error(ws))?;
        if let Some(exp_id) = explicit {
            if matched.id != exp_id {
                return Err(format!(
                    "Workspace path '{ws}' is bound to project '{}' ({}), not requested project_id '{exp_id}'.",
                    matched.name, matched.id
                ));
            }
            return Ok((exp_id.to_string(), ProjectSource::Explicit));
        }
        return Ok((matched.id, ProjectSource::Workspace));
    }

    if let Some(exp_id) = explicit {
        return Ok((exp_id.to_string(), ProjectSource::Explicit));
    }

    let settings = settings_repo::get_all_settings(conn)
        .map_err(|err| format!("Failed to read TaskHUD settings: {err}"))?;

    if let Some(active_id) = settings.active_project_id {
        if projects_repo::get_project_summary(conn, &active_id).is_ok() {
            return Ok((active_id, ProjectSource::Active));
        }
    }

    if !allow_first_fallback {
        return Err(
            "No active project is set (or the active project no longer exists). Pass an explicit 'project_id' or 'workspace_path', or select an active project in TaskHUD first."
                .to_string(),
        );
    }

    let projects = projects_repo::list_project_summaries(conn)
        .map_err(|err| format!("Failed to list TaskHUD projects: {err}"))?;

    projects
        .into_iter()
        .next()
        .map(|project| (project.id, ProjectSource::Active))
        .ok_or_else(|| "No active project found in TaskHUD. Create a project first.".to_string())
}

fn verify_expected_project(
    actual_project_id: &str,
    expected_project_id: Option<&str>,
) -> Result<(), String> {
    if let Some(raw_expected) = expected_project_id {
        let expected = raw_expected.trim();
        if expected.is_empty() {
            return Err("Field 'expected_project_id' cannot be empty.".to_string());
        }
        if expected != actual_project_id {
            return Err(format!(
                "Project scope mismatch: expected project '{expected}', but target belongs to project '{actual_project_id}'."
            ));
        }
    }
    Ok(())
}

fn verify_task_workspace_guard(
    conn: &Connection,
    task_project_id: &str,
    workspace_path: Option<&str>,
) -> Result<(), String> {
    if let Some(raw_ws) = workspace_path {
        let ws = raw_ws.trim();
        if ws.is_empty() {
            return Err("Field 'workspace_path' cannot be empty.".to_string());
        }
        let bound = projects_repo::find_project_by_workspace_path(conn, ws)
            .map_err(|err| err.to_string())?
            .ok_or_else(|| unbound_workspace_error(ws))?;
        if bound.id != task_project_id {
            return Err(format!(
                "Workspace path '{ws}' is bound to project '{}' ({}), not the task's project '{task_project_id}'.",
                bound.name, bound.id
            ));
        }
    }
    Ok(())
}

fn group_tasks_with_subtasks(
    all_tasks: Vec<TaskDto>,
    is_done_filter: bool,
) -> Vec<TaskWithSubtasks> {
    let mut children_by_parent: HashMap<String, Vec<TaskDto>> = HashMap::new();
    let mut roots: Vec<TaskDto> = Vec::new();

    for task in all_tasks {
        if let Some(pid) = task.parent_task_id.clone() {
            children_by_parent.entry(pid).or_default().push(task);
        } else {
            roots.push(task);
        }
    }

    for children in children_by_parent.values_mut() {
        children.sort_by(|a, b| {
            a.is_done
                .cmp(&b.is_done)
                .then_with(|| a.sort_order.cmp(&b.sort_order))
                .then_with(|| a.created_at.cmp(&b.created_at))
        });
    }

    roots
        .into_iter()
        .filter(|root| root.is_done == is_done_filter)
        .map(|root| {
            let subtasks = children_by_parent.remove(&root.id).unwrap_or_default();
            TaskWithSubtasks {
                task: root,
                subtasks,
            }
        })
        .collect()
}

fn derive_default_project_name(normalized_workspace: &str) -> String {
    let candidate = Path::new(normalized_workspace)
        .file_name()
        .and_then(|s| s.to_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("Workspace Project");
    candidate.chars().take(80).collect()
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

    if let Some(raw_ws) = args.workspace_path.as_deref() {
        let ws = raw_ws.trim();
        if ws.is_empty() {
            return ToolCallResult::error("Field 'workspace_path' cannot be empty.");
        }
        let matched = match projects_repo::find_project_by_workspace_path(conn, ws) {
            Ok(Some(project)) => project,
            Ok(None) => return ToolCallResult::error(unbound_workspace_error(ws)),
            Err(err) => return ToolCallResult::error(err.to_string()),
        };
        let mut projects = vec![matched];
        if let Some(filter) = status_filter {
            projects.retain(|project| project.status == filter);
        }
        return ToolCallResult::ok_json(&ListProjectsOutput {
            active_project_id: settings.active_project_id,
            projects,
        });
    }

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

    let (project_id, _) = match resolve_target_project(
        conn,
        args.project_id.as_deref(),
        args.workspace_path.as_deref(),
        true,
    ) {
        Ok(resolved) => resolved,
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

fn handle_complete_task(
    conn: &mut Connection,
    arguments: Value,
    session: &SessionContext,
) -> ToolCallResult {
    let args: CompleteTaskArgs = match serde_json::from_value(arguments) {
        Ok(parsed) => parsed,
        Err(err) => {
            return ToolCallResult::error(format!("Invalid arguments for complete_task: {err}"));
        }
    };

    let explicit_project_id = match args.project_id.as_deref() {
        Some(raw) => {
            let trimmed = raw.trim();
            if trimmed.is_empty() {
                return ToolCallResult::error("Field 'project_id' cannot be empty.");
            }
            Some(trimmed)
        }
        None => None,
    };

    let (target_task_id, target_project_id, project_source) = match args.task_id.as_deref() {
        Some(raw) => {
            let task_id = raw.trim();
            if task_id.is_empty() {
                return ToolCallResult::error("Field 'task_id' cannot be empty.");
            }
            let existing = match tasks_repo::get_task_by_id(conn, task_id) {
                Ok(Some(task)) => task,
                Ok(None) => return ToolCallResult::error(format!("Task '{task_id}' not found")),
                Err(err) => return ToolCallResult::error(err.to_string()),
            };
            if let Some(req_project_id) = explicit_project_id {
                if existing.project_id != req_project_id {
                    return ToolCallResult::error(format!(
                        "Task '{task_id}' belongs to project '{}', not requested project '{req_project_id}'.",
                        existing.project_id
                    ));
                }
            }
            if let Err(msg) = verify_task_workspace_guard(
                conn,
                &existing.project_id,
                args.workspace_path.as_deref(),
            ) {
                return ToolCallResult::error(msg);
            }
            if let Err(msg) =
                verify_expected_project(&existing.project_id, args.expected_project_id.as_deref())
            {
                return ToolCallResult::error(msg);
            }
            (
                task_id.to_string(),
                existing.project_id,
                ProjectSource::Explicit,
            )
        }
        None => {
            let (project_id, source) = match resolve_target_project(
                conn,
                explicit_project_id,
                args.workspace_path.as_deref(),
                false,
            ) {
                Ok(resolved) => resolved,
                Err(msg) => return ToolCallResult::error(msg),
            };
            if let Err(msg) =
                verify_expected_project(&project_id, args.expected_project_id.as_deref())
            {
                return ToolCallResult::error(msg);
            }
            if let Err(err) = projects_repo::get_project_summary(conn, &project_id) {
                return ToolCallResult::error(err.to_string());
            }
            let task_id = match tasks_repo::get_next_action(conn, &project_id) {
                Ok(Some(task)) => task.id,
                Ok(None) => {
                    return ToolCallResult::error(format!(
                        "Project '{project_id}' has no open Next Action task to complete."
                    ));
                }
                Err(err) => return ToolCallResult::error(err.to_string()),
            };
            (task_id, project_id, source)
        }
    };

    let update = match tasks_repo::toggle_task_done_with_source(
        conn,
        &target_task_id,
        true,
        false,
        Some(session.activity_source()),
    ) {
        Ok(res) => res,
        Err(err) => return ToolCallResult::error(err.to_string()),
    };

    let next_action = update.project.next_action.clone();

    ToolCallResult::ok_json(&CompleteTaskOutput {
        completed_task_id: target_task_id,
        previous_was_pinned: update.previous_was_pinned,
        auto_completed_parent_id: update.auto_completed_parent_id,
        parent_previous_was_pinned: update.parent_previous_was_pinned,
        project: update.project,
        next_action,
        target_project_id,
        project_source: project_source.as_str(),
    })
}

fn handle_add_task(conn: &mut Connection, arguments: Value) -> ToolCallResult {
    let args: AddTaskArgs = match serde_json::from_value(arguments) {
        Ok(parsed) => parsed,
        Err(err) => return ToolCallResult::error(format!("Invalid arguments for add_task: {err}")),
    };

    let (project_id, project_source) = match resolve_target_project(
        conn,
        args.project_id.as_deref(),
        args.workspace_path.as_deref(),
        false,
    ) {
        Ok(resolved) => resolved,
        Err(msg) => return ToolCallResult::error(msg),
    };

    if let Err(msg) = verify_expected_project(&project_id, args.expected_project_id.as_deref()) {
        return ToolCallResult::error(msg);
    }

    let task = match tasks_repo::create_task_with_parent_options(
        conn,
        &project_id,
        &args.title,
        args.description.as_deref(),
        args.pin_as_next,
        args.parent_task_id.as_deref(),
    ) {
        Ok(created) => created,
        Err(err) => return ToolCallResult::error(err.to_string()),
    };

    let project = match projects_repo::get_project_summary(conn, &project_id) {
        Ok(summary) => summary,
        Err(err) => return ToolCallResult::error(err.to_string()),
    };

    let next_action = project.next_action.clone();

    ToolCallResult::ok_json(&AddTaskOutput {
        task,
        project,
        next_action,
        target_project_id: project_id,
        project_source: project_source.as_str(),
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

    let existing = match tasks_repo::get_task_by_id(conn, task_id) {
        Ok(Some(task)) => task,
        Ok(None) => return ToolCallResult::error(format!("Task '{task_id}' not found")),
        Err(err) => return ToolCallResult::error(err.to_string()),
    };

    if let Err(msg) =
        verify_task_workspace_guard(conn, &existing.project_id, args.workspace_path.as_deref())
    {
        return ToolCallResult::error(msg);
    }

    if let Err(msg) =
        verify_expected_project(&existing.project_id, args.expected_project_id.as_deref())
    {
        return ToolCallResult::error(msg);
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

    let target_project_id = task.project_id.clone();

    ToolCallResult::ok_json(&UpdateTaskOutput {
        task,
        project,
        target_project_id,
        project_source: ProjectSource::Explicit.as_str(),
    })
}

fn handle_update_context(conn: &mut Connection, arguments: Value) -> ToolCallResult {
    let args: UpdateContextArgs = match serde_json::from_value(arguments) {
        Ok(parsed) => parsed,
        Err(err) => {
            return ToolCallResult::error(format!("Invalid arguments for update_context: {err}"));
        }
    };

    let (project_id, project_source) = match resolve_target_project(
        conn,
        args.project_id.as_deref(),
        args.workspace_path.as_deref(),
        false,
    ) {
        Ok(resolved) => resolved,
        Err(msg) => return ToolCallResult::error(msg),
    };

    if let Err(msg) = verify_expected_project(&project_id, args.expected_project_id.as_deref()) {
        return ToolCallResult::error(msg);
    }

    let project = match projects_repo::update_project_context(conn, &project_id, &args.context_note)
    {
        Ok(updated) => updated,
        Err(err) => return ToolCallResult::error(err.to_string()),
    };

    let context_note = project.context_note.clone();

    ToolCallResult::ok_json(&UpdateContextOutput {
        project,
        context_note,
        target_project_id: project_id,
        project_source: project_source.as_str(),
    })
}

fn handle_ensure_project(
    conn: &mut Connection,
    arguments: Value,
    session: &SessionContext,
) -> ToolCallResult {
    let args: EnsureProjectArgs = match serde_json::from_value(arguments) {
        Ok(parsed) => parsed,
        Err(err) => {
            return ToolCallResult::error(format!("Invalid arguments for ensure_project: {err}"));
        }
    };

    let normalized_ws =
        match projects_repo::validate_and_normalize_workspace_path(&args.workspace_path) {
            Ok(ws) => ws,
            Err(err) => return ToolCallResult::error(err.to_string()),
        };

    match projects_repo::find_project_by_workspace_path(conn, &normalized_ws) {
        Ok(Some(existing)) => {
            return ToolCallResult::ok_json(&EnsureProjectOutput {
                project: existing,
                created: false,
            });
        }
        Ok(None) => {}
        Err(err) => return ToolCallResult::error(err.to_string()),
    }

    let name = match args
        .name
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        Some(custom) => custom.to_string(),
        None => derive_default_project_name(&normalized_ws),
    };
    let color = args.color.as_deref().unwrap_or("#F59E0B");

    let created = match projects_repo::create_project_with_workspace(
        conn,
        &name,
        color,
        Some(&normalized_ws),
    ) {
        Ok(proj) => proj,
        Err(err) => return ToolCallResult::error(err.to_string()),
    };

    let _ = activity_repo::log_activity(
        conn,
        &created.id,
        None,
        "project_ensured",
        session.activity_source(),
        &format!(
            "Created and bound project '{}' to {}",
            created.name, normalized_ws
        ),
    );

    ToolCallResult::ok_json(&EnsureProjectOutput {
        project: created,
        created: true,
    })
}

fn handle_get_project_tasks(conn: &Connection, arguments: Value) -> ToolCallResult {
    let args: GetProjectTasksArgs = match serde_json::from_value(arguments) {
        Ok(parsed) => parsed,
        Err(err) => {
            return ToolCallResult::error(format!(
                "Invalid arguments for get_project_tasks: {err}"
            ));
        }
    };

    let (project_id, project_source) = match resolve_target_project(
        conn,
        args.project_id.as_deref(),
        args.workspace_path.as_deref(),
        true,
    ) {
        Ok(resolved) => resolved,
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

    let open_tasks = group_tasks_with_subtasks(all_tasks.clone(), false);
    let done_tasks = if args.include_done {
        Some(group_tasks_with_subtasks(all_tasks, true))
    } else {
        None
    };

    let recent_logs = if args.include_logs {
        let limit = args.log_limit.unwrap_or(20);
        match activity_repo::list_activity_logs(conn, &project_id, limit, None) {
            Ok(logs) => Some(logs),
            Err(err) => return ToolCallResult::error(err.to_string()),
        }
    } else {
        None
    };

    let context_note = project.context_note.clone();
    let next_action = project.next_action.clone();

    ToolCallResult::ok_json(&GetProjectTasksOutput {
        project,
        context_note,
        next_action,
        open_tasks,
        done_tasks,
        recent_logs,
        target_project_id: project_id,
        project_source: project_source.as_str(),
    })
}

fn handle_bind_project_workspace(
    conn: &mut Connection,
    arguments: Value,
    session: &SessionContext,
) -> ToolCallResult {
    let args: BindProjectWorkspaceArgs = match serde_json::from_value(arguments) {
        Ok(parsed) => parsed,
        Err(err) => {
            return ToolCallResult::error(format!(
                "Invalid arguments for bind_project_workspace: {err}"
            ));
        }
    };

    let project_id = args.project_id.trim();
    if project_id.is_empty() {
        return ToolCallResult::error("Field 'project_id' cannot be empty.");
    }

    let project = match projects_repo::set_project_workspace_path(
        conn,
        project_id,
        args.workspace_path.as_deref(),
    ) {
        Ok(updated) => updated,
        Err(err) => return ToolCallResult::error(err.to_string()),
    };

    let (event_type, summary) = match project.workspace_path.as_deref() {
        Some(ws) => ("workspace_bound", format!("Bound workspace path to {ws}")),
        None => (
            "workspace_unbound",
            "Cleared workspace path binding".to_string(),
        ),
    };
    let _ = activity_repo::log_activity(
        conn,
        &project.id,
        None,
        event_type,
        session.activity_source(),
        &summary,
    );

    ToolCallResult::ok_json(&BindProjectWorkspaceOutput { project })
}

fn handle_break_down_task(
    conn: &mut Connection,
    arguments: Value,
    session: &SessionContext,
) -> ToolCallResult {
    let args: BreakDownTaskArgs = match serde_json::from_value(arguments) {
        Ok(parsed) => parsed,
        Err(err) => {
            return ToolCallResult::error(format!("Invalid arguments for break_down_task: {err}"));
        }
    };

    let task_id = args.task_id.trim();
    if task_id.is_empty() {
        return ToolCallResult::error("Field 'task_id' cannot be empty.");
    }

    let existing = match tasks_repo::get_task_by_id(conn, task_id) {
        Ok(Some(task)) => task,
        Ok(None) => return ToolCallResult::error(format!("Task '{task_id}' not found")),
        Err(err) => return ToolCallResult::error(err.to_string()),
    };

    if let Err(msg) =
        verify_task_workspace_guard(conn, &existing.project_id, args.workspace_path.as_deref())
    {
        return ToolCallResult::error(msg);
    }

    if let Err(msg) =
        verify_expected_project(&existing.project_id, args.expected_project_id.as_deref())
    {
        return ToolCallResult::error(msg);
    }

    let items: Vec<tasks_repo::SubtaskInput> = args
        .subtasks
        .into_iter()
        .map(|s| tasks_repo::SubtaskInput {
            title: s.title,
            description: s.description,
        })
        .collect();

    let subtasks =
        match tasks_repo::break_down_task(conn, task_id, &items, Some(session.activity_source())) {
            Ok(created) => created,
            Err(err) => return ToolCallResult::error(err.to_string()),
        };

    let project = match projects_repo::get_project_summary(conn, &existing.project_id) {
        Ok(summary) => summary,
        Err(err) => return ToolCallResult::error(err.to_string()),
    };

    ToolCallResult::ok_json(&BreakDownTaskOutput {
        parent_task_id: task_id.to_string(),
        subtasks,
        project,
        target_project_id: existing.project_id,
        project_source: if args.workspace_path.is_some() {
            ProjectSource::Workspace.as_str()
        } else {
            ProjectSource::Explicit.as_str()
        },
    })
}

fn handle_log_activity(
    conn: &mut Connection,
    arguments: Value,
    session: &SessionContext,
) -> ToolCallResult {
    let args: LogActivityArgs = match serde_json::from_value(arguments) {
        Ok(parsed) => parsed,
        Err(err) => {
            return ToolCallResult::error(format!("Invalid arguments for log_activity: {err}"));
        }
    };

    let (project_id, project_source) = match resolve_target_project(
        conn,
        args.project_id.as_deref(),
        args.workspace_path.as_deref(),
        false,
    ) {
        Ok(resolved) => resolved,
        Err(msg) => return ToolCallResult::error(msg),
    };

    if let Err(msg) = verify_expected_project(&project_id, args.expected_project_id.as_deref()) {
        return ToolCallResult::error(msg);
    }

    let event_type = args
        .event_type
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("note");
    let source = args
        .source
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| session.activity_source());

    let entry = match activity_repo::log_activity(
        conn,
        &project_id,
        args.task_id.as_deref(),
        event_type,
        source,
        &args.summary,
    ) {
        Ok(created) => created,
        Err(err) => return ToolCallResult::error(err.to_string()),
    };

    ToolCallResult::ok_json(&LogActivityOutput {
        entry,
        target_project_id: project_id,
        project_source: project_source.as_str(),
    })
}

fn handle_get_project_log(conn: &Connection, arguments: Value) -> ToolCallResult {
    let args: GetProjectLogArgs = match serde_json::from_value(arguments) {
        Ok(parsed) => parsed,
        Err(err) => {
            return ToolCallResult::error(format!("Invalid arguments for get_project_log: {err}"));
        }
    };

    let (project_id, project_source) = match resolve_target_project(
        conn,
        args.project_id.as_deref(),
        args.workspace_path.as_deref(),
        true,
    ) {
        Ok(resolved) => resolved,
        Err(msg) => return ToolCallResult::error(msg),
    };

    let project = match projects_repo::get_project_summary(conn, &project_id) {
        Ok(summary) => summary,
        Err(err) => return ToolCallResult::error(err.to_string()),
    };

    let limit = args.limit.unwrap_or(20);
    let logs = match activity_repo::list_activity_logs(
        conn,
        &project_id,
        limit,
        args.event_type.as_deref(),
    ) {
        Ok(entries) => entries,
        Err(err) => return ToolCallResult::error(err.to_string()),
    };

    let markdown = activity_repo::format_activity_markdown(&project.name, &logs);

    ToolCallResult::ok_json(&GetProjectLogOutput {
        project,
        logs,
        markdown,
        target_project_id: project_id,
        project_source: project_source.as_str(),
    })
}
