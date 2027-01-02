//! JSON-RPC 2.0 framing and MCP lifecycle dispatcher (`2024-11-05`, `2025-03-26`, `2025-06-18`).

use serde::{Deserialize, Deserializer, Serialize};
use serde_json::{json, Value};
use taskhud_core::rusqlite::Connection;

use crate::tools::{self, ToolDispatchError};
use taskhud_core::models::dto::ACTIVITY_SOURCE_MAX_CHARS;

pub const JSONRPC_VERSION: &str = "2.0";
pub const MCP_PROTOCOL_VERSION: &str = "2024-11-05";
pub const SUPPORTED_PROTOCOL_VERSIONS: &[&str] = &["2024-11-05", "2025-03-26", "2025-06-18"];
pub const SERVER_NAME: &str = "taskhud-mcp";
pub const SERVER_VERSION: &str = env!("CARGO_PKG_VERSION");

pub const INITIALIZE_INSTRUCTIONS: &str = "\
TaskHUD MCP 4-step workflow for AI coding agents:
1. Resolve/bind the current workspace: call `get_project_tasks` with `workspace_path` first; if unbound, call `ensure_project` or `bind_project_workspace` (never guess an unrelated active project).
2. Read context: inspect `contextNote`, `nextAction`, open tasks with subtasks/descriptions, and `recentLogs` (`get_project_log`).
3. Execute & track work: use `break_down_task` for 1-level subtasks, `add_task`, `update_task`, and `complete_task` (finishing the last open subtask auto-completes its parent).
4. Record checkpoints: call `log_activity` and `update_context` with file:line breadcrumbs before handing off.";

/// Per-session state persisted across a stdio MCP connection.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct SessionContext {
    pub client_name: Option<String>,
}

impl SessionContext {
    /// Returns the attributed activity `source` for this session (`clientInfo.name` or `"mcp"`).
    pub fn activity_source(&self) -> &str {
        self.client_name
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or("mcp")
    }

    pub fn capture_client_info(&mut self, params: Option<&Value>) {
        if let Some(raw_name) = params
            .and_then(|p| p.get("clientInfo"))
            .and_then(|ci| ci.get("name"))
            .and_then(Value::as_str)
        {
            let trimmed = raw_name.trim();
            if !trimmed.is_empty() && !trimmed.chars().any(char::is_control) {
                let capped: String = trimmed.chars().take(ACTIVITY_SOURCE_MAX_CHARS).collect();
                self.client_name = Some(capped);
            }
        }
    }
}

pub const ERR_PARSE_ERROR: i64 = -32700;
pub const ERR_INVALID_REQUEST: i64 = -32600;
pub const ERR_METHOD_NOT_FOUND: i64 = -32601;
pub const ERR_INVALID_PARAMS: i64 = -32602;
pub const ERR_INTERNAL_ERROR: i64 = -32603;

fn deserialize_present_id<'de, D>(deserializer: D) -> Result<Option<Value>, D::Error>
where
    D: Deserializer<'de>,
{
    Value::deserialize(deserializer).map(Some)
}

fn is_valid_request_id(id: &Value) -> bool {
    id.is_string() || id.is_number()
}

fn negotiate_protocol_version(params: Option<&Value>) -> &'static str {
    if let Some(requested) = params
        .and_then(|p| p.get("protocolVersion"))
        .and_then(Value::as_str)
    {
        if let Some(&matched) = SUPPORTED_PROTOCOL_VERSIONS
            .iter()
            .find(|&&supported| supported == requested)
        {
            return matched;
        }
    }
    MCP_PROTOCOL_VERSION
}

/// Incoming JSON-RPC 2.0 request or notification.
///
/// An omitted `id` deserializes as `None` (notification), whereas an explicit `"id": null`
/// deserializes as `Some(Value::Null)` so it can be rejected with `-32600`.
#[derive(Debug, Clone, Deserialize)]
pub struct JsonRpcRequest {
    pub jsonrpc: String,
    #[serde(default, deserialize_with = "deserialize_present_id")]
    pub id: Option<Value>,
    pub method: String,
    #[serde(default)]
    pub params: Option<Value>,
}

/// Outgoing JSON-RPC 2.0 response.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct JsonRpcResponse {
    pub jsonrpc: String,
    pub id: Value,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub result: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<JsonRpcError>,
}

/// Standard JSON-RPC 2.0 error object.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct JsonRpcError {
    pub code: i64,
    pub message: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub data: Option<Value>,
}

impl JsonRpcResponse {
    pub fn ok(id: Value, result: Value) -> Self {
        Self {
            jsonrpc: JSONRPC_VERSION.to_string(),
            id,
            result: Some(result),
            error: None,
        }
    }

    pub fn error(id: Value, code: i64, message: impl Into<String>) -> Self {
        Self {
            jsonrpc: JSONRPC_VERSION.to_string(),
            id,
            result: None,
            error: Some(JsonRpcError {
                code,
                message: message.into(),
                data: None,
            }),
        }
    }
}

#[derive(Debug, Deserialize)]
struct CallToolParams {
    name: String,
    #[serde(default)]
    arguments: Option<Value>,
}

