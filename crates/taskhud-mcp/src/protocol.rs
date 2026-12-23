//! JSON-RPC 2.0 framing and MCP (`2024-11-05`) lifecycle dispatcher.

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use taskhud_core::rusqlite::Connection;

use crate::tools::{self, ToolDispatchError};

pub const JSONRPC_VERSION: &str = "2.0";
pub const MCP_PROTOCOL_VERSION: &str = "2024-11-05";
pub const SERVER_NAME: &str = "taskhud-mcp";
pub const SERVER_VERSION: &str = env!("CARGO_PKG_VERSION");

pub const ERR_PARSE_ERROR: i64 = -32700;
pub const ERR_INVALID_REQUEST: i64 = -32600;
pub const ERR_METHOD_NOT_FOUND: i64 = -32601;
pub const ERR_INVALID_PARAMS: i64 = -32602;
pub const ERR_INTERNAL_ERROR: i64 = -32603;

/// Incoming JSON-RPC 2.0 request or notification.
#[derive(Debug, Clone, Deserialize)]
pub struct JsonRpcRequest {
    pub jsonrpc: String,
    #[serde(default)]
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

/// Parses a single newline-delimited JSON-RPC frame and dispatches it.
///
/// Returns `None` for empty lines and JSON-RPC notifications (such as `notifications/initialized`).
pub fn handle_message(line: &str, conn: &mut Connection) -> Option<JsonRpcResponse> {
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

    handle_request(request, conn)
}

/// Dispatches a parsed JSON-RPC 2.0 request to MCP lifecycle and tool handlers.
pub fn handle_request(request: JsonRpcRequest, conn: &mut Connection) -> Option<JsonRpcResponse> {
    if request.jsonrpc != JSONRPC_VERSION {
        return Some(JsonRpcResponse::error(
            request.id.unwrap_or(Value::Null),
            ERR_INVALID_REQUEST,
            format!(
                "Invalid jsonrpc version '{}'; expected '{JSONRPC_VERSION}'",
                request.jsonrpc
            ),
        ));
    }

    if request.method == "notifications/initialized" || request.method == "notifications/cancelled"
    {
        return None;
    }

    // Per JSON-RPC 2.0, notifications (requests without an `id`) MUST NOT receive a response.
    let id = request.id?;

    match request.method.as_str() {
        "initialize" => Some(JsonRpcResponse::ok(
            id,
            json!({
                "protocolVersion": MCP_PROTOCOL_VERSION,
                "capabilities": {
                    "tools": {}
                },
                "serverInfo": {
                    "name": SERVER_NAME,
                    "version": SERVER_VERSION
                }
            }),
        )),
        "ping" => Some(JsonRpcResponse::ok(id, json!({}))),
        "tools/list" => Some(JsonRpcResponse::ok(
            id,
            json!({
                "tools": tools::list_tools()
            }),
        )),
        "tools/call" => Some(handle_tools_call(id, request.params, conn)),
        other => Some(JsonRpcResponse::error(
            id,
            ERR_METHOD_NOT_FOUND,
            format!("Method not found: {other}"),
        )),
    }
}

fn handle_tools_call(id: Value, params: Option<Value>, conn: &mut Connection) -> JsonRpcResponse {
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

    match tools::call_tool(conn, &call_params.name, arguments) {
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
