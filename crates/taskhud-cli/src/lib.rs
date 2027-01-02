use std::collections::HashMap;
use std::path::Path;

use serde_json::json;
use taskhud_core::db::{activity_repo, projects_repo, settings_repo, tasks_repo};
use taskhud_core::error::AppError;
use taskhud_core::models::dto::{ProjectDetailDto, ProjectSummaryDto, SyncReportDto, TaskDto};
use taskhud_core::rusqlite::Connection;
use taskhud_core::sync;

const CLI_VERSION: &str = env!("CARGO_PKG_VERSION");
const MIN_ID_PREFIX_LEN: usize = 4;

struct ParsedArgs<'a> {
    json: bool,
    help: bool,
    version: bool,
    positional: Vec<&'a str>,
    double_dash_idx: Option<usize>,
}

fn parse_args(args: &[String]) -> ParsedArgs<'_> {
    let mut json = false;
    let mut help = false;
    let mut version = false;
    let mut positional = Vec::with_capacity(args.len());
    let mut after_double_dash = false;
    let mut double_dash_idx = None;

    for raw in args {
        let arg = raw.as_str();
        if after_double_dash {
            positional.push(arg);
            continue;
        }
        match arg {
            "--" => {
                after_double_dash = true;
                double_dash_idx = Some(positional.len());
            }
            "--json" => {
                json = true;
            }
            "-h" | "--help" if positional.is_empty() => {
                help = true;
            }
            "-V" | "--version" if positional.is_empty() => {
                version = true;
            }
            _ => {
                positional.push(arg);
            }
        }
    }

    // Also allow `-h`/`--help`/`-V`/`--version` as the sole non-literal argument right after a subcommand
    // (e.g. `hud add --help`), while never intercepting them mid-sentence or after `--`.
    let non_literal_len = double_dash_idx.unwrap_or(positional.len());
    if !help && !version && positional.len() == 2 && non_literal_len == 2 {
        match positional[1] {
            "-h" | "--help" => help = true,
            "-V" | "--version" => version = true,
            _ => {}
        }
    }

    ParsedArgs {
        json,
        help,
        version,
        positional,
        double_dash_idx,
    }
}

/// Returns `true` if `--json` appears in the argument list prior to `--`.
pub fn wants_json(args: &[String]) -> bool {
    parse_args(args).json
}

fn is_help_command(parsed: &ParsedArgs<'_>) -> bool {
    parsed.help
        || (parsed.double_dash_idx != Some(0)
            && matches!(parsed.positional.first().copied(), Some("help")))
}

/// Handles `--help`, `-h`, `help`, `--version`, and `-V` without opening the database.
pub fn try_handle_meta_args(args: &[String]) -> Option<String> {
    let parsed = parse_args(args);
    if is_help_command(&parsed) {
        return Some(help_text());
    }
    if parsed.version {
        return Some(format!("hud {CLI_VERSION}"));
    }
    None
}

/// Pure, testable CLI command router operating on an existing SQLite connection.
pub fn run_with_conn(conn: &mut Connection, args: &[String]) -> Result<String, AppError> {
    let parsed = parse_args(args);

    if is_help_command(&parsed) {
        return Ok(help_text());
    }
    if parsed.version {
        return Ok(format!("hud {CLI_VERSION}"));
    }

    let (cmd, rest) = match parsed.positional.split_first() {
        Some((first, tail)) => (*first, tail),
        None => ("next", &[][..]),
    };

    let literal_start = parsed
        .double_dash_idx
        .map(|idx| idx.saturating_sub(1))
        .unwrap_or(rest.len());

    match cmd {
        "next" => cmd_next(conn, rest, parsed.json),
        "done" => cmd_done(conn, rest, parsed.json),
        "add" => cmd_add(conn, rest, literal_start, parsed.json),
        "switch" => cmd_switch(conn, rest, parsed.json),
        "ctx" => cmd_ctx(conn, rest, literal_start, parsed.json),
        "list" | "ls" => cmd_list(conn, rest, parsed.json),
        "pin" => cmd_pin(conn, rest, parsed.json),
        "bind" => cmd_bind(conn, rest, literal_start, parsed.json),
        "sub" => cmd_sub(conn, rest, literal_start, parsed.json),
        "log" => cmd_log(conn, rest, literal_start, parsed.json),
        "setup-agent" => cmd_setup_agent(rest, parsed.json),
        "export" => cmd_export(conn, rest, parsed.json),
        "import" => cmd_import(conn, rest, parsed.json),
        other => Err(AppError::ValidationError(format!(
            "Unknown command '{other}'. Run `hud --help` for usage."
        ))),
    }
}

fn help_text() -> String {
    [
        format!("TaskHUD Companion CLI (hud {CLI_VERSION})"),
        String::new(),
        "USAGE:".to_string(),
        "  hud [COMMAND] [ARGS] [--json]".to_string(),
        String::new(),
        "COMMANDS:".to_string(),
        "  next                         Show active project, Next Action, and Context Note (default)"
            .to_string(),
        "  done [task_id_prefix]        Complete current Next Action or matching open task (min 4-char prefix)"
            .to_string(),
        "  add <title...> [--desc <text>] Add a new open task to the active project (alias: -d)"
            .to_string(),
        "  switch [name_or_id]          List projects or switch the active project".to_string(),
        "  ctx [note... | --clear]      Show, update, or clear the active project's Context Note"
            .to_string(),
        "  list [--subtasks] [--done] [--cwd] List tasks in the active or cwd-bound project".to_string(),
        "  pin <task_id_prefix|index>   Pin an open root task (by 1-based index or 4+ char ID prefix) as Next Action"
            .to_string(),
        "  bind [path | --clear | --show] Bind, inspect, or clear workspace_path on the active project"
            .to_string(),
        "  sub <parent_id> <title...>   Create a 1-level subtask (or `hud sub list <parent_id>`)"
            .to_string(),
        "  log [summary...] [--limit N] Show or append activity_logs for the target project"
            .to_string(),
        "  setup-agent <claude|codex|antigravity> Print MCP setup snippet & workflow for AI IDEs"
            .to_string(),
        "  export json <file_path>      Export full database snapshot to a JSON file".to_string(),
        "  import json <file_path>      Import a JSON backup snapshot file into the database"
            .to_string(),
        "  export md <dir_path>         Export all projects as Markdown files (alias: markdown)"
            .to_string(),
        "  import md <dir_path>         Import TaskHUD Markdown files from a folder (alias: markdown)"
            .to_string(),
        String::new(),
        "OPTIONS:".to_string(),
        "  --json                       Output structured JSON for scripting".to_string(),
        "  --                           End flag parsing; treat remaining arguments literally"
            .to_string(),
        "  -h, --help                   Show this help message".to_string(),
        "  -V, --version                Show CLI version".to_string(),
        String::new(),
        "EXIT CODES:".to_string(),
        "  0                            Success".to_string(),
        "  2                            Validation or argument error".to_string(),
        "  3                            Requested project or task not found".to_string(),
        "  4                            Database, I/O, or unexpected error".to_string(),
    ]
    .join("\n")
}

fn format_json_result(result: serde_json::Result<String>) -> Result<String, AppError> {
    result.map_err(|e| AppError::DbError(format!("Failed to serialize JSON output: {e}")))
}

fn short_id(id: &str) -> String {
    id.chars().take(8).collect()
}

fn next_action_badge(task: &TaskDto) -> &'static str {
    if task.is_pinned_next {
        "[Pinned]"
    } else {
        "[Auto #1]"
    }
}

fn resolve_active_project(conn: &Connection) -> Result<ProjectSummaryDto, AppError> {
    let settings = settings_repo::get_all_settings(conn)?;
    if let Some(active_id) = settings.active_project_id.as_deref() {
        match projects_repo::get_project_summary(conn, active_id) {
            Ok(project) => return Ok(project),
            Err(AppError::NotFound(_)) => {}
            Err(err) => return Err(err),
        }
    }

    let projects = projects_repo::list_project_summaries(conn)?;
    projects.into_iter().next().ok_or_else(|| {
        AppError::NotFound("No projects found. Create a project in TaskHUD first.".to_string())
    })
}

fn format_description_preview(description: &str) -> Option<String> {
    let mut non_empty_lines = description
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty());
    let first = non_empty_lines.next()?;
    let has_more_lines = non_empty_lines.next().is_some();

    const MAX_PREVIEW_CHARS: usize = 96;
    if first.chars().count() > MAX_PREVIEW_CHARS {
        let truncated: String = first.chars().take(MAX_PREVIEW_CHARS - 3).collect();
        Some(format!("{truncated}..."))
    } else if has_more_lines {
        Some(format!("{first}..."))
    } else {
        Some(first.to_string())
    }
}

