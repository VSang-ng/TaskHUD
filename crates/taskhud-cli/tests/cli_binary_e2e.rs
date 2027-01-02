//! Live binary end-to-end tests for the compiled `hud` CLI (`taskhud-cli`).
//!
//! Every test spawns the real compiled `hud` executable with `TASKHUD_DATA_DIR` pointed
//! at an isolated RAII temporary directory so zero host state is read or mutated.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::atomic::{AtomicU64, Ordering};

use serde_json::Value;

struct TempDirGuard {
    path: PathBuf,
}

impl TempDirGuard {
    fn new(label: &str) -> Self {
        static COUNTER: AtomicU64 = AtomicU64::new(0);
        let seq = COUNTER.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "taskhud_cli_bin_e2e_{label}_{}_{seq}",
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

fn run_hud(data_dir: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_hud"))
        .env("TASKHUD_DATA_DIR", data_dir)
        .args(args)
        .output()
        .expect("spawn compiled `hud` binary")
}

fn assert_success_stdout(output: &Output, context: &str) -> String {
    let stdout = String::from_utf8_lossy(&output.stdout).into_owned();
    let stderr = String::from_utf8_lossy(&output.stderr).into_owned();
    assert!(
        output.status.success(),
        "{context} failed with status {:?}\nstdout:\n{stdout}\nstderr:\n{stderr}",
        output.status.code()
    );
    stdout
}

#[test]
fn cli_binary_version_and_seeded_quickstart_workflow_e2e() {
    let data_dir = TempDirGuard::new("workflow");

    // 1. `hud --version` outputs `hud <CARGO_PKG_VERSION>`.
    let version_out =
        assert_success_stdout(&run_hud(data_dir.path(), &["--version"]), "hud --version");
    assert_eq!(
        version_out.trim(),
        format!("hud {}", env!("CARGO_PKG_VERSION"))
    );

    // 2. `hud next --json` verifies English `TaskHUD Quickstart` seed.
    let next_json_raw = assert_success_stdout(
        &run_hud(data_dir.path(), &["next", "--json"]),
        "hud next --json",
    );
    let seeded_project: Value =
        serde_json::from_str(&next_json_raw).expect("parse seeded `hud next --json`");
    assert_eq!(seeded_project["name"], "TaskHUD Quickstart");
    assert_eq!(seeded_project["status"], "active");
    assert_eq!(seeded_project["openTaskCount"], 2);
    assert_eq!(seeded_project["doneTaskCount"], 0);
    let original_first_task_id = seeded_project["nextAction"]["id"]
        .as_str()
        .expect("seeded nextAction id")
        .to_string();
    assert!(seeded_project["nextAction"]["title"]
        .as_str()
        .expect("seeded title")
        .contains("Next Action"));

    // 3. Add a task with multiline description, pin it as #3, verify `hud next` preview,
    //    and complete it with `hud done --json` verifying auto-promotion!
    let add_out = assert_success_stdout(
        &run_hud(
            data_dir.path(),
            &[
                "add",
                "S3.06 BE Task",
                "--desc",
                "POST /orders/confirm\nAudit ORD-01",
            ],
        ),
        "hud add with --desc",
    );
    assert!(add_out.contains("Added: S3.06 BE Task"));

    let pin_out = assert_success_stdout(&run_hud(data_dir.path(), &["pin", "3"]), "hud pin 3");
    assert!(pin_out.contains("Pinned: [Pinned] S3.06 BE Task"));

    let next_human = assert_success_stdout(&run_hud(data_dir.path(), &["next"]), "hud next");
    assert!(next_human.contains("[Pinned] S3.06 BE Task"));
    assert!(
        next_human.contains("         POST /orders/confirm..."),
        "Expected indented description preview in `hud next` output:\n{next_human}"
    );

    let done_json_raw = assert_success_stdout(
        &run_hud(data_dir.path(), &["done", "--json"]),
        "hud done --json",
    );
    let done_payload: Value =
        serde_json::from_str(&done_json_raw).expect("parse `hud done --json`");
    assert_eq!(done_payload["completedTask"]["title"], "S3.06 BE Task");
    assert_eq!(
        done_payload["completedTask"]["description"],
        "POST /orders/confirm\nAudit ORD-01"
    );
    assert_eq!(done_payload["previousWasPinned"], true);
    assert_eq!(done_payload["project"]["openTaskCount"], 2);
    assert_eq!(done_payload["project"]["doneTaskCount"], 1);
    assert_eq!(
        done_payload["project"]["nextAction"]["id"],
        original_first_task_id
    );

    // 4. `hud ctx "src/orders.rs:88 — ready"` -> `hud ctx` reads it back cleanly.
    let ctx_set_out = assert_success_stdout(
        &run_hud(data_dir.path(), &["ctx", "src/orders.rs:88 — ready"]),
        "hud ctx update",
    );
    assert!(ctx_set_out.contains("src/orders.rs:88 — ready"));

    let ctx_read_out = assert_success_stdout(&run_hud(data_dir.path(), &["ctx"]), "hud ctx read");
    assert_eq!(ctx_read_out.trim(), "src/orders.rs:88 — ready");
}

#[test]
fn cli_binary_export_import_json_and_markdown_into_fresh_data_dirs_e2e() {
    let src_dir = TempDirGuard::new("export_src");
    let artifact_dir = TempDirGuard::new("export_artifacts");
    let dst_json_dir = TempDirGuard::new("import_json_dst");
    let dst_md_dir = TempDirGuard::new("import_md_dst");

    let json_file = artifact_dir.path().join("snapshot.json");
    let json_file_str = json_file.to_string_lossy().into_owned();
    let md_folder = artifact_dir.path().join("vault_md");
    let md_folder_str = md_folder.to_string_lossy().into_owned();

    // Populate source database via live `hud` binary commands.
    let initial_next = assert_success_stdout(
        &run_hud(src_dir.path(), &["next", "--json"]),
        "seed source db",
    );
    let initial_val: Value = serde_json::from_str(&initial_next).expect("parse initial next");
    let src_project_id = initial_val["id"]
        .as_str()
        .expect("source project id")
        .to_string();

    assert_success_stdout(
        &run_hud(
            src_dir.path(),
            &[
                "add",
                "S3.06 受注 BE: 受注登録",
                "--desc",
                "POST /orders/confirm\nKiểm tra trạng thái 受注\nAudit ORD-01",
            ],
        ),
        "add unicode multiline task",
    );
    assert_success_stdout(
        &run_hud(src_dir.path(), &["pin", "3"]),
        "pin unicode multiline task",
    );
    assert_success_stdout(
        &run_hud(
            src_dir.path(),
            &["ctx", "src/orders.rs:88 — verified unicode context"],
        ),
        "set context note",
    );

    // Export both JSON and Markdown via the live binary.
    let export_json_out = assert_success_stdout(
        &run_hud(src_dir.path(), &["export", "json", &json_file_str]),
        "hud export json",
    );
    assert!(export_json_out.contains("Exported JSON:"));
    assert!(json_file.is_file());

    let export_md_out = assert_success_stdout(
        &run_hud(src_dir.path(), &["export", "md", &md_folder_str]),
        "hud export md",
    );
    assert!(export_md_out.contains("Exported Markdown:"));
    assert!(md_folder.is_dir());

    // Import JSON into a SECOND fresh isolated `TASKHUD_DATA_DIR` and verify 100% survival.
    let import_json_out = assert_success_stdout(
        &run_hud(dst_json_dir.path(), &["import", "json", &json_file_str]),
        "hud import json",
    );
    assert!(import_json_out.contains("Imported JSON:"));

    let dst_json_list_raw = assert_success_stdout(
        &run_hud(dst_json_dir.path(), &["list", "--json"]),
        "hud list --json after json import",
    );
    let dst_json_detail: Value =
        serde_json::from_str(&dst_json_list_raw).expect("parse json-imported detail");
    assert_eq!(dst_json_detail["project"]["id"], src_project_id);
    assert_eq!(
        dst_json_detail["project"]["contextNote"],
        "src/orders.rs:88 — verified unicode context"
    );
    assert_eq!(
        dst_json_detail["project"]["nextAction"]["title"],
        "S3.06 受注 BE: 受注登録"
    );
    assert_eq!(
        dst_json_detail["project"]["nextAction"]["description"],
        "POST /orders/confirm\nKiểm tra trạng thái 受注\nAudit ORD-01"
    );
    assert_eq!(dst_json_detail["project"]["openTaskCount"], 3);

    // Import Markdown into a THIRD fresh isolated `TASKHUD_DATA_DIR`, switch to the imported
    // project ID, and verify projects, tasks, and multiline descriptions survive 100% intact.
    let import_md_out = assert_success_stdout(
        &run_hud(dst_md_dir.path(), &["import", "md", &md_folder_str]),
        "hud import md",
    );
    assert!(import_md_out.contains("Imported Markdown:"));

    let switched_md_raw = assert_success_stdout(
        &run_hud(dst_md_dir.path(), &["switch", &src_project_id, "--json"]),
        "hud switch to markdown-imported project",
    );
    let dst_md_detail: Value =
        serde_json::from_str(&switched_md_raw).expect("parse md-imported detail");
    assert_eq!(dst_md_detail["project"]["id"], src_project_id);
    assert_eq!(
        dst_md_detail["project"]["contextNote"],
        "src/orders.rs:88 — verified unicode context"
    );
    assert_eq!(
        dst_md_detail["project"]["nextAction"]["title"],
        "S3.06 受注 BE: 受注登録"
    );
    assert_eq!(
        dst_md_detail["project"]["nextAction"]["description"],
        "POST /orders/confirm\nKiểm tra trạng thái 受注\nAudit ORD-01"
    );
    assert_eq!(dst_md_detail["project"]["openTaskCount"], 3);
}

#[test]
fn cli_binary_invalid_commands_and_missing_args_exit_with_code_2() {
    let data_dir = TempDirGuard::new("invalid_args");

    let cases: &[&[&str]] = &[
        &["nonexistent-cmd"],
        &["add"],
        &["add", "Missing desc value", "--desc"],
        &["pin"],
        &["export"],
        &["export", "json"],
        &["import", "md"],
        &["export", "yaml", "out.yaml"],
    ];

    for args in cases {
        let output = run_hud(data_dir.path(), args);
        assert_eq!(
            output.status.code(),
            Some(2),
            "Expected exit code 2 for `hud {}`, got {:?}\nstderr: {}",
            args.join(" "),
            output.status.code(),
            String::from_utf8_lossy(&output.stderr)
        );
        assert!(
            !output.stderr.is_empty(),
            "Expected diagnostic error message on stderr for `hud {}`",
            args.join(" ")
        );
    }
}

#[test]
fn cli_binary_flag_parsing_double_dash_min_prefix_and_structured_exit_codes_e2e() {
    let data_dir = TempDirGuard::new("hardening_flags_exit_codes");

    // 1. `hud add Fix -h flag` must create the task rather than printing help.
    let add_h_out = assert_success_stdout(
        &run_hud(data_dir.path(), &["add", "Fix", "-h", "flag", "--json"]),
        "hud add Fix -h flag",
    );
    let added: Value = serde_json::from_str(&add_h_out).expect("parse added task json");
    assert_eq!(added["title"], "Fix -h flag");

    // 2. `hud ctx "check -V"` must update context rather than printing version.
    assert_success_stdout(
        &run_hud(data_dir.path(), &["ctx", "check -V"]),
        "hud ctx check -V",
    );
    let ctx_read = assert_success_stdout(&run_hud(data_dir.path(), &["ctx"]), "hud ctx read");
    assert_eq!(ctx_read.trim(), "check -V");

    // 3. `hud ctx -- --clear` sets literal "--clear" instead of clearing the context note.
    assert_success_stdout(
        &run_hud(data_dir.path(), &["ctx", "--", "--clear"]),
        "hud ctx -- --clear",
    );
    let ctx_literal =
        assert_success_stdout(&run_hud(data_dir.path(), &["ctx"]), "hud ctx read literal");
    assert_eq!(ctx_literal.trim(), "--clear");

    // 4. `hud done a` (<4-char prefix) returns validation exit code 2 and emits JSON error on stdout.
    let short_prefix_out = run_hud(data_dir.path(), &["done", "a", "--json"]);
    assert_eq!(short_prefix_out.status.code(), Some(2));
    assert!(
        short_prefix_out.stderr.is_empty(),
        "stderr should stay empty when emitting JSON error to stdout"
    );
    let short_err_json: Value = serde_json::from_slice(&short_prefix_out.stdout)
        .expect("stdout should be structured JSON error in --json mode");
    assert_eq!(short_err_json["code"], "VALIDATION_ERROR");

    // 5. NotFound returns exit code 3 and emits JSON error on stdout in --json mode.
    let not_found_out = run_hud(data_dir.path(), &["switch", "no-such-project", "--json"]);
    assert_eq!(not_found_out.status.code(), Some(3));
    assert!(
        not_found_out.stderr.is_empty(),
        "stderr should stay empty when emitting JSON error to stdout"
    );
    let nf_err_json: Value = serde_json::from_slice(&not_found_out.stdout)
        .expect("stdout should be structured JSON error in --json mode");
    assert_eq!(nf_err_json["code"], "NOT_FOUND");

    // Non-JSON errors still write human-readable diagnostics to stderr.
    let missing_task_out = run_hud(data_dir.path(), &["done", "deadbeef"]);
    assert_eq!(missing_task_out.status.code(), Some(3));
    assert!(missing_task_out.stdout.is_empty());
    assert!(!missing_task_out.stderr.is_empty());

    // 6. Database / I/O error returns exit code 4 and emits JSON error on stdout in --json mode.
    let blocker_file = data_dir.path().join("not-a-directory");
    fs::write(&blocker_file, b"file").expect("create blocker file");
    let db_err_out = run_hud(&blocker_file.join("nested"), &["next", "--json"]);
    assert_eq!(db_err_out.status.code(), Some(4));
    assert!(db_err_out.stderr.is_empty());
    let db_err_json: Value = serde_json::from_slice(&db_err_out.stdout)
        .expect("stdout should contain DB_ERROR JSON in --json mode");
    assert_eq!(db_err_json["code"], "DB_ERROR");
}

#[test]
fn cli_binary_v1_6_bind_sub_list_subtasks_log_and_setup_agent_e2e() {
    let data_dir = TempDirGuard::new("v16_cli_e2e");
    let repo_dir = TempDirGuard::new("v16_fake_repo");

    // Seed DB & bind repo_dir to active project.
    assert_success_stdout(&run_hud(data_dir.path(), &["next"]), "seed db");
    let bind_out = assert_success_stdout(
        &run_hud(
            data_dir.path(),
            &["bind", &repo_dir.path().to_string_lossy()],
        ),
        "hud bind <path>",
    );
    assert!(bind_out.contains("Bound 'TaskHUD Quickstart'"));

    let show_out = assert_success_stdout(
        &run_hud(data_dir.path(), &["bind", "--show"]),
        "hud bind --show",
    );
    assert!(show_out.contains("Bound (TaskHUD Quickstart):"));

    // Add a root task and create a 1-level subtask under it.
    let added_json = assert_success_stdout(
        &run_hud(data_dir.path(), &["add", "Epic v1.6", "--json"]),
        "add root",
    );
    let added: Value = serde_json::from_str(&added_json).expect("parse added");
    let parent_id = added["id"].as_str().unwrap().to_string();
    let parent_prefix: String = parent_id.chars().take(6).collect();

    let sub_json = assert_success_stdout(
        &run_hud(
            data_dir.path(),
            &["sub", &parent_prefix, "Subtask alpha", "--json"],
        ),
        "hud sub create",
    );
    let sub: Value = serde_json::from_str(&sub_json).expect("parse sub");
    let sub_id = sub["id"].as_str().unwrap().to_string();
    assert_eq!(sub["parentTaskId"], parent_id);

    // `hud list --subtasks --cwd` run inside repo_dir resolves the bound project and prints subtasks.
    let list_cwd_output = Command::new(env!("CARGO_BIN_EXE_hud"))
        .env("TASKHUD_DATA_DIR", data_dir.path())
        .current_dir(repo_dir.path())
        .args(["list", "--subtasks", "--cwd"])
        .output()
        .expect("run hud list --subtasks --cwd");
    let list_cwd_stdout = assert_success_stdout(&list_cwd_output, "hud list --subtasks --cwd");
    assert!(list_cwd_stdout.contains("Epic v1.6"));
    assert!(list_cwd_stdout.contains("- [ ] Subtask alpha"));

    // Completing the sole subtask auto-completes parent `Epic v1.6`.
    let sub_prefix: String = sub_id.chars().take(6).collect();
    let done_json = assert_success_stdout(
        &run_hud(data_dir.path(), &["done", &sub_prefix, "--json"]),
        "hud done subtask",
    );
    let done_val: Value = serde_json::from_str(&done_json).expect("parse done");
    assert_eq!(done_val["autoCompletedParentId"], parent_id);

    // `hud list --subtasks --done` shows the completed root and subtask.
    let list_done = assert_success_stdout(
        &run_hud(data_dir.path(), &["list", "--subtasks", "--done"]),
        "hud list --subtasks --done",
    );
    assert!(list_done.contains("Done:"));
    assert!(list_done.contains("- [x] Epic v1.6"));
    assert!(list_done.contains("- [x] Subtask alpha"));

    // `hud log` appends and reads back activity logs.
    let log_add = assert_success_stdout(
        &run_hud(data_dir.path(), &["log", "Finished", "CLI", "tests"]),
        "hud log append",
    );
    assert!(log_add.contains("Finished CLI tests"));

    let log_list = assert_success_stdout(&run_hud(data_dir.path(), &["log"]), "hud log list");
    assert!(log_list.contains("Finished CLI tests"));
    assert!(log_list.contains("parent_auto_completed"));

    // `hud setup-agent <claude|codex|antigravity>` works for all 3 targets.
    for agent in ["claude", "codex", "antigravity"] {
        let out = assert_success_stdout(
            &run_hud(data_dir.path(), &["setup-agent", agent, "--json"]),
            "hud setup-agent",
        );
        let parsed: Value = serde_json::from_str(&out).expect("parse setup-agent json");
        assert_eq!(parsed["agent"], agent);
        assert_eq!(parsed["mcpCommand"], "taskhud-mcp");
    }

    // Invalid agent target returns exit code 2.
    let bad_agent = run_hud(data_dir.path(), &["setup-agent", "unknown-ide"]);
    assert_eq!(bad_agent.status.code(), Some(2));
}
