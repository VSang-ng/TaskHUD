//! Live binary stdio JSON-RPC 2.0 E2E tests for the compiled `taskhud-mcp` server.
//!
//! Spawns the real compiled `taskhud-mcp` binary with piped `stdin`/`stdout` against an
//! isolated RAII `TASKHUD_DATA_DIR`, exercising the full MCP `2024-11-05` lifecycle,
//! all 6 tools, SQLite WAL persistence across restarts, and protocol/tool error handling.

use std::fs;
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};

use serde_json::{json, Value};

struct TempDirGuard {
    path: PathBuf,
}

impl TempDirGuard {
    fn new(label: &str) -> Self {
        static COUNTER: AtomicU64 = AtomicU64::new(0);
        let seq = COUNTER.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "taskhud_mcp_bin_e2e_{label}_{}_{seq}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).expect("create isolated temp dir");
        Self { path }
    }

    fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for TempDirGuard {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

struct LiveMcpSession {
    child: Child,
    stdin: Option<ChildStdin>,
    stdout: BufReader<ChildStdout>,
}

impl LiveMcpSession {
    fn spawn(data_dir: &Path) -> Self {
        let mut child = Command::new(env!("CARGO_BIN_EXE_taskhud-mcp"))
            .env("TASKHUD_DATA_DIR", data_dir)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("spawn compiled `taskhud-mcp` binary");

        let stdin = child.stdin.take().expect("capture child stdin");
        let stdout = BufReader::new(child.stdout.take().expect("capture child stdout"));

        Self {
            child,
            stdin: Some(stdin),
            stdout,
        }
    }

    fn send_raw_bytes(&mut self, bytes: &[u8]) {
        let stdin = self.stdin.as_mut().expect("stdin still open");
        stdin
            .write_all(bytes)
            .expect("write raw bytes to child stdin");
        stdin.flush().expect("flush child stdin");
    }

    fn send_raw_line(&mut self, line: &str) {
        let stdin = self.stdin.as_mut().expect("stdin still open");
        writeln!(stdin, "{line}").expect("write JSON-RPC line to child stdin");
        stdin.flush().expect("flush child stdin");
    }

    fn send_json(&mut self, value: &Value) {
        let encoded = serde_json::to_string(value).expect("serialize JSON-RPC frame");
        self.send_raw_line(&encoded);
    }

    fn read_response(&mut self) -> Value {
        let mut line = String::new();
        let n = self
            .stdout
            .read_line(&mut line)
            .expect("read JSON-RPC response line from child stdout");
        assert!(n > 0, "Expected JSON-RPC response line but reached EOF");
        serde_json::from_str(line.trim()).expect("stdout line must be valid JSON")
    }

    fn request(&mut self, frame: &Value) -> Value {
        self.send_json(frame);
        self.read_response()
    }

    fn finish_expect_clean_exit(mut self) {
        drop(self.stdin.take());
        let status = self.child.wait().expect("wait for taskhud-mcp exit");
        let mut stderr = String::new();
        if let Some(mut err_pipe) = self.child.stderr.take() {
            let _ = err_pipe.read_to_string(&mut stderr);
        }
        assert!(
            status.success(),
            "taskhud-mcp exited with non-zero status {:?}\nstderr:\n{stderr}",
            status.code()
        );
        assert!(
            stderr.trim().is_empty(),
            "Expected empty stderr on clean exit, got:\n{stderr}"
        );
    }
}

fn parse_tool_payload(response: &Value) -> Value {
    assert!(
        response.get("error").is_none(),
        "Unexpected JSON-RPC error: {response}"
    );
    assert!(
        response["result"].get("isError").is_none(),
        "Unexpected MCP tool error: {response}"
    );
    let text = response["result"]["content"][0]["text"]
        .as_str()
        .expect("tool content[0].text should be a string");
    serde_json::from_str(text).expect("tool content[0].text should be valid JSON")
}

#[test]
fn mcp_binary_full_lifecycle_and_all_six_tools_e2e() {
    let data_dir = TempDirGuard::new("full_lifecycle");
    let mut mcp = LiveMcpSession::spawn(data_dir.path());

    // 1. initialize -> protocolVersion == "2024-11-05" and serverInfo.version matches CARGO_PKG_VERSION.
    let init_res = mcp.request(&json!({
        "jsonrpc": "2.0",
        "id": 1,
        "method": "initialize",
        "params": {
            "protocolVersion": "2024-11-05",
            "capabilities": {},
            "clientInfo": { "name": "qa-rust-e2e", "version": "1.0.0" }
        }
    }));
    assert_eq!(init_res["jsonrpc"], "2.0");
    assert_eq!(init_res["id"], 1);
    assert_eq!(init_res["result"]["protocolVersion"], "2024-11-05");
    assert_eq!(init_res["result"]["serverInfo"]["name"], "taskhud-mcp");
    assert_eq!(
        init_res["result"]["serverInfo"]["version"],
        env!("CARGO_PKG_VERSION")
    );
    assert_eq!(init_res["result"]["capabilities"]["tools"], json!({}));

    // 2. notifications/initialized -> emits NO response, immediately followed by 3. ping -> `{}`.
    mcp.send_json(&json!({
        "jsonrpc": "2.0",
        "method": "notifications/initialized"
    }));
    let ping_res = mcp.request(&json!({
        "jsonrpc": "2.0",
        "id": 2,
        "method": "ping"
    }));
    assert_eq!(ping_res["id"], 2);
    assert_eq!(ping_res["result"], json!({}));

    // 4. tools/list -> asserts all 12 v1.6 tools in exact schema contract.
    let list_tools_res = mcp.request(&json!({
        "jsonrpc": "2.0",
        "id": 3,
        "method": "tools/list"
    }));
    assert_eq!(list_tools_res["id"], 3);
    let tool_names: Vec<&str> = list_tools_res["result"]["tools"]
        .as_array()
        .expect("tools array")
        .iter()
        .map(|tool| tool["name"].as_str().expect("tool name"))
        .collect();
    assert_eq!(
        tool_names,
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

    // 5a. tools/call -> list_projects
    let projects_res = mcp.request(&json!({
        "jsonrpc": "2.0",
        "id": 4,
        "method": "tools/call",
        "params": {
            "name": "list_projects",
            "arguments": {}
        }
    }));
    let projects_payload = parse_tool_payload(&projects_res);
    assert_eq!(
        projects_payload["projects"]
            .as_array()
            .expect("projects array")
            .len(),
        1
    );
    assert_eq!(
        projects_payload["projects"][0]["name"],
        "TaskHUD Quickstart"
    );
    let original_first_task_id = projects_payload["projects"][0]["nextAction"]["id"]
        .as_str()
        .expect("seeded nextAction id")
        .to_string();

    // 5b. tools/call -> add_task (with multiline description + pin_as_next: true)
    let add_res = mcp.request(&json!({
        "jsonrpc": "2.0",
        "id": 5,
        "method": "tools/call",
        "params": {
            "name": "add_task",
            "arguments": {
                "title": "S3.06 受注 BE: 受注登録",
                "description": "POST /orders/confirm\nAudit ORD-01",
                "pin_as_next": true
            }
        }
    }));
    let added = parse_tool_payload(&add_res);
    let created_task_id = added["task"]["id"]
        .as_str()
        .expect("created task id")
        .to_string();
    assert_eq!(added["task"]["title"], "S3.06 受注 BE: 受注登録");
    assert_eq!(
        added["task"]["description"],
        "POST /orders/confirm\nAudit ORD-01"
    );
    assert_eq!(added["task"]["isPinnedNext"], true);
    assert_eq!(added["nextAction"]["id"], created_task_id);

    // 5c. tools/call -> update_task (updating title & description)
    let update_res = mcp.request(&json!({
        "jsonrpc": "2.0",
        "id": 6,
        "method": "tools/call",
        "params": {
            "name": "update_task",
            "arguments": {
                "task_id": created_task_id,
                "title": "S3.06 受注 BE: 受注確定 API",
                "description": "POST /orders/confirm\nKiểm tra trạng thái 受注済み\nAudit ORD-01"
            }
        }
    }));
    let updated = parse_tool_payload(&update_res);
    assert_eq!(updated["task"]["title"], "S3.06 受注 BE: 受注確定 API");
    assert_eq!(
        updated["task"]["description"],
        "POST /orders/confirm\nKiểm tra trạng thái 受注済み\nAudit ORD-01"
    );

    // 5d. tools/call -> update_context
    let ctx_res = mcp.request(&json!({
        "jsonrpc": "2.0",
        "id": 7,
        "method": "tools/call",
        "params": {
            "name": "update_context",
            "arguments": {
                "context_note": "src/orders.rs:88 — ready for MCP verification"
            }
        }
    }));
    let ctx_payload = parse_tool_payload(&ctx_res);
    assert_eq!(
        ctx_payload["contextNote"],
        "src/orders.rs:88 — ready for MCP verification"
    );

    // 5e. tools/call -> get_next_action (verifying updated title, description, context)
    let next_res = mcp.request(&json!({
        "jsonrpc": "2.0",
        "id": 8,
        "method": "tools/call",
        "params": {
            "name": "get_next_action",
            "arguments": {}
        }
    }));
    let next_payload = parse_tool_payload(&next_res);
    assert_eq!(next_payload["nextAction"]["id"], created_task_id);
    assert_eq!(
        next_payload["nextAction"]["title"],
        "S3.06 受注 BE: 受注確定 API"
    );
    assert_eq!(
        next_payload["nextAction"]["description"],
        "POST /orders/confirm\nKiểm tra trạng thái 受注済み\nAudit ORD-01"
    );
    assert_eq!(
        next_payload["contextNote"],
        "src/orders.rs:88 — ready for MCP verification"
    );

    // 5f. tools/call -> complete_task (verifying completion & auto-promotion)
    let complete_res = mcp.request(&json!({
        "jsonrpc": "2.0",
        "id": 9,
        "method": "tools/call",
        "params": {
            "name": "complete_task",
            "arguments": {}
        }
    }));
    let completed = parse_tool_payload(&complete_res);
    assert_eq!(completed["completedTaskId"], created_task_id);
    assert_eq!(completed["previousWasPinned"], true);
    assert_eq!(completed["project"]["openTaskCount"], 2);
    assert_eq!(completed["project"]["doneTaskCount"], 1);
    assert_eq!(completed["nextAction"]["id"], original_first_task_id);

    mcp.finish_expect_clean_exit();

    // 6. Restart a fresh `taskhud-mcp` process against the same `TASKHUD_DATA_DIR` and verify
    //    all WAL-committed state survived cleanly.
    let mut mcp_restarted = LiveMcpSession::spawn(data_dir.path());
    let persisted_next_res = mcp_restarted.request(&json!({
        "jsonrpc": "2.0",
        "id": 1,
        "method": "tools/call",
        "params": {
            "name": "get_next_action",
            "arguments": {}
        }
    }));
    let persisted_next = parse_tool_payload(&persisted_next_res);
    assert_eq!(
        persisted_next["contextNote"],
        "src/orders.rs:88 — ready for MCP verification"
    );
    assert_eq!(persisted_next["project"]["openTaskCount"], 2);
    assert_eq!(persisted_next["project"]["doneTaskCount"], 1);
    assert_eq!(persisted_next["nextAction"]["id"], original_first_task_id);
    mcp_restarted.finish_expect_clean_exit();
}

#[test]
fn mcp_binary_protocol_and_tool_error_handling_e2e() {
    let data_dir = TempDirGuard::new("protocol_errors");
    let mut mcp = LiveMcpSession::spawn(data_dir.path());

    // 1. Malformed JSON -> JSON-RPC Parse error (-32700).
    mcp.send_raw_line("{not valid json");
    let parse_err = mcp.read_response();
    assert_eq!(parse_err["id"], Value::Null);
    assert_eq!(parse_err["error"]["code"], -32700);

    // 2. Unknown JSON-RPC method -> Method not found (-32601).
    let method_err = mcp.request(&json!({
        "jsonrpc": "2.0",
        "id": 2,
        "method": "resources/list"
    }));
    assert_eq!(method_err["id"], 2);
    assert_eq!(method_err["error"]["code"], -32601);

    // 3. Unknown tool in `tools/call` -> protocol Invalid params (-32602).
    let unknown_tool_err = mcp.request(&json!({
        "jsonrpc": "2.0",
        "id": 3,
        "method": "tools/call",
        "params": {
            "name": "nonexistent_tool",
            "arguments": {}
        }
    }));
    assert_eq!(unknown_tool_err["id"], 3);
    assert_eq!(unknown_tool_err["error"]["code"], -32602);
    assert!(unknown_tool_err["error"]["message"]
        .as_str()
        .expect("unknown tool message")
        .contains("Unknown tool"));

    // 4. Tool execution errors -> MCP `isError: true` payload (server stays healthy).
    let invalid_task_res = mcp.request(&json!({
        "jsonrpc": "2.0",
        "id": 4,
        "method": "tools/call",
        "params": {
            "name": "complete_task",
            "arguments": {
                "task_id": "nonexistent-task-id"
            }
        }
    }));
    assert_eq!(invalid_task_res["id"], 4);
    assert!(invalid_task_res.get("error").is_none());
    assert_eq!(invalid_task_res["result"]["isError"], true);
    assert_eq!(invalid_task_res["result"]["content"][0]["type"], "text");

    let empty_title_res = mcp.request(&json!({
        "jsonrpc": "2.0",
        "id": 5,
        "method": "tools/call",
        "params": {
            "name": "add_task",
            "arguments": {
                "title": "   "
            }
        }
    }));
    assert_eq!(empty_title_res["id"], 5);
    assert_eq!(empty_title_res["result"]["isError"], true);

    // Confirm server remains responsive after all error frames.
    let ping_res = mcp.request(&json!({
        "jsonrpc": "2.0",
        "id": 6,
        "method": "ping"
    }));
    assert_eq!(ping_res["id"], 6);
    assert_eq!(ping_res["result"], json!({}));

    mcp.finish_expect_clean_exit();
}

#[test]
fn mcp_binary_hardening_framing_strict_args_protocol_and_project_scoping_e2e() {
    let data_dir = TempDirGuard::new("hardening");
    let mut mcp = LiveMcpSession::spawn(data_dir.path());

    // 1. Protocol version negotiation echoes 2025-03-26 and 2025-06-18.
    let init_2025_03 = mcp.request(&json!({
        "jsonrpc": "2.0",
        "id": 1,
        "method": "initialize",
        "params": { "protocolVersion": "2025-03-26" }
    }));
    assert_eq!(init_2025_03["result"]["protocolVersion"], "2025-03-26");

    let init_2025_06 = mcp.request(&json!({
        "jsonrpc": "2.0",
        "id": 2,
        "method": "initialize",
        "params": { "protocolVersion": "2025-06-18" }
    }));
    assert_eq!(init_2025_06["result"]["protocolVersion"], "2025-06-18");

    // 2. Omitted `id` is silent; explicit `id: null` returns -32600 with `id: null`.
    mcp.send_json(&json!({
        "jsonrpc": "2.0",
        "method": "notifications/initialized"
    }));
    let null_id_res = mcp.request(&json!({
        "jsonrpc": "2.0",
        "id": Value::Null,
        "method": "ping"
    }));
    assert_eq!(null_id_res["id"], Value::Null);
    assert_eq!(null_id_res["error"]["code"], -32600);

    // 3. Invalid UTF-8 bytes and >1 MiB oversized frame return -32700 without breaking framing.
    mcp.send_raw_bytes(&[0xff, 0xfe, b'\n']);
    let utf8_err = mcp.read_response();
    assert_eq!(utf8_err["id"], Value::Null);
    assert_eq!(utf8_err["error"]["code"], -32700);

    let mut oversized = Vec::with_capacity(1_048_640);
    oversized.extend_from_slice(br#"{"jsonrpc":"2.0","id":99,"method":"ping","pad":""#);
    oversized.resize(oversized.len() + 1_048_576 + 16, b'x');
    oversized.extend_from_slice(br#""}"#);
    oversized.push(b'\n');
    mcp.send_raw_bytes(&oversized);
    let oversized_err = mcp.read_response();
    assert_eq!(oversized_err["id"], Value::Null);
    assert_eq!(oversized_err["error"]["code"], -32700);

    let ping_after = mcp.request(&json!({
        "jsonrpc": "2.0",
        "id": 3,
        "method": "ping"
    }));
    assert_eq!(ping_after["id"], 3);
    assert_eq!(ping_after["result"], json!({}));

    // 4. Unknown tool argument key returns isError: true with clear field diagnostic.
    let unknown_arg_res = mcp.request(&json!({
        "jsonrpc": "2.0",
        "id": 4,
        "method": "tools/call",
        "params": {
            "name": "get_next_action",
            "arguments": { "projectId": "wrong-case" }
        }
    }));
    assert_eq!(unknown_arg_res["id"], 4);
    assert_eq!(unknown_arg_res["result"]["isError"], true);
    assert!(unknown_arg_res["result"]["content"][0]["text"]
        .as_str()
        .expect("unknown field message")
        .contains("projectId"));

    // 5. expected_project_id mismatch rejects mutation; valid add_task echoes targetProjectId & projectSource.
    let mismatch_res = mcp.request(&json!({
        "jsonrpc": "2.0",
        "id": 5,
        "method": "tools/call",
        "params": {
            "name": "complete_task",
            "arguments": { "expected_project_id": "nonexistent-project-scope" }
        }
    }));
    assert_eq!(mismatch_res["id"], 5);
    assert_eq!(mismatch_res["result"]["isError"], true);

    let add_ok_res = mcp.request(&json!({
        "jsonrpc": "2.0",
        "id": 6,
        "method": "tools/call",
        "params": {
            "name": "add_task",
            "arguments": { "title": "Scoped task", "pin_as_next": true }
        }
    }));
    let added = parse_tool_payload(&add_ok_res);
    assert_eq!(added["projectSource"], "active");
    assert_eq!(added["targetProjectId"], added["project"]["id"]);

    mcp.finish_expect_clean_exit();
}

#[test]
fn mcp_binary_v1_6_workspace_subtasks_and_activity_e2e() {
    let data_dir = TempDirGuard::new("v16_workflow");
    let mut mcp = LiveMcpSession::spawn(data_dir.path());

    let init = mcp.request(&json!({
        "jsonrpc": "2.0",
        "id": 1,
        "method": "initialize",
        "params": {
            "protocolVersion": "2024-11-05",
            "clientInfo": { "name": "codex-cli", "version": "1.0" }
        }
    }));
    assert!(init["result"]["instructions"]
        .as_str()
        .expect("instructions")
        .contains("4-step"));

    let ensured = parse_tool_payload(&mcp.request(&json!({
        "jsonrpc": "2.0",
        "id": 2,
        "method": "tools/call",
        "params": {
            "name": "ensure_project",
            "arguments": { "workspace_path": "D:\\Projects\\DemoRepo" }
        }
    })));
    assert_eq!(ensured["created"], true);
    assert_eq!(ensured["project"]["name"], "DemoRepo");

    let added = parse_tool_payload(&mcp.request(&json!({
        "jsonrpc": "2.0",
        "id": 3,
        "method": "tools/call",
        "params": {
            "name": "add_task",
            "arguments": {
                "workspace_path": "D:\\Projects\\DemoRepo",
                "title": "Build API",
                "pin_as_next": true
            }
        }
    })));
    let parent_id = added["task"]["id"].as_str().unwrap().to_string();

    let bd = parse_tool_payload(&mcp.request(&json!({
        "jsonrpc": "2.0",
        "id": 4,
        "method": "tools/call",
        "params": {
            "name": "break_down_task",
            "arguments": {
                "task_id": parent_id,
                "workspace_path": "D:\\Projects\\DemoRepo",
                "subtasks": [{ "title": "Single step" }]
            }
        }
    })));
    let sub_id = bd["subtasks"][0]["id"].as_str().unwrap().to_string();

    let done = parse_tool_payload(&mcp.request(&json!({
        "jsonrpc": "2.0",
        "id": 5,
        "method": "tools/call",
        "params": {
            "name": "complete_task",
            "arguments": {
                "task_id": sub_id,
                "workspace_path": "D:\\Projects\\DemoRepo"
            }
        }
    })));
    assert_eq!(done["autoCompletedParentId"], parent_id);
    assert_eq!(done["parentPreviousWasPinned"], true);

    let log_res = parse_tool_payload(&mcp.request(&json!({
        "jsonrpc": "2.0",
        "id": 6,
        "method": "tools/call",
        "params": {
            "name": "get_project_log",
            "arguments": { "workspace_path": "D:\\Projects\\DemoRepo" }
        }
    })));
    assert!(log_res["logs"]
        .as_array()
        .unwrap()
        .iter()
        .any(|l| l["eventType"] == "parent_auto_completed" && l["source"] == "codex-cli"));

    mcp.finish_expect_clean_exit();
}
