//! 2-way Obsidian Vault Markdown mirror with `notify` watcher, 400ms debounce,
//! `PRAGMA data_version` DB-change detection, schema v3 `obsidian_sync_state` 3-way
//! reconciliation, and FNV-1a content hashing for echo-loop prevention (S7-T03 / S8).

use std::collections::{BTreeSet, HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use notify::{Config, Event, EventKind, RecommendedWatcher, RecursiveMode, Watcher};
use rusqlite::{params, Connection, OptionalExtension, Transaction, TransactionBehavior};

use crate::db::{self, migrations, now_ms, projects_repo, settings_repo, tasks_repo};
use crate::error::{AppError, AppResult};
use crate::models::dto::{ObsidianSyncStatusDto, ProjectSummaryDto, TaskDto};
use crate::sync::backup::{
    is_markdown_path, upsert_parsed_markdown_project,
    upsert_parsed_markdown_project_tx_with_options, write_utf8_file, MarkdownUpsertOptions,
};
use crate::sync::markdown::{
    has_taskhud_frontmatter, parse_project_markdown, project_filename, serialize_project_markdown,
    unescape_yaml_scalar, ParsedMarkdownProject,
};

pub const DEFAULT_DEBOUNCE_MS: u64 = 400;
pub const ARCHIVE_DIR_NAME: &str = ".taskhud-archive";
const POLL_TICK_MS: u64 = 100;
const DB_CHECK_INTERVAL_MS: u64 = 250;
const ARCHIVE_RENAME_MAX_ATTEMPTS: usize = 5;
const ARCHIVE_RENAME_RETRY_DELAY_MS: u64 = 25;

/// Deterministic zero-dependency 64-bit FNV-1a content hash used for echo-loop prevention.
pub fn fnv1a64(bytes: &[u8]) -> u64 {
    const OFFSET_BASIS: u64 = 0xcbf2_9ce4_8422_2325;
    const PRIME: u64 = 0x0100_0000_01b3;

    let mut hash = OFFSET_BASIS;
    for &byte in bytes {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(PRIME);
    }
    hash
}

/// Strips a leading UTF-8 BOM and normalizes CRLF (`\r\n`) to LF (`\n`) so Windows line-ending
/// variations never cause spurious re-imports or conflicts.
fn normalize_line_endings(bytes: &[u8]) -> Vec<u8> {
    let slice = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(bytes);
    let mut out = Vec::with_capacity(slice.len());
    let mut i = 0;
    while i < slice.len() {
        if slice[i] == b'\r' && i + 1 < slice.len() && slice[i + 1] == b'\n' {
            out.push(b'\n');
            i += 2;
        } else {
            out.push(slice[i]);
            i += 1;
        }
    }
    out
}

fn hash_content_u64(bytes: &[u8]) -> u64 {
    fnv1a64(&normalize_line_endings(bytes))
}

fn hash_hex(hash: u64) -> String {
    format!("{hash:016x}")
}

/// Returns `true` when `file_name` is a TaskHUD conflict copy (`*.conflict.md` or `*.conflict-*.md`).
fn is_conflict_filename(file_name: &str) -> bool {
    let lower = file_name.to_ascii_lowercase();
    let Some(stem) = lower.strip_suffix(".md") else {
        return false;
    };
    if stem.ends_with(".conflict") {
        return true;
    }
    if let Some(idx) = stem.rfind(".conflict-") {
        return !stem[idx + ".conflict-".len()..].is_empty();
    }
    false
}

/// Returns `true` when any path component points inside `.taskhud-archive/`.
fn is_in_archive_dir(path: &Path) -> bool {
    path.components().any(|comp| {
        comp.as_os_str()
            .to_str()
            .map(|s| s.eq_ignore_ascii_case(ARCHIVE_DIR_NAME))
            .unwrap_or(false)
    })
}

/// Returns `true` when `path` is a syncable `.md` file in the vault (ignoring `.taskhud-archive/`,
/// `*.conflict.md`, and `*.conflict-*.md` so conflict copies and archives never re-import or loop).
pub fn is_syncable_markdown_path(path: &Path) -> bool {
    if !is_markdown_path(path) || is_in_archive_dir(path) {
        return false;
    }
    let Some(file_name) = path.file_name().and_then(|n| n.to_str()) else {
        return false;
    };
    !is_conflict_filename(file_name)
}

/// Normalizes a vault directory path into a deterministic lookup key for `obsidian_sync_state`
/// across Windows `\\?\` prefixes, slash styles, trailing separators, and case differences.
pub(crate) fn normalize_vault_dir_key(vault_dir: &Path) -> String {
    let resolved = fs::canonicalize(vault_dir).unwrap_or_else(|_| vault_dir.to_path_buf());
    let raw = resolved.to_string_lossy();

    #[cfg(target_os = "windows")]
    {
        let stripped = raw.strip_prefix(r"\\?\").unwrap_or(&raw);
        let unc_fixed = if let Some(unc_rest) = stripped.strip_prefix(r"UNC\") {
            format!(r"\\{unc_rest}")
        } else {
            stripped.to_string()
        };
        let normalized_sep = unc_fixed.replace('/', "\\");
        let trimmed = if normalized_sep.len() > 3 {
            normalized_sep.trim_end_matches('\\')
        } else {
            normalized_sep.as_str()
        };
        trimmed.to_lowercase()
    }

    #[cfg(not(target_os = "windows"))]
    {
        let trimmed = if raw.len() > 1 {
            raw.trim_end_matches('/')
        } else {
            raw.as_ref()
        };
        trimmed.to_string()
    }
}

/// Normalizes a filesystem path into a canonical lookup key so Windows `\\?\` prefixes
/// and differing case/separators always match inside the in-memory hash map.
fn normalize_path_key(path: &Path) -> PathBuf {
    let resolved = fs::canonicalize(path).unwrap_or_else(|_| {
        if let (Some(parent), Some(name)) = (path.parent(), path.file_name()) {
            if let Ok(canon_parent) = fs::canonicalize(parent) {
                return canon_parent.join(name);
            }
        }
        path.to_path_buf()
    });

    let raw = resolved.to_string_lossy();
    #[cfg(target_os = "windows")]
    {
        let stripped = raw.strip_prefix(r"\\?\").unwrap_or(&raw);
        let unc_fixed = if let Some(unc_rest) = stripped.strip_prefix(r"UNC\") {
            format!(r"\\{unc_rest}")
        } else {
            stripped.to_string()
        };
        PathBuf::from(unc_fixed.replace('/', "\\").to_lowercase())
    }
    #[cfg(not(target_os = "windows"))]
    {
        PathBuf::from(raw.into_owned())
    }
}

/// Formats a Unix timestamp (seconds) as UTC `YYYYMMDD-HHMMSS` without external crates.
fn format_utc_timestamp_compact(unix_secs: i64) -> String {
    let secs_of_day = unix_secs.rem_euclid(86_400);
    let days = unix_secs.div_euclid(86_400);

    // Howard Hinnant's civil-from-days algorithm (days since 1970-01-01).
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let y = (yoe as i64) + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = if m <= 2 { y + 1 } else { y };

    let hour = secs_of_day / 3600;
    let minute = (secs_of_day % 3600) / 60;
    let second = secs_of_day % 60;

    format!("{year:04}{m:02}{d:02}-{hour:02}{minute:02}{second:02}")
}

fn current_utc_timestamp_compact() -> String {
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);
    format_utc_timestamp_compact(secs)
}

fn file_stem_without_md(file_name: &str) -> &str {
    if file_name.len() >= 3 && file_name[file_name.len() - 3..].eq_ignore_ascii_case(".md") {
        &file_name[..file_name.len() - 3]
    } else {
        file_name
    }
}

/// Chooses `<stem>.conflict.md` if unused, otherwise `<stem>.conflict-<YYYYMMDD-HHMMSS>.md`
/// (appending `-<n>` if multiple conflicts occur within the same second).
fn next_conflict_copy_path(vault_dir: &Path, file_name: &str) -> PathBuf {
    let stem = file_stem_without_md(file_name);
    let primary = vault_dir.join(format!("{stem}.conflict.md"));
    if !primary.exists() {
        return primary;
    }

    let ts = current_utc_timestamp_compact();
    let dated = vault_dir.join(format!("{stem}.conflict-{ts}.md"));
    if !dated.exists() {
        return dated;
    }

    let mut counter: usize = 1;
    loop {
        let candidate = vault_dir.join(format!("{stem}.conflict-{ts}-{counter}.md"));
        if !candidate.exists() {
            return candidate;
        }
        counter += 1;
    }
}

/// Chooses the non-destructive archive destination inside `<vault>/.taskhud-archive/`:
/// - Clean delete: `<file_name>` (or `<stem>-<YYYYMMDD-HHMMSS>.md` on collision).
/// - Delete-vs-edit conflict: `<stem>.conflict-<YYYYMMDD-HHMMSS>.md`.
fn next_archive_path(vault_dir: &Path, file_name: &str, is_conflict: bool) -> PathBuf {
    let archive_dir = vault_dir.join(ARCHIVE_DIR_NAME);
    let stem = file_stem_without_md(file_name);
    let ts = current_utc_timestamp_compact();

    if is_conflict {
        let primary = archive_dir.join(format!("{stem}.conflict-{ts}.md"));
        if !primary.exists() {
            return primary;
        }
        let mut counter: usize = 1;
        loop {
            let candidate = archive_dir.join(format!("{stem}.conflict-{ts}-{counter}.md"));
            if !candidate.exists() {
                return candidate;
            }
            counter += 1;
        }
    }

    let primary = archive_dir.join(file_name);
    if !primary.exists() {
        return primary;
    }

    let dated = archive_dir.join(format!("{stem}-{ts}.md"));
    if !dated.exists() {
        return dated;
    }

    let mut counter: usize = 1;
    loop {
        let candidate = archive_dir.join(format!("{stem}-{ts}-{counter}.md"));
        if !candidate.exists() {
            return candidate;
        }
        counter += 1;
    }
}

fn is_transient_fs_error(err: &std::io::Error) -> bool {
    if matches!(
        err.kind(),
        std::io::ErrorKind::PermissionDenied | std::io::ErrorKind::WouldBlock
    ) {
        return true;
    }
    #[cfg(windows)]
    {
        // ERROR_ACCESS_DENIED (5), ERROR_SHARING_VIOLATION (32), ERROR_LOCK_VIOLATION (33)
        if matches!(err.raw_os_error(), Some(5 | 32 | 33)) {
            return true;
        }
    }
    false
}

fn move_file_to_archive(src: &Path, dst: &Path) -> AppResult<()> {
    if let Some(parent) = dst.parent() {
        fs::create_dir_all(parent).map_err(|e| {
            AppError::DbError(format!(
                "Failed to create archive directory '{}': {e}",
                parent.display()
            ))
        })?;
    }

    let mut last_err: Option<std::io::Error> = None;
    for attempt in 1..=ARCHIVE_RENAME_MAX_ATTEMPTS {
        match fs::rename(src, dst) {
            Ok(()) => return Ok(()),
            Err(err) => {
                let retry = attempt < ARCHIVE_RENAME_MAX_ATTEMPTS && is_transient_fs_error(&err);
                last_err = Some(err);
                if retry {
                    thread::sleep(Duration::from_millis(ARCHIVE_RENAME_RETRY_DELAY_MS));
                } else {
                    break;
                }
            }
        }
    }

    fs::copy(src, dst).map_err(|copy_err| {
        let rename_msg = last_err
            .map(|e| e.to_string())
            .unwrap_or_else(|| "unknown error".to_string());
        AppError::DbError(format!(
            "Failed to archive '{}' to '{}' (rename: {rename_msg}; copy: {copy_err})",
            src.display(),
            dst.display()
        ))
    })?;
    fs::remove_file(src).map_err(|rm_err| {
        AppError::DbError(format!(
            "Archived '{}' to '{}' but failed to remove original: {rm_err}",
            src.display(),
            dst.display()
        ))
    })?;
    Ok(())
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct SyncStateRow {
    vault_dir: String,
    project_id: String,
    file_name: String,
    last_file_hash: String,
    last_db_hash: String,
    last_task_ids: Vec<String>,
    synced_at: i64,
}

fn parse_task_ids_json(raw: &str) -> Vec<String> {
    serde_json::from_str::<Vec<String>>(raw).unwrap_or_default()
}

fn load_sync_states_for_vault(
    conn: &Connection,
    vault_key: &str,
) -> AppResult<HashMap<String, SyncStateRow>> {
    let mut stmt = conn.prepare(
        "SELECT vault_dir, project_id, file_name, last_file_hash, last_db_hash, last_task_ids, synced_at
         FROM obsidian_sync_state
         WHERE vault_dir = ?1",
    )?;
    let rows = stmt.query_map(params![vault_key], |row| {
        let ids_json: String = row.get(5)?;
        Ok(SyncStateRow {
            vault_dir: row.get(0)?,
            project_id: row.get(1)?,
            file_name: row.get(2)?,
            last_file_hash: row.get(3)?,
            last_db_hash: row.get(4)?,
            last_task_ids: parse_task_ids_json(&ids_json),
            synced_at: row.get(6)?,
        })
    })?;

    let mut map = HashMap::new();
    for row in rows {
        let state = row?;
        map.insert(state.project_id.clone(), state);
    }
    Ok(map)
}

fn load_sync_state(
    conn: &Connection,
    vault_key: &str,
    project_id: &str,
) -> AppResult<Option<SyncStateRow>> {
    conn.query_row(
        "SELECT vault_dir, project_id, file_name, last_file_hash, last_db_hash, last_task_ids, synced_at
         FROM obsidian_sync_state
         WHERE vault_dir = ?1 AND project_id = ?2",
        params![vault_key, project_id],
        |row| {
            let ids_json: String = row.get(5)?;
            Ok(SyncStateRow {
                vault_dir: row.get(0)?,
                project_id: row.get(1)?,
                file_name: row.get(2)?,
                last_file_hash: row.get(3)?,
                last_db_hash: row.get(4)?,
                last_task_ids: parse_task_ids_json(&ids_json),
                synced_at: row.get(6)?,
            })
        },
    )
    .optional()
    .map_err(Into::into)
}

fn upsert_sync_state(conn: &Connection, state: &SyncStateRow) -> AppResult<()> {
    let mut sorted_ids = state.last_task_ids.clone();
    sorted_ids.sort();
    sorted_ids.dedup();
    let ids_json = serde_json::to_string(&sorted_ids)
        .map_err(|e| AppError::DbError(format!("Failed to serialize sync task IDs: {e}")))?;

    conn.execute(
        "INSERT INTO obsidian_sync_state (
             vault_dir, project_id, file_name, last_file_hash, last_db_hash, last_task_ids, synced_at
         )
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
         ON CONFLICT(vault_dir, project_id) DO UPDATE SET
             file_name = excluded.file_name,
             last_file_hash = excluded.last_file_hash,
             last_db_hash = excluded.last_db_hash,
             last_task_ids = excluded.last_task_ids,
             synced_at = excluded.synced_at",
        params![
            state.vault_dir,
            state.project_id,
            state.file_name,
            state.last_file_hash,
            state.last_db_hash,
            ids_json,
            state.synced_at,
        ],
    )?;
    Ok(())
}

fn delete_sync_state(conn: &Connection, vault_key: &str, project_id: &str) -> AppResult<()> {
    conn.execute(
        "DELETE FROM obsidian_sync_state WHERE vault_dir = ?1 AND project_id = ?2",
        params![vault_key, project_id],
    )?;
    Ok(())
}

struct DbProjectSnapshot {
    project: ProjectSummaryDto,
    tasks: Vec<TaskDto>,
    markdown: String,
    hash_u64: u64,
    hash_hex: String,
    task_ids: Vec<String>,
    target_file_name: String,
}

impl DbProjectSnapshot {
    fn from_parts(project: ProjectSummaryDto, tasks: Vec<TaskDto>) -> Self {
        let markdown = serialize_project_markdown(&project, &tasks);
        let hash_u64 = hash_content_u64(markdown.as_bytes());
        let hash_hex = hash_hex(hash_u64);
        let mut task_ids: Vec<String> = tasks.iter().map(|t| t.id.clone()).collect();
        task_ids.sort();
        let target_file_name = project_filename(&project.name, &project.id);
        Self {
            project,
            tasks,
            markdown,
            hash_u64,
            hash_hex,
            task_ids,
            target_file_name,
        }
    }
}

fn load_all_db_project_snapshots(
    conn: &Connection,
) -> AppResult<HashMap<String, DbProjectSnapshot>> {
    let tx = Transaction::new_unchecked(conn, TransactionBehavior::Deferred)?;
    let projects = projects_repo::list_project_summaries(&tx)?;
    let mut snapshots = HashMap::with_capacity(projects.len());
    for project in projects {
        let tasks = tasks_repo::list_tasks_for_project(&tx, &project.id)?;
        let snapshot = DbProjectSnapshot::from_parts(project, tasks);
        snapshots.insert(snapshot.project.id.clone(), snapshot);
    }
    tx.commit()?;
    Ok(snapshots)
}

fn load_db_project_snapshot(
    conn: &Connection,
    project_id: &str,
) -> AppResult<Option<DbProjectSnapshot>> {
    let tx = Transaction::new_unchecked(conn, TransactionBehavior::Deferred)?;
    let project = match projects_repo::get_project_summary(&tx, project_id) {
        Ok(p) => p,
        Err(AppError::NotFound(_)) => {
            tx.commit()?;
            return Ok(None);
        }
        Err(err) => return Err(err),
    };
    let tasks = tasks_repo::list_tasks_for_project(&tx, &project.id)?;
    tx.commit()?;
    Ok(Some(DbProjectSnapshot::from_parts(project, tasks)))
}

struct DiskProjectFile {
    path: PathBuf,
    file_name: String,
    content: String,
    hash_u64: u64,
    hash_hex: String,
}

fn read_disk_project_file(path: &Path) -> AppResult<Option<DiskProjectFile>> {
    let bytes = match fs::read(path) {
        Ok(b) => b,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => {
            return Err(AppError::DbError(format!(
                "Failed to read Markdown file '{}': {e}",
                path.display()
            )));
        }
    };
    let Ok(content) = String::from_utf8(bytes) else {
        return Ok(None);
    };
    let hash_u64 = hash_content_u64(content.as_bytes());
    let file_name = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("project.md")
        .to_string();
    Ok(Some(DiskProjectFile {
        path: path.to_path_buf(),
        file_name,
        content,
        hash_u64,
        hash_hex: hash_hex(hash_u64),
    }))
}

/// Extracts the `id:` scalar from a TaskHUD YAML frontmatter block without failing on body errors.
fn extract_frontmatter_project_id(content: &str) -> Option<String> {
    if !has_taskhud_frontmatter(content) {
        return None;
    }
    let normalized = content
        .strip_prefix('\u{FEFF}')
        .unwrap_or(content)
        .replace("\r\n", "\n");
    let mut lines = normalized.lines();
    if lines.next()?.trim() != "---" {
        return None;
    }
    for line in lines {
        let trimmed = line.trim();
        if trimmed == "---" {
            return None;
        }
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        if let Some((key, val)) = trimmed.split_once(':') {
            if key.trim() == "id" {
                if let Ok(unescaped) = unescape_yaml_scalar(val) {
                    let id = unescaped.trim();
                    if !id.is_empty() {
                        return Some(id.to_string());
                    }
                }
            }
        }
    }
    None
}

/// Extracts all task IDs explicitly stamped as `<!-- taskhud:id=... -->` in Markdown text.
fn extract_stamped_task_ids(content: &str) -> HashSet<String> {
    let mut ids = HashSet::new();
    for line in content.lines() {
        let trimmed = line.trim_end();
        if let Some(without_close) = trimmed.strip_suffix("-->") {
            if let Some(start_idx) = without_close.rfind("<!--") {
                let comment_body = without_close[start_idx + 4..].trim();
                if let Some(kv_str) = comment_body.strip_prefix("taskhud:") {
                    for part in kv_str.split(',') {
                        if let Some((k, v)) = part.split_once('=') {
                            if k.trim() == "id" {
                                let val = v.trim();
                                if !val.is_empty() {
                                    ids.insert(val.to_string());
                                }
                            }
                        }
                    }
                }
            }
        }
    }
    ids
}

fn ensure_active_project_tx(tx: &Transaction<'_>, now: i64) -> AppResult<()> {
    let current_active: Option<String> = tx
        .query_row(
            "SELECT value FROM app_settings WHERE key = ?1",
            params![settings_repo::KEY_ACTIVE_PROJECT_ID],
            |row| row.get::<_, String>(0),
        )
        .optional()?
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());

    let current_valid = match current_active.as_deref() {
        Some(active_id) => tx
            .query_row(
                "SELECT 1 FROM projects WHERE id = ?1",
                params![active_id],
                |row| row.get::<_, i64>(0),
            )
            .optional()?
            .is_some(),
        None => false,
    };

    if !current_valid {
        let fallback: Option<String> = tx
            .query_row(
                "SELECT id FROM projects
                 ORDER BY
                     CASE status
                         WHEN 'active' THEN 0
                         WHEN 'paused' THEN 1
                         ELSE 2
                     END ASC,
                     sort_order ASC,
                     created_at ASC
                 LIMIT 1",
                [],
                |row| row.get(0),
            )
            .optional()?;
        if let Some(id) = fallback {
            tx.execute(
                "INSERT INTO app_settings (key, value, updated_at)
                 VALUES (?1, ?2, ?3)
                 ON CONFLICT(key) DO UPDATE SET value = excluded.value, updated_at = excluded.updated_at",
                params![settings_repo::KEY_ACTIVE_PROJECT_ID, id, now],
            )?;
        }
    }
    Ok(())
}

fn apply_markdown_upsert(
    conn: &Connection,
    parsed: &ParsedMarkdownProject,
    options: &MarkdownUpsertOptions<'_>,
) -> AppResult<()> {
    let now = now_ms();
    let tx = Transaction::new_unchecked(conn, TransactionBehavior::Immediate)?;
    upsert_parsed_markdown_project_tx_with_options(&tx, parsed, now, options)?;
    tx.execute(
        "INSERT INTO app_settings (key, value, updated_at)
         VALUES (?1, 'true', ?2)
         ON CONFLICT(key) DO UPDATE SET value = excluded.value, updated_at = excluded.updated_at",
        params![settings_repo::KEY_HAS_SEEDED, now],
    )?;
    ensure_active_project_tx(&tx, now)?;
    tx.commit()?;
    Ok(())
}

/// Writes `content` atomically to `target_path`, recording its normalized hash BEFORE writing
/// and again after creation so concurrent `notify` events recognize TaskHUD's own writes as echoes.
fn write_tracked_markdown(
    target_path: &Path,
    content: &str,
    content_hash_u64: u64,
    hashes: &mut HashMap<PathBuf, u64>,
) -> AppResult<()> {
    let pre_key = normalize_path_key(target_path);
    hashes.insert(pre_key, content_hash_u64);
    write_utf8_file(target_path, content)?;
    let post_key = normalize_path_key(target_path);
    hashes.insert(post_key, content_hash_u64);
    Ok(())
}

#[derive(Debug, Default, Clone, Copy)]
struct ReconcileOutcome {
    db_changed: bool,
    disk_written: bool,
}

/// Scans `vault_dir` for existing syncable TaskHUD `.md` files and returns
/// `project_id -> Vec<PathBuf>` so duplicate project IDs are detected instead of silently overwritten.
///
/// Non-UTF-8 unrelated `.md` files, conflict copies, and `.taskhud-archive/` are skipped cleanly.
fn scan_existing_taskhud_files(vault_dir: &Path) -> HashMap<String, Vec<PathBuf>> {
    let mut map: HashMap<String, Vec<PathBuf>> = HashMap::new();
    let Ok(entries) = fs::read_dir(vault_dir) else {
        return map;
    };
    let mut paths: Vec<PathBuf> = entries
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.is_file() && is_syncable_markdown_path(path))
        .collect();
    paths.sort();

    for path in paths {
        let Ok(bytes) = fs::read(&path) else {
            continue;
        };
        let Ok(content) = String::from_utf8(bytes) else {
            continue;
        };
        if let Some(project_id) = extract_frontmatter_project_id(&content) {
            map.entry(project_id).or_default().push(path);
        }
    }
    map
}

