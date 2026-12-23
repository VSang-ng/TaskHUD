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
