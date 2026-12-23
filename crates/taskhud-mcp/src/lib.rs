//! Synchronous `stdio` JSON-RPC 2.0 MCP server backed by `taskhud-core` SQLite WAL storage.

pub mod protocol;
pub mod tools;

use std::io::{self, BufRead, Write};

use taskhud_core::rusqlite::Connection;

/// Serves newline-delimited JSON-RPC 2.0 MCP frames from `reader` and writes responses to `writer`.
///
/// Flushes `writer` after every emitted response so MCP clients over stdio never stall.
pub fn serve_stdio<R: BufRead, W: Write>(
    mut reader: R,
    mut writer: W,
    conn: &mut Connection,
) -> io::Result<()> {
    let mut line = String::new();

    loop {
        line.clear();
        let bytes_read = reader.read_line(&mut line)?;
        if bytes_read == 0 {
            break;
        }

        if let Some(response) = protocol::handle_message(&line, conn) {
            let encoded = serde_json::to_string(&response)
                .map_err(|err| io::Error::new(io::ErrorKind::InvalidData, err))?;
            writeln!(writer, "{encoded}")?;
            writer.flush()?;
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

        // 2. ping
        assert_eq!(responses[1]["id"], 2);
        assert_eq!(responses[1]["result"], json!({}));

        // 3. tools/list
        assert_eq!(responses[2]["id"], 3);
        let tools = responses[2]["result"]["tools"]
            .as_array()
            .expect("tools array");
        assert_eq!(tools.len(), 6);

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
                "update_context"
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
}
