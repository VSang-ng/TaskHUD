//! Lossless 1-file-per-project Markdown serializer & parser with YAML frontmatter (S7-T01).
//!
//! Format:
//! ```markdown
//! ---
//! id: "<uuid>"
//! name: "<escaped name>"
//! status: active
//! color: "#F59E0B"
//! sort_order: 0
//! context_note: "<escaped utf-8 note>"
//! ---
//!
//! # <name>
//!
//! - [ ] ⚡ <pinned task title> <!-- taskhud:id=<uuid>,pinned=true,order=100 -->
//!   > Optional multiline task description
//! - [ ] <open task title> <!-- taskhud:id=<uuid>,order=200 -->
//! - [x] <done task title> <!-- taskhud:id=<uuid>,order=0 -->
//! ```

use std::cmp::Ordering;
use std::collections::HashSet;

use uuid::Uuid;

use crate::db::{projects_repo, tasks_repo};
use crate::error::{AppError, AppResult};
use crate::models::dto::{ProjectStatus, ProjectSummaryDto, TaskDto};

const DEFAULT_PROJECT_COLOR: &str = "#F59E0B";
const MAX_SLUG_LEN: usize = 48;
const PIN_MARKER: char = '⚡';

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedMarkdownTask {
    pub id: String,
    pub title: String,
    pub description: String,
    pub is_done: bool,
    pub is_pinned_next: bool,
    pub sort_order: i64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedMarkdownProject {
    pub id: String,
    pub name: String,
    pub status: ProjectStatus,
    pub color: String,
    pub sort_order: i64,
    pub context_note: String,
    pub tasks: Vec<ParsedMarkdownTask>,
}

/// Escapes a UTF-8 string for inclusion inside a double-quoted YAML scalar (`"..."`).
/// Preserves Unicode characters (including Vietnamese diacritics and emoji) directly.
pub fn escape_yaml_string(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for ch in value.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\0' => out.push_str("\\0"),
            c if c.is_control() => {
                let code = c as u32;
                out.push_str(&format!("\\u{code:04x}"));
            }
            c => out.push(c),
        }
    }
    out
}

/// Unescapes a YAML scalar value (double-quoted, single-quoted, or bare unquoted).
pub fn unescape_yaml_scalar(raw: &str) -> AppResult<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Ok(String::new());
    }

    if let Some(rest) = trimmed.strip_prefix('"') {
        let Some(inner) = rest.strip_suffix('"') else {
            return Err(AppError::ValidationError(
                "Unterminated double-quoted YAML string in frontmatter".to_string(),
            ));
        };
        return parse_double_quoted_yaml(inner);
    }

    if let Some(rest) = trimmed.strip_prefix('\'') {
        let Some(inner) = rest.strip_suffix('\'') else {
            return Err(AppError::ValidationError(
                "Unterminated single-quoted YAML string in frontmatter".to_string(),
            ));
        };
        return Ok(inner.replace("''", "'"));
    }

    Ok(trimmed.to_string())
}

fn parse_double_quoted_yaml(inner: &str) -> AppResult<String> {
    let mut out = String::with_capacity(inner.len());
    let mut chars = inner.chars();

    while let Some(ch) = chars.next() {
        if ch != '\\' {
            out.push(ch);
            continue;
        }
        let Some(esc) = chars.next() else {
            return Err(AppError::ValidationError(
                "Trailing backslash in YAML double-quoted string".to_string(),
            ));
        };
        match esc {
            '\\' => out.push('\\'),
            '"' => out.push('"'),
            '/' => out.push('/'),
            'n' => out.push('\n'),
            'r' => out.push('\r'),
            't' => out.push('\t'),
            '0' => out.push('\0'),
            'u' => {
                let hex: String = chars.by_ref().take(4).collect();
                if hex.len() != 4 {
                    return Err(AppError::ValidationError(
                        "Invalid \\u escape sequence in YAML frontmatter".to_string(),
                    ));
                }
                let code = u32::from_str_radix(&hex, 16).map_err(|_| {
                    AppError::ValidationError(format!(
                        "Invalid hex code '\\u{hex}' in YAML frontmatter"
                    ))
                })?;
                let decoded = char::from_u32(code).ok_or_else(|| {
                    AppError::ValidationError(format!(
                        "Invalid Unicode scalar '\\u{hex}' in YAML frontmatter"
                    ))
                })?;
                out.push(decoded);
            }
            'U' => {
                let hex: String = chars.by_ref().take(8).collect();
                if hex.len() != 8 {
                    return Err(AppError::ValidationError(
                        "Invalid \\U escape sequence in YAML frontmatter".to_string(),
                    ));
                }
                let code = u32::from_str_radix(&hex, 16).map_err(|_| {
                    AppError::ValidationError(format!(
                        "Invalid hex code '\\U{hex}' in YAML frontmatter"
                    ))
                })?;
                let decoded = char::from_u32(code).ok_or_else(|| {
                    AppError::ValidationError(format!(
                        "Invalid Unicode scalar '\\U{hex}' in YAML frontmatter"
                    ))
                })?;
                out.push(decoded);
            }
            other => {
                out.push('\\');
                out.push(other);
            }
        }
    }

    Ok(out)
}