struct ReconcileContext<'a> {
    vault_dir: &'a Path,
    vault_key: &'a str,
    hashes: &'a mut HashMap<PathBuf, u64>,
}

/// Finalizes a Case 8 new-vault-file import after `parsed` has been persisted in SQLite.
fn finalize_new_vault_file_import(
    conn: &Connection,
    ctx: &mut ReconcileContext<'_>,
    project_id: &str,
    disk_file: &DiskProjectFile,
) -> AppResult<ReconcileOutcome> {
    let post_db = load_db_project_snapshot(conn, project_id)?
        .ok_or_else(|| AppError::NotFound(format!("Project '{project_id}'")))?;
    let stamped_ids = extract_stamped_task_ids(&disk_file.content);
    let minted_new_ids = post_db.tasks.iter().any(|t| !stamped_ids.contains(&t.id));

    let (final_file_hash, disk_written) = if minted_new_ids {
        write_tracked_markdown(
            &disk_file.path,
            &post_db.markdown,
            post_db.hash_u64,
            ctx.hashes,
        )?;
        (post_db.hash_hex.clone(), true)
    } else {
        ctx.hashes
            .insert(normalize_path_key(&disk_file.path), disk_file.hash_u64);
        (disk_file.hash_hex.clone(), false)
    };

    upsert_sync_state(
        conn,
        &SyncStateRow {
            vault_dir: ctx.vault_key.to_string(),
            project_id: project_id.to_string(),
            file_name: disk_file.file_name.clone(),
            last_file_hash: final_file_hash,
            last_db_hash: post_db.hash_hex.clone(),
            last_task_ids: post_db.task_ids.clone(),
            synced_at: now_ms(),
        },
    )?;

    Ok(ReconcileOutcome {
        db_changed: true,
        disk_written,
    })
}