fn format_project_next(project: &ProjectSummaryDto) -> String {
    let mut lines = Vec::with_capacity(5);
    lines.push(format!(
        "Project: {} [{}]",
        project.name,
        project.status.as_str()
    ));

    match &project.next_action {
        Some(task) => {
            lines.push(format!(
                "Next:    {} {} [{}]",
                next_action_badge(task),
                task.title,
                short_id(&task.id)
            ));
            if let Some(preview) = format_description_preview(&task.description) {
                lines.push(format!("         {preview}"));
            }
        }
        None => {
            lines.push("Next:    (none - all tasks completed)".to_string());
        }
    }

    if !project.context_note.trim().is_empty() {
        lines.push(format!("Context: {}", project.context_note));
    }

    lines.push(format!(
        "Tasks:   {} open, {} done",
        project.open_task_count, project.done_task_count
    ));

    lines.join("\n")
}

fn cmd_next(conn: &Connection, rest: &[&str], json_mode: bool) -> Result<String, AppError> {
    if !rest.is_empty() {
        return Err(AppError::ValidationError(
            "Unexpected arguments for `next`. Usage: hud next [--json]".to_string(),
        ));
    }

    let project = resolve_active_project(conn)?;
    if json_mode {
        return format_json_result(serde_json::to_string_pretty(&project));
    }

    Ok(format_project_next(&project))
}

fn cmd_done(conn: &mut Connection, rest: &[&str], json_mode: bool) -> Result<String, AppError> {
    if rest.len() > 1 {
        return Err(AppError::ValidationError(
            "Too many arguments for `done`. Usage: hud done [task_id_prefix] [--json]".to_string(),
        ));
    }

    let project = resolve_active_project(conn)?;

    let target_task = if let Some(raw_query) = rest.first() {
        let query = raw_query.trim();
        if query.is_empty() {
            return Err(AppError::ValidationError(
                "Task ID prefix cannot be empty. Usage: hud done [task_id_prefix] [--json]"
                    .to_string(),
            ));
        }
        let all_tasks = tasks_repo::list_tasks_for_project(conn, &project.id)?;
        resolve_open_task_by_id(&all_tasks, query, &project.name)?
    } else {
        project.next_action.clone().ok_or_else(|| {
            AppError::NotFound(format!(
                "No open tasks to complete in project '{}'",
                project.name
            ))
        })?
    };

    let update =
        tasks_repo::toggle_task_done_with_source(conn, &target_task.id, true, false, Some("cli"))?;
    let completed_task = update
        .tasks
        .iter()
        .find(|t| t.id == target_task.id)
        .cloned()
        .unwrap_or(target_task);

    if json_mode {
        let payload = json!({
            "completedTask": completed_task,
            "project": update.project,
            "previousWasPinned": update.previous_was_pinned,
            "autoCompletedParentId": update.auto_completed_parent_id,
            "parentPreviousWasPinned": update.parent_previous_was_pinned,
        });
        return format_json_result(serde_json::to_string_pretty(&payload));
    }

    let mut lines = Vec::with_capacity(4);
    lines.push(format!(
        "Done:  {} [{}]",
        completed_task.title,
        short_id(&completed_task.id)
    ));
    if let Some(ref parent_id) = update.auto_completed_parent_id {
        let parent_title = update
            .tasks
            .iter()
            .find(|t| t.id == *parent_id)
            .map(|t| t.title.as_str())
            .unwrap_or("parent");
        lines.push(format!(
            "Auto-completed parent: {} [{}]",
            parent_title,
            short_id(parent_id)
        ));
    }

    match &update.project.next_action {
        Some(next) => {
            lines.push(format!(
                "Next:  {} {} [{}]",
                next_action_badge(next),
                next.title,
                short_id(&next.id)
            ));
        }
        None => {
            lines.push("All tasks completed!".to_string());
        }
    }

    lines.push(format!(
        "Tasks: {} open, {} done",
        update.project.open_task_count, update.project.done_task_count
    ));

    Ok(lines.join("\n"))
}

fn resolve_open_task_by_id(
    all_tasks: &[TaskDto],
    query: &str,
    project_name: &str,
) -> Result<TaskDto, AppError> {
    let query_lower = query.to_ascii_lowercase();
    let open_tasks: Vec<&TaskDto> = all_tasks.iter().filter(|t| !t.is_done).collect();

    if let Some(exact) = open_tasks.iter().find(|t| t.id.eq_ignore_ascii_case(query)) {
        return Ok((*exact).clone());
    }

    if query.chars().count() < MIN_ID_PREFIX_LEN {
        return Err(AppError::ValidationError(format!(
            "Task ID prefix '{query}' is too short; provide at least {MIN_ID_PREFIX_LEN} characters (or the full task ID)."
        )));
    }

    let prefix_matches: Vec<&TaskDto> = open_tasks
        .iter()
        .copied()
        .filter(|t| t.id.to_ascii_lowercase().starts_with(&query_lower))
        .collect();

    match prefix_matches.len() {
        1 => Ok(prefix_matches[0].clone()),
        n if n > 1 => Err(AppError::ValidationError(format!(
            "Ambiguous task ID prefix '{query}' matches {n} open tasks in project '{project_name}'"
        ))),
        _ => {
            let already_done = all_tasks.iter().any(|t| {
                t.is_done
                    && (t.id.eq_ignore_ascii_case(query)
                        || t.id.to_ascii_lowercase().starts_with(&query_lower))
            });
            if already_done {
                Err(AppError::ValidationError(format!(
                    "Task matching '{query}' is already completed"
                )))
            } else {
                Err(AppError::NotFound(format!(
                    "No open task matching ID '{query}' in project '{project_name}'"
                )))
            }
        }
    }
}

fn cmd_add(
    conn: &mut Connection,
    rest: &[&str],
    literal_start: usize,
    json_mode: bool,
) -> Result<String, AppError> {
    let mut title_parts: Vec<&str> = Vec::with_capacity(rest.len());
    let mut description: Option<&str> = None;
    let mut idx = 0;

    while idx < rest.len() {
        let token = rest[idx];
        if idx < literal_start {
            if token == "--desc" || token == "-d" {
                if description.is_some() {
                    return Err(AppError::ValidationError(
                        "Duplicate `--desc` option. Usage: hud add <title...> [--desc <text>] [--json]"
                            .to_string(),
                    ));
                }
                let Some(&value) = rest.get(idx + 1) else {
                    return Err(AppError::ValidationError(
                        "Missing value for `--desc`. Usage: hud add <title...> [--desc <text>] [--json]"
                            .to_string(),
                    ));
                };
                description = Some(value);
                idx += 2;
                continue;
            }
            if let Some(value) = token
                .strip_prefix("--desc=")
                .or_else(|| token.strip_prefix("-d="))
            {
                if description.is_some() {
                    return Err(AppError::ValidationError(
                        "Duplicate `--desc` option. Usage: hud add <title...> [--desc <text>] [--json]"
                            .to_string(),
                    ));
                }
                description = Some(value);
                idx += 1;
                continue;
            }
        }
        title_parts.push(token);
        idx += 1;
    }

    let title = title_parts.join(" ");
    if title.trim().is_empty() {
        return Err(AppError::ValidationError(
            "Task title cannot be empty. Usage: hud add <title...> [--desc <text>] [--json]"
                .to_string(),
        ));
    }

    let project = resolve_active_project(conn)?;
    let created = tasks_repo::create_task_with_description(
        conn,
        &project.id,
        &title,
        description.unwrap_or(""),
    )?;

    if json_mode {
        return format_json_result(serde_json::to_string_pretty(&created));
    }

    Ok(format!(
        "Added: {} [{}] (project: {})",
        created.title,
        short_id(&created.id),
        project.name
    ))
}

fn cmd_switch(conn: &mut Connection, rest: &[&str], json_mode: bool) -> Result<String, AppError> {
    let projects = projects_repo::list_project_summaries(conn)?;
    let active_id = settings_repo::get_all_settings(conn)?.active_project_id;

    if rest.is_empty() {
        if json_mode {
            let payload = json!({
                "activeProjectId": active_id,
                "projects": projects,
            });
            return format_json_result(serde_json::to_string_pretty(&payload));
        }

        if projects.is_empty() {
            return Ok("No projects found.".to_string());
        }

        let mut lines = Vec::with_capacity(projects.len());
        for project in &projects {
            let marker = if active_id.as_deref() == Some(project.id.as_str()) {
                "*"
            } else {
                " "
            };
            lines.push(format!(
                "{marker} {} [{}] ({} open, {} done) [{}]",
                project.name,
                project.status.as_str(),
                project.open_task_count,
                project.done_task_count,
                short_id(&project.id)
            ));
        }
        return Ok(lines.join("\n"));
    }

    let query = rest.join(" ");
    let trimmed = query.trim();
    if trimmed.is_empty() {
        return Err(AppError::ValidationError(
            "Project name or ID cannot be empty. Usage: hud switch [name_or_id] [--json]"
                .to_string(),
        ));
    }

    let matched = resolve_project_by_query(&projects, trimmed)?;
    let detail = projects_repo::set_active_project(conn, &matched.id)?;

    if json_mode {
        return format_json_result(serde_json::to_string_pretty(&detail));
    }

    let mut lines = Vec::with_capacity(4);
    lines.push(format!(
        "Switched: {} [{}]",
        detail.project.name,
        detail.project.status.as_str()
    ));

    match &detail.project.next_action {
        Some(task) => {
            lines.push(format!(
                "Next:     {} {} [{}]",
                next_action_badge(task),
                task.title,
                short_id(&task.id)
            ));
        }
        None => {
            lines.push("Next:     (none - all tasks completed)".to_string());
        }
    }

    if !detail.project.context_note.trim().is_empty() {
        lines.push(format!("Context:  {}", detail.project.context_note));
    }

    lines.push(format!(
        "Tasks:    {} open, {} done",
        detail.project.open_task_count, detail.project.done_task_count
    ));

    Ok(lines.join("\n"))
}