/// Folds common Vietnamese/Latin accented characters to readable ASCII equivalents
/// for safe cross-platform / Windows filenames.
fn fold_char_to_ascii(ch: char) -> Option<char> {
    if ch.is_ascii_alphanumeric() {
        return Some(ch.to_ascii_lowercase());
    }
    match ch {
        'à' | 'á' | 'ả' | 'ã' | 'ạ' | 'ă' | 'ằ' | 'ắ' | 'ẳ' | 'ẵ' | 'ặ' | 'â' | 'ầ' | 'ấ' | 'ẩ'
        | 'ẫ' | 'ậ' | 'À' | 'Á' | 'Ả' | 'Ã' | 'Ạ' | 'Ă' | 'Ằ' | 'Ắ' | 'Ẳ' | 'Ẵ' | 'Ặ' | 'Â'
        | 'Ầ' | 'Ấ' | 'Ẩ' | 'Ẫ' | 'Ậ' | 'ä' | 'å' | 'Ä' | 'Å' => Some('a'),
        'è' | 'é' | 'ẻ' | 'ẽ' | 'ẹ' | 'ê' | 'ề' | 'ế' | 'ể' | 'ễ' | 'ệ' | 'È' | 'É' | 'Ẻ' | 'Ẽ'
        | 'Ẹ' | 'Ê' | 'Ề' | 'Ế' | 'Ể' | 'Ễ' | 'Ệ' | 'ë' | 'Ë' => Some('e'),
        'ì' | 'í' | 'ỉ' | 'ĩ' | 'ị' | 'Ì' | 'Í' | 'Ỉ' | 'Ĩ' | 'Ị' | 'î' | 'ï' | 'Î' | 'Ï' => {
            Some('i')
        }
        'ò' | 'ó' | 'ỏ' | 'õ' | 'ọ' | 'ô' | 'ồ' | 'ố' | 'ổ' | 'ỗ' | 'ộ' | 'ơ' | 'ờ' | 'ớ' | 'ở'
        | 'ỡ' | 'ợ' | 'Ò' | 'Ó' | 'Ỏ' | 'Õ' | 'Ọ' | 'Ô' | 'Ồ' | 'Ố' | 'Ổ' | 'Ỗ' | 'Ộ' | 'Ơ'
        | 'Ờ' | 'Ớ' | 'Ở' | 'Ỡ' | 'Ợ' | 'ö' | 'ø' | 'Ö' | 'Ø' => Some('o'),
        'ù' | 'ú' | 'ủ' | 'ũ' | 'ụ' | 'ư' | 'ừ' | 'ứ' | 'ử' | 'ữ' | 'ự' | 'Ù' | 'Ú' | 'Ủ' | 'Ũ'
        | 'Ụ' | 'Ư' | 'Ừ' | 'Ứ' | 'Ử' | 'Ữ' | 'Ự' | 'û' | 'ü' | 'Û' | 'Ü' => {
            Some('u')
        }
        'ỳ' | 'ý' | 'ỷ' | 'ỹ' | 'ỵ' | 'Ỳ' | 'Ý' | 'Ỷ' | 'Ỹ' | 'Ỵ' | 'ÿ' => {
            Some('y')
        }
        'đ' | 'Đ' => Some('d'),
        'ç' | 'Ç' => Some('c'),
        'ñ' | 'Ñ' => Some('n'),
        _ => None,
    }
}

/// Generates a deterministic, Windows-safe Markdown filename: `<slug>-<first8id>.md`.
///
/// Strips `<>:"/\|?*` and control characters, preserves a readable lowercase ASCII slug
/// (falling back to `"project"` if no alphanumeric characters remain), and appends the
/// first 8 ASCII alphanumeric characters of `id`.
pub fn project_filename(name: &str, id: &str) -> String {
    let mut slug = String::new();
    let mut last_was_dash = false;

    for ch in name.chars() {
        if matches!(ch, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*') || ch.is_control() {
            if !slug.is_empty() && !last_was_dash {
                slug.push('-');
                last_was_dash = true;
            }
            continue;
        }
        if let Some(folded) = fold_char_to_ascii(ch) {
            if slug.len() < MAX_SLUG_LEN {
                slug.push(folded);
                last_was_dash = false;
            }
        } else if !slug.is_empty() && !last_was_dash && slug.len() < MAX_SLUG_LEN {
            slug.push('-');
            last_was_dash = true;
        }
    }

    let trimmed_slug = slug.trim_matches('-');
    let final_slug = if trimmed_slug.is_empty() {
        "project"
    } else {
        trimmed_slug
    };

    let short_id: String = id
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .take(8)
        .map(|c| c.to_ascii_lowercase())
        .collect();
    let final_short_id = if short_id.is_empty() {
        "00000000"
    } else {
        short_id.as_str()
    };

    format!("{final_slug}-{final_short_id}.md")
}