/// Executes the unified 3-way reconciliation matrix for a single `project_id`.
fn reconcile_single_project(
    conn: &Connection,
    ctx: &mut ReconcileContext<'_>,
    project_id: &str,
    db: Option<&DbProjectSnapshot>,
    disk: Option<&DiskProjectFile>,
    base: Option<&SyncStateRow>,
) -> AppResult<ReconcileOutcome> {
    match (db, disk, base) {
        // Case 1 / 2 / 3 / 4: Exists on DB, Disk, and SyncState base.
        (Some(db_snap), Some(disk_file), Some(base_row)) => {
            let disk_changed = disk_file.hash_hex != base_row.last_file_hash;
            let db_changed = db_snap.hash_hex != base_row.last_db_hash;

            match (disk_changed, db_changed) {
                // Case 1: Unchanged — strict no-op (0 DB writes, 0 disk writes).
                (false, false) => {
                    ctx.hashes
                        .insert(normalize_path_key(&disk_file.path), disk_file.hash_u64);
                    Ok(ReconcileOutcome::default())
                }

                // Case 2: DB-only changed — atomic export DB -> Disk, remove stale renamed file.
                (false, true) => {
                    let target_path = ctx.vault_dir.join(&db_snap.target_file_name);
                    write_tracked_markdown(
                        &target_path,
                        &db_snap.markdown,
                        db_snap.hash_u64,
                        ctx.hashes,
                    )?;

                    let old_key = normalize_path_key(&disk_file.path);
                    let new_key = normalize_path_key(&target_path);
                    if old_key != new_key && disk_file.path.exists() {
                        let _ = fs::remove_file(&disk_file.path);
                        ctx.hashes.remove(&old_key);
                    }

                    upsert_sync_state(
                        conn,
                        &SyncStateRow {
                            vault_dir: ctx.vault_key.to_string(),
                            project_id: project_id.to_string(),
                            file_name: db_snap.target_file_name.clone(),
                            last_file_hash: db_snap.hash_hex.clone(),
                            last_db_hash: db_snap.hash_hex.clone(),
                            last_task_ids: db_snap.task_ids.clone(),
                            synced_at: now_ms(),
                        },
                    )?;

                    Ok(ReconcileOutcome {
                        db_changed: false,
                        disk_written: true,
                    })
                }

                // Case 3: Disk-only changed — parse + base-diff upsert + mass-delete guard.
                (true, false) => {
                    let parsed = parse_project_markdown(&disk_file.content)?;
                    let base_ids: HashSet<String> =
                        base_row.last_task_ids.iter().cloned().collect();
                    let options = MarkdownUpsertOptions {
                        base_task_ids: Some(&base_ids),
                        enforce_mass_delete_guard: true,
                    };
                    apply_markdown_upsert(conn, &parsed, &options)?;

                    let post_db = load_db_project_snapshot(conn, project_id)?
                        .ok_or_else(|| AppError::NotFound(format!("Project '{project_id}'")))?;
                    let stamped_ids = extract_stamped_task_ids(&disk_file.content);
                    let minted_new_ids = post_db.tasks.iter().any(|t| !stamped_ids.contains(&t.id));

                    let (final_file_hash, disk_written) = if minted_new_ids {
                        write_tracked_markdown(
                            &disk_file.path,
                            &post_db.markdown,
                            post_db.hash_u64,
                            ctx.hashes,
                        )?;
                        (post_db.hash_hex.clone(), true)
                    } else {
                        ctx.hashes
                            .insert(normalize_path_key(&disk_file.path), disk_file.hash_u64);
                        (disk_file.hash_hex.clone(), false)
                    };

                    upsert_sync_state(
                        conn,
                        &SyncStateRow {
                            vault_dir: ctx.vault_key.to_string(),
                            project_id: project_id.to_string(),
                            file_name: disk_file.file_name.clone(),
                            last_file_hash: final_file_hash,
                            last_db_hash: post_db.hash_hex.clone(),
                            last_task_ids: post_db.task_ids.clone(),
                            synced_at: now_ms(),
                        },
                    )?;

                    Ok(ReconcileOutcome {
                        db_changed: true,
                        disk_written,
                    })
                }

                // Case 4: Both changed — conflict copy + base-diff merge + re-export.
                (true, true) => {
                    let base_ids: HashSet<String> =
                        base_row.last_task_ids.iter().cloned().collect();
                    reconcile_conflict_merge(conn, ctx, project_id, db_snap, disk_file, &base_ids)
                }
            }
        }

        // Case 5: Deleted in DB (`!db_exists && base_exists`) — archive non-destructively into
        // `<vault>/.taskhud-archive/` (or `<stem>.conflict-<ts>.md` on delete-vs-edit conflict)
        // and delete the `obsidian_sync_state` row so the project never resurrects on restart.
        (None, maybe_disk, Some(base_row)) => {
            let mut archived = false;
            if let Some(disk_file) = maybe_disk {
                let is_edit_conflict = disk_file.hash_hex != base_row.last_file_hash;
                let archive_path =
                    next_archive_path(ctx.vault_dir, &disk_file.file_name, is_edit_conflict);
                move_file_to_archive(&disk_file.path, &archive_path)?;
                ctx.hashes.remove(&normalize_path_key(&disk_file.path));
                archived = true;
            }
            delete_sync_state(conn, ctx.vault_key, project_id)?;
            Ok(ReconcileOutcome {
                db_changed: false,
                disk_written: archived,
            })
        }

        // Case 6 & Brand-new DB project (`db_exists && !disk_exists`):
        // Never delete the SQLite project; atomically export DB -> Disk and update sync state.
        (Some(db_snap), None, _) => {
            let target_path = ctx.vault_dir.join(&db_snap.target_file_name);
            write_tracked_markdown(
                &target_path,
                &db_snap.markdown,
                db_snap.hash_u64,
                ctx.hashes,
            )?;

            upsert_sync_state(
                conn,
                &SyncStateRow {
                    vault_dir: ctx.vault_key.to_string(),
                    project_id: project_id.to_string(),
                    file_name: db_snap.target_file_name.clone(),
                    last_file_hash: db_snap.hash_hex.clone(),
                    last_db_hash: db_snap.hash_hex.clone(),
                    last_task_ids: db_snap.task_ids.clone(),
                    synced_at: now_ms(),
                },
            )?;

            Ok(ReconcileOutcome {
                db_changed: false,
                disk_written: true,
            })
        }

        // Case 7: First-time v2 -> v3 upgrade (`db_exists && disk_exists && !base_exists`).
        (Some(db_snap), Some(disk_file), None) => {
            if disk_file.hash_hex == db_snap.hash_hex {
                // Equal after CRLF normalization -> strict no-op + seed sync_state.
                ctx.hashes
                    .insert(normalize_path_key(&disk_file.path), disk_file.hash_u64);
                upsert_sync_state(
                    conn,
                    &SyncStateRow {
                        vault_dir: ctx.vault_key.to_string(),
                        project_id: project_id.to_string(),
                        file_name: disk_file.file_name.clone(),
                        last_file_hash: disk_file.hash_hex.clone(),
                        last_db_hash: db_snap.hash_hex.clone(),
                        last_task_ids: db_snap.task_ids.clone(),
                        synced_at: now_ms(),
                    },
                )?;
                Ok(ReconcileOutcome::default())
            } else {
                // Divergent without a prior base -> follow Conflict (4) with empty base_task_ids
                // so zero offline edits on either side are lost.
                let empty_base_ids: HashSet<String> = HashSet::new();
                reconcile_conflict_merge(conn, ctx, project_id, db_snap, disk_file, &empty_base_ids)
            }
        }

        // Case 8: New vault file (`!db_exists && disk_exists && !base_exists`).
        (None, Some(disk_file), None) => {
            let parsed = parse_project_markdown(&disk_file.content)?;
            let options = MarkdownUpsertOptions {
                base_task_ids: None,
                enforce_mass_delete_guard: true,
            };
            apply_markdown_upsert(conn, &parsed, &options)?;
            finalize_new_vault_file_import(conn, ctx, &parsed.id, disk_file)
        }

        (None, None, None) => Ok(ReconcileOutcome::default()),
    }
}

