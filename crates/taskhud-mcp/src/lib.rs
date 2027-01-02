//! Synchronous `stdio` JSON-RPC 2.0 MCP server backed by `taskhud-core` SQLite WAL storage.

pub mod protocol;
pub mod tools;

use std::io::{self, BufRead, Write};

use serde_json::Value;
use taskhud_core::rusqlite::Connection;

use crate::protocol::JsonRpcResponse;

/// Hard per-frame byte cap (1 MiB) to prevent unbounded memory growth on malformed stdio input.
pub const MAX_FRAME_BYTES: usize = 1_048_576;

enum FrameRead {
    Eof,
    Line,
    Oversized,
}

fn read_capped_frame<R: BufRead>(
    reader: &mut R,
    buf: &mut Vec<u8>,
    max_bytes: usize,
) -> io::Result<FrameRead> {
    buf.clear();
    let mut oversized = false;

    loop {
        let available = reader.fill_buf()?;
        if available.is_empty() {
            if oversized {
                return Ok(FrameRead::Oversized);
            }
            if buf.is_empty() {
                return Ok(FrameRead::Eof);
            }
            return Ok(FrameRead::Line);
        }

        if let Some(newline_pos) = available.iter().position(|&b| b == b'\n') {
            let take = newline_pos + 1;
            if !oversized {
                if buf.len().saturating_add(take) > max_bytes {
                    oversized = true;
                    buf.clear();
                } else {
                    buf.extend_from_slice(&available[..take]);
                }
            }
            reader.consume(take);
            return Ok(if oversized {
                FrameRead::Oversized
            } else {
                FrameRead::Line
            });
        }

        let avail_len = available.len();
        if !oversized {
            if buf.len().saturating_add(avail_len) > max_bytes {
                oversized = true;
                buf.clear();
            } else {
                buf.extend_from_slice(available);
            }
        }
        reader.consume(avail_len);
    }
}

fn write_response<W: Write>(writer: &mut W, response: &JsonRpcResponse) -> io::Result<()> {
    let encoded = serde_json::to_string(response)
        .map_err(|err| io::Error::new(io::ErrorKind::InvalidData, err))?;
    writeln!(writer, "{encoded}")?;
    writer.flush()
}