fn resolve_project_by_query<'a>(
    projects: &'a [ProjectSummaryDto],
    query: &str,
) -> Result<&'a ProjectSummaryDto, AppError> {
    let query_lower = query.to_lowercase();

    if let Some(exact_id) = projects.iter().find(|p| p.id.eq_ignore_ascii_case(query)) {
        return Ok(exact_id);
    }

    let exact_name_matches: Vec<&ProjectSummaryDto> = projects
        .iter()
        .filter(|p| p.name.to_lowercase() == query_lower)
        .collect();
    if exact_name_matches.len() == 1 {
        return Ok(exact_name_matches[0]);
    }
    if exact_name_matches.len() > 1 {
        let names: Vec<&str> = exact_name_matches.iter().map(|p| p.name.as_str()).collect();
        return Err(AppError::ValidationError(format!(
            "Ambiguous project '{query}' matches multiple projects: {}",
            names.join(", ")
        )));
    }

    let allow_id_prefix = query.chars().count() >= MIN_ID_PREFIX_LEN;
    let fuzzy_matches: Vec<&ProjectSummaryDto> = projects
        .iter()
        .filter(|p| {
            p.name.to_lowercase().contains(&query_lower)
                || (allow_id_prefix && p.id.to_ascii_lowercase().starts_with(&query_lower))
        })
        .collect();

    match fuzzy_matches.len() {
        1 => Ok(fuzzy_matches[0]),
        n if n > 1 => {
            let names: Vec<&str> = fuzzy_matches.iter().map(|p| p.name.as_str()).collect();
            Err(AppError::ValidationError(format!(
                "Ambiguous project '{query}' matches {n} projects: {}",
                names.join(", ")
            )))
        }
        _ => Err(AppError::NotFound(format!("Project '{query}' not found"))),
    }
}

fn cmd_ctx(
    conn: &mut Connection,
    rest: &[&str],
    literal_start: usize,
    json_mode: bool,
) -> Result<String, AppError> {
    let project = resolve_active_project(conn)?;

    if rest.is_empty() {
        if json_mode {
            return format_json_result(serde_json::to_string_pretty(&project));
        }
        if project.context_note.trim().is_empty() {
            return Ok(format!("Context ({}): (empty)", project.name));
        }
        return Ok(project.context_note);
    }

    if literal_start > 0 && rest.first().copied() == Some("--clear") {
        if rest.len() > 1 {
            return Err(AppError::ValidationError(
                "Unexpected arguments after `--clear`. Usage: hud ctx --clear [--json]".to_string(),
            ));
        }
        let updated = projects_repo::update_project_context(conn, &project.id, "")?;
        if json_mode {
            return format_json_result(serde_json::to_string_pretty(&updated));
        }
        return Ok(format!("Context cleared ({})", updated.name));
    }

    let note = rest.join(" ");
    let updated = projects_repo::update_project_context(conn, &project.id, &note)?;
    if json_mode {
        return format_json_result(serde_json::to_string_pretty(&updated));
    }

    Ok(format!(
        "Context updated ({}): {}",
        updated.name, updated.context_note
    ))
}

fn resolve_project_for_cwd(conn: &Connection) -> Result<ProjectSummaryDto, AppError> {
    let cwd = std::env::current_dir()
        .map_err(|e| AppError::DbError(format!("Failed to read current working directory: {e}")))?;
    let cwd_str = cwd.to_string_lossy().into_owned();
    projects_repo::find_project_by_workspace_path(conn, &cwd_str)?.ok_or_else(|| {
        AppError::NotFound(format!(
            "No project is bound to current directory '{cwd_str}'. Run `hud bind` to bind the active project."
        ))
    })
}