/// Resolves a Case 4 / Case 7 conflict by validating & merging disk edits using base-diff
/// semantics, preserving the pre-merge DB markdown in `<stem>.conflict.md`, and atomically
/// re-exporting the merged DB state.
fn reconcile_conflict_merge(
    conn: &Connection,
    ctx: &mut ReconcileContext<'_>,
    project_id: &str,
    pre_merge_db: &DbProjectSnapshot,
    disk_file: &DiskProjectFile,
    base_task_ids: &HashSet<String>,
) -> AppResult<ReconcileOutcome> {
    // Parse disk file first; if invalid or mass-delete guard rejects, skip overwrite and
    // preserve both DB and disk safely without creating duplicate conflict copies.
    let parsed = parse_project_markdown(&disk_file.content)?;
    let options = MarkdownUpsertOptions {
        base_task_ids: Some(base_task_ids),
        enforce_mass_delete_guard: true,
    };
    apply_markdown_upsert(conn, &parsed, &options)?;

    // Atomically write pre-merge DB markdown snapshot to `<stem>.conflict.md` (or timestamped).
    let conflict_path = next_conflict_copy_path(ctx.vault_dir, &disk_file.file_name);
    write_utf8_file(&conflict_path, &pre_merge_db.markdown)?;

    // Re-export merged DB state and update sync_state.
    let merged_db = load_db_project_snapshot(conn, project_id)?
        .ok_or_else(|| AppError::NotFound(format!("Project '{project_id}'")))?;
    let target_path = ctx.vault_dir.join(&merged_db.target_file_name);
    write_tracked_markdown(
        &target_path,
        &merged_db.markdown,
        merged_db.hash_u64,
        ctx.hashes,
    )?;

    let old_key = normalize_path_key(&disk_file.path);
    let new_key = normalize_path_key(&target_path);
    if old_key != new_key && disk_file.path.exists() {
        let _ = fs::remove_file(&disk_file.path);
        ctx.hashes.remove(&old_key);
    }

    upsert_sync_state(
        conn,
        &SyncStateRow {
            vault_dir: ctx.vault_key.to_string(),
            project_id: project_id.to_string(),
            file_name: merged_db.target_file_name.clone(),
            last_file_hash: merged_db.hash_hex.clone(),
            last_db_hash: merged_db.hash_hex.clone(),
            last_task_ids: merged_db.task_ids.clone(),
            synced_at: now_ms(),
        },
    )?;

    Ok(ReconcileOutcome {
        db_changed: true,
        disk_written: true,
    })
}

/// Runs the unified 3-way reconciliation pass across all projects in `conn`, `vault_dir`, and
/// `obsidian_sync_state`.
///
/// Updates `hashes` BEFORE writing to disk so a concurrent `notify` watcher immediately
/// recognizes TaskHUD's own write as an echo and ignores it.
///
/// Returns the number of vault files written during this pass.
pub fn sync_db_to_vault_once(
    conn: &Connection,
    vault_dir: &Path,
    hashes: &mut HashMap<PathBuf, u64>,
) -> AppResult<usize> {
    let (written, _warnings) = sync_db_to_vault_once_detailed(conn, vault_dir, hashes)?;
    Ok(written)
}

fn sync_db_to_vault_once_detailed(
    conn: &Connection,
    vault_dir: &Path,
    hashes: &mut HashMap<PathBuf, u64>,
) -> AppResult<(usize, Vec<String>)> {
    fs::create_dir_all(vault_dir).map_err(|e| {
        AppError::DbError(format!(
            "Failed to create Obsidian vault directory '{}': {e}",
            vault_dir.display()
        ))
    })?;

    let vault_key = normalize_vault_dir_key(vault_dir);
    let db_snapshots = load_all_db_project_snapshots(conn)?;
    let existing_by_id = scan_existing_taskhud_files(vault_dir);
    let sync_states = load_sync_states_for_vault(conn, &vault_key)?;

    let mut all_project_ids: BTreeSet<String> = BTreeSet::new();
    all_project_ids.extend(db_snapshots.keys().cloned());
    all_project_ids.extend(existing_by_id.keys().cloned());
    all_project_ids.extend(sync_states.keys().cloned());

    let mut ctx = ReconcileContext {
        vault_dir,
        vault_key: &vault_key,
        hashes,
    };
    let mut files_written: usize = 0;
    let mut warnings: Vec<String> = Vec::new();

    for project_id in all_project_ids {
        let disk_paths = existing_by_id.get(&project_id);
        if let Some(paths) = disk_paths {
            if paths.len() > 1 {
                let file_names: Vec<String> = paths
                    .iter()
                    .filter_map(|p| p.file_name().and_then(|n| n.to_str()).map(str::to_string))
                    .collect();
                let msg = format!(
                    "Duplicate project id '{project_id}' found in {} vault files ({}); skipped without deleting",
                    paths.len(),
                    file_names.join(", ")
                );
                eprintln!("[taskhud-obsidian] {msg}");
                warnings.push(msg);
                continue;
            }
        }

        let db_snap = db_snapshots.get(&project_id);
        let base_row = sync_states.get(&project_id);
        let disk_file = match disk_paths.and_then(|paths| paths.first()) {
            Some(path) => read_disk_project_file(path)?,
            None => None,
        };

        match reconcile_single_project(
            conn,
            &mut ctx,
            &project_id,
            db_snap,
            disk_file.as_ref(),
            base_row,
        ) {
            Ok(outcome) => {
                if outcome.disk_written {
                    files_written += 1;
                }
            }
            Err(AppError::ValidationError(msg)) => {
                // Preserve both DB and disk safely when an individual note has invalid syntax
                // or triggers the mass-delete guard, without blocking other projects.
                let warning = format!("Skipped project '{project_id}': {msg}");
                eprintln!("[taskhud-obsidian] {warning}");
                warnings.push(warning);
            }
            Err(err) => return Err(err),
        }
    }

    Ok((files_written, warnings))
}

/// Reconciles a single Markdown file against SQLite and `obsidian_sync_state` using the same
/// 3-way reconcile matrix as full-vault sync.
///
/// Returns `Ok(true)` if SQLite was updated, or `Ok(false)` if ignored (echo, unchanged,
/// conflict copy, archive, or unrelated note).
pub fn sync_file_to_db_once(
    conn: &mut Connection,
    file_path: &Path,
    hashes: &mut HashMap<PathBuf, u64>,
) -> AppResult<bool> {
    let (changed, _warning) = sync_file_to_db_once_detailed(conn, file_path, hashes)?;
    Ok(changed)
}

fn sync_file_to_db_once_detailed(
    conn: &mut Connection,
    file_path: &Path,
    hashes: &mut HashMap<PathBuf, u64>,
) -> AppResult<(bool, Option<String>)> {
    if !is_syncable_markdown_path(file_path) || !file_path.is_file() {
        return Ok((false, None));
    }

    let Some(disk_file) = read_disk_project_file(file_path)? else {
        return Ok((false, None));
    };

    let key = normalize_path_key(file_path);
    if hashes.get(&key) == Some(&disk_file.hash_u64) {
        // Echo from our own write or unchanged file — ignore safely.
        return Ok((false, None));
    }

    if !has_taskhud_frontmatter(&disk_file.content) {
        return Ok((false, None));
    }

    let project_id = match extract_frontmatter_project_id(&disk_file.content) {
        Some(id) => id,
        None => return Ok((false, None)),
    };

    let vault_dir = file_path.parent().unwrap_or_else(|| Path::new("."));
    let existing_by_id = scan_existing_taskhud_files(vault_dir);
    if let Some(paths) = existing_by_id.get(&project_id) {
        if paths.len() > 1 {
            let file_names: Vec<String> = paths
                .iter()
                .filter_map(|p| p.file_name().and_then(|n| n.to_str()).map(str::to_string))
                .collect();
            let msg = format!(
                "Duplicate project id '{project_id}' found in {} vault files ({}); skipped without deleting",
                paths.len(),
                file_names.join(", ")
            );
            eprintln!("[taskhud-obsidian] {msg}");
            return Ok((false, Some(msg)));
        }
    }

    let vault_key = normalize_vault_dir_key(vault_dir);
    let db_snap = load_db_project_snapshot(conn, &project_id)?;
    let base_row = load_sync_state(conn, &vault_key, &project_id)?;
    let mut ctx = ReconcileContext {
        vault_dir,
        vault_key: &vault_key,
        hashes,
    };

    let outcome = if db_snap.is_none() && base_row.is_none() {
        // Case 8: New vault file — reuse `upsert_parsed_markdown_project` directly.
        let parsed = parse_project_markdown(&disk_file.content)?;
        upsert_parsed_markdown_project(conn, &parsed)?;
        finalize_new_vault_file_import(conn, &mut ctx, &parsed.id, &disk_file)?
    } else {
        reconcile_single_project(
            conn,
            &mut ctx,
            &project_id,
            db_snap.as_ref(),
            Some(&disk_file),
            base_row.as_ref(),
        )?
    };

    Ok((outcome.db_changed, None))
}

fn set_last_error(slot: &Arc<Mutex<Option<String>>>, err: Option<String>) {
    let mut guard = slot.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    *guard = err;
}

fn join_warnings(warnings: &[String]) -> Option<String> {
    if warnings.is_empty() {
        None
    } else {
        Some(warnings.join("; "))
    }
}

/// Live 2-way background mirror between TaskHUD's SQLite WAL database and an Obsidian Vault folder.
pub struct ObsidianMirror {
    vault_dir: PathBuf,
    db_path: PathBuf,
    stop_flag: Arc<AtomicBool>,
    sync_lock: Arc<Mutex<()>>,
    last_hashes: Arc<Mutex<HashMap<PathBuf, u64>>>,
    last_synced_at: Arc<Mutex<Option<i64>>>,
    last_error: Arc<Mutex<Option<String>>>,
    watcher: Option<RecommendedWatcher>,
    worker_thread: Option<JoinHandle<()>>,
}