/// Checks whether a Markdown document starts with valid YAML frontmatter containing a non-empty
/// TaskHUD `id:` field, allowing vault scanners to cleanly ignore unrelated Obsidian notes.
pub fn has_taskhud_frontmatter(content: &str) -> bool {
    let normalized = strip_bom(content).replace("\r\n", "\n");
    let Some((frontmatter, _)) = split_frontmatter(&normalized) else {
        return false;
    };

    for line in frontmatter.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        if let Some((key, val)) = trimmed.split_once(':') {
            if key.trim() == "id" {
                if let Ok(unescaped) = unescape_yaml_scalar(val) {
                    if !unescaped.trim().is_empty() {
                        return true;
                    }
                }
            }
        }
    }
    false
}

/// Serializes a project and its tasks into the canonical TaskHUD Markdown format.
pub fn serialize_project_markdown(project: &ProjectSummaryDto, tasks: &[TaskDto]) -> String {
    let mut ordered_tasks: Vec<&TaskDto> = tasks.iter().collect();
    ordered_tasks.sort_by(|a, b| match (a.is_done, b.is_done) {
        (false, true) => Ordering::Less,
        (true, false) => Ordering::Greater,
        (false, false) => b
            .is_pinned_next
            .cmp(&a.is_pinned_next)
            .then_with(|| a.sort_order.cmp(&b.sort_order))
            .then_with(|| a.created_at.cmp(&b.created_at))
            .then_with(|| a.id.cmp(&b.id)),
        (true, true) => b
            .completed_at
            .unwrap_or(b.updated_at)
            .cmp(&a.completed_at.unwrap_or(a.updated_at))
            .then_with(|| a.sort_order.cmp(&b.sort_order))
            .then_with(|| a.id.cmp(&b.id)),
    });

    let mut out = String::new();
    out.push_str("---\n");
    out.push_str(&format!("id: \"{}\"\n", escape_yaml_string(&project.id)));
    out.push_str(&format!(
        "name: \"{}\"\n",
        escape_yaml_string(&project.name)
    ));
    out.push_str(&format!("status: {}\n", project.status.as_str()));
    out.push_str(&format!(
        "color: \"{}\"\n",
        escape_yaml_string(&project.color)
    ));
    out.push_str(&format!("sort_order: {}\n", project.sort_order));
    out.push_str(&format!(
        "context_note: \"{}\"\n",
        escape_yaml_string(&project.context_note)
    ));
    out.push_str("---\n\n");

    let safe_heading = sanitize_single_line(&project.name);
    out.push_str(&format!("# {safe_heading}\n"));

    if !ordered_tasks.is_empty() {
        out.push('\n');
        for task in ordered_tasks {
            let safe_title = sanitize_single_line(&task.title);
            let safe_id = sanitize_single_line(&task.id);
            if task.is_done {
                out.push_str(&format!(
                    "- [x] {safe_title} <!-- taskhud:id={safe_id},order={} -->\n",
                    task.sort_order
                ));
            } else if task.is_pinned_next {
                out.push_str(&format!(
                    "- [ ] {PIN_MARKER} {safe_title} <!-- taskhud:id={safe_id},pinned=true,order={} -->\n",
                    task.sort_order
                ));
            } else {
                out.push_str(&format!(
                    "- [ ] {safe_title} <!-- taskhud:id={safe_id},order={} -->\n",
                    task.sort_order
                ));
            }
            if !task.description.is_empty() {
                let normalized_desc = task.description.replace("\r\n", "\n").replace('\r', "\n");
                for desc_line in normalized_desc.split('\n') {
                    if desc_line.is_empty() {
                        out.push_str("  >\n");
                    } else {
                        out.push_str(&format!("  > {desc_line}\n"));
                    }
                }
            }
        }
    }

    out
}