/// Serves newline-delimited JSON-RPC 2.0 MCP frames from `reader` and writes responses to `writer`.
///
/// Caps each incoming frame at [`MAX_FRAME_BYTES`], drains oversized lines so subsequent frames
/// stay aligned, returns `-32700` on invalid UTF-8 or oversized input, and flushes `writer` after
/// every emitted response so MCP clients over stdio never stall.
pub fn serve_stdio<R: BufRead, W: Write>(
    mut reader: R,
    mut writer: W,
    conn: &mut Connection,
) -> io::Result<()> {
    let mut frame_buf = Vec::new();
    let mut session = protocol::SessionContext::default();

    loop {
        match read_capped_frame(&mut reader, &mut frame_buf, MAX_FRAME_BYTES)? {
            FrameRead::Eof => break,
            FrameRead::Oversized => {
                let err_resp = JsonRpcResponse::error(
                    Value::Null,
                    protocol::ERR_PARSE_ERROR,
                    format!("Frame exceeds maximum allowed size of {MAX_FRAME_BYTES} bytes"),
                );
                write_response(&mut writer, &err_resp)?;
            }
            FrameRead::Line => match std::str::from_utf8(&frame_buf) {
                Ok(line) => {
                    if let Some(response) =
                        protocol::handle_message_with_session(line, conn, &mut session)
                    {
                        write_response(&mut writer, &response)?;
                    }
                }
                Err(err) => {
                    let err_resp = JsonRpcResponse::error(
                        Value::Null,
                        protocol::ERR_PARSE_ERROR,
                        format!("Invalid UTF-8 in frame: {err}"),
                    );
                    write_response(&mut writer, &err_resp)?;
                }
            },
        }
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use std::io::Cursor;

    use serde_json::{json, Value};
    use taskhud_core::db::{open_in_memory_database, projects_repo};

    use super::*;

    fn run_frames(conn: &mut Connection, frames: &[&str]) -> Vec<Value> {
        let input = format!("{}\n", frames.join("\n"));
        let reader = Cursor::new(input.into_bytes());
        let mut output = Vec::new();

        serve_stdio(reader, &mut output, conn).expect("serve_stdio should succeed");

        let stdout = String::from_utf8(output).expect("stdout must be valid UTF-8");
        stdout
            .lines()
            .filter(|line| !line.trim().is_empty())
            .map(|line| serde_json::from_str::<Value>(line).expect("each line must be valid JSON"))
            .collect()
    }

    fn parse_tool_payload(response: &Value) -> Value {
        let text = response["result"]["content"][0]["text"]
            .as_str()
            .expect("tool result content[0].text should be a string");
        serde_json::from_str(text).expect("tool result text should be valid JSON")
    }

    #[test]
    fn mcp_lifecycle_initialize_notification_ping_and_tools_list() {
        let mut conn = open_in_memory_database().expect("open in-memory db");
        projects_repo::seed_quickstart_if_empty(&mut conn).expect("seed quickstart");

        let responses = run_frames(
            &mut conn,
            &[
                r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2024-11-05","capabilities":{},"clientInfo":{"name":"test-client","version":"1.0.0"}}}"#,
                r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#,
                "",
                r#"{"jsonrpc":"2.0","id":2,"method":"ping"}"#,
                r#"{"jsonrpc":"2.0","id":3,"method":"tools/list"}"#,
            ],
        );

        // `notifications/initialized` and blank lines produce no response.
        assert_eq!(responses.len(), 3);

        // 1. initialize
        assert_eq!(responses[0]["jsonrpc"], "2.0");
        assert_eq!(responses[0]["id"], 1);
        assert_eq!(responses[0]["result"]["protocolVersion"], "2024-11-05");
        assert_eq!(responses[0]["result"]["capabilities"]["tools"], json!({}));
        assert_eq!(responses[0]["result"]["serverInfo"]["name"], "taskhud-mcp");
        assert_eq!(
            responses[0]["result"]["serverInfo"]["version"],
            env!("CARGO_PKG_VERSION")
        );
        assert!(responses[0]["result"]["instructions"]
            .as_str()
            .expect("initialize instructions")
            .contains("get_project_tasks"));

        // 2. ping
        assert_eq!(responses[1]["id"], 2);
        assert_eq!(responses[1]["result"], json!({}));

        // 3. tools/list (all 12 v1.6 tools)
        assert_eq!(responses[2]["id"], 3);
        let tools = responses[2]["result"]["tools"]
            .as_array()
            .expect("tools array");
        assert_eq!(tools.len(), 12);

        let names: Vec<&str> = tools
            .iter()
            .map(|t| t["name"].as_str().expect("tool name"))
            .collect();
        assert_eq!(
            names,
            vec![
                "list_projects",
                "get_next_action",
                "complete_task",
                "add_task",
                "update_task",
                "update_context",
                "ensure_project",
                "get_project_tasks",
                "bind_project_workspace",
                "break_down_task",
                "log_activity",
                "get_project_log"
            ]
        );
        for tool in tools {
            assert_eq!(tool["inputSchema"]["type"], "object");
        }
    }

    #[test]
    fn mcp_all_five_tools_end_to_end_against_seeded_database() {
        let mut conn = open_in_memory_database().expect("open in-memory db");
        projects_repo::seed_quickstart_if_empty(&mut conn).expect("seed quickstart");

        // 1. list_projects (all + status filter)
        let responses = run_frames(
            &mut conn,
            &[
                r#"{"jsonrpc":"2.0","id":10,"method":"tools/call","params":{"name":"list_projects","arguments":{}}}"#,
                r#"{"jsonrpc":"2.0","id":11,"method":"tools/call","params":{"name":"list_projects","arguments":{"status":"paused"}}}"#,
            ],
        );
        assert_eq!(responses.len(), 2);
        assert!(responses[0]["result"].get("isError").is_none());

        let list_all = parse_tool_payload(&responses[0]);
        let active_project_id = list_all["activeProjectId"]
            .as_str()
            .expect("activeProjectId")
            .to_string();
        assert_eq!(list_all["projects"].as_array().expect("projects").len(), 1);
        assert_eq!(list_all["projects"][0]["name"], "TaskHUD Quickstart");

        let list_paused = parse_tool_payload(&responses[1]);
        assert!(list_paused["projects"]
            .as_array()
            .expect("paused projects")
            .is_empty());

        // 2. get_next_action (defaults to active project)
        let next_res = run_frames(
            &mut conn,
            &[
                r#"{"jsonrpc":"2.0","id":12,"method":"tools/call","params":{"name":"get_next_action"}}"#,
            ],
        );
        let next_payload = parse_tool_payload(&next_res[0]);
        assert_eq!(next_payload["project"]["id"], active_project_id);
        let first_task_id = next_payload["nextAction"]["id"]
            .as_str()
            .expect("first nextAction id")
            .to_string();
        assert_eq!(
            next_payload["openTasks"]
                .as_array()
                .expect("openTasks")
                .len(),
            2
        );

        // 3. add_task (normal + pin_as_next)
        let add_res = run_frames(
            &mut conn,
            &[
                r#"{"jsonrpc":"2.0","id":13,"method":"tools/call","params":{"name":"add_task","arguments":{"title":"Write MCP docs"}}}"#,
                r#"{"jsonrpc":"2.0","id":14,"method":"tools/call","params":{"name":"add_task","arguments":{"title":"Urgent hotfix","pin_as_next":true}}}"#,
            ],
        );
        let normal_add = parse_tool_payload(&add_res[0]);
        assert_eq!(normal_add["task"]["title"], "Write MCP docs");
        assert_eq!(normal_add["task"]["isPinnedNext"], false);
        assert_eq!(normal_add["nextAction"]["id"], first_task_id);

        let pinned_add = parse_tool_payload(&add_res[1]);
        let pinned_task_id = pinned_add["task"]["id"]
            .as_str()
            .expect("pinned task id")
            .to_string();
        assert_eq!(pinned_add["task"]["title"], "Urgent hotfix");
        assert_eq!(pinned_add["task"]["isPinnedNext"], true);
        assert_eq!(pinned_add["nextAction"]["id"], pinned_task_id);

        // 4. complete_task (omitting task_id completes active project's current Next Action -> pinned_task_id)
        let complete_default_res = run_frames(
            &mut conn,
            &[
                r#"{"jsonrpc":"2.0","id":15,"method":"tools/call","params":{"name":"complete_task","arguments":{}}}"#,
            ],
        );
        let completed_default = parse_tool_payload(&complete_default_res[0]);
        assert_eq!(completed_default["completedTaskId"], pinned_task_id);
        assert_eq!(completed_default["previousWasPinned"], true);
        // Auto-promotes original first task!
        assert_eq!(completed_default["nextAction"]["id"], first_task_id);
        assert_eq!(completed_default["project"]["doneTaskCount"], 1);
        assert_eq!(completed_default["project"]["openTaskCount"], 3);

        // complete_task with explicit task_id
        let complete_explicit_frame = json!({
            "jsonrpc": "2.0",
            "id": 16,
            "method": "tools/call",
            "params": {
                "name": "complete_task",
                "arguments": {
                    "task_id": first_task_id
                }
            }
        })
        .to_string();
        let complete_explicit_res = run_frames(&mut conn, &[&complete_explicit_frame]);
        let completed_explicit = parse_tool_payload(&complete_explicit_res[0]);
        assert_eq!(completed_explicit["completedTaskId"], first_task_id);
        assert_eq!(completed_explicit["project"]["doneTaskCount"], 2);
        assert_eq!(completed_explicit["project"]["openTaskCount"], 2);

        // 5. update_context and verify persistence via get_next_action
        let ctx_res = run_frames(
            &mut conn,
            &[
                r#"{"jsonrpc":"2.0","id":17,"method":"tools/call","params":{"name":"update_context","arguments":{"context_note":"crates/taskhud-mcp/src/protocol.rs:42 — finished stdio framing"}}}"#,
                r#"{"jsonrpc":"2.0","id":18,"method":"tools/call","params":{"name":"get_next_action","arguments":{}}}"#,
            ],
        );
        let ctx_updated = parse_tool_payload(&ctx_res[0]);
        assert_eq!(
            ctx_updated["contextNote"],
            "crates/taskhud-mcp/src/protocol.rs:42 — finished stdio framing"
        );
        let next_after_ctx = parse_tool_payload(&ctx_res[1]);
        assert_eq!(
            next_after_ctx["contextNote"],
            "crates/taskhud-mcp/src/protocol.rs:42 — finished stdio framing"
        );
    }

    #[test]
    fn mcp_targets_explicit_project_id_without_mutating_active_project() {
        let mut conn = open_in_memory_database().expect("open in-memory db");
        projects_repo::seed_quickstart_if_empty(&mut conn).expect("seed quickstart");
        let second = projects_repo::create_project(&mut conn, "Side Project", "#38BDF8")
            .expect("create second project");

        let add_frame = json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": "tools/call",
            "params": {
                "name": "add_task",
                "arguments": {
                    "project_id": second.id,
                    "title": "Ship CLI",
                    "pin_as_next": true
                }
            }
        })
        .to_string();

        let ctx_frame = json!({
            "jsonrpc": "2.0",
            "id": 2,
            "method": "tools/call",
            "params": {
                "name": "update_context",
                "arguments": {
                    "project_id": second.id,
                    "context_note": "src/main.rs:10"
                }
            }
        })
        .to_string();

        let get_frame = json!({
            "jsonrpc": "2.0",
            "id": 3,
            "method": "tools/call",
            "params": {
                "name": "get_next_action",
                "arguments": {
                    "project_id": second.id
                }
            }
        })
        .to_string();

        let responses = run_frames(&mut conn, &[&add_frame, &ctx_frame, &get_frame]);
        assert_eq!(responses.len(), 3);

        let payload = parse_tool_payload(&responses[2]);
        assert_eq!(payload["project"]["id"], second.id);
        assert_eq!(payload["project"]["name"], "Side Project");
        assert_eq!(payload["nextAction"]["title"], "Ship CLI");
        assert_eq!(payload["contextNote"], "src/main.rs:10");
        assert_eq!(payload["openTasks"].as_array().expect("openTasks").len(), 1);
    }

    #[test]
    fn mcp_protocol_and_tool_execution_error_handling() {
        let mut conn = open_in_memory_database().expect("open in-memory db");
        projects_repo::seed_quickstart_if_empty(&mut conn).expect("seed quickstart");

        let responses = run_frames(
            &mut conn,
            &[
                // 0: Malformed JSON -> -32700
                r#"{not valid json"#,
                // 1: Invalid jsonrpc version -> -32600
                r#"{"jsonrpc":"1.0","id":1,"method":"ping"}"#,
                // 2: Unknown method -> -32601
                r#"{"jsonrpc":"2.0","id":2,"method":"resources/list"}"#,
                // 3: Unknown tool -> -32602
                r#"{"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"drop_database","arguments":{}}}"#,
                // 4: Invalid tools/call params (non-object arguments) -> -32602
                r#"{"jsonrpc":"2.0","id":4,"method":"tools/call","params":{"name":"list_projects","arguments":"bad"}}"#,
                // 5: Tool execution error: invalid status filter -> isError: true
                r#"{"jsonrpc":"2.0","id":5,"method":"tools/call","params":{"name":"list_projects","arguments":{"status":"archived"}}}"#,
                // 6: Tool execution error: empty task title -> isError: true
                r#"{"jsonrpc":"2.0","id":6,"method":"tools/call","params":{"name":"add_task","arguments":{"title":"   "}}}"#,
                // 7: Tool execution error: unknown task_id -> isError: true
                r#"{"jsonrpc":"2.0","id":7,"method":"tools/call","params":{"name":"complete_task","arguments":{"task_id":"nonexistent-task"}}}"#,
                // 8: Tool execution error: unknown project_id -> isError: true
                r#"{"jsonrpc":"2.0","id":8,"method":"tools/call","params":{"name":"get_next_action","arguments":{"project_id":"nonexistent-project"}}}"#,
                // 9: Tool execution error: missing required title -> isError: true
                r#"{"jsonrpc":"2.0","id":9,"method":"tools/call","params":{"name":"add_task","arguments":{}}}"#,
            ],
        );

        assert_eq!(responses.len(), 10);

        assert_eq!(responses[0]["error"]["code"], protocol::ERR_PARSE_ERROR);
        assert_eq!(responses[0]["id"], Value::Null);

        assert_eq!(responses[1]["error"]["code"], protocol::ERR_INVALID_REQUEST);
        assert_eq!(responses[1]["id"], 1);

        assert_eq!(
            responses[2]["error"]["code"],
            protocol::ERR_METHOD_NOT_FOUND
        );
        assert_eq!(responses[2]["id"], 2);

        assert_eq!(responses[3]["error"]["code"], protocol::ERR_INVALID_PARAMS);
        assert_eq!(responses[3]["id"], 3);

        assert_eq!(responses[4]["error"]["code"], protocol::ERR_INVALID_PARAMS);
        assert_eq!(responses[4]["id"], 4);

        for (idx, expected_id) in [(5, 5), (6, 6), (7, 7), (8, 8), (9, 9)] {
            assert_eq!(responses[idx]["id"], expected_id);
            assert!(responses[idx].get("error").is_none());
            assert_eq!(responses[idx]["result"]["isError"], true);
            assert_eq!(responses[idx]["result"]["content"][0]["type"], "text");
            assert!(!responses[idx]["result"]["content"][0]["text"]
                .as_str()
                .expect("error text")
                .is_empty());
        }

        // Tool execution error: context_note > 500 chars -> isError: true
        let overlong_ctx = json!({
            "jsonrpc": "2.0",
            "id": 10,
            "method": "tools/call",
            "params": {
                "name": "update_context",
                "arguments": {
                    "context_note": "x".repeat(501)
                }
            }
        })
        .to_string();
        let ctx_err_res = run_frames(&mut conn, &[&overlong_ctx]);
        assert_eq!(ctx_err_res.len(), 1);
        assert_eq!(ctx_err_res[0]["result"]["isError"], true);
    }

    #[test]
    fn mcp_add_task_with_description_get_next_and_update_task() {
        let mut conn = open_in_memory_database().expect("open in-memory db");
        projects_repo::seed_quickstart_if_empty(&mut conn).expect("seed quickstart");

        let add_frame = json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": "tools/call",
            "params": {
                "name": "add_task",
                "arguments": {
                    "title": "Design details drawer",
                    "description": "Line 1: support multiline\nLine 2: save on blur",
                    "pin_as_next": true
                }
            }
        })
        .to_string();

        let add_res = run_frames(&mut conn, &[&add_frame]);
        let added = parse_tool_payload(&add_res[0]);
        let task_id = added["task"]["id"]
            .as_str()
            .expect("created task id")
            .to_string();
        assert_eq!(
            added["task"]["description"],
            "Line 1: support multiline\nLine 2: save on blur"
        );

        let get_next_res = run_frames(
            &mut conn,
            &[
                r#"{"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"get_next_action","arguments":{}}}"#,
            ],
        );
        let next_payload = parse_tool_payload(&get_next_res[0]);
        assert_eq!(
            next_payload["nextAction"]["description"],
            "Line 1: support multiline\nLine 2: save on blur"
        );

        let update_frame = json!({
            "jsonrpc": "2.0",
            "id": 3,
            "method": "tools/call",
            "params": {
                "name": "update_task",
                "arguments": {
                    "task_id": task_id,
                    "title": "Ship details drawer",
                    "description": "Updated spec notes"
                }
            }
        })
        .to_string();
        let update_res = run_frames(&mut conn, &[&update_frame]);
        let updated = parse_tool_payload(&update_res[0]);
        assert_eq!(updated["task"]["title"], "Ship details drawer");
        assert_eq!(updated["task"]["description"], "Updated spec notes");

        // Tool execution error: description > 4000 chars -> isError: true.
        let overlong_desc = json!({
            "jsonrpc": "2.0",
            "id": 4,
            "method": "tools/call",
            "params": {
                "name": "update_task",
                "arguments": {
                    "task_id": task_id,
                    "description": "x".repeat(4001)
                }
            }
        })
        .to_string();
        let err_res = run_frames(&mut conn, &[&overlong_desc]);
        assert_eq!(err_res[0]["result"]["isError"], true);
    }

    #[test]
    fn mcp_denies_unknown_tool_arg_fields_and_exposes_schema_bounds() {
        let mut conn = open_in_memory_database().expect("open in-memory db");
        projects_repo::seed_quickstart_if_empty(&mut conn).expect("seed quickstart");

        // Unknown camelCase field `projectId` must fail cleanly with isError: true.
        let responses = run_frames(
            &mut conn,
            &[
                r#"{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"get_next_action","arguments":{"projectId":"abc"}}}"#,
                r#"{"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"add_task","arguments":{"title":"Valid","extraField":true}}}"#,
                // CallToolParams stays permissive for client `_meta`.
                r#"{"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"list_projects","arguments":{},"_meta":{"progressToken":"tok-1"}}}"#,
                r#"{"jsonrpc":"2.0","id":4,"method":"tools/list"}"#,
            ],
        );

        assert_eq!(responses.len(), 4);
        assert_eq!(responses[0]["result"]["isError"], true);
        assert!(responses[0]["result"]["content"][0]["text"]
            .as_str()
            .expect("error text")
            .contains("projectId"));

        assert_eq!(responses[1]["result"]["isError"], true);
        assert!(responses[1]["result"]["content"][0]["text"]
            .as_str()
            .expect("error text")
            .contains("extraField"));

        assert!(responses[2]["result"].get("isError").is_none());

        let tools = responses[3]["result"]["tools"]
            .as_array()
            .expect("tools array");
        let add_tool = tools
            .iter()
            .find(|t| t["name"] == "add_task")
            .expect("add_task tool");
        assert_eq!(
            add_tool["inputSchema"]["properties"]["title"]["minLength"],
            1
        );
        assert_eq!(
            add_tool["inputSchema"]["properties"]["title"]["maxLength"],
            240
        );
        assert_eq!(
            add_tool["inputSchema"]["properties"]["description"]["maxLength"],
            4000
        );
        assert_eq!(
            add_tool["inputSchema"]["properties"]["project_id"]["minLength"],
            1
        );

        let ctx_tool = tools
            .iter()
            .find(|t| t["name"] == "update_context")
            .expect("update_context tool");
        assert_eq!(
            ctx_tool["inputSchema"]["properties"]["context_note"]["maxLength"],
            500
        );
    }

    #[test]
    fn mcp_framing_handles_invalid_utf8_and_oversized_lines_without_losing_alignment() {
        let mut conn = open_in_memory_database().expect("open in-memory db");
        projects_repo::seed_quickstart_if_empty(&mut conn).expect("seed quickstart");

        let mut raw_input = Vec::new();
        // Frame 1: invalid UTF-8 bytes
        raw_input.extend_from_slice(&[0xff, 0xfe, b'b', b'a', b'd', b'\n']);
        // Frame 2: valid ping after invalid UTF-8
        raw_input.extend_from_slice(br#"{"jsonrpc":"2.0","id":1,"method":"ping"}"#);
        raw_input.push(b'\n');
        // Frame 3: oversized (> 1 MiB) frame
        raw_input.extend_from_slice(br#"{"jsonrpc":"2.0","id":2,"method":"ping","pad":""#);
        raw_input.resize(raw_input.len() + MAX_FRAME_BYTES + 32, b'a');
        raw_input.extend_from_slice(br#""}"#);
        raw_input.push(b'\n');
        // Frame 4: valid ping after oversized line must stay aligned and succeed
        raw_input.extend_from_slice(br#"{"jsonrpc":"2.0","id":3,"method":"ping"}"#);
        raw_input.push(b'\n');

        let mut output = Vec::new();
        serve_stdio(Cursor::new(raw_input), &mut output, &mut conn)
            .expect("serve_stdio should survive framing errors");

        let stdout = String::from_utf8(output).expect("valid UTF-8 stdout");
        let responses: Vec<Value> = stdout
            .lines()
            .filter(|l| !l.trim().is_empty())
            .map(|l| serde_json::from_str(l).expect("valid JSON line"))
            .collect();

        assert_eq!(responses.len(), 4);
        assert_eq!(responses[0]["id"], Value::Null);
        assert_eq!(responses[0]["error"]["code"], protocol::ERR_PARSE_ERROR);

        assert_eq!(responses[1]["id"], 1);
        assert_eq!(responses[1]["result"], json!({}));

        assert_eq!(responses[2]["id"], Value::Null);
        assert_eq!(responses[2]["error"]["code"], protocol::ERR_PARSE_ERROR);

        assert_eq!(responses[3]["id"], 3);
        assert_eq!(responses[3]["result"], json!({}));
    }

    #[test]
    fn mcp_protocol_version_negotiation_and_id_validation() {
        let mut conn = open_in_memory_database().expect("open in-memory db");

        let responses = run_frames(
            &mut conn,
            &[
                // Supported 2025-03-26 echoed back
                r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-03-26"}}"#,
                // Supported 2025-06-18 echoed back
                r#"{"jsonrpc":"2.0","id":2,"method":"initialize","params":{"protocolVersion":"2025-06-18"}}"#,
                // Unsupported future version falls back to 2024-11-05
                r#"{"jsonrpc":"2.0","id":3,"method":"initialize","params":{"protocolVersion":"2099-01-01"}}"#,
                // Omitted id (notification) -> silent, no response
                r#"{"jsonrpc":"2.0","method":"ping"}"#,
                // Explicit id: null -> -32600 with id: null
                r#"{"jsonrpc":"2.0","id":null,"method":"ping"}"#,
                // Invalid id type (bool) -> -32600 with id: null
                r#"{"jsonrpc":"2.0","id":true,"method":"ping"}"#,
            ],
        );

        assert_eq!(responses.len(), 5);
        assert_eq!(responses[0]["id"], 1);
        assert_eq!(responses[0]["result"]["protocolVersion"], "2025-03-26");

        assert_eq!(responses[1]["id"], 2);
        assert_eq!(responses[1]["result"]["protocolVersion"], "2025-06-18");

        assert_eq!(responses[2]["id"], 3);
        assert_eq!(responses[2]["result"]["protocolVersion"], "2024-11-05");

        assert_eq!(responses[3]["id"], Value::Null);
        assert_eq!(responses[3]["error"]["code"], protocol::ERR_INVALID_REQUEST);

        assert_eq!(responses[4]["id"], Value::Null);
        assert_eq!(responses[4]["error"]["code"], protocol::ERR_INVALID_REQUEST);
    }

    #[test]
    fn mcp_project_scoping_guards_writes_and_echoes_target_project_source() {
        let mut conn = open_in_memory_database().expect("open in-memory db");
        let p1 = projects_repo::create_project(&mut conn, "Alpha", "#F59E0B").expect("create p1");
        let p2 = projects_repo::create_project(&mut conn, "Beta", "#38BDF8").expect("create p2");
        let t1 =
            taskhud_core::db::tasks_repo::create_task(&mut conn, &p1.id, "Alpha task").expect("t1");
        let t2 =
            taskhud_core::db::tasks_repo::create_task(&mut conn, &p2.id, "Beta task").expect("t2");

        // Simulate unset active_project_id (e.g. fresh import or cleared setting):
        // - Read (`get_next_action`) still falls back to first project.
        // - Writes (`add_task`, `update_context`, `complete_task`) fail safely with isError: true!
        conn.execute(
            "DELETE FROM app_settings WHERE key = 'active_project_id'",
            [],
        )
        .expect("clear active_project_id");

        let unset_res = run_frames(
            &mut conn,
            &[
                r#"{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"get_next_action","arguments":{}}}"#,
                r#"{"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"add_task","arguments":{"title":"Should fail"}}}"#,
                r#"{"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"update_context","arguments":{"context_note":"Should fail"}}}"#,
                r#"{"jsonrpc":"2.0","id":4,"method":"tools/call","params":{"name":"complete_task","arguments":{}}}"#,
            ],
        );
        assert!(unset_res[0]["result"].get("isError").is_none());
        assert_eq!(unset_res[1]["result"]["isError"], true);
        assert_eq!(unset_res[2]["result"]["isError"], true);
        assert_eq!(unset_res[3]["result"]["isError"], true);

        // Also simulate a dangling active_project_id pointing to a deleted project.
        conn.execute(
            "INSERT OR REPLACE INTO app_settings (key, value, updated_at) VALUES ('active_project_id', 'deleted-proj-id', 0)",
            [],
        )
        .expect("set dangling active_project_id");
        let dangling_res = run_frames(
            &mut conn,
            &[
                r#"{"jsonrpc":"2.0","id":41,"method":"tools/call","params":{"name":"get_next_action","arguments":{}}}"#,
                r#"{"jsonrpc":"2.0","id":42,"method":"tools/call","params":{"name":"add_task","arguments":{"title":"Blocked by dangling"}}}"#,
            ],
        );
        assert!(dangling_res[0]["result"].get("isError").is_none());
        assert_eq!(dangling_res[1]["result"]["isError"], true);

        // Set p1 as active project.
        projects_repo::set_active_project(&mut conn, &p1.id).expect("set active p1");

        // Explicit `project_id` on complete_task completes p2's Next Action without touching p1.
        let complete_p2_next = json!({
            "jsonrpc": "2.0",
            "id": 5,
            "method": "tools/call",
            "params": {
                "name": "complete_task",
                "arguments": {
                    "project_id": p2.id
                }
            }
        })
        .to_string();

        // Cross-project mismatch: t1 belongs to p1, requesting project_id = p2 must fail.
        let wrong_project_id = json!({
            "jsonrpc": "2.0",
            "id": 6,
            "method": "tools/call",
            "params": {
                "name": "complete_task",
                "arguments": {
                    "task_id": t1.id,
                    "project_id": p2.id
                }
            }
        })
        .to_string();

        // expected_project_id mismatch on add_task, update_task, update_context must fail without mutating.
        let mismatch_add = json!({
            "jsonrpc": "2.0",
            "id": 7,
            "method": "tools/call",
            "params": {
                "name": "add_task",
                "arguments": {
                    "title": "Blocked",
                    "expected_project_id": p2.id
                }
            }
        })
        .to_string();

        let mismatch_update = json!({
            "jsonrpc": "2.0",
            "id": 8,
            "method": "tools/call",
            "params": {
                "name": "update_task",
                "arguments": {
                    "task_id": t1.id,
                    "title": "Blocked edit",
                    "expected_project_id": p2.id
                }
            }
        })
        .to_string();

        let mismatch_ctx = json!({
            "jsonrpc": "2.0",
            "id": 9,
            "method": "tools/call",
            "params": {
                "name": "update_context",
                "arguments": {
                    "context_note": "Blocked ctx",
                    "expected_project_id": p2.id
                }
            }
        })
        .to_string();

        // Valid active-project write echoes targetProjectId & projectSource: "active".
        let ok_active_add = json!({
            "jsonrpc": "2.0",
            "id": 10,
            "method": "tools/call",
            "params": {
                "name": "add_task",
                "arguments": {
                    "title": "Active scoped",
                    "expected_project_id": p1.id
                }
            }
        })
        .to_string();

        let scoped_res = run_frames(
            &mut conn,
            &[
                &complete_p2_next,
                &wrong_project_id,
                &mismatch_add,
                &mismatch_update,
                &mismatch_ctx,
                &ok_active_add,
            ],
        );

        let completed_p2 = parse_tool_payload(&scoped_res[0]);
        assert_eq!(completed_p2["completedTaskId"], t2.id);
        assert_eq!(completed_p2["targetProjectId"], p2.id);
        assert_eq!(completed_p2["projectSource"], "explicit");

        assert_eq!(scoped_res[1]["result"]["isError"], true);
        assert_eq!(scoped_res[2]["result"]["isError"], true);
        assert_eq!(scoped_res[3]["result"]["isError"], true);
        assert_eq!(scoped_res[4]["result"]["isError"], true);

        let added_active = parse_tool_payload(&scoped_res[5]);
        assert_eq!(added_active["targetProjectId"], p1.id);
        assert_eq!(added_active["projectSource"], "active");

        // Verify t1 was NOT mutated by blocked update_task.
        let t1_reloaded = taskhud_core::db::tasks_repo::get_task_by_id(&conn, &t1.id)
            .expect("query t1")
            .expect("t1 exists");
        assert_eq!(t1_reloaded.title, "Alpha task");
        assert!(!t1_reloaded.is_done);
    }

    #[test]
    fn mcp_v1_6_session_context_workspace_safety_subtasks_and_activity_logs() {
        let mut conn = open_in_memory_database().expect("open in-memory db");
        projects_repo::seed_quickstart_if_empty(&mut conn).expect("seed quickstart");

        // 1. Unbound workspace_path is safely rejected on read tools without mutating DB.
        let unbound_res = run_frames(
            &mut conn,
            &[
                r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2024-11-05","capabilities":{},"clientInfo":{"name":"claude-code","version":"2.0"}}}"#,
                r#"{"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"get_project_tasks","arguments":{"workspace_path":"D:\\Projects\\UnboundRepo"}}}"#,
                r#"{"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"list_projects","arguments":{"workspace_path":"D:\\Projects\\UnboundRepo"}}}"#,
            ],
        );
        assert_eq!(unbound_res[1]["result"]["isError"], true);
        assert_eq!(unbound_res[2]["result"]["isError"], true);
        // Verify Quickstart project was NOT mutated.
        let all_projs = projects_repo::list_project_summaries(&conn).expect("list");
        assert_eq!(all_projs.len(), 1);
        assert_eq!(all_projs[0].workspace_path, None);

        // 2. Full 4-step workflow inside one session (`clientInfo.name = "antigravity"`).
        let workflow_res = run_frames(
            &mut conn,
            &[
                r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2024-11-05","capabilities":{},"clientInfo":{"name":"antigravity","version":"1.0"}}}"#,
                r#"{"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"ensure_project","arguments":{"workspace_path":"D:\\Projects\\TaskHUD","name":"TaskHUD"}}}"#,
                // Second ensure_project is idempotent (created: false) even from nested subdir!
                r#"{"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"ensure_project","arguments":{"workspace_path":"D:\\Projects\\TaskHUD\\crates\\taskhud-mcp"}}}"#,
                r#"{"jsonrpc":"2.0","id":4,"method":"tools/call","params":{"name":"add_task","arguments":{"workspace_path":"D:\\Projects\\TaskHUD","title":"Ship v1.6","pin_as_next":true}}}"#,
            ],
        );
        let ensured1 = parse_tool_payload(&workflow_res[1]);
        assert_eq!(ensured1["created"], true);
        let proj_id = ensured1["project"]["id"].as_str().unwrap().to_string();
        let ensured2 = parse_tool_payload(&workflow_res[2]);
        assert_eq!(ensured2["created"], false);
        assert_eq!(ensured2["project"]["id"], proj_id);

        let added_parent = parse_tool_payload(&workflow_res[3]);
        let parent_id = added_parent["task"]["id"].as_str().unwrap().to_string();

        // 3. break_down_task + get_project_tasks + complete subtasks -> auto-complete parent + log_activity + get_project_log.
        let breakdown_frame = json!({
            "jsonrpc": "2.0",
            "id": 5,
            "method": "tools/call",
            "params": {
                "name": "break_down_task",
                "arguments": {
                    "task_id": parent_id,
                    "workspace_path": "D:\\Projects\\TaskHUD",
                    "subtasks": [
                        { "title": "Sub 1", "description": "Step one" },
                        { "title": "Sub 2" }
                    ]
                }
            }
        })
        .to_string();
        let get_tasks_frame = json!({
            "jsonrpc": "2.0",
            "id": 6,
            "method": "tools/call",
            "params": {
                "name": "get_project_tasks",
                "arguments": {
                    "workspace_path": "D:\\Projects\\TaskHUD\\crates",
                    "include_done": true,
                    "include_logs": true
                }
            }
        })
        .to_string();
        let step2_res = run_frames(
            &mut conn,
            &[
                r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2024-11-05","clientInfo":{"name":"antigravity"}}}"#,
                &breakdown_frame,
                &get_tasks_frame,
            ],
        );
        let bd = parse_tool_payload(&step2_res[1]);
        let sub1_id = bd["subtasks"][0]["id"].as_str().unwrap().to_string();
        let sub2_id = bd["subtasks"][1]["id"].as_str().unwrap().to_string();

        let gpt = parse_tool_payload(&step2_res[2]);
        assert_eq!(gpt["projectSource"], "workspace");
        assert_eq!(gpt["openTasks"].as_array().unwrap().len(), 1);
        assert_eq!(gpt["openTasks"][0]["subtasks"].as_array().unwrap().len(), 2);
        assert_eq!(
            gpt["openTasks"][0]["subtasks"][0]["description"],
            "Step one"
        );
        assert!(gpt["recentLogs"].as_array().unwrap().len() >= 2);

        // Complete both subtasks -> second auto-completes pinned parent with source = "antigravity".
        let done_sub1 = json!({
            "jsonrpc": "2.0", "id": 7, "method": "tools/call",
            "params": { "name": "complete_task", "arguments": { "task_id": sub1_id, "workspace_path": "D:\\Projects\\TaskHUD" } }
        }).to_string();
        let done_sub2 = json!({
            "jsonrpc": "2.0", "id": 8, "method": "tools/call",
            "params": { "name": "complete_task", "arguments": { "task_id": sub2_id, "workspace_path": "D:\\Projects\\TaskHUD" } }
        }).to_string();
        let log_frame = json!({
            "jsonrpc": "2.0", "id": 9, "method": "tools/call",
            "params": { "name": "log_activity", "arguments": { "workspace_path": "D:\\Projects\\TaskHUD", "summary": "Completed v1.6 verification" } }
        }).to_string();
        let get_log_frame = json!({
            "jsonrpc": "2.0", "id": 10, "method": "tools/call",
            "params": { "name": "get_project_log", "arguments": { "workspace_path": "D:\\Projects\\TaskHUD", "limit": 10 } }
        }).to_string();
        let unbind_frame = json!({
            "jsonrpc": "2.0", "id": 11, "method": "tools/call",
            "params": { "name": "bind_project_workspace", "arguments": { "project_id": proj_id, "workspace_path": null } }
        }).to_string();

        let step3_res = run_frames(
            &mut conn,
            &[
                r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2024-11-05","clientInfo":{"name":"antigravity"}}}"#,
                &done_sub1,
                &done_sub2,
                &log_frame,
                &get_log_frame,
                &unbind_frame,
            ],
        );
        let c1 = parse_tool_payload(&step3_res[1]);
        assert!(c1["autoCompletedParentId"].is_null());
        let c2 = parse_tool_payload(&step3_res[2]);
        assert_eq!(c2["autoCompletedParentId"], parent_id);
        assert_eq!(c2["parentPreviousWasPinned"], true);

        let logged = parse_tool_payload(&step3_res[3]);
        assert_eq!(logged["entry"]["source"], "antigravity");

        let proj_log = parse_tool_payload(&step3_res[4]);
        assert!(proj_log["markdown"]
            .as_str()
            .unwrap()
            .contains("Completed v1.6 verification"));
        assert!(proj_log["logs"]
            .as_array()
            .unwrap()
            .iter()
            .any(|l| l["eventType"] == "parent_auto_completed" && l["source"] == "antigravity"));

        let unbound = parse_tool_payload(&step3_res[5]);
        assert!(unbound["project"]["workspacePath"].is_null());
    }

    #[test]
    fn mcp_all_tool_schemas_declare_min_and_max_length_constraints_matching_core() {
        let tools = tools::list_tools();
        assert_eq!(tools.len(), 12);

        let find_props = |tool_name: &str| -> serde_json::Map<String, Value> {
            tools
                .iter()
                .find(|t| t.name == tool_name)
                .unwrap_or_else(|| panic!("missing tool '{tool_name}'"))
                .input_schema["properties"]
                .as_object()
                .expect("properties object")
                .clone()
        };

        let add_props = find_props("add_task");
        assert_eq!(add_props["title"]["minLength"], 1);
        assert_eq!(add_props["title"]["maxLength"], 240);
        assert_eq!(add_props["description"]["minLength"], 0);
        assert_eq!(add_props["description"]["maxLength"], 4000);
        assert_eq!(add_props["workspace_path"]["minLength"], 1);
        assert_eq!(add_props["workspace_path"]["maxLength"], 1024);

        let update_props = find_props("update_task");
        assert_eq!(update_props["task_id"]["minLength"], 1);
        assert_eq!(update_props["title"]["minLength"], 1);
        assert_eq!(update_props["title"]["maxLength"], 240);
        assert_eq!(update_props["description"]["minLength"], 0);
        assert_eq!(update_props["description"]["maxLength"], 4000);

        let ctx_props = find_props("update_context");
        assert_eq!(ctx_props["context_note"]["minLength"], 0);
        assert_eq!(ctx_props["context_note"]["maxLength"], 500);

        let ensure_props = find_props("ensure_project");
        assert_eq!(ensure_props["workspace_path"]["minLength"], 1);
        assert_eq!(ensure_props["workspace_path"]["maxLength"], 1024);
        assert_eq!(ensure_props["name"]["minLength"], 1);
        assert_eq!(ensure_props["name"]["maxLength"], 80);
        assert_eq!(ensure_props["color"]["minLength"], 4);
        assert_eq!(ensure_props["color"]["maxLength"], 7);

        let bind_props = find_props("bind_project_workspace");
        assert_eq!(bind_props["project_id"]["minLength"], 1);
        assert_eq!(bind_props["workspace_path"]["minLength"], 1);
        assert_eq!(bind_props["workspace_path"]["maxLength"], 1024);

        let breakdown_props = find_props("break_down_task");
        assert_eq!(breakdown_props["task_id"]["minLength"], 1);
        assert_eq!(breakdown_props["subtasks"]["minItems"], 1);
        assert_eq!(
            breakdown_props["subtasks"]["items"]["properties"]["title"]["minLength"],
            1
        );
        assert_eq!(
            breakdown_props["subtasks"]["items"]["properties"]["title"]["maxLength"],
            240
        );
        assert_eq!(
            breakdown_props["subtasks"]["items"]["properties"]["description"]["maxLength"],
            4000
        );

        let log_props = find_props("log_activity");
        assert_eq!(log_props["summary"]["minLength"], 1);
        assert_eq!(log_props["summary"]["maxLength"], 500);
        assert_eq!(log_props["event_type"]["minLength"], 1);
        assert_eq!(log_props["event_type"]["maxLength"], 64);
        assert_eq!(log_props["source"]["minLength"], 1);
        assert_eq!(log_props["source"]["maxLength"], 64);
    }
}