/// Parses a single newline-delimited JSON-RPC frame and dispatches it using a fresh default session.
///
/// Returns `None` for empty lines and JSON-RPC notifications (such as `notifications/initialized`).
pub fn handle_message(line: &str, conn: &mut Connection) -> Option<JsonRpcResponse> {
    let mut session = SessionContext::default();
    handle_message_with_session(line, conn, &mut session)
}

/// Parses a single newline-delimited JSON-RPC frame and dispatches it with persistent [`SessionContext`].
pub fn handle_message_with_session(
    line: &str,
    conn: &mut Connection,
    session: &mut SessionContext,
) -> Option<JsonRpcResponse> {
    let trimmed = line.trim();
    if trimmed.is_empty() {
        return None;
    }

    let raw_value: Value = match serde_json::from_str(trimmed) {
        Ok(value) => value,
        Err(err) => {
            return Some(JsonRpcResponse::error(
                Value::Null,
                ERR_PARSE_ERROR,
                format!("Parse error: {err}"),
            ));
        }
    };

    let request: JsonRpcRequest = match serde_json::from_value(raw_value) {
        Ok(req) => req,
        Err(err) => {
            return Some(JsonRpcResponse::error(
                Value::Null,
                ERR_INVALID_REQUEST,
                format!("Invalid Request: {err}"),
            ));
        }
    };

    handle_request_with_session(request, conn, session)
}

/// Dispatches a parsed JSON-RPC 2.0 request to MCP lifecycle and tool handlers.
pub fn handle_request(request: JsonRpcRequest, conn: &mut Connection) -> Option<JsonRpcResponse> {
    let mut session = SessionContext::default();
    handle_request_with_session(request, conn, &mut session)
}

/// Dispatches a parsed JSON-RPC 2.0 request with persistent [`SessionContext`].
pub fn handle_request_with_session(
    request: JsonRpcRequest,
    conn: &mut Connection,
    session: &mut SessionContext,
) -> Option<JsonRpcResponse> {
    if request.jsonrpc != JSONRPC_VERSION {
        let err_id = match request.id {
            Some(id) if is_valid_request_id(&id) => id,
            _ => Value::Null,
        };
        return Some(JsonRpcResponse::error(
            err_id,
            ERR_INVALID_REQUEST,
            format!(
                "Invalid jsonrpc version '{}'; expected '{JSONRPC_VERSION}'",
                request.jsonrpc
            ),
        ));
    }

    // Per JSON-RPC 2.0, notifications (omitted `id`) MUST NOT receive a response.
    let id = request.id?;

    // Reject explicit `id: null` or non-scalar `id` types (e.g. bool/array/object).
    if !is_valid_request_id(&id) {
        return Some(JsonRpcResponse::error(
            Value::Null,
            ERR_INVALID_REQUEST,
            "Invalid Request: 'id' must be a string or number",
        ));
    }

    match request.method.as_str() {
        "initialize" => {
            session.capture_client_info(request.params.as_ref());
            let negotiated_version = negotiate_protocol_version(request.params.as_ref());
            Some(JsonRpcResponse::ok(
                id,
                json!({
                    "protocolVersion": negotiated_version,
                    "capabilities": {
                        "tools": {}
                    },
                    "serverInfo": {
                        "name": SERVER_NAME,
                        "version": SERVER_VERSION
                    },
                    "instructions": INITIALIZE_INSTRUCTIONS
                }),
            ))
        }
        "ping" => Some(JsonRpcResponse::ok(id, json!({}))),
        "tools/list" => Some(JsonRpcResponse::ok(
            id,
            json!({
                "tools": tools::list_tools()
            }),
        )),
        "tools/call" => Some(handle_tools_call(id, request.params, conn, session)),
        other => Some(JsonRpcResponse::error(
            id,
            ERR_METHOD_NOT_FOUND,
            format!("Method not found: {other}"),
        )),
    }
}

fn handle_tools_call(
    id: Value,
    params: Option<Value>,
    conn: &mut Connection,
    session: &SessionContext,
) -> JsonRpcResponse {
    let Some(raw_params) = params else {
        return JsonRpcResponse::error(
            id,
            ERR_INVALID_PARAMS,
            "Missing params object for tools/call",
        );
    };

    let call_params: CallToolParams = match serde_json::from_value(raw_params) {
        Ok(parsed) => parsed,
        Err(err) => {
            return JsonRpcResponse::error(
                id,
                ERR_INVALID_PARAMS,
                format!("Invalid tools/call params: {err}"),
            );
        }
    };

    let arguments = match call_params.arguments {
        None | Some(Value::Null) => json!({}),
        Some(value) if value.is_object() => value,
        Some(_) => {
            return JsonRpcResponse::error(
                id,
                ERR_INVALID_PARAMS,
                "Field 'arguments' must be a JSON object",
            );
        }
    };

    match tools::call_tool_with_session(conn, &call_params.name, arguments, session) {
        Ok(result) => match serde_json::to_value(result) {
            Ok(val) => JsonRpcResponse::ok(id, val),
            Err(err) => JsonRpcResponse::error(
                id,
                ERR_INTERNAL_ERROR,
                format!("Failed to serialize tool result: {err}"),
            ),
        },
        Err(ToolDispatchError::UnknownTool(name)) => {
            JsonRpcResponse::error(id, ERR_INVALID_PARAMS, format!("Unknown tool: {name}"))
        }
    }
}