/// Parses a TaskHUD Markdown file (either TaskHUD-generated or human-edited in Obsidian)
/// into a validated `ParsedMarkdownProject`.
pub fn parse_project_markdown(content: &str) -> AppResult<ParsedMarkdownProject> {
    let normalized = strip_bom(content).replace("\r\n", "\n");
    let Some((frontmatter, body)) = split_frontmatter(&normalized) else {
        return Err(AppError::ValidationError(
            "Markdown file is missing YAML frontmatter delimited by '---'".to_string(),
        ));
    };

    let mut id: Option<String> = None;
    let mut name: Option<String> = None;
    let mut status = ProjectStatus::Active;
    let mut color = DEFAULT_PROJECT_COLOR.to_string();
    let mut sort_order: i64 = 0;
    let mut context_note = String::new();

    for line in frontmatter.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let Some((raw_key, raw_val)) = trimmed.split_once(':') else {
            continue;
        };
        let key = raw_key.trim();
        match key {
            "id" => {
                let parsed = unescape_yaml_scalar(raw_val)?;
                if !parsed.trim().is_empty() {
                    id = Some(parsed.trim().to_string());
                }
            }
            "name" => {
                let parsed = unescape_yaml_scalar(raw_val)?;
                if !parsed.trim().is_empty() {
                    name = Some(parsed);
                }
            }
            "status" => {
                let parsed = unescape_yaml_scalar(raw_val)?;
                let lowered = parsed.trim().to_ascii_lowercase();
                status = ProjectStatus::try_from(lowered.as_str())?;
            }
            "color" => {
                let parsed = unescape_yaml_scalar(raw_val)?;
                if !parsed.trim().is_empty() {
                    color = projects_repo::validate_project_color(&parsed)?;
                }
            }
            "sort_order" => {
                let parsed = unescape_yaml_scalar(raw_val)?;
                sort_order = parsed.trim().parse::<i64>().map_err(|_| {
                    AppError::ValidationError(format!(
                        "Invalid project sort_order '{}' in frontmatter",
                        parsed.trim()
                    ))
                })?;
            }
            "context_note" => {
                let parsed = unescape_yaml_scalar(raw_val)?;
                projects_repo::validate_context_note(&parsed)?;
                context_note = parsed;
            }
            _ => {
                // Ignore arbitrary Obsidian frontmatter properties (tags, aliases, cssclasses, etc.).
            }
        }
    }

    let Some(project_id) = id else {
        return Err(AppError::ValidationError(
            "Markdown frontmatter is missing required 'id' field".to_string(),
        ));
    };

    // Fallback to first `# Heading` in body if `name` was removed from frontmatter.
    let raw_name = match name {
        Some(n) => n,
        None => extract_first_h1(body).ok_or_else(|| {
            AppError::ValidationError(
                "Markdown file is missing project 'name' in frontmatter and '# Heading' in body"
                    .to_string(),
            )
        })?,
    };
    let validated_name = projects_repo::validate_project_name(&raw_name)?;
    let validated_color = projects_repo::validate_project_color(&color)?;

    let tasks = parse_checklist_tasks(body)?;

    Ok(ParsedMarkdownProject {
        id: project_id,
        name: validated_name,
        status,
        color: validated_color,
        sort_order,
        context_note,
        tasks,
    })
}

struct RawParsedTask {
    id: String,
    title: String,
    description_lines: Vec<String>,
    is_done: bool,
    human_pinned_shorthand: bool,
    meta_pinned: bool,
    explicit_sort_order: Option<i64>,
}

fn parse_task_description_quote_line(line: &str) -> Option<&str> {
    // Only indented blockquote lines (`  > ...` or `\t> ...`) directly beneath a checklist item
    // belong to the task's description; top-level `> ...` quotes are ignored.
    if !line.starts_with(' ') && !line.starts_with('\t') {
        return None;
    }
    let trimmed_start = line.trim_start_matches([' ', '\t']);
    let after_gt = trimmed_start.strip_prefix('>')?;
    if let Some(content) = after_gt.strip_prefix(' ') {
        Some(content)
    } else if after_gt.is_empty() {
        Some("")
    } else {
        Some(after_gt)
    }
}