fn cmd_list(conn: &Connection, rest: &[&str], json_mode: bool) -> Result<String, AppError> {
    let mut show_subtasks = false;
    let mut include_done = false;
    let mut use_cwd = false;

    for &arg in rest {
        match arg {
            "--subtasks" | "-s" => show_subtasks = true,
            "--done" => include_done = true,
            "--cwd" => use_cwd = true,
            other => {
                return Err(AppError::ValidationError(format!(
                    "Unexpected argument '{other}' for `list`. Usage: hud list [--subtasks] [--done] [--cwd] [--json]"
                )));
            }
        }
    }

    let project = if use_cwd {
        resolve_project_for_cwd(conn)?
    } else {
        resolve_active_project(conn)?
    };
    let tasks = tasks_repo::list_tasks_for_project(conn, &project.id)?;

    if json_mode {
        let filtered_tasks: Vec<TaskDto> = if include_done {
            tasks
        } else {
            tasks.into_iter().filter(|t| !t.is_done).collect()
        };
        let detail = ProjectDetailDto {
            project,
            tasks: filtered_tasks,
        };
        return format_json_result(serde_json::to_string_pretty(&detail));
    }

    let mut children_by_parent: HashMap<&str, Vec<&TaskDto>> = HashMap::new();
    for task in &tasks {
        if let Some(pid) = task.parent_task_id.as_deref() {
            children_by_parent.entry(pid).or_default().push(task);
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

    let open_roots: Vec<&TaskDto> = tasks
        .iter()
        .filter(|t| !t.is_done && t.parent_task_id.is_none())
        .collect();
    let done_roots: Vec<&TaskDto> = tasks
        .iter()
        .filter(|t| t.is_done && t.parent_task_id.is_none())
        .collect();
    let next_id = project.next_action.as_ref().map(|t| t.id.as_str());

    let mut lines = Vec::with_capacity(open_roots.len() + 4);
    lines.push(format!(
        "{} [{}] ({} open, {} done)",
        project.name,
        project.status.as_str(),
        project.open_task_count,
        project.done_task_count
    ));

    if open_roots.is_empty() {
        lines.push("  (no open tasks)".to_string());
    } else {
        for (idx, task) in open_roots.iter().enumerate() {
            let num = idx + 1;
            if next_id == Some(task.id.as_str()) {
                lines.push(format!(
                    "  {num}. * {} {} [{}]",
                    next_action_badge(task),
                    task.title,
                    short_id(&task.id)
                ));
            } else {
                lines.push(format!(
                    "  {num}.   {} [{}]",
                    task.title,
                    short_id(&task.id)
                ));
            }
            if show_subtasks {
                if let Some(subs) = children_by_parent.get(task.id.as_str()) {
                    for sub in subs {
                        if sub.is_done && !include_done {
                            continue;
                        }
                        let mark = if sub.is_done { "x" } else { " " };
                        lines.push(format!(
                            "       - [{mark}] {} [{}]",
                            sub.title,
                            short_id(&sub.id)
                        ));
                    }
                }
            }
        }
    }

    if include_done && !done_roots.is_empty() {
        lines.push("Done:".to_string());
        for task in &done_roots {
            lines.push(format!("  - [x] {} [{}]", task.title, short_id(&task.id)));
            if show_subtasks {
                if let Some(subs) = children_by_parent.get(task.id.as_str()) {
                    for sub in subs {
                        let mark = if sub.is_done { "x" } else { " " };
                        lines.push(format!(
                            "      - [{mark}] {} [{}]",
                            sub.title,
                            short_id(&sub.id)
                        ));
                    }
                }
            }
        }
    }

    Ok(lines.join("\n"))
}

fn cmd_bind(
    conn: &mut Connection,
    rest: &[&str],
    literal_start: usize,
    json_mode: bool,
) -> Result<String, AppError> {
    let mut clear = false;
    let mut show_only = false;
    let mut project_query: Option<&str> = None;
    let mut path_parts: Vec<&str> = Vec::new();
    let mut idx = 0;

    while idx < rest.len() {
        let token = rest[idx];
        if idx < literal_start {
            match token {
                "--clear" => {
                    clear = true;
                    idx += 1;
                    continue;
                }
                "--show" => {
                    show_only = true;
                    idx += 1;
                    continue;
                }
                "--project" | "-p" => {
                    let Some(&val) = rest.get(idx + 1) else {
                        return Err(AppError::ValidationError(
                            "Missing value for `--project`. Usage: hud bind [path | --clear | --show] [--project <name_or_id>] [--json]".to_string(),
                        ));
                    };
                    project_query = Some(val);
                    idx += 2;
                    continue;
                }
                _ => {}
            }
        }
        path_parts.push(token);
        idx += 1;
    }

    if clear && show_only {
        return Err(AppError::ValidationError(
            "Cannot combine `--clear` and `--show`.".to_string(),
        ));
    }
    if (clear || show_only) && !path_parts.is_empty() {
        return Err(AppError::ValidationError(
            "Unexpected path argument with `--clear` or `--show`.".to_string(),
        ));
    }

    let project = match project_query {
        Some(q) => {
            let projects = projects_repo::list_project_summaries(conn)?;
            resolve_project_by_query(&projects, q)?.clone()
        }
        None => resolve_active_project(conn)?,
    };

    if show_only {
        if json_mode {
            return format_json_result(serde_json::to_string_pretty(&project));
        }
        return match project.workspace_path.as_deref() {
            Some(ws) => Ok(format!("Bound ({}): {ws}", project.name)),
            None => Ok(format!("Bound ({}): (none)", project.name)),
        };
    }

    if clear {
        let updated = projects_repo::set_project_workspace_path(conn, &project.id, None)?;
        if json_mode {
            return format_json_result(serde_json::to_string_pretty(&updated));
        }
        return Ok(format!("Unbound workspace from '{}'", updated.name));
    }

    let target_path = if path_parts.is_empty() {
        std::env::current_dir()
            .map_err(|e| AppError::DbError(format!("Failed to read current directory: {e}")))?
            .to_string_lossy()
            .into_owned()
    } else {
        path_parts.join(" ")
    };

    let updated = projects_repo::set_project_workspace_path(conn, &project.id, Some(&target_path))?;
    if json_mode {
        return format_json_result(serde_json::to_string_pretty(&updated));
    }
    Ok(format!(
        "Bound '{}' -> {}",
        updated.name,
        updated.workspace_path.as_deref().unwrap_or("")
    ))
}

fn resolve_root_task_by_id(
    all_tasks: &[TaskDto],
    query: &str,
    project_name: &str,
) -> Result<TaskDto, AppError> {
    let query_lower = query.to_ascii_lowercase();
    let roots: Vec<&TaskDto> = all_tasks
        .iter()
        .filter(|t| t.parent_task_id.is_none())
        .collect();

    if let Some(exact) = roots.iter().find(|t| t.id.eq_ignore_ascii_case(query)) {
        return Ok((*exact).clone());
    }
    if query.chars().count() < MIN_ID_PREFIX_LEN {
        return Err(AppError::ValidationError(format!(
            "Parent task ID prefix '{query}' is too short; provide at least {MIN_ID_PREFIX_LEN} characters."
        )));
    }
    let matches: Vec<&TaskDto> = roots
        .iter()
        .copied()
        .filter(|t| t.id.to_ascii_lowercase().starts_with(&query_lower))
        .collect();
    match matches.len() {
        1 => Ok(matches[0].clone()),
        n if n > 1 => Err(AppError::ValidationError(format!(
            "Ambiguous parent task ID prefix '{query}' matches {n} root tasks in project '{project_name}'"
        ))),
        _ => {
            if all_tasks.iter().any(|t| {
                t.parent_task_id.is_some()
                    && (t.id.eq_ignore_ascii_case(query)
                        || t.id.to_ascii_lowercase().starts_with(&query_lower))
            }) {
                Err(AppError::ValidationError(
                    "Maximum 1-level subtask depth exceeded: target task is already a subtask"
                        .to_string(),
                ))
            } else {
                Err(AppError::NotFound(format!(
                    "No root task matching ID '{query}' in project '{project_name}'"
                )))
            }
        }
    }
}

fn cmd_sub(
    conn: &mut Connection,
    rest: &[&str],
    literal_start: usize,
    json_mode: bool,
) -> Result<String, AppError> {
    let mut use_cwd = false;
    let mut description: Option<&str> = None;
    let mut positional: Vec<&str> = Vec::new();
    let mut idx = 0;

    while idx < rest.len() {
        let token = rest[idx];
        if idx < literal_start {
            if token == "--cwd" {
                use_cwd = true;
                idx += 1;
                continue;
            }
            if token == "--desc" || token == "-d" {
                let Some(&val) = rest.get(idx + 1) else {
                    return Err(AppError::ValidationError(
                        "Missing value for `--desc`. Usage: hud sub <parent_id> <title...> [--desc <text>] [--cwd] [--json]".to_string(),
                    ));
                };
                description = Some(val);
                idx += 2;
                continue;
            }
            if let Some(val) = token
                .strip_prefix("--desc=")
                .or_else(|| token.strip_prefix("-d="))
            {
                description = Some(val);
                idx += 1;
                continue;
            }
        }
        positional.push(token);
        idx += 1;
    }

    if positional.is_empty() {
        return Err(AppError::ValidationError(
            "Usage: hud sub <parent_id_prefix> <title...> [--desc <text>] [--cwd] [--json] | hud sub list <parent_id_prefix> [--cwd] [--json]".to_string(),
        ));
    }

    let project = if use_cwd {
        resolve_project_for_cwd(conn)?
    } else {
        resolve_active_project(conn)?
    };
    let all_tasks = tasks_repo::list_tasks_for_project(conn, &project.id)?;

    if positional[0] == "list" || positional[0] == "ls" {
        if positional.len() != 2 {
            return Err(AppError::ValidationError(
                "Usage: hud sub list <parent_id_prefix> [--cwd] [--json]".to_string(),
            ));
        }
        let parent = resolve_root_task_by_id(&all_tasks, positional[1], &project.name)?;
        let subs = tasks_repo::list_subtasks_for_parent(conn, &parent.id)?;
        if json_mode {
            return format_json_result(serde_json::to_string_pretty(&json!({
                "parentTask": parent,
                "subtasks": subs,
            })));
        }
        let mut lines = vec![format!("{} [{}]", parent.title, short_id(&parent.id))];
        if subs.is_empty() {
            lines.push("  (no subtasks)".to_string());
        } else {
            for sub in &subs {
                let mark = if sub.is_done { "x" } else { " " };
                lines.push(format!(
                    "  - [{mark}] {} [{}]",
                    sub.title,
                    short_id(&sub.id)
                ));
            }
        }
        return Ok(lines.join("\n"));
    }

    if positional.len() < 2 {
        return Err(AppError::ValidationError(
            "Subtask title cannot be empty. Usage: hud sub <parent_id_prefix> <title...> [--desc <text>] [--cwd] [--json]".to_string(),
        ));
    }

    let parent = resolve_root_task_by_id(&all_tasks, positional[0], &project.name)?;
    let title = positional[1..].join(" ");
    let created = tasks_repo::create_task_with_parent_options(
        conn,
        &project.id,
        &title,
        description,
        false,
        Some(&parent.id),
    )?;

    if json_mode {
        return format_json_result(serde_json::to_string_pretty(&created));
    }
    Ok(format!(
        "Added subtask: {} [{}] (parent: {} [{}])",
        created.title,
        short_id(&created.id),
        parent.title,
        short_id(&parent.id)
    ))
}

fn cmd_log(
    conn: &mut Connection,
    rest: &[&str],
    literal_start: usize,
    json_mode: bool,
) -> Result<String, AppError> {
    let mut use_cwd = false;
    let mut event_type: Option<&str> = None;
    let mut source: Option<&str> = None;
    let mut task_query: Option<&str> = None;
    let mut limit: usize = 20;
    let mut summary_parts: Vec<&str> = Vec::new();
    let mut idx = 0;

    while idx < rest.len() {
        let token = rest[idx];
        if idx < literal_start {
            match token {
                "--cwd" => {
                    use_cwd = true;
                    idx += 1;
                    continue;
                }
                "--type" | "-t" => {
                    let Some(&val) = rest.get(idx + 1) else {
                        return Err(AppError::ValidationError(
                            "Missing value for `--type`.".to_string(),
                        ));
                    };
                    event_type = Some(val);
                    idx += 2;
                    continue;
                }
                "--source" => {
                    let Some(&val) = rest.get(idx + 1) else {
                        return Err(AppError::ValidationError(
                            "Missing value for `--source`.".to_string(),
                        ));
                    };
                    source = Some(val);
                    idx += 2;
                    continue;
                }
                "--task" => {
                    let Some(&val) = rest.get(idx + 1) else {
                        return Err(AppError::ValidationError(
                            "Missing value for `--task`.".to_string(),
                        ));
                    };
                    task_query = Some(val);
                    idx += 2;
                    continue;
                }
                "--limit" | "-n" => {
                    let Some(&val) = rest.get(idx + 1) else {
                        return Err(AppError::ValidationError(
                            "Missing value for `--limit`.".to_string(),
                        ));
                    };
                    limit = val.parse::<usize>().map_err(|_| {
                        AppError::ValidationError(format!(
                            "Invalid `--limit` value '{val}'; expected positive integer"
                        ))
                    })?;
                    idx += 2;
                    continue;
                }
                _ => {}
            }
        }
        summary_parts.push(token);
        idx += 1;
    }

    let project = if use_cwd {
        resolve_project_for_cwd(conn)?
    } else {
        resolve_active_project(conn)?
    };

    if summary_parts.is_empty() {
        let logs = activity_repo::list_activity_logs(conn, &project.id, limit, event_type)?;
        let markdown = activity_repo::format_activity_markdown(&project.name, &logs);
        if json_mode {
            return format_json_result(serde_json::to_string_pretty(&json!({
                "project": project,
                "logs": logs,
                "markdown": markdown,
            })));
        }
        return Ok(markdown.trim_end().to_string());
    }

    let resolved_task_id = if let Some(tq) = task_query {
        let query = tq.trim();
        let all_tasks = tasks_repo::list_tasks_for_project(conn, &project.id)?;
        if let Some(exact) = all_tasks.iter().find(|t| t.id.eq_ignore_ascii_case(query)) {
            Some(exact.id.clone())
        } else if query.chars().count() < MIN_ID_PREFIX_LEN {
            return Err(AppError::ValidationError(format!(
                "Task ID prefix '{query}' is too short; provide at least {MIN_ID_PREFIX_LEN} characters (or the full task ID)."
            )));
        } else {
            let tq_lower = query.to_ascii_lowercase();
            let matched: Vec<&TaskDto> = all_tasks
                .iter()
                .filter(|t| t.id.to_ascii_lowercase().starts_with(&tq_lower))
                .collect();
            match matched.len() {
                1 => Some(matched[0].id.clone()),
                0 => {
                    return Err(AppError::NotFound(format!(
                        "No task matching ID '{query}' in project '{}'",
                        project.name
                    )));
                }
                n => {
                    return Err(AppError::ValidationError(format!(
                        "Ambiguous task ID prefix '{query}' matches {n} tasks"
                    )));
                }
            }
        }
    } else {
        None
    };

    let summary = summary_parts.join(" ");
    let entry = activity_repo::log_activity(
        conn,
        &project.id,
        resolved_task_id.as_deref(),
        event_type.unwrap_or("note"),
        source.unwrap_or("cli"),
        &summary,
    )?;

    if json_mode {
        return format_json_result(serde_json::to_string_pretty(&entry));
    }
    Ok(format!(
        "Logged [{}] ({}) in {}: {}",
        entry.event_type, entry.source, project.name, entry.summary
    ))
}

fn cmd_setup_agent(rest: &[&str], json_mode: bool) -> Result<String, AppError> {
    if rest.len() != 1 {
        return Err(AppError::ValidationError(
            "Usage: hud setup-agent <claude|codex|antigravity> [--json]".to_string(),
        ));
    }

    let target = rest[0].trim().to_ascii_lowercase();
    let (agent_name, config_path, snippet) = match target.as_str() {
        "claude" => (
            "Claude Code",
            "~/.claude.json (or project .mcp.json)",
            r#"{
  "mcpServers": {
    "taskhud": {
      "command": "taskhud-mcp",
      "args": []
    }
  }
}"#,
        ),
        "codex" => (
            "OpenAI Codex CLI",
            "~/.codex/config.toml",
            r#"[mcp_servers.taskhud]
command = "taskhud-mcp"
args = []"#,
        ),
        "antigravity" => (
            "Google Antigravity",
            "~/.gemini/antigravity/mcp_config.json",
            r#"{
  "mcpServers": {
    "taskhud": {
      "command": "taskhud-mcp",
      "args": []
    }
  }
}"#,
        ),
        other => {
            return Err(AppError::ValidationError(format!(
                "Unsupported agent '{other}'. Expected one of: claude, codex, antigravity."
            )));
        }
    };

    let workflow = "1. Call get_project_tasks(workspace_path) -> ensure_project/bind_project_workspace if unbound.\n2. Read contextNote, nextAction, openTasks (with subtasks), and recentLogs.\n3. Track work with break_down_task, add_task, update_task, complete_task.\n4. Checkpoint with log_activity and update_context before stopping.";

    if json_mode {
        return format_json_result(serde_json::to_string_pretty(&json!({
            "agent": target,
            "displayName": agent_name,
            "configPath": config_path,
            "mcpCommand": "taskhud-mcp",
            "configSnippet": snippet,
            "workflow": workflow,
        })));
    }

    Ok(format!(
        "TaskHUD MCP Setup — {agent_name}\nConfig file: {config_path}\n\n{snippet}\n\nRecommended 4-step workflow:\n{workflow}"
    ))
}