impl ObsidianMirror {
    /// Starts the 2-way Obsidian mirror:
    /// 1. Ensures `vault_dir` exists and runs an initial 3-way reconciliation pass against
    ///    `obsidian_sync_state`.
    /// 2. Starts a `notify::recommended_watcher` with a `400ms` debounce worker thread.
    /// 3. Watches `PRAGMA data_version` on the SQLite WAL database to push external Desktop/CLI/MCP
    ///    writes back into the vault automatically.
    pub fn start(vault_dir: PathBuf, db_path: PathBuf) -> AppResult<Self> {
        fs::create_dir_all(&vault_dir).map_err(|e| {
            AppError::DbError(format!(
                "Failed to create Obsidian vault directory '{}': {e}",
                vault_dir.display()
            ))
        })?;

        let mut conn = open_mirror_connection(&db_path)?;
        let sync_lock = Arc::new(Mutex::new(()));
        let last_hashes = Arc::new(Mutex::new(HashMap::new()));
        let last_synced_at = Arc::new(Mutex::new(None));
        let last_error = Arc::new(Mutex::new(None));

        // Capture `PRAGMA data_version` before `initial_reconcile` and before spawning the
        // worker thread so any external WAL commit arriving during or immediately after
        // `start()` is guaranteed to differ from `initial_data_version` (SQLite does not
        // increment `data_version` for writes performed on `conn` itself).
        let initial_data_version = db::get_data_version(&conn).unwrap_or(0);

        // Initial 3-way reconciliation pass before watching for live deltas.
        let initial_warnings = {
            let _sync_guard = sync_lock
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            let mut hashes = last_hashes
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            initial_reconcile(&mut conn, &vault_dir, &mut hashes)?
        };
        set_last_error(&last_error, join_warnings(&initial_warnings));
        {
            let mut ts = last_synced_at
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            *ts = Some(now_ms());
        }

        let (tx, rx) = mpsc::channel::<PathBuf>();
        let mut watcher = RecommendedWatcher::new(
            move |res: notify::Result<Event>| {
                if let Ok(event) = res {
                    let is_relevant = matches!(
                        event.kind,
                        EventKind::Create(_) | EventKind::Modify(_) | EventKind::Any
                    );
                    if !is_relevant {
                        return;
                    }
                    for path in event.paths {
                        if is_syncable_markdown_path(&path) {
                            let _ = tx.send(path);
                        }
                    }
                }
            },
            Config::default(),
        )
        .map_err(|e| AppError::DbError(format!("Failed to initialize file watcher: {e}")))?;

        watcher
            .watch(&vault_dir, RecursiveMode::NonRecursive)
            .map_err(|e| {
                AppError::DbError(format!(
                    "Failed to watch Obsidian vault '{}': {e}",
                    vault_dir.display()
                ))
            })?;

        let stop_flag = Arc::new(AtomicBool::new(false));
        let thread_stop = Arc::clone(&stop_flag);
        let thread_sync_lock = Arc::clone(&sync_lock);
        let thread_hashes = Arc::clone(&last_hashes);
        let thread_synced_at = Arc::clone(&last_synced_at);
        let thread_last_error = Arc::clone(&last_error);
        let thread_vault = vault_dir.clone();

        let loop_ctx = MirrorLoopContext {
            conn,
            vault_dir: thread_vault,
            rx,
            stop_flag: thread_stop,
            sync_lock: thread_sync_lock,
            last_hashes: thread_hashes,
            last_synced_at: thread_synced_at,
            last_error: thread_last_error,
            initial_data_version,
        };

        let worker_thread = thread::Builder::new()
            .name("taskhud-obsidian-mirror".to_string())
            .spawn(move || {
                run_mirror_loop(loop_ctx);
            })
            .map_err(|e| {
                AppError::DbError(format!(
                    "Failed to spawn Obsidian mirror worker thread: {e}"
                ))
            })?;

        Ok(Self {
            vault_dir,
            db_path,
            stop_flag,
            sync_lock,
            last_hashes,
            last_synced_at,
            last_error,
            watcher: Some(watcher),
            worker_thread: Some(worker_thread),
        })
    }

    /// Signals the background watcher loop to stop cleanly.
    ///
    /// Preserves `obsidian_sync_state` rows in SQLite so offline project deletions and edits
    /// are still reconciled accurately on restart.
    pub fn stop(&self) {
        self.stop_flag.store(true, Ordering::SeqCst);
    }

    /// Returns a snapshot of the mirror's current status for UI/CLI reporting.
    pub fn status(&self) -> ObsidianSyncStatusDto {
        let last_synced_at = *self
            .last_synced_at
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let synced_files = self
            .last_hashes
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .len();
        let last_error = self
            .last_error
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clone();

        ObsidianSyncStatusDto {
            enabled: !self.stop_flag.load(Ordering::SeqCst),
            vault_dir: Some(self.vault_dir.to_string_lossy().to_string()),
            last_synced_at,
            synced_files,
            last_error,
        }
    }

    pub fn vault_dir(&self) -> &Path {
        &self.vault_dir
    }

    pub fn db_path(&self) -> &Path {
        &self.db_path
    }

    /// Forces an immediate 3-way synchronization pass serialized against the background watcher.
    pub fn sync_now(&self) -> AppResult<usize> {
        let _sync_guard = self
            .sync_lock
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let conn = match open_mirror_connection(&self.db_path) {
            Ok(conn) => conn,
            Err(err) => {
                set_last_error(&self.last_error, Some(err.to_string()));
                return Err(err);
            }
        };
        let sync_res = {
            let mut hashes = self
                .last_hashes
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            sync_db_to_vault_once_detailed(&conn, &self.vault_dir, &mut hashes)
        };
        match sync_res {
            Ok((written, warnings)) => {
                set_last_error(&self.last_error, join_warnings(&warnings));
                if written > 0 {
                    let mut ts = self
                        .last_synced_at
                        .lock()
                        .unwrap_or_else(|poisoned| poisoned.into_inner());
                    *ts = Some(now_ms());
                }
                Ok(written)
            }
            Err(err) => {
                set_last_error(&self.last_error, Some(err.to_string()));
                Err(err)
            }
        }
    }
}

impl Drop for ObsidianMirror {
    fn drop(&mut self) {
        self.stop();
        // Drop watcher first so the channel sender closes and unblocks `rx.recv_timeout`.
        let _ = self.watcher.take();
        if let Some(handle) = self.worker_thread.take() {
            let _ = handle.join();
        }
    }
}

fn open_mirror_connection(db_path: &Path) -> AppResult<Connection> {
    let mut conn = Connection::open(db_path)?;
    db::configure_connection(&conn)?;
    migrations::run_migrations(&mut conn, Some(db_path))?;
    Ok(conn)
}

fn initial_reconcile(
    conn: &mut Connection,
    vault_dir: &Path,
    hashes: &mut HashMap<PathBuf, u64>,
) -> AppResult<Vec<String>> {
    let (_written, warnings) = sync_db_to_vault_once_detailed(conn, vault_dir, hashes)?;
    Ok(warnings)
}

struct MirrorLoopContext {
    conn: Connection,
    vault_dir: PathBuf,
    rx: mpsc::Receiver<PathBuf>,
    stop_flag: Arc<AtomicBool>,
    sync_lock: Arc<Mutex<()>>,
    last_hashes: Arc<Mutex<HashMap<PathBuf, u64>>>,
    last_synced_at: Arc<Mutex<Option<i64>>>,
    last_error: Arc<Mutex<Option<String>>>,
    initial_data_version: i64,
}