fn parse_checklist_tasks(body: &str) -> AppResult<Vec<ParsedMarkdownTask>> {
    let mut raw_tasks: Vec<RawParsedTask> = Vec::new();
    let mut seen_ids: HashSet<String> = HashSet::new();
    let mut collecting_desc_for_last = false;

    for line in body.lines() {
        if let Some((is_done, remainder)) = parse_checklist_prefix(line) {
            let (text_part, meta) = split_taskhud_comment(remainder);
            let trimmed_text = text_part.trim();

            // When TaskHUD metadata (`meta.id`) is present, trust ONLY `meta.pinned` for pin
            // state. Only strip ONE leading `⚡` (plus optional single separator space) when
            // `meta.pinned == true` to undo TaskHUD's own serialized pin marker, so literal
            // leading `⚡` in unpinned, done, or pinned task titles round-trips losslessly.
            // When `meta.id` is absent (human-added task in Obsidian), keep `- [ ] ⚡ Title`
            // shorthand to mark the new task pinned.
            let (human_pinned_shorthand, parsed_title_text) = if meta.id.is_some() {
                if meta.pinned {
                    if let Some(after_bolt) = trimmed_text.strip_prefix(PIN_MARKER) {
                        let stripped = after_bolt.strip_prefix(' ').unwrap_or(after_bolt).trim();
                        (false, stripped)
                    } else {
                        (false, trimmed_text)
                    }
                } else {
                    (false, trimmed_text)
                }
            } else if let Some(after_bolt) = trimmed_text.strip_prefix(PIN_MARKER) {
                (true, after_bolt.trim())
            } else {
                (false, trimmed_text)
            };

            // Skip empty placeholder checklist lines (e.g. `- [ ] ` while typing in Obsidian).
            if parsed_title_text.is_empty() {
                collecting_desc_for_last = false;
                continue;
            }

            let validated_title = tasks_repo::validate_task_title(parsed_title_text)?;

            let task_id = match meta.id {
                Some(candidate) if !candidate.is_empty() && !seen_ids.contains(&candidate) => {
                    candidate
                }
                _ => Uuid::new_v4().to_string(),
            };
            seen_ids.insert(task_id.clone());

            raw_tasks.push(RawParsedTask {
                id: task_id,
                title: validated_title,
                description_lines: Vec::new(),
                is_done,
                human_pinned_shorthand,
                meta_pinned: meta.pinned,
                explicit_sort_order: meta.sort_order,
            });
            collecting_desc_for_last = true;
            continue;
        }

        if collecting_desc_for_last {
            if let Some(desc_line) = parse_task_description_quote_line(line) {
                if let Some(last_task) = raw_tasks.last_mut() {
                    last_task.description_lines.push(desc_line.to_string());
                }
            } else {
                collecting_desc_for_last = false;
            }
        }
    }

    // Enforce invariant: at most 1 open task is pinned as Next Action.
    // Priority: if the user newly added a human shorthand `⚡` task in Obsidian (no TaskHUD id),
    // prefer that newly human-pinned open task; otherwise take the first open task with `pinned=true`.
    let chosen_pinned_idx = raw_tasks
        .iter()
        .enumerate()
        .find(|(_, t)| !t.is_done && t.human_pinned_shorthand)
        .or_else(|| {
            raw_tasks
                .iter()
                .enumerate()
                .find(|(_, t)| !t.is_done && t.meta_pinned)
        })
        .map(|(idx, _)| idx);

    let mut next_open_sort_order: i64 = 0;
    let mut next_done_sort_order: i64 = 0;
    let mut tasks = Vec::with_capacity(raw_tasks.len());

    for (idx, raw) in raw_tasks.into_iter().enumerate() {
        let is_pinned_next = !raw.is_done && chosen_pinned_idx == Some(idx);
        let sort_order = if let Some(explicit) = raw.explicit_sort_order {
            if raw.is_done {
                next_done_sort_order = next_done_sort_order.max(explicit.saturating_add(100));
            } else {
                next_open_sort_order = next_open_sort_order.max(explicit.saturating_add(100));
            }
            explicit
        } else if raw.is_done {
            let order = next_done_sort_order;
            next_done_sort_order = next_done_sort_order.saturating_add(100);
            order
        } else {
            let order = next_open_sort_order;
            next_open_sort_order = next_open_sort_order.saturating_add(100);
            order
        };
        let description = tasks_repo::validate_task_description(&raw.description_lines.join("\n"))?;

        tasks.push(ParsedMarkdownTask {
            id: raw.id,
            title: raw.title,
            description,
            is_done: raw.is_done,
            is_pinned_next,
            sort_order,
        });
    }

    Ok(tasks)
}

#[derive(Default)]
struct TaskCommentMeta {
    id: Option<String>,
    pinned: bool,
    sort_order: Option<i64>,
}

fn split_taskhud_comment(input: &str) -> (&str, TaskCommentMeta) {
    let trimmed_end = input.trim_end();
    if let Some(without_close) = trimmed_end.strip_suffix("-->") {
        if let Some(start_idx) = without_close.rfind("<!--") {
            let comment_body = without_close[start_idx + 4..].trim();
            if let Some(kv_str) = comment_body.strip_prefix("taskhud:") {
                let mut meta = TaskCommentMeta::default();
                for part in kv_str.split(',') {
                    if let Some((k, v)) = part.split_once('=') {
                        let key = k.trim();
                        let val = v.trim();
                        match key {
                            "id" if !val.is_empty() => meta.id = Some(val.to_string()),
                            "pinned" => {
                                meta.pinned = val.eq_ignore_ascii_case("true") || val == "1"
                            }
                            "sort_order" | "order" => {
                                meta.sort_order = val.parse::<i64>().ok();
                            }
                            _ => {}
                        }
                    }
                }
                return (without_close[..start_idx].trim_end(), meta);
            }
        }
    }
    (trimmed_end, TaskCommentMeta::default())
}

fn parse_checklist_prefix(line: &str) -> Option<(bool, &str)> {
    let trimmed = line.trim_start();
    let after_bullet = trimmed
        .strip_prefix("- ")
        .or_else(|| trimmed.strip_prefix("* "))?;
    if let Some(rest) = after_bullet.strip_prefix("[ ]") {
        if rest.is_empty() || rest.starts_with(' ') || rest.starts_with('\t') {
            return Some((false, rest));
        }
    }
    if let Some(rest) = after_bullet
        .strip_prefix("[x]")
        .or_else(|| after_bullet.strip_prefix("[X]"))
    {
        if rest.is_empty() || rest.starts_with(' ') || rest.starts_with('\t') {
            return Some((true, rest));
        }
    }
    None
}