fn cmd_pin(conn: &mut Connection, rest: &[&str], json_mode: bool) -> Result<String, AppError> {
    if rest.len() != 1 {
        return Err(AppError::ValidationError(
            "Usage: hud pin <task_id_prefix|1-based-index> [--json]".to_string(),
        ));
    }

    let query = rest[0].trim();
    if query.is_empty() {
        return Err(AppError::ValidationError(
            "Task index or ID prefix cannot be empty. Usage: hud pin <task_id_prefix|index> [--json]"
                .to_string(),
        ));
    }

    let project = resolve_active_project(conn)?;
    let all_tasks = tasks_repo::list_tasks_for_project(conn, &project.id)?;
    let open_tasks: Vec<&TaskDto> = all_tasks.iter().filter(|t| !t.is_done).collect();

    if open_tasks.is_empty() {
        return Err(AppError::NotFound(format!(
            "No open tasks to pin in project '{}'",
            project.name
        )));
    }

    let target = resolve_pin_target(&all_tasks, &open_tasks, query, &project.name)?;
    let tasks = tasks_repo::pin_task_as_next(conn, &target.id)?;
    let updated_project = projects_repo::get_project_summary(conn, &project.id)?;

    if json_mode {
        let detail = ProjectDetailDto {
            project: updated_project,
            tasks,
        };
        return format_json_result(serde_json::to_string_pretty(&detail));
    }

    Ok(format!(
        "Pinned: [Pinned] {} [{}]",
        target.title,
        short_id(&target.id)
    ))
}

fn resolve_pin_target(
    all_tasks: &[TaskDto],
    open_tasks: &[&TaskDto],
    query: &str,
    project_name: &str,
) -> Result<TaskDto, AppError> {
    if let Some(exact) = open_tasks.iter().find(|t| t.id.eq_ignore_ascii_case(query)) {
        return Ok((*exact).clone());
    }

    if let Some(task) = query
        .parse::<usize>()
        .ok()
        .and_then(|idx| idx.checked_sub(1))
        .and_then(|zero_idx| open_tasks.get(zero_idx))
    {
        return Ok((*task).clone());
    }

    resolve_open_task_by_id(all_tasks, query, project_name)
}

#[derive(Clone, Copy)]
enum SyncFormat {
    Json,
    Markdown,
}

fn parse_sync_target<'a>(verb: &str, rest: &[&'a str]) -> Result<(SyncFormat, &'a str), AppError> {
    let Some((raw_format, tail)) = rest.split_first() else {
        return Err(AppError::ValidationError(format!(
            "Missing {verb} format and path. Usage: hud {verb} <json|md> <path> [--json]"
        )));
    };

    let format = match raw_format.trim().to_ascii_lowercase().as_str() {
        "json" => SyncFormat::Json,
        "md" | "markdown" => SyncFormat::Markdown,
        other => {
            return Err(AppError::ValidationError(format!(
                "Unknown {verb} format '{other}'. Expected 'json' or 'md' (alias: 'markdown'). Usage: hud {verb} <json|md> <path> [--json]"
            )));
        }
    };

    let (format_label, expected_arg) = match format {
        SyncFormat::Json => ("json", "<file_path>"),
        SyncFormat::Markdown => ("md", "<dir_path>"),
    };

    match tail {
        [] => Err(AppError::ValidationError(format!(
            "Missing target path. Usage: hud {verb} {format_label} {expected_arg} [--json]"
        ))),
        [raw_path] => {
            let path = (*raw_path).trim();
            if path.is_empty() {
                return Err(AppError::ValidationError(format!(
                    "Target path cannot be empty. Usage: hud {verb} {format_label} {expected_arg} [--json]"
                )));
            }
            Ok((format, path))
        }
        _ => Err(AppError::ValidationError(format!(
            "Too many arguments for `{verb} {format_label}`. Quote paths containing spaces. Usage: hud {verb} {format_label} {expected_arg} [--json]"
        ))),
    }
}

fn format_sync_report(action: &str, format: SyncFormat, report: &SyncReportDto) -> String {
    let format_name = match format {
        SyncFormat::Json => "JSON",
        SyncFormat::Markdown => "Markdown",
    };
    let direction = if action == "Exported" { "to" } else { "from" };
    let projects_count = report.projects_count;
    let tasks_count = report.tasks_count;
    let files_written = report.files_written;
    let path = &report.path;
    let projects_word = if projects_count == 1 {
        "project"
    } else {
        "projects"
    };
    let tasks_word = if tasks_count == 1 { "task" } else { "tasks" };
    let files_word = if files_written == 1 { "file" } else { "files" };

    format!(
        "{action} {format_name}: {projects_count} {projects_word}, {tasks_count} {tasks_word}, {files_written} {files_word} written ({direction} {path})"
    )
}