fn run_mirror_loop(ctx: MirrorLoopContext) {
    let MirrorLoopContext {
        mut conn,
        vault_dir,
        rx,
        stop_flag,
        sync_lock,
        last_hashes,
        last_synced_at,
        last_error,
        initial_data_version,
    } = ctx;

    let debounce = Duration::from_millis(DEFAULT_DEBOUNCE_MS);
    let db_check_interval = Duration::from_millis(DB_CHECK_INTERVAL_MS);
    let mut pending_files: HashMap<PathBuf, Instant> = HashMap::new();
    let mut last_data_version = initial_data_version;
    let mut last_db_check = Instant::now();

    while !stop_flag.load(Ordering::SeqCst) {
        match rx.recv_timeout(Duration::from_millis(POLL_TICK_MS)) {
            Ok(path) => {
                if is_syncable_markdown_path(&path) {
                    pending_files.insert(path, Instant::now());
                }
                while let Ok(more_path) = rx.try_recv() {
                    if is_syncable_markdown_path(&more_path) {
                        pending_files.insert(more_path, Instant::now());
                    }
                }
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {}
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
        }

        if stop_flag.load(Ordering::SeqCst) {
            break;
        }

        // Flush debounced file edits into SQLite under the shared sync mutex.
        let now_instant = Instant::now();
        let ready_paths: Vec<PathBuf> = pending_files
            .iter()
            .filter(|(_, ts)| now_instant.duration_since(**ts) >= debounce)
            .map(|(p, _)| p.clone())
            .collect();

        for path in ready_paths {
            pending_files.remove(&path);
            let res = {
                let _sync_guard = sync_lock
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner());
                let mut hashes = last_hashes
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner());
                sync_file_to_db_once_detailed(&mut conn, &path, &mut hashes)
            };
            match res {
                Ok((changed, Some(warning))) => {
                    set_last_error(&last_error, Some(warning));
                    if changed {
                        let mut ts = last_synced_at
                            .lock()
                            .unwrap_or_else(|poisoned| poisoned.into_inner());
                        *ts = Some(now_ms());
                    }
                }
                Ok((true, None)) => {
                    set_last_error(&last_error, None);
                    let mut ts = last_synced_at
                        .lock()
                        .unwrap_or_else(|poisoned| poisoned.into_inner());
                    *ts = Some(now_ms());
                }
                Ok((false, None)) => {}
                Err(err) => {
                    let msg = format!("Failed to sync '{}': {err}", path.display());
                    eprintln!("[taskhud-obsidian] {msg}");
                    set_last_error(&last_error, Some(msg));
                }
            }
        }

        // Detect external SQLite WAL commits via `PRAGMA data_version` and reconcile with vault.
        if now_instant.duration_since(last_db_check) >= db_check_interval {
            last_db_check = now_instant;
            match db::get_data_version(&conn) {
                Ok(current_ver) => {
                    if current_ver != last_data_version {
                        last_data_version = current_ver;
                        let res = {
                            let _sync_guard = sync_lock
                                .lock()
                                .unwrap_or_else(|poisoned| poisoned.into_inner());
                            let mut hashes = last_hashes
                                .lock()
                                .unwrap_or_else(|poisoned| poisoned.into_inner());
                            sync_db_to_vault_once_detailed(&conn, &vault_dir, &mut hashes)
                        };
                        match res {
                            Ok((written, warnings)) => {
                                set_last_error(&last_error, join_warnings(&warnings));
                                if written > 0 {
                                    let mut ts = last_synced_at
                                        .lock()
                                        .unwrap_or_else(|poisoned| poisoned.into_inner());
                                    *ts = Some(now_ms());
                                }
                            }
                            Err(err) => {
                                let msg = format!("Failed to reconcile vault: {err}");
                                eprintln!("[taskhud-obsidian] {msg}");
                                set_last_error(&last_error, Some(msg));
                            }
                        }
                    }
                }
                Err(err) => {
                    let msg = format!("Failed to check SQLite data_version: {err}");
                    eprintln!("[taskhud-obsidian] {msg}");
                    set_last_error(&last_error, Some(msg));
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::open_test_db;

    #[test]
    fn fnv1a64_is_deterministic_and_distinguishes_inputs() {
        let h1 = fnv1a64(b"TaskHUD Obsidian Sync");
        let h2 = fnv1a64(b"TaskHUD Obsidian Sync");
        let h3 = fnv1a64(b"TaskHUD Obsidian Sync!");
        assert_eq!(h1, h2);
        assert_ne!(h1, h3);
    }

    #[test]
    fn echo_loop_prevention_ignores_own_write_and_imports_external_edit() {
        let temp_vault =
            std::env::temp_dir().join(format!("taskhud_echo_test_{}", uuid::Uuid::new_v4()));

        let mut conn = open_test_db();
        let proj =
            projects_repo::create_project(&mut conn, "Mirror Core", "#F59E0B").expect("project");
        let t1 = tasks_repo::create_task(&mut conn, &proj.id, "Initial task").expect("t1");

        let mut hashes = HashMap::new();

        // 1. Export DB -> Vault writes 1 file.
        let written_first =
            sync_db_to_vault_once(&conn, &temp_vault, &mut hashes).expect("first sync to vault");
        assert_eq!(written_first, 1);

        let file_path = temp_vault.join(project_filename(&proj.name, &proj.id));
        assert!(file_path.exists());

        // 2. Immediate second DB -> Vault with no DB changes writes 0 files.
        let written_second =
            sync_db_to_vault_once(&conn, &temp_vault, &mut hashes).expect("second sync to vault");
        assert_eq!(written_second, 0);

        // 3. Echo check: reading our own file back into DB returns Ok(false) (echo ignored!).
        let echo_imported =
            sync_file_to_db_once(&mut conn, &file_path, &mut hashes).expect("echo check");
        assert!(
            !echo_imported,
            "sync_file_to_db_once must ignore echo of our own write"
        );

        // 4. Simulate an external Obsidian edit (user checks off t1 and adds a new pinned task).
        let existing_md = fs::read_to_string(&file_path).expect("read exported md");
        let edited_md = existing_md.replace("- [ ] Initial task", "- [x] Initial task")
            + "- [ ] ⚡ Added from Obsidian\n";
        fs::write(&file_path, edited_md.as_bytes()).expect("write external obsidian edit");

        // 5. Importing externally modified file returns Ok(true) and updates SQLite!
        let external_imported =
            sync_file_to_db_once(&mut conn, &file_path, &mut hashes).expect("import external edit");
        assert!(
            external_imported,
            "External file modification must be imported into SQLite"
        );

        let tasks = tasks_repo::list_tasks_for_project(&conn, &proj.id).expect("list tasks");
        assert_eq!(tasks.len(), 2);

        let done_t1 = tasks.iter().find(|t| t.id == t1.id).expect("find t1");
        assert!(done_t1.is_done);

        let new_pinned = tasks
            .iter()
            .find(|t| t.title == "Added from Obsidian")
            .expect("find newly added obsidian task");
        assert!(!new_pinned.is_done);
        assert!(new_pinned.is_pinned_next);

        // 6. Calling sync_file_to_db_once again without further edits returns Ok(false).
        let repeat_import =
            sync_file_to_db_once(&mut conn, &file_path, &mut hashes).expect("repeat check");
        assert!(!repeat_import);

        let _ = fs::remove_dir_all(&temp_vault);
    }

    #[test]
    fn obsidian_mirror_starts_syncs_and_stops_cleanly() {
        let base_dir =
            std::env::temp_dir().join(format!("taskhud_mirror_live_{}", uuid::Uuid::new_v4()));
        let data_dir = base_dir.join("data");
        let vault_dir = base_dir.join("vault");

        {
            let mut conn = db::init_database(&data_dir).expect("init db");
            let proj = projects_repo::create_project(&mut conn, "Live Sync", "#10B981")
                .expect("create project");
            tasks_repo::create_task(&mut conn, &proj.id, "Before mirror start").expect("t1");

            let db_path = data_dir.join(db::DB_FILENAME);
            let mirror =
                ObsidianMirror::start(vault_dir.clone(), db_path).expect("start obsidian mirror");

            let st = mirror.status();
            assert!(st.enabled);
            assert!(st.last_synced_at.is_some());
            assert!(st.synced_files >= 2); // Quickstart + Live Sync

            let live_file = vault_dir.join(project_filename(&proj.name, &proj.id));
            assert!(live_file.exists());

            // Commit a new task from a separate connection -> mirror detects via PRAGMA data_version.
            tasks_repo::create_task(&mut conn, &proj.id, "Pushed via WAL data_version")
                .expect("create t2");

            // Wait up to 2s for background loop to detect `data_version` and update vault file.
            let mut synced_from_db = false;
            for _ in 0..20 {
                if let Ok(content) = fs::read_to_string(&live_file) {
                    if content.contains("Pushed via WAL data_version") {
                        synced_from_db = true;
                        break;
                    }
                }
                thread::sleep(Duration::from_millis(100));
            }
            assert!(
                synced_from_db,
                "Mirror should push WAL DB change to Obsidian vault file automatically"
            );

            // Simulate editing the watched `.md` file externally (Obsidian -> SQLite via 400ms debounce).
            let current_md = fs::read_to_string(&live_file).expect("read live md");
            let updated_md = format!("{current_md}- [ ] Written live from Obsidian\n");
            fs::write(&live_file, updated_md.as_bytes()).expect("write external edit");

            let mut synced_from_vault = false;
            for _ in 0..30 {
                let tasks = tasks_repo::list_tasks_for_project(&conn, &proj.id)
                    .expect("query tasks from db");
                if tasks
                    .iter()
                    .any(|t| t.title == "Written live from Obsidian")
                {
                    synced_from_vault = true;
                    break;
                }
                thread::sleep(Duration::from_millis(100));
            }
            assert!(
                synced_from_vault,
                "Mirror should import debounced external Obsidian file edits into SQLite"
            );

            mirror.stop();
            assert!(!mirror.status().enabled);
        }

        let _ = fs::remove_dir_all(&base_dir);
    }

    #[test]
    fn helpers_filter_conflict_archive_and_normalize_keys_and_timestamps() {
        assert!(is_syncable_markdown_path(Path::new(
            "vault/alpha-12345678.md"
        )));
        assert!(!is_syncable_markdown_path(Path::new(
            "vault/alpha-12345678.conflict.md"
        )));
        assert!(!is_syncable_markdown_path(Path::new(
            "vault/alpha-12345678.conflict-20261223-120000.md"
        )));
        assert!(!is_syncable_markdown_path(Path::new(
            "vault/.taskhud-archive/alpha-12345678.md"
        )));
        assert!(!is_syncable_markdown_path(Path::new(
            "vault/.taskhud-archive/alpha-12345678.conflict-20261223-120000.md"
        )));
        assert!(!is_syncable_markdown_path(Path::new("vault/notes.txt")));

        assert_eq!(format_utc_timestamp_compact(0), "19700101-000000");
        assert_eq!(
            format_utc_timestamp_compact(1_709_210_096),
            "20240229-123456"
        );

        let temp_vault =
            std::env::temp_dir().join(format!("taskhud_norm_key_{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&temp_vault).expect("create temp vault");
        let k1 = normalize_vault_dir_key(&temp_vault);
        let k2 = normalize_vault_dir_key(&temp_vault.join("."));
        assert_eq!(k1, k2);
        #[cfg(target_os = "windows")]
        {
            assert!(!k1.starts_with(r"\\?\"));
            let slash_variant = PathBuf::from(k1.replace('\\', "/") + "/");
            assert_eq!(k1, normalize_vault_dir_key(&slash_variant));
        }
        let _ = fs::remove_dir_all(&temp_vault);
    }

    #[test]
    fn at01_concurrent_both_changed_conflict_preserves_all_edits_in_both_race_orders() {
        for db_first in [true, false] {
            let temp_vault = std::env::temp_dir().join(format!(
                "taskhud_at01_{}_{}",
                if db_first { "db_first" } else { "file_first" },
                uuid::Uuid::new_v4()
            ));

            let mut conn = open_test_db();
            let proj = projects_repo::create_project(&mut conn, "Race Project", "#F59E0B")
                .expect("create project");
            let t1 = tasks_repo::create_task(&mut conn, &proj.id, "T1 original").expect("t1");

            let mut hashes = HashMap::new();
            assert_eq!(
                sync_db_to_vault_once(&conn, &temp_vault, &mut hashes).expect("initial sync"),
                1
            );

            let file_path = temp_vault.join(project_filename(&proj.name, &proj.id));
            let base_md = fs::read_to_string(&file_path).expect("read base md");

            // Side 1 (Obsidian disk): modify T1 and add T_obs without TaskHUD id comment.
            let disk_edited = base_md.replace("T1 original", "T1 edited in Obsidian")
                + "- [ ] T_obs added in Obsidian\n";
            fs::write(&file_path, disk_edited.as_bytes()).expect("write disk edits");

            // Side 2 (SQLite DB): create T_db concurrently.
            let t_db = tasks_repo::create_task(&mut conn, &proj.id, "T_db added in SQLite")
                .expect("create T_db");

            if db_first {
                let written = sync_db_to_vault_once(&conn, &temp_vault, &mut hashes)
                    .expect("db_first sync_db_to_vault_once");
                assert_eq!(written, 1);
                let second = sync_file_to_db_once(&mut conn, &file_path, &mut hashes)
                    .expect("db_first follow-up sync_file_to_db_once");
                assert!(!second, "follow-up file sync must be an echo no-op");
            } else {
                let imported = sync_file_to_db_once(&mut conn, &file_path, &mut hashes)
                    .expect("file_first sync_file_to_db_once");
                assert!(imported);
                let second = sync_db_to_vault_once(&conn, &temp_vault, &mut hashes)
                    .expect("file_first follow-up sync_db_to_vault_once");
                assert_eq!(second, 0, "follow-up db sync must be a no-op");
            }

            // Assert T1 edit, T_obs, and T_db ALL survived in SQLite.
            let tasks = tasks_repo::list_tasks_for_project(&conn, &proj.id).expect("list tasks");
            assert_eq!(tasks.len(), 3, "Expected all 3 tasks to survive merge");
            assert!(
                tasks
                    .iter()
                    .any(|t| t.id == t1.id && t.title == "T1 edited in Obsidian"),
                "T1 edit from Obsidian must survive"
            );
            assert!(
                tasks.iter().any(|t| t.title == "T_obs added in Obsidian"),
                "T_obs from Obsidian must survive"
            );
            assert!(
                tasks
                    .iter()
                    .any(|t| t.id == t_db.id && t.title == "T_db added in SQLite"),
                "T_db from SQLite must survive"
            );

            // Assert merged `.md` file contains all 3 tasks with stamped IDs.
            let merged_md = fs::read_to_string(&file_path).expect("read merged md");
            assert!(merged_md.contains("T1 edited in Obsidian"));
            assert!(merged_md.contains("T_obs added in Obsidian"));
            assert!(merged_md.contains("T_db added in SQLite"));

            // Assert `.conflict.md` snapshot exists with pre-merge DB content and is ignored.
            let proj_file_name = project_filename(&proj.name, &proj.id);
            let stem = file_stem_without_md(&proj_file_name);
            let conflict_path = temp_vault.join(format!("{stem}.conflict.md"));
            assert!(
                conflict_path.is_file(),
                "Expected conflict copy at {}",
                conflict_path.display()
            );
            let conflict_md = fs::read_to_string(&conflict_path).expect("read conflict copy");
            assert!(conflict_md.contains("T1 original"));
            assert!(conflict_md.contains("T_db added in SQLite"));

            // Subsequent syncs ignore `.conflict.md` and perform 0 writes.
            assert!(
                !sync_file_to_db_once(&mut conn, &conflict_path, &mut hashes)
                    .expect("conflict copy must be ignored")
            );
            assert_eq!(
                sync_db_to_vault_once(&conn, &temp_vault, &mut hashes)
                    .expect("subsequent sync must be no-op"),
                0
            );
            assert_eq!(
                projects_repo::list_project_summaries(&conn)
                    .expect("list projects")
                    .len(),
                1
            );

            let _ = fs::remove_dir_all(&temp_vault);
        }
    }

    #[test]
    fn at02_deleted_project_archives_cleanly_and_handles_delete_vs_edit_conflict() {
        let temp_vault =
            std::env::temp_dir().join(format!("taskhud_at02_unit_{}", uuid::Uuid::new_v4()));

        let mut conn = open_test_db();
        let clean_proj = projects_repo::create_project(&mut conn, "Archive Clean", "#10B981")
            .expect("clean project");
        tasks_repo::create_task(&mut conn, &clean_proj.id, "Clean task").expect("clean task");

        let conflict_proj = projects_repo::create_project(&mut conn, "Archive Conflict", "#38BDF8")
            .expect("conflict project");
        tasks_repo::create_task(&mut conn, &conflict_proj.id, "Original conflict task")
            .expect("conflict task");

        let mut hashes = HashMap::new();
        assert_eq!(
            sync_db_to_vault_once(&conn, &temp_vault, &mut hashes).expect("initial sync"),
            2
        );

        let clean_file_name = project_filename(&clean_proj.name, &clean_proj.id);
        let clean_path = temp_vault.join(&clean_file_name);
        let conflict_file_name = project_filename(&conflict_proj.name, &conflict_proj.id);
        let conflict_path = temp_vault.join(&conflict_file_name);

        // Edit conflict_proj on disk before deleting both projects in SQLite.
        let edited_conflict = format!(
            "{}- [ ] Unsaved Obsidian edit before delete\n",
            fs::read_to_string(&conflict_path).expect("read conflict file")
        );
        fs::write(&conflict_path, edited_conflict.as_bytes()).expect("write conflict edit");

        projects_repo::delete_project(&mut conn, &clean_proj.id).expect("delete clean_proj");
        projects_repo::delete_project(&mut conn, &conflict_proj.id).expect("delete conflict_proj");

        // Reconcile archives both files without resurrecting either project.
        let ops = sync_db_to_vault_once(&conn, &temp_vault, &mut hashes).expect("archive sync");
        assert_eq!(ops, 2);

        assert!(
            projects_repo::list_project_summaries(&conn)
                .expect("list projects")
                .is_empty(),
            "Deleted projects must never resurrect"
        );
        assert!(!clean_path.exists());
        assert!(!conflict_path.exists());

        let archive_dir = temp_vault.join(ARCHIVE_DIR_NAME);
        let archived_clean = archive_dir.join(&clean_file_name);
        assert!(
            archived_clean.is_file(),
            "Cleanly deleted project must archive to .taskhud-archive/<file_name>"
        );

        let conflict_stem = file_stem_without_md(&conflict_file_name);
        let archived_conflicts: Vec<PathBuf> = fs::read_dir(&archive_dir)
            .expect("read archive dir")
            .flatten()
            .map(|e| e.path())
            .filter(|p| {
                p.file_name()
                    .and_then(|n| n.to_str())
                    .map(|n| n.starts_with(&format!("{conflict_stem}.conflict-")))
                    .unwrap_or(false)
            })
            .collect();
        assert_eq!(
            archived_conflicts.len(),
            1,
            "Delete-vs-edit conflict must move to .taskhud-archive/<stem>.conflict-<ts>.md"
        );
        let archived_conflict_text =
            fs::read_to_string(&archived_conflicts[0]).expect("read archived conflict");
        assert!(archived_conflict_text.contains("Unsaved Obsidian edit before delete"));

        // Sync state rows are deleted so future syncs remain strict no-ops.
        let vault_key = normalize_vault_dir_key(&temp_vault);
        assert!(load_sync_states_for_vault(&conn, &vault_key)
            .expect("load states")
            .is_empty());
        assert_eq!(
            sync_db_to_vault_once(&conn, &temp_vault, &mut hashes).expect("post-archive no-op"),
            0
        );

        let _ = fs::remove_dir_all(&temp_vault);
    }

    #[test]
    fn v2_to_v3_first_upgrade_handles_crlf_noop_and_divergent_conflict() {
        let temp_vault =
            std::env::temp_dir().join(format!("taskhud_v2_v3_upgrade_{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&temp_vault).expect("create vault");

        let mut conn = open_test_db();
        let same_proj =
            projects_repo::create_project(&mut conn, "CRLF Same", "#10B981").expect("same project");
        let same_t1 = tasks_repo::create_task(&mut conn, &same_proj.id, "Same task").expect("t1");

        let diff_proj = projects_repo::create_project(&mut conn, "Offline Diverged", "#F59E0B")
            .expect("diff project");
        let diff_t_db =
            tasks_repo::create_task(&mut conn, &diff_proj.id, "DB offline task").expect("db task");

        // Write pre-v3 disk files with NO obsidian_sync_state rows yet.
        let same_summary = projects_repo::get_project_summary(&conn, &same_proj.id).expect("sum");
        let same_tasks = tasks_repo::list_tasks_for_project(&conn, &same_proj.id).expect("tasks");
        let same_md_crlf =
            serialize_project_markdown(&same_summary, &same_tasks).replace('\n', "\r\n");
        let same_path = temp_vault.join(project_filename(&same_proj.name, &same_proj.id));
        fs::write(&same_path, same_md_crlf.as_bytes()).expect("write crlf file");

        let diff_summary = projects_repo::get_project_summary(&conn, &diff_proj.id).expect("sum");
        let diff_md_disk = format!(
            "{}- [ ] Disk offline task\n",
            serialize_project_markdown(&diff_summary, &[])
        );
        let diff_path = temp_vault.join(project_filename(&diff_proj.name, &diff_proj.id));
        fs::write(&diff_path, diff_md_disk.as_bytes()).expect("write divergent file");

        let orig_updated_at = same_summary.updated_at;
        let orig_task_updated = same_t1.updated_at;

        let mut hashes = HashMap::new();
        let written =
            sync_db_to_vault_once(&conn, &temp_vault, &mut hashes).expect("first v3 reconcile");
        // Only the divergent project should write (the CRLF-identical project is a strict no-op).
        assert_eq!(written, 1);

        let same_after =
            projects_repo::get_project_summary(&conn, &same_proj.id).expect("same after");
        let same_tasks_after =
            tasks_repo::list_tasks_for_project(&conn, &same_proj.id).expect("same tasks after");
        assert_eq!(same_after.updated_at, orig_updated_at);
        assert_eq!(same_tasks_after[0].updated_at, orig_task_updated);

        // Divergent project must preserve BOTH the offline DB task and the offline disk task.
        let diff_tasks_after =
            tasks_repo::list_tasks_for_project(&conn, &diff_proj.id).expect("diff tasks after");
        assert_eq!(diff_tasks_after.len(), 2);
        assert!(diff_tasks_after.iter().any(|t| t.id == diff_t_db.id));
        assert!(diff_tasks_after
            .iter()
            .any(|t| t.title == "Disk offline task"));

        let diff_file_name = project_filename(&diff_proj.name, &diff_proj.id);
        let diff_stem = file_stem_without_md(&diff_file_name);
        assert!(temp_vault
            .join(format!("{diff_stem}.conflict.md"))
            .is_file());

        let _ = fs::remove_dir_all(&temp_vault);
    }

    #[test]
    fn at06_mirror_mass_delete_guard_and_deleted_on_disk_reexport() {
        let temp_vault =
            std::env::temp_dir().join(format!("taskhud_at06_guard_{}", uuid::Uuid::new_v4()));

        let mut conn = open_test_db();
        let proj = projects_repo::create_project(&mut conn, "Protected Four", "#F59E0B")
            .expect("create project");
        for idx in 1..=4 {
            tasks_repo::create_task(&mut conn, &proj.id, &format!("Task {idx}")).expect("task");
        }

        let mut hashes = HashMap::new();
        assert_eq!(
            sync_db_to_vault_once(&conn, &temp_vault, &mut hashes).expect("initial sync"),
            1
        );

        let file_path = temp_vault.join(project_filename(&proj.name, &proj.id));
        let truncated_md = format!(
            "---\nid: \"{}\"\nname: \"Protected Four\"\nstatus: active\ncolor: \"#F59E0B\"\nsort_order: 0\ncontext_note: \"\"\n---\n\n# Protected Four\n",
            proj.id
        );
        fs::write(&file_path, truncated_md.as_bytes()).expect("truncate md to 0 tasks");

        // Live single-file sync refuses mass-delete, preserves all 4 DB tasks and truncated disk.
        let file_err = sync_file_to_db_once(&mut conn, &file_path, &mut hashes);
        assert!(
            matches!(file_err, Err(AppError::ValidationError(_))),
            "Expected mass-delete guard ValidationError, got: {file_err:?}"
        );
        assert_eq!(
            tasks_repo::list_tasks_for_project(&conn, &proj.id)
                .expect("list tasks")
                .len(),
            4
        );
        assert_eq!(
            fs::read_to_string(&file_path).expect("read disk"),
            truncated_md,
            "Disk file must not be wiped/overwritten on guard rejection"
        );

        // Full-vault reconcile also skips safely without wiping DB or overwriting disk.
        assert_eq!(
            sync_db_to_vault_once(&conn, &temp_vault, &mut hashes).expect("vault reconcile"),
            0
        );
        assert_eq!(
            tasks_repo::list_tasks_for_project(&conn, &proj.id)
                .expect("list tasks after vault sync")
                .len(),
            4
        );
        assert_eq!(
            fs::read_to_string(&file_path).expect("read disk after vault sync"),
            truncated_md
        );

        // Case 6: Deleting the `.md` file on disk must NOT delete SQLite project; re-exports it.
        fs::remove_file(&file_path).expect("delete md on disk");
        assert_eq!(
            sync_db_to_vault_once(&conn, &temp_vault, &mut hashes).expect("re-export missing md"),
            1
        );
        assert!(file_path.is_file());
        assert_eq!(
            tasks_repo::list_tasks_for_project(&conn, &proj.id)
                .expect("db tasks intact")
                .len(),
            4
        );

        let _ = fs::remove_dir_all(&temp_vault);
    }

    #[test]
    fn duplicate_project_id_and_non_utf8_files_are_guarded_without_silent_deletion() {
        let temp_vault =
            std::env::temp_dir().join(format!("taskhud_dup_id_guard_{}", uuid::Uuid::new_v4()));

        let mut conn = open_test_db();
        let dup_proj =
            projects_repo::create_project(&mut conn, "Dup Project", "#F59E0B").expect("dup proj");
        tasks_repo::create_task(&mut conn, &dup_proj.id, "Original dup task").expect("t1");

        let ok_proj =
            projects_repo::create_project(&mut conn, "Healthy Project", "#10B981").expect("ok");
        tasks_repo::create_task(&mut conn, &ok_proj.id, "Healthy task").expect("t2");

        let mut hashes = HashMap::new();
        assert_eq!(
            sync_db_to_vault_once(&conn, &temp_vault, &mut hashes).expect("initial sync"),
            2
        );

        let orig_dup_path = temp_vault.join(project_filename(&dup_proj.name, &dup_proj.id));
        let copy_dup_path = temp_vault.join("dup-project-manual-copy.md");
        let orig_content = fs::read_to_string(&orig_dup_path).expect("read orig dup");
        let copy_content = format!("{orig_content}- [ ] Edited in duplicate copy\n");
        fs::write(&copy_dup_path, copy_content.as_bytes()).expect("write duplicate copy");

        // Drop a non-UTF-8 unrelated `.md` file into the vault.
        let binary_md = temp_vault.join("binary-unrelated.md");
        fs::write(&binary_md, [0xFFu8, 0xFE, 0x80, 0x00]).expect("write non-utf8 md");

        // Modify both projects in DB.
        tasks_repo::create_task(&mut conn, &dup_proj.id, "DB task during dup").expect("db dup");
        tasks_repo::create_task(&mut conn, &ok_proj.id, "DB task healthy").expect("db ok");

        // Full reconcile must skip dup_proj (neither file deleted/overwritten) and still sync ok_proj.
        let written = sync_db_to_vault_once(&conn, &temp_vault, &mut hashes).expect("reconcile");
        assert_eq!(written, 1, "Only Healthy Project should be written");
        assert!(
            orig_dup_path.is_file(),
            "Original dup file must not be deleted"
        );
        assert!(
            copy_dup_path.is_file(),
            "Duplicate copy must not be deleted"
        );
        assert_eq!(
            fs::read_to_string(&orig_dup_path).expect("read orig after"),
            orig_content
        );
        assert_eq!(
            fs::read_to_string(&copy_dup_path).expect("read copy after"),
            copy_content
        );

        let ok_path = temp_vault.join(project_filename(&ok_proj.name, &ok_proj.id));
        assert!(fs::read_to_string(&ok_path)
            .expect("read healthy")
            .contains("DB task healthy"));

        // Single-file sync also skips duplicate-ID files and non-UTF-8 files cleanly.
        assert!(
            !sync_file_to_db_once(&mut conn, &copy_dup_path, &mut hashes)
                .expect("skip duplicate in single-file sync")
        );
        assert!(!sync_file_to_db_once(&mut conn, &binary_md, &mut hashes)
            .expect("skip non-utf8 in single-file sync"));

        let _ = fs::remove_dir_all(&temp_vault);
    }

    #[test]
    fn mirror_detects_external_write_immediately_after_start_without_race() {
        let temp_root = std::env::temp_dir().join(format!(
            "taskhud_mirror_start_race_{}",
            uuid::Uuid::new_v4()
        ));

        for iter in 0..6 {
            let iter_dir = temp_root.join(format!("iter_{iter}"));
            let data_dir = iter_dir.join("data");
            let vault_dir = iter_dir.join("vault");
            let db_path = data_dir.join(db::DB_FILENAME);

            let mut external_conn = db::init_database(&data_dir).expect("init wal db");
            let proj = projects_repo::create_project(
                &mut external_conn,
                &format!("Race Project {iter}"),
                "#10B981",
            )
            .expect("create project");
            tasks_repo::create_task(&mut external_conn, &proj.id, "Initial task")
                .expect("create initial task");

            let file_name = project_filename(&proj.name, &proj.id);
            let active_file = vault_dir.join(&file_name);
            let archived_file = vault_dir.join(ARCHIVE_DIR_NAME).join(&file_name);

            let mirror =
                ObsidianMirror::start(vault_dir.clone(), db_path.clone()).expect("start mirror");
            assert!(active_file.is_file(), "iter {iter}: initial export missing");

            // Zero sleep between `ObsidianMirror::start` and external WAL commit:
            // alternate between `delete_project` (archive) and `create_task` (vault update)
            // to cover both live reconciliation paths under the tight startup race window.
            if iter % 2 == 0 {
                projects_repo::delete_project(&mut external_conn, &proj.id)
                    .expect("external delete_project");

                let mut archived = false;
                for _ in 0..40 {
                    if archived_file.is_file() && !active_file.exists() {
                        archived = true;
                        break;
                    }
                    thread::sleep(Duration::from_millis(100));
                }
                assert!(
                    archived,
                    "iter {iter}: live mirror missed immediate post-start delete_project"
                );
            } else {
                let marker = format!("Immediate post-start task {iter}");
                tasks_repo::create_task(&mut external_conn, &proj.id, &marker)
                    .expect("external create_task");

                let mut synced = false;
                for _ in 0..40 {
                    if let Ok(content) = fs::read_to_string(&active_file) {
                        if content.contains(&marker) {
                            synced = true;
                            break;
                        }
                    }
                    thread::sleep(Duration::from_millis(100));
                }
                assert!(
                    synced,
                    "iter {iter}: live mirror missed immediate post-start create_task"
                );
            }

            mirror.stop();
            drop(mirror);
            drop(external_conn);
        }

        let _ = fs::remove_dir_all(&temp_root);
    }

    #[test]
    fn mirror_surfaces_and_clears_last_error_for_duplicate_id_and_invalid_notes() {
        let base_dir = std::env::temp_dir().join(format!(
            "taskhud_mirror_last_error_{}",
            uuid::Uuid::new_v4()
        ));
        let data_dir = base_dir.join("data");
        let vault_dir = base_dir.join("vault");
        let db_path = data_dir.join(db::DB_FILENAME);

        {
            let mut conn = db::init_database(&data_dir).expect("init db");
            let proj = projects_repo::create_project(&mut conn, "Error Surface", "#F59E0B")
                .expect("create project");
            for idx in 1..=3 {
                tasks_repo::create_task(&mut conn, &proj.id, &format!("Task {idx}"))
                    .expect("create task");
            }

            let mirror = ObsidianMirror::start(vault_dir.clone(), db_path.clone())
                .expect("start clean mirror");
            assert_eq!(mirror.status().last_error, None);

            // 1. Introduce a duplicate vault note sharing the same project ID -> surfaces last_error
            //    without deleting either file, and clears once the duplicate is removed.
            let orig_path = vault_dir.join(project_filename(&proj.name, &proj.id));
            let dup_path = vault_dir.join("error-surface-duplicate.md");
            let orig_md = fs::read_to_string(&orig_path).expect("read original note");
            fs::write(&dup_path, orig_md.as_bytes()).expect("write duplicate note");

            mirror.sync_now().expect("sync_now with duplicate id");
            let dup_err = mirror
                .status()
                .last_error
                .expect("duplicate project id must populate last_error");
            assert!(
                dup_err.contains(&proj.id),
                "expected project id in last_error, got: {dup_err}"
            );
            assert!(orig_path.is_file(), "original note must stay intact");
            assert!(dup_path.is_file(), "duplicate note must stay intact");

            fs::remove_file(&dup_path).expect("remove duplicate note");
            mirror
                .sync_now()
                .expect("sync_now after resolving duplicate");
            assert_eq!(
                mirror.status().last_error,
                None,
                "last_error must clear once duplicate is resolved"
            );

            // 2. Live watcher edit triggering mass-delete guard -> surfaces last_error on status(),
            //    then valid edit clears last_error back to None.
            let wiped_md = format!(
                "---\nid: \"{}\"\nname: \"Error Surface\"\nstatus: active\ncolor: \"#F59E0B\"\nsort_order: 0\ncontext_note: \"\"\n---\n\n# Error Surface\n",
                proj.id
            );
            fs::write(&orig_path, wiped_md.as_bytes()).expect("write wiped note");

            let mut surfaced = false;
            for _ in 0..30 {
                if let Some(err) = mirror.status().last_error {
                    if err.contains("Mass-delete guard") {
                        surfaced = true;
                        break;
                    }
                }
                thread::sleep(Duration::from_millis(100));
            }
            assert!(
                surfaced,
                "live watcher must surface mass-delete validation error in status().last_error"
            );

            // Restore valid content + add a new task -> live watcher imports and clears last_error.
            let fixed_md = format!("{orig_md}- [ ] Recovered task\n");
            fs::write(&orig_path, fixed_md.as_bytes()).expect("restore valid note");

            let mut cleared = false;
            for _ in 0..30 {
                if mirror.status().last_error.is_none()
                    && tasks_repo::list_tasks_for_project(&conn, &proj.id)
                        .expect("list tasks")
                        .iter()
                        .any(|t| t.title == "Recovered task")
                {
                    cleared = true;
                    break;
                }
                thread::sleep(Duration::from_millis(100));
            }
            assert!(
                cleared,
                "valid vault edit must import and clear status().last_error"
            );

            mirror.stop();
        }

        let _ = fs::remove_dir_all(&base_dir);
    }

    #[test]
    fn cross_project_duplicate_task_id_in_vault_does_not_ping_pong_between_projects() {
        let temp_vault =
            std::env::temp_dir().join(format!("taskhud_no_pingpong_{}", uuid::Uuid::new_v4()));

        let mut conn = open_test_db();
        let proj_a = projects_repo::create_project(&mut conn, "Alpha", "#F59E0B").expect("a");
        let proj_b = projects_repo::create_project(&mut conn, "Beta", "#38BDF8").expect("b");
        let task_a = tasks_repo::create_task(&mut conn, &proj_a.id, "Alpha task").expect("ta");
        let _task_b = tasks_repo::create_task(&mut conn, &proj_b.id, "Beta task").expect("tb");

        let mut hashes = HashMap::new();
        assert_eq!(
            sync_db_to_vault_once(&conn, &temp_vault, &mut hashes).expect("initial sync"),
            2
        );

        let path_a = temp_vault.join(project_filename(&proj_a.name, &proj_a.id));
        let path_b = temp_vault.join(project_filename(&proj_b.name, &proj_b.id));

        // Copy-paste Alpha's stamped task line verbatim into Beta's Markdown note.
        let md_b = fs::read_to_string(&path_b).expect("read beta md");
        let pasted_b = format!(
            "{md_b}- [ ] Copied from Alpha <!-- taskhud:id={},order=200 -->\n",
            task_a.id
        );
        fs::write(&path_b, pasted_b.as_bytes()).expect("write beta with duplicate task id");

        assert!(sync_file_to_db_once(&mut conn, &path_b, &mut hashes).expect("import beta edit"));

        // Alpha still owns its original task ID untouched.
        let tasks_a = tasks_repo::list_tasks_for_project(&conn, &proj_a.id).expect("list a");
        assert_eq!(tasks_a.len(), 1);
        assert_eq!(tasks_a[0].id, task_a.id);

        // Beta received a freshly minted UUID and its vault file was re-stamped to prevent ping-pong.
        let tasks_b = tasks_repo::list_tasks_for_project(&conn, &proj_b.id).expect("list b");
        assert_eq!(tasks_b.len(), 2);
        let copied = tasks_b
            .iter()
            .find(|t| t.title == "Copied from Alpha")
            .expect("copied task in beta");
        assert_ne!(copied.id, task_a.id);

        let restamped_b = fs::read_to_string(&path_b).expect("read restamped beta md");
        assert!(restamped_b.contains(&copied.id));
        assert!(!restamped_b.contains(&task_a.id));

        // Subsequent passes on both sides are strict no-ops (zero ping-pong).
        assert!(!sync_file_to_db_once(&mut conn, &path_a, &mut hashes).expect("noop a"));
        assert!(!sync_file_to_db_once(&mut conn, &path_b, &mut hashes).expect("noop b"));
        assert_eq!(
            sync_db_to_vault_once(&conn, &temp_vault, &mut hashes).expect("noop vault sync"),
            0
        );

        let _ = fs::remove_dir_all(&temp_vault);
    }
}