fn extract_first_h1(body: &str) -> Option<String> {
    for line in body.lines() {
        let trimmed = line.trim();
        if let Some(heading) = trimmed.strip_prefix("# ") {
            let clean = heading.trim();
            if !clean.is_empty() {
                return Some(clean.to_string());
            }
        }
    }
    None
}

fn strip_bom(input: &str) -> &str {
    input.strip_prefix('\u{FEFF}').unwrap_or(input)
}

fn split_frontmatter(normalized: &str) -> Option<(&str, &str)> {
    let mut lines = normalized.split_inclusive('\n');
    let first_line = lines.next()?;
    if first_line.trim() != "---" {
        return None;
    }

    let fm_start = first_line.len();
    let mut offset = fm_start;
    for line in lines {
        if line.trim() == "---" {
            let frontmatter = &normalized[fm_start..offset];
            let body_start = offset + line.len();
            let body = normalized.get(body_start..).unwrap_or("");
            return Some((frontmatter, body));
        }
        offset += line.len();
    }

    None
}

fn sanitize_single_line(input: &str) -> String {
    input.replace(['\r', '\n'], " ").trim().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_project() -> ProjectSummaryDto {
        ProjectSummaryDto {
            id: "11111111-2222-3333-4444-555555555555".to_string(),
            name: "Dự án TaskHUD: \"v1.4\"".to_string(),
            color: "#F59E0B".to_string(),
            status: ProjectStatus::Active,
            context_note:
                "Đang làm dở: src\\auth.rs:42 — \"quotes\" & tiếng Việt có dấu\nDòng thứ 2"
                    .to_string(),
            sort_order: 200,
            open_task_count: 2,
            done_task_count: 1,
            next_action: None,
            updated_at: 1_700_000_000_000,
        }
    }

    fn sample_tasks(project_id: &str) -> Vec<TaskDto> {
        vec![
            TaskDto {
                id: "aaaaaaaa-0000-0000-0000-000000000001".to_string(),
                project_id: project_id.to_string(),
                title: "Sửa lỗi UTF-8 tiếng Việt cho bộ sync".to_string(),
                description: "Ghi chú dòng 1: kiểm tra dấu tiếng Việt\n\nGhi chú dòng 3:\n  - giữ thụt lề 2 khoảng trắng".to_string(),
                is_done: false,
                is_pinned_next: true,
                sort_order: 100,
                created_at: 100,
                updated_at: 100,
                completed_at: None,
            },
            TaskDto {
                id: "aaaaaaaa-0000-0000-0000-000000000002".to_string(),
                project_id: project_id.to_string(),
                title: "Viết test backup JSON & Markdown".to_string(),
                description: String::new(),
                is_done: false,
                is_pinned_next: false,
                sort_order: 200,
                created_at: 101,
                updated_at: 101,
                completed_at: None,
            },
            TaskDto {
                id: "aaaaaaaa-0000-0000-0000-000000000003".to_string(),
                project_id: project_id.to_string(),
                title: "Khởi tạo workspace Rust".to_string(),
                description: "Done summary line".to_string(),
                is_done: true,
                is_pinned_next: false,
                sort_order: 0,
                created_at: 99,
                updated_at: 105,
                completed_at: Some(105),
            },
        ]
    }

    #[test]
    fn vietnamese_utf8_markdown_round_trip_preserves_all_fields() {
        let project = sample_project();
        let tasks = sample_tasks(&project.id);

        let md = serialize_project_markdown(&project, &tasks);
        assert!(has_taskhud_frontmatter(&md));
        assert!(md.contains("- [ ] ⚡ Sửa lỗi UTF-8 tiếng Việt cho bộ sync <!-- taskhud:id=aaaaaaaa-0000-0000-0000-000000000001,pinned=true,order=100 -->"));
        assert!(md.contains("- [x] Khởi tạo workspace Rust <!-- taskhud:id=aaaaaaaa-0000-0000-0000-000000000003,order=0 -->"));

        let parsed = parse_project_markdown(&md).expect("parse serialized markdown");
        assert_eq!(parsed.id, project.id);
        assert_eq!(parsed.name, project.name);
        assert_eq!(parsed.status, project.status);
        assert_eq!(parsed.color, project.color);
        assert_eq!(parsed.sort_order, project.sort_order);
        assert_eq!(parsed.context_note, project.context_note);
        assert_eq!(parsed.tasks.len(), 3);

        assert_eq!(parsed.tasks[0].id, tasks[0].id);
        assert_eq!(parsed.tasks[0].title, tasks[0].title);
        assert_eq!(parsed.tasks[0].description, tasks[0].description);
        assert!(!parsed.tasks[0].is_done);
        assert!(parsed.tasks[0].is_pinned_next);
        assert_eq!(parsed.tasks[0].sort_order, tasks[0].sort_order);

        assert_eq!(parsed.tasks[1].id, tasks[1].id);
        assert_eq!(parsed.tasks[1].title, tasks[1].title);
        assert_eq!(parsed.tasks[1].description, "");
        assert!(!parsed.tasks[1].is_done);
        assert!(!parsed.tasks[1].is_pinned_next);
        assert_eq!(parsed.tasks[1].sort_order, tasks[1].sort_order);

        assert_eq!(parsed.tasks[2].id, tasks[2].id);
        assert_eq!(parsed.tasks[2].title, tasks[2].title);
        assert_eq!(parsed.tasks[2].description, "Done summary line");
        assert!(parsed.tasks[2].is_done);
        assert!(!parsed.tasks[2].is_pinned_next);
        assert_eq!(parsed.tasks[2].sort_order, tasks[2].sort_order);
    }

    #[test]
    fn markdown_description_stops_on_blank_line_and_ignores_top_level_quotes() {
        let md = r##"---
id: "proj-desc-1"
name: "Desc Edge Cases"
status: active
color: "#10B981"
sort_order: 0
context_note: ""
---

# Desc Edge Cases

> Top-level quote before tasks should be ignored.

- [ ] Task with multiline details <!-- taskhud:id=t-1 -->
  > First line of detail
  > Second line with tiếng Việt & `code`

  > Detached indented quote after blank line should NOT attach to t-1
- [ ] Task without details <!-- taskhud:id=t-2 -->
> Top-level quote right under t-2 should NOT attach
"##;

        let parsed = parse_project_markdown(md).expect("parse edge cases");
        assert_eq!(parsed.tasks.len(), 2);
        assert_eq!(
            parsed.tasks[0].description,
            "First line of detail\nSecond line with tiếng Việt & `code`"
        );
        assert_eq!(parsed.tasks[1].description, "");
    }

    #[test]
    fn human_edited_obsidian_checklist_generates_uuids_and_enforces_single_pin() {
        let md = r##"---
id: "proj-obsidian-1"
name: "Obsidian Edited"
status: paused
color: "#38BDF8"
sort_order: 100
context_note: "docs/note.md:10"
tags: [work, obsidian]
---

# Obsidian Edited

Some personal Obsidian note paragraph that should be ignored safely.

- [ ] ⚡ Previously pinned <!-- taskhud:id=old-pin,pinned=true -->
- [ ] ⚡ Newly human pinned in Obsidian
- [ ] Plain task added in Obsidian
- [x] ⚡ Checked off pinned task <!-- taskhud:id=done-1,pinned=true -->
- [ ]
"##;

        let parsed = parse_project_markdown(md).expect("parse obsidian edited file");
        assert_eq!(parsed.id, "proj-obsidian-1");
        assert_eq!(parsed.status, ProjectStatus::Paused);
        assert_eq!(parsed.tasks.len(), 4);

        // Newly human-pinned task (has ⚡ without old pinned=true metadata) wins the single pin slot.
        let pinned_tasks: Vec<&ParsedMarkdownTask> =
            parsed.tasks.iter().filter(|t| t.is_pinned_next).collect();
        assert_eq!(pinned_tasks.len(), 1);
        assert_eq!(pinned_tasks[0].title, "Newly human pinned in Obsidian");
        assert!(!pinned_tasks[0].id.is_empty());

        // Existing IDs are preserved, new ones receive fresh UUIDs.
        assert_eq!(parsed.tasks[0].id, "old-pin");
        assert!(!parsed.tasks[0].is_pinned_next);
        assert_ne!(parsed.tasks[1].id, parsed.tasks[2].id);
        assert!(Uuid::parse_str(&parsed.tasks[2].id).is_ok());

        // Checked-off task has ⚡ stripped and is_pinned_next = false.
        assert_eq!(parsed.tasks[3].id, "done-1");
        assert_eq!(parsed.tasks[3].title, "Checked off pinned task");
        assert!(parsed.tasks[3].is_done);
        assert!(!parsed.tasks[3].is_pinned_next);
    }

    #[test]
    fn project_filename_strips_windows_invalid_chars_and_handles_fallback() {
        let f1 = project_filename(
            "Dự án: Core <v1.4> / API?",
            "12345678-aaaa-bbbb-cccc-ddddeeeeffff",
        );
        assert_eq!(f1, "du-an-core-v1-4-api-12345678.md");
        assert!(!f1.chars().any(|c| "<>:\"/\\|?*".contains(c)));

        let f2 = project_filename("??? *** <>|", "ABCDEF99-1111");
        assert_eq!(f2, "project-abcdef99.md");
    }

    #[test]
    fn unrelated_obsidian_note_is_not_recognized_as_taskhud_file() {
        let plain_note = "# Daily Journal\n\n- [ ] Buy coffee\n";
        assert!(!has_taskhud_frontmatter(plain_note));

        let other_fm = "---\ntitle: Meeting Notes\ntags: [team]\n---\n\n# Meeting\n";
        assert!(!has_taskhud_frontmatter(other_fm));
    }

    #[test]
    fn literal_leading_lightning_bolt_preserves_titles_and_pin_invariants() {
        let project = ProjectSummaryDto {
            id: "proj-bolt-1".to_string(),
            name: "Bolt Safety".to_string(),
            color: "#F59E0B".to_string(),
            status: ProjectStatus::Active,
            context_note: String::new(),
            sort_order: 0,
            open_task_count: 2,
            done_task_count: 1,
            next_action: None,
            updated_at: 1_700_000_000_000,
        };

        let tasks = vec![
            TaskDto {
                id: "t-unpinned-bolt".to_string(),
                project_id: project.id.clone(),
                title: "⚡ Hotfix".to_string(),
                description: String::new(),
                is_done: false,
                is_pinned_next: false,
                sort_order: 100,
                created_at: 100,
                updated_at: 100,
                completed_at: None,
            },
            TaskDto {
                id: "t-pinned-bolt".to_string(),
                project_id: project.id.clone(),
                title: "⚡ Pinned".to_string(),
                description: String::new(),
                is_done: false,
                is_pinned_next: true,
                sort_order: 300,
                created_at: 101,
                updated_at: 101,
                completed_at: None,
            },
            TaskDto {
                id: "t-done-bolt".to_string(),
                project_id: project.id.clone(),
                title: "⚡ Done".to_string(),
                description: String::new(),
                is_done: true,
                is_pinned_next: false,
                sort_order: 200,
                created_at: 99,
                updated_at: 105,
                completed_at: Some(105),
            },
        ];

        // 1. Pure TaskHUD round-trip: pinned `"⚡ Pinned"` emits double bolt and preserves
        //    underlying sort_order (300); unpinned `"⚡ Hotfix"` and done `"⚡ Done"` preserve
        //    their literal leading bolt and never steal pin.
        let md = serialize_project_markdown(&project, &tasks);
        assert!(md.contains(
            "- [ ] ⚡ ⚡ Pinned <!-- taskhud:id=t-pinned-bolt,pinned=true,order=300 -->"
        ));
        assert!(md.contains("- [ ] ⚡ Hotfix <!-- taskhud:id=t-unpinned-bolt,order=100 -->"));
        assert!(md.contains("- [x] ⚡ Done <!-- taskhud:id=t-done-bolt,order=200 -->"));

        let parsed = parse_project_markdown(&md).expect("parse round-tripped lightning titles");
        assert_eq!(parsed.tasks.len(), 3);

        let pinned = parsed
            .tasks
            .iter()
            .find(|t| t.id == "t-pinned-bolt")
            .expect("pinned task");
        assert_eq!(pinned.title, "⚡ Pinned");
        assert!(pinned.is_pinned_next);
        assert!(!pinned.is_done);
        assert_eq!(pinned.sort_order, 300);

        let unpinned = parsed
            .tasks
            .iter()
            .find(|t| t.id == "t-unpinned-bolt")
            .expect("unpinned task");
        assert_eq!(unpinned.title, "⚡ Hotfix");
        assert!(!unpinned.is_pinned_next);
        assert!(!unpinned.is_done);
        assert_eq!(unpinned.sort_order, 100);

        let done = parsed
            .tasks
            .iter()
            .find(|t| t.id == "t-done-bolt")
            .expect("done task");
        assert_eq!(done.title, "⚡ Done");
        assert!(!done.is_pinned_next);
        assert!(done.is_done);
        assert_eq!(done.sort_order, 200);

        // 2. Same project with a human-added `- [ ] ⚡ New` task in Obsidian:
        //    human shorthand strips its `⚡` and claims the single pin slot while all existing
        //    TaskHUD tasks keep their exact literal `⚡` titles intact.
        let md_with_human = format!("{md}- [ ] ⚡ New\n");
        let parsed_with_human =
            parse_project_markdown(&md_with_human).expect("parse with human-added pinned task");
        assert_eq!(parsed_with_human.tasks.len(), 4);

        let pinned_after: Vec<&ParsedMarkdownTask> = parsed_with_human
            .tasks
            .iter()
            .filter(|t| t.is_pinned_next)
            .collect();
        assert_eq!(pinned_after.len(), 1);
        assert_eq!(pinned_after[0].title, "New");
        assert!(!pinned_after[0].is_done);

        let prev_pinned = parsed_with_human
            .tasks
            .iter()
            .find(|t| t.id == "t-pinned-bolt")
            .expect("previously pinned task");
        assert_eq!(prev_pinned.title, "⚡ Pinned");
        assert!(!prev_pinned.is_pinned_next);
        assert_eq!(prev_pinned.sort_order, 300);

        let unpinned_after = parsed_with_human
            .tasks
            .iter()
            .find(|t| t.id == "t-unpinned-bolt")
            .expect("unpinned task after human add");
        assert_eq!(unpinned_after.title, "⚡ Hotfix");
        assert!(!unpinned_after.is_pinned_next);

        let done_after = parsed_with_human
            .tasks
            .iter()
            .find(|t| t.id == "t-done-bolt")
            .expect("done task after human add");
        assert_eq!(done_after.title, "⚡ Done");
        assert!(done_after.is_done);
        assert!(!done_after.is_pinned_next);
    }
}