fn cmd_export(conn: &Connection, rest: &[&str], json_mode: bool) -> Result<String, AppError> {
    let (format, path_str) = parse_sync_target("export", rest)?;
    let path = Path::new(path_str);
    let report = match format {
        SyncFormat::Json => sync::export_json_to_file(conn, path)?,
        SyncFormat::Markdown => sync::export_markdown_folder(conn, path)?,
    };

    if json_mode {
        return format_json_result(serde_json::to_string_pretty(&report));
    }

    Ok(format_sync_report("Exported", format, &report))
}

fn cmd_import(conn: &mut Connection, rest: &[&str], json_mode: bool) -> Result<String, AppError> {
    let (format, path_str) = parse_sync_target("import", rest)?;
    let path = Path::new(path_str);
    let report = match format {
        SyncFormat::Json => sync::import_json_from_file(conn, path)?,
        SyncFormat::Markdown => sync::import_markdown_folder(conn, path)?,
    };

    if json_mode {
        return format_json_result(serde_json::to_string_pretty(&report));
    }

    Ok(format_sync_report("Imported", format, &report))
}

#[cfg(test)]
mod tests {
    use super::*;
    use taskhud_core::db::open_in_memory_database;

    fn setup_seeded_db() -> Connection {
        let mut conn = open_in_memory_database().expect("open in-memory db");
        projects_repo::seed_quickstart_if_empty(&mut conn).expect("seed quickstart");
        conn
    }

    fn args(items: &[&str]) -> Vec<String> {
        items.iter().map(|s| (*s).to_string()).collect()
    }

    #[test]
    fn next_and_bare_hud_print_active_project_and_json() {
        let mut conn = setup_seeded_db();

        let bare_out = run_with_conn(&mut conn, &args(&[])).expect("bare hud");
        let next_out = run_with_conn(&mut conn, &args(&["next"])).expect("hud next");
        assert_eq!(bare_out, next_out);
        assert!(next_out.contains("TaskHUD Quickstart"));
        assert!(next_out.contains("[Auto #1]"));
        assert!(next_out.contains("Context:"));
        assert!(next_out.contains("2 open, 0 done"));

        let json_out =
            run_with_conn(&mut conn, &args(&["next", "--json"])).expect("hud next --json");
        let parsed: ProjectSummaryDto = serde_json::from_str(&json_out).expect("parse next json");
        assert_eq!(parsed.name, "TaskHUD Quickstart");
        assert_eq!(parsed.open_task_count, 2);
        assert_eq!(parsed.done_task_count, 0);
        assert!(parsed.next_action.is_some());
    }

    #[test]
    fn add_creates_task_with_quoted_and_multiword_arguments() {
        let mut conn = setup_seeded_db();

        let out = run_with_conn(&mut conn, &args(&["add", "Ship", "companion", "CLI"]))
            .expect("multi-word add");
        assert!(out.contains("Added: Ship companion CLI"));
        assert!(out.contains("TaskHUD Quickstart"));

        let json_out = run_with_conn(
            &mut conn,
            &args(&["add", "--json", "--", "Support --json flag"]),
        )
        .expect("quoted add with --json and --");
        let created: TaskDto = serde_json::from_str(&json_out).expect("parse created task");
        assert_eq!(created.title, "Support --json flag");
        assert!(!created.is_done);

        let err = run_with_conn(&mut conn, &args(&["add"]));
        assert!(matches!(err, Err(AppError::ValidationError(_))));
    }

    #[test]
    fn add_supports_desc_flag_and_next_prints_compact_description_preview() {
        let mut conn = setup_seeded_db();

        let created_json = run_with_conn(
            &mut conn,
            &args(&[
                "add",
                "Investigate",
                "WAL",
                "lock",
                "--desc",
                "Check busy_timeout in db/mod.rs\nSecond line details",
                "--json",
            ]),
        )
        .expect("add with --desc");
        let created: TaskDto = serde_json::from_str(&created_json).expect("parse created");
        assert_eq!(created.title, "Investigate WAL lock");
        assert_eq!(
            created.description,
            "Check busy_timeout in db/mod.rs\nSecond line details"
        );

        // Pin the task with description and verify `hud next` renders compact indented preview.
        let prefix: String = created.id.chars().take(8).collect();
        run_with_conn(&mut conn, &args(&["pin", &prefix])).expect("pin task");
        let next_out = run_with_conn(&mut conn, &args(&["next"])).expect("next output");
        assert!(next_out.contains("Investigate WAL lock"));
        assert!(next_out.contains("         Check busy_timeout in db/mod.rs..."));

        // Short `-d` alias and `--desc=` syntax work cleanly.
        let short_json = run_with_conn(
            &mut conn,
            &args(&["add", "-d", "Short flag note", "Short task", "--json"]),
        )
        .expect("add with -d");
        let short_task: TaskDto = serde_json::from_str(&short_json).expect("parse short task");
        assert_eq!(short_task.title, "Short task");
        assert_eq!(short_task.description, "Short flag note");

        let eq_json = run_with_conn(
            &mut conn,
            &args(&["add", "--desc=Inline note", "Inline task", "--json"]),
        )
        .expect("add with --desc=");
        let eq_task: TaskDto = serde_json::from_str(&eq_json).expect("parse inline task");
        assert_eq!(eq_task.title, "Inline task");
        assert_eq!(eq_task.description, "Inline note");

        // Missing value for `--desc` returns ValidationError.
        assert!(matches!(
            run_with_conn(&mut conn, &args(&["add", "No value", "--desc"])),
            Err(AppError::ValidationError(_))
        ));

        // `--` stops `--desc` parsing so titles can literally include `--desc`.
        let literal_json = run_with_conn(
            &mut conn,
            &args(&["add", "--json", "--", "Document", "--desc", "option"]),
        )
        .expect("literal --desc after --");
        let literal_task: TaskDto = serde_json::from_str(&literal_json).expect("parse literal");
        assert_eq!(literal_task.title, "Document --desc option");
        assert_eq!(literal_task.description, "");
    }

    #[test]
    fn done_auto_promotes_next_action_and_supports_id_prefix() {
        let mut conn = setup_seeded_db();

        let added_json = run_with_conn(&mut conn, &args(&["add", "Third task", "--json"]))
            .expect("add third task");
        let third: TaskDto = serde_json::from_str(&added_json).expect("parse third task");
        let third_prefix: String = third.id.chars().take(8).collect();

        // Complete task #3 specifically by ID prefix.
        let done_specific =
            run_with_conn(&mut conn, &args(&["done", &third_prefix])).expect("done by id prefix");
        assert!(done_specific.contains("Done:  Third task"));
        assert!(done_specific.contains("2 open, 1 done"));

        // Complete current Next Action (#1) -> auto-promotes #2.
        let done_next_json =
            run_with_conn(&mut conn, &args(&["done", "--json"])).expect("done next json");
        let val: serde_json::Value =
            serde_json::from_str(&done_next_json).expect("parse done json");
        assert_eq!(val["project"]["openTaskCount"], 1);
        assert_eq!(val["project"]["doneTaskCount"], 2);
        assert!(val["project"]["nextAction"].is_object());

        // Complete last remaining open task (#2) -> "All tasks completed!".
        let done_last = run_with_conn(&mut conn, &args(&["done"])).expect("done last");
        assert!(done_last.contains("All tasks completed!"));
        assert!(done_last.contains("0 open, 3 done"));

        // Completing when no open tasks remain returns NotFound.
        let err = run_with_conn(&mut conn, &args(&["done"]));
        assert!(matches!(err, Err(AppError::NotFound(_))));
    }

    #[test]
    fn switch_lists_switches_and_rejects_ambiguous_or_missing_projects() {
        let mut conn = setup_seeded_db();
        let backend = projects_repo::create_project(&mut conn, "Backend API", "#F59E0B")
            .expect("create Backend API");
        projects_repo::create_project(&mut conn, "Backend Worker", "#38BDF8")
            .expect("create Backend Worker");
        tasks_repo::create_task(&mut conn, &backend.id, "Implement WAL sync")
            .expect("add backend task");

        // List projects without args marks active project with '*'.
        let list_out = run_with_conn(&mut conn, &args(&["switch"])).expect("list projects");
        assert!(list_out.contains("* TaskHUD Quickstart [active]"));
        assert!(list_out.contains("  Backend API [active]"));
        assert!(list_out.contains("  Backend Worker [active]"));

        // Ambiguous substring match returns ValidationError.
        let ambig = run_with_conn(&mut conn, &args(&["switch", "backend"]));
        assert!(matches!(ambig, Err(AppError::ValidationError(_))));

        // Unknown project returns NotFound.
        let missing = run_with_conn(&mut conn, &args(&["switch", "nonexistent"]));
        assert!(matches!(missing, Err(AppError::NotFound(_))));

        // Case-insensitive substring switch works and shows new Next Action.
        let switched = run_with_conn(&mut conn, &args(&["switch", "api"])).expect("switch api");
        assert!(switched.contains("Switched: Backend API [active]"));
        assert!(switched.contains("[Auto #1] Implement WAL sync"));

        // JSON mode returns ProjectDetailDto.
        let switched_json = run_with_conn(&mut conn, &args(&["switch", "quickstart", "--json"]))
            .expect("switch quickstart json");
        let detail: ProjectDetailDto =
            serde_json::from_str(&switched_json).expect("parse switch json");
        assert_eq!(detail.project.name, "TaskHUD Quickstart");
        assert_eq!(detail.tasks.len(), 2);
    }

    #[test]
    fn ctx_reads_updates_and_clears_context_note() {
        let mut conn = setup_seeded_db();

        let initial = run_with_conn(&mut conn, &args(&["ctx"])).expect("read initial ctx");
        assert!(initial.contains("docs/01-mvp-spec.md:1"));

        let updated = run_with_conn(
            &mut conn,
            &args(&["ctx", "crates/taskhud-cli/src/lib.rs:1", "debugging", "CLI"]),
        )
        .expect("update ctx");
        assert!(updated.contains("crates/taskhud-cli/src/lib.rs:1 debugging CLI"));

        let reread = run_with_conn(&mut conn, &args(&["ctx"])).expect("reread ctx");
        assert_eq!(reread, "crates/taskhud-cli/src/lib.rs:1 debugging CLI");

        let cleared_json =
            run_with_conn(&mut conn, &args(&["ctx", "--clear", "--json"])).expect("clear ctx json");
        let summary: ProjectSummaryDto =
            serde_json::from_str(&cleared_json).expect("parse cleared ctx");
        assert_eq!(summary.context_note, "");

        let empty_out = run_with_conn(&mut conn, &args(&["ctx"])).expect("read empty ctx");
        assert!(empty_out.contains("(empty)"));
    }

    #[test]
    fn list_and_pin_by_index_and_id_prefix() {
        let mut conn = setup_seeded_db();

        let third_json = run_with_conn(&mut conn, &args(&["add", "Pin target", "--json"]))
            .expect("add third task");
        let third: TaskDto = serde_json::from_str(&third_json).expect("parse third");
        let third_prefix: String = third.id.chars().take(8).collect();

        // List open tasks marks #1 as Auto #1.
        let list_out = run_with_conn(&mut conn, &args(&["list"])).expect("list tasks");
        assert!(list_out.contains("1. * [Auto #1]"));
        assert!(list_out.contains("3.   Pin target"));

        // Pin by 1-based index (2).
        let pin_idx = run_with_conn(&mut conn, &args(&["pin", "2"])).expect("pin index 2");
        assert!(pin_idx.contains("Pinned: [Pinned]"));

        let next_after_pin2 = run_with_conn(&mut conn, &args(&["next"])).expect("next after pin 2");
        assert!(next_after_pin2.contains("[Pinned]"));

        // Pin by ID prefix (third task) with --json.
        let pin_id_json = run_with_conn(&mut conn, &args(&["pin", &third_prefix, "--json"]))
            .expect("pin by id prefix");
        let detail: ProjectDetailDto = serde_json::from_str(&pin_id_json).expect("parse pin json");
        assert_eq!(
            detail.project.next_action.as_ref().map(|t| t.id.as_str()),
            Some(third.id.as_str())
        );
        assert!(
            detail
                .project
                .next_action
                .as_ref()
                .expect("pinned next")
                .is_pinned_next
        );

        // Pin with missing argument or unknown target returns clean error.
        assert!(matches!(
            run_with_conn(&mut conn, &args(&["pin"])),
            Err(AppError::ValidationError(_))
        ));
        assert!(matches!(
            run_with_conn(&mut conn, &args(&["pin", "zzzzzzzz"])),
            Err(AppError::NotFound(_))
        ));
    }

    #[test]
    fn help_version_and_unknown_command_handling() {
        let mut conn = setup_seeded_db();

        let help = run_with_conn(&mut conn, &args(&["--help"])).expect("help");
        assert!(help.contains("hud [COMMAND]"));
        assert!(help.contains("pin <task_id_prefix|index>"));
        assert!(help.contains("export json <file_path>"));
        assert!(help.contains("import json <file_path>"));
        assert!(help.contains("export md <dir_path>"));
        assert!(help.contains("import md <dir_path>"));

        let short_help = run_with_conn(&mut conn, &args(&["-h"])).expect("short help");
        assert_eq!(help, short_help);

        let version = run_with_conn(&mut conn, &args(&["--version"])).expect("version");
        assert_eq!(version, format!("hud {}", env!("CARGO_PKG_VERSION")));

        let unknown = run_with_conn(&mut conn, &args(&["bogus"]));
        assert!(matches!(unknown, Err(AppError::ValidationError(_))));
    }

    struct TempTestDir {
        path: std::path::PathBuf,
    }

    impl TempTestDir {
        fn new(label: &str) -> Self {
            use std::sync::atomic::{AtomicU64, Ordering};

            static COUNTER: AtomicU64 = AtomicU64::new(0);
            let seq = COUNTER.fetch_add(1, Ordering::Relaxed);
            let dir_name = format!("taskhud-cli-test-{label}-{}-{seq}", std::process::id());
            let path = std::env::temp_dir().join(dir_name);
            let _ = std::fs::remove_dir_all(&path);
            std::fs::create_dir_all(&path).expect("create temp test dir");
            Self { path }
        }

        fn path(&self) -> &Path {
            &self.path
        }
    }

    impl Drop for TempTestDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.path);
        }
    }

    #[test]
    fn export_and_import_json_round_trip_with_human_and_json_output() {
        let temp_dir = TempTestDir::new("json-sync");
        let backup_path = temp_dir.path().join("snapshot.json");
        let backup_str = backup_path.to_string_lossy().into_owned();
        let backup_json_mode_path = temp_dir.path().join("snapshot-json.json");
        let backup_json_mode_str = backup_json_mode_path.to_string_lossy().into_owned();

        let mut src_conn = setup_seeded_db();
        run_with_conn(&mut src_conn, &args(&["add", "Kiểm tra backup JSON"]))
            .expect("add unicode task");

        // Human-readable JSON export
        let export_out = run_with_conn(&mut src_conn, &args(&["export", "json", &backup_str]))
            .expect("export json");
        assert!(export_out.contains("Exported JSON:"));
        assert!(export_out.contains("1 project, 3 tasks, 1 file written"));
        assert!(export_out.contains(&backup_str));
        assert!(backup_path.is_file());

        // --json export returns SyncReportDto
        let export_json_out = run_with_conn(
            &mut src_conn,
            &args(&["export", "json", &backup_json_mode_str, "--json"]),
        )
        .expect("export json --json");
        let export_report: SyncReportDto =
            serde_json::from_str(&export_json_out).expect("parse export SyncReportDto");
        assert_eq!(export_report.projects_count, 1);
        assert_eq!(export_report.tasks_count, 3);
        assert_eq!(export_report.files_written, 1);
        assert_eq!(export_report.path, backup_json_mode_str);

        // Human-readable JSON import into a fresh empty DB
        let mut dst_conn = open_in_memory_database().expect("open fresh dst db");
        let import_out = run_with_conn(&mut dst_conn, &args(&["import", "json", &backup_str]))
            .expect("import json");
        assert!(import_out.contains("Imported JSON:"));
        assert!(import_out.contains("1 project, 3 tasks, 0 files written"));
        assert!(import_out.contains(&backup_str));

        let list_out = run_with_conn(&mut dst_conn, &args(&["list"])).expect("list imported");
        assert!(list_out.contains("TaskHUD Quickstart"));
        assert!(list_out.contains("Kiểm tra backup JSON"));
        assert!(list_out.contains("3 open, 0 done"));

        // --json import into another fresh empty DB returns SyncReportDto
        let mut dst_conn_json = open_in_memory_database().expect("open fresh dst json db");
        let import_json_out = run_with_conn(
            &mut dst_conn_json,
            &args(&["import", "json", &backup_json_mode_str, "--json"]),
        )
        .expect("import json --json");
        let import_report: SyncReportDto =
            serde_json::from_str(&import_json_out).expect("parse import SyncReportDto");
        assert_eq!(import_report.projects_count, 1);
        assert_eq!(import_report.tasks_count, 3);
        assert_eq!(import_report.files_written, 0);
        assert_eq!(import_report.path, backup_json_mode_str);
    }

    #[test]
    fn export_and_import_markdown_round_trip_with_alias_and_json_output() {
        let temp_dir = TempTestDir::new("md-sync");
        let md_dir = temp_dir.path().join("vault-md");
        let md_dir_str = md_dir.to_string_lossy().into_owned();
        let alias_dir = temp_dir.path().join("vault-markdown");
        let alias_dir_str = alias_dir.to_string_lossy().into_owned();

        let mut src_conn = setup_seeded_db();
        let second = projects_repo::create_project(&mut src_conn, "Obsidian Sync", "#38BDF8")
            .expect("create second project");
        tasks_repo::create_task(&mut src_conn, &second.id, "Đồng bộ ghi chú Markdown")
            .expect("create second project task");

        // Human-readable `export md`
        let export_out =
            run_with_conn(&mut src_conn, &args(&["export", "md", &md_dir_str])).expect("export md");
        assert!(export_out.contains("Exported Markdown:"));
        assert!(export_out.contains("2 projects, 3 tasks, 2 files written"));
        assert!(export_out.contains(&md_dir_str));

        // Alias `export markdown --json`
        let export_alias_json = run_with_conn(
            &mut src_conn,
            &args(&["export", "markdown", &alias_dir_str, "--json"]),
        )
        .expect("export markdown --json");
        let export_report: SyncReportDto =
            serde_json::from_str(&export_alias_json).expect("parse md export SyncReportDto");
        assert_eq!(export_report.projects_count, 2);
        assert_eq!(export_report.tasks_count, 3);
        assert_eq!(export_report.files_written, 2);
        assert_eq!(export_report.path, alias_dir_str);

        // Human-readable `import md` into fresh DB
        let mut dst_conn = open_in_memory_database().expect("open fresh dst db");
        let import_out =
            run_with_conn(&mut dst_conn, &args(&["import", "md", &md_dir_str])).expect("import md");
        assert!(import_out.contains("Imported Markdown:"));
        assert!(import_out.contains("2 projects, 3 tasks, 0 files written"));
        assert!(import_out.contains(&md_dir_str));

        let restored = projects_repo::list_project_summaries(&dst_conn).expect("list restored");
        assert_eq!(restored.len(), 2);
        let synced_project = restored
            .iter()
            .find(|p| p.name == "Obsidian Sync")
            .expect("find Obsidian Sync project");
        assert_eq!(synced_project.open_task_count, 1);

        // Alias `import markdown --json` into another fresh DB
        let mut dst_conn_alias = open_in_memory_database().expect("open fresh alias dst db");
        let import_alias_json = run_with_conn(
            &mut dst_conn_alias,
            &args(&["import", "markdown", &alias_dir_str, "--json"]),
        )
        .expect("import markdown --json");
        let import_report: SyncReportDto =
            serde_json::from_str(&import_alias_json).expect("parse md import SyncReportDto");
        assert_eq!(import_report.projects_count, 2);
        assert_eq!(import_report.tasks_count, 3);
        assert_eq!(import_report.files_written, 0);
        assert_eq!(import_report.path, alias_dir_str);
    }

    #[test]
    fn export_and_import_validate_missing_or_invalid_arguments() {
        let mut conn = setup_seeded_db();

        for invalid_args in [
            &["export"][..],
            &["import"][..],
            &["export", "json"][..],
            &["import", "json"][..],
            &["export", "md"][..],
            &["import", "md"][..],
            &["export", "markdown"][..],
            &["import", "markdown"][..],
            &["export", "json", "   "][..],
            &["import", "md", ""][..],
            &["export", "yaml", "backup.yaml"][..],
            &["import", "csv", "backup.csv"][..],
            &["export", "json", "a.json", "b.json"][..],
            &["import", "md", "dir1", "dir2"][..],
        ] {
            let result = run_with_conn(&mut conn, &args(invalid_args));
            assert!(
                matches!(result, Err(AppError::ValidationError(_))),
                "expected ValidationError for {invalid_args:?}, got {result:?}"
            );
        }
    }

    #[test]
    fn meta_flags_are_not_intercepted_mid_sentence_and_ctx_honors_double_dash() {
        let mut conn = setup_seeded_db();

        // Mid-sentence `-h` and `-V` in add/ctx must NOT trigger help/version.
        assert!(try_handle_meta_args(&args(&["add", "Fix", "-h", "flag"])).is_none());
        let added_json = run_with_conn(&mut conn, &args(&["add", "Fix", "-h", "flag", "--json"]))
            .expect("add with mid-sentence -h");
        let added: TaskDto = serde_json::from_str(&added_json).expect("parse added task");
        assert_eq!(added.title, "Fix -h flag");

        assert!(try_handle_meta_args(&args(&["ctx", "check -V"])).is_none());
        run_with_conn(&mut conn, &args(&["ctx", "check -V"])).expect("ctx with quoted -V");
        assert_eq!(
            run_with_conn(&mut conn, &args(&["ctx"])).expect("read ctx"),
            "check -V"
        );

        assert!(try_handle_meta_args(&args(&["ctx", "check", "-V"])).is_none());
        run_with_conn(&mut conn, &args(&["ctx", "check", "-V"])).expect("ctx with token -V");
        assert_eq!(
            run_with_conn(&mut conn, &args(&["ctx"])).expect("read ctx 2"),
            "check -V"
        );

        // `--` prevents `-h` from acting as help and prevents `--clear` from clearing ctx.
        assert!(try_handle_meta_args(&args(&["add", "--", "-h"])).is_none());
        let literal_h_json =
            run_with_conn(&mut conn, &args(&["add", "--json", "--", "-h"])).expect("add -- -h");
        let literal_h: TaskDto = serde_json::from_str(&literal_h_json).expect("parse literal -h");
        assert_eq!(literal_h.title, "-h");

        run_with_conn(&mut conn, &args(&["ctx", "--", "--clear"])).expect("ctx -- --clear");
        assert_eq!(
            run_with_conn(&mut conn, &args(&["ctx"])).expect("read literal --clear"),
            "--clear"
        );

        let ctx_json_literal = run_with_conn(&mut conn, &args(&["ctx", "--json", "--", "--clear"]))
            .expect("ctx --json -- --clear");
        let ctx_summary: ProjectSummaryDto =
            serde_json::from_str(&ctx_json_literal).expect("parse ctx json literal");
        assert_eq!(ctx_summary.context_note, "--clear");

        // Sole `-h`/`--help` right after a subcommand still prints help.
        let sub_help = try_handle_meta_args(&args(&["add", "--help"])).expect("add --help");
        assert!(sub_help.contains("EXIT CODES:"));
    }

    #[test]
    fn min_id_prefix_length_enforced_while_preserving_pin_index_and_short_project_names() {
        let mut conn = setup_seeded_db();
        let api_proj =
            projects_repo::create_project(&mut conn, "API", "#38BDF8").expect("create API project");
        let first_char_of_api_id: String = api_proj.id.chars().take(1).collect();

        // Short task ID prefix (< 4 chars) must be rejected with ValidationError.
        assert!(matches!(
            run_with_conn(&mut conn, &args(&["done", "a"])),
            Err(AppError::ValidationError(_))
        ));
        assert!(matches!(
            run_with_conn(&mut conn, &args(&["done", "abc"])),
            Err(AppError::ValidationError(_))
        ));
        assert!(matches!(
            run_with_conn(&mut conn, &args(&["pin", "abc"])),
            Err(AppError::ValidationError(_))
        ));
        assert!(matches!(
            run_with_conn(&mut conn, &args(&["log", "--task", "abc", "Short prefix"])),
            Err(AppError::ValidationError(_))
        ));

        // Exact full task ID always works even alongside min-prefix rules.
        let seeded_tasks = tasks_repo::list_tasks_for_project(
            &conn,
            &projects_repo::list_project_summaries(&conn).expect("list projects")[0].id,
        )
        .expect("list seeded tasks");
        let exact_log = run_with_conn(
            &mut conn,
            &args(&["log", "--task", &seeded_tasks[0].id, "Exact ID log"]),
        )
        .expect("log with exact full task id");
        assert!(exact_log.contains("Exact ID log"));

        // 1-based numeric index `hud pin 2` still works.
        let pinned = run_with_conn(&mut conn, &args(&["pin", "2"])).expect("pin index 2");
        assert!(pinned.contains("Pinned: [Pinned]"));

        // Short project name match `hud switch api` still works.
        let switched = run_with_conn(&mut conn, &args(&["switch", "api"])).expect("switch api");
        assert!(switched.contains("Switched: API"));

        // 4+ char project ID prefix matches cleanly.
        let id_prefix4: String = api_proj.id.chars().take(4).collect();
        let switched_by_id =
            run_with_conn(&mut conn, &args(&["switch", &id_prefix4])).expect("switch 4-char id");
        assert!(switched_by_id.contains("Switched: API"));

        // A 1-char query that does NOT appear in any project name must NOT match via UUID prefix.
        if !api_proj
            .name
            .to_lowercase()
            .contains(&first_char_of_api_id.to_lowercase())
            && !"taskhud quickstart".contains(&first_char_of_api_id.to_lowercase())
        {
            let err = run_with_conn(&mut conn, &args(&["switch", &first_char_of_api_id]));
            assert!(matches!(err, Err(AppError::NotFound(_))));
        }
    }
}
