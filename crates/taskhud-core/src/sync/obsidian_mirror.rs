//! 2-way Obsidian Vault Markdown mirror with `notify` watcher, 400ms debounce,
//! `PRAGMA data_version` DB-change detection, and FNV-1a content hashing for echo-loop prevention (S7-T03).

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant, UNIX_EPOCH};

use notify::{Config, Event, EventKind, RecommendedWatcher, RecursiveMode, Watcher};
use rusqlite::Connection;

use crate::db::{self, migrations, now_ms, projects_repo, tasks_repo};
use crate::error::{AppError, AppResult};
use crate::models::dto::ObsidianSyncStatusDto;
use crate::sync::backup::{is_markdown_path, upsert_parsed_markdown_project, write_utf8_file};
use crate::sync::markdown::{
    has_taskhud_frontmatter, parse_project_markdown, project_filename, serialize_project_markdown,
};

pub const DEFAULT_DEBOUNCE_MS: u64 = 400;
const POLL_TICK_MS: u64 = 100;
const DB_CHECK_INTERVAL_MS: u64 = 250;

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

/// Normalizes a filesystem path into a canonical lookup key so Windows `\\?\` prefixes
/// and differing case/separators always match inside the hash map.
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
        PathBuf::from(stripped.to_lowercase())
    }
    #[cfg(not(target_os = "windows"))]
    {
        PathBuf::from(raw.into_owned())
    }
}

/// Scans `vault_dir` for existing TaskHUD `.md` files and returns a map of `project_id -> file_path`.
fn scan_existing_taskhud_files(vault_dir: &Path) -> HashMap<String, PathBuf> {
    let mut map = HashMap::new();
    let Ok(entries) = fs::read_dir(vault_dir) else {
        return map;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_file() || !is_markdown_path(&path) {
            continue;
        }
        if let Ok(content) = fs::read_to_string(&path) {
            if has_taskhud_frontmatter(&content) {
                if let Ok(parsed) = parse_project_markdown(&content) {
                    map.insert(parsed.id, path);
                }
            }
        }
    }
    map
}

/// Serializes all SQLite projects to `vault_dir`, writing ONLY files whose content hash changed.
///
/// Updates `hashes` BEFORE writing to disk so a concurrent `notify` watcher immediately
/// recognizes TaskHUD's own write as an echo and ignores it.
pub fn sync_db_to_vault_once(
    conn: &Connection,
    vault_dir: &Path,
    hashes: &mut HashMap<PathBuf, u64>,
) -> AppResult<usize> {
    fs::create_dir_all(vault_dir).map_err(|e| {
        AppError::DbError(format!(
            "Failed to create Obsidian vault directory '{}': {e}",
            vault_dir.display()
        ))
    })?;

    let existing_by_id = scan_existing_taskhud_files(vault_dir);
    let projects = projects_repo::list_project_summaries(conn)?;
    let mut files_written: usize = 0;

    for project in &projects {
        let tasks = tasks_repo::list_tasks_for_project(conn, &project.id)?;
        let markdown = serialize_project_markdown(project, &tasks);
        let new_hash = fnv1a64(markdown.as_bytes());
        let target_path = vault_dir.join(project_filename(&project.name, &project.id));
        let target_key = normalize_path_key(&target_path);

        let disk_matches = fs::read(&target_path)
            .map(|bytes| fnv1a64(&bytes) == new_hash)
            .unwrap_or(false);

        if disk_matches {
            hashes.insert(target_key.clone(), new_hash);
        } else {
            // Record hash BEFORE writing to prevent our own notify event from looping back.
            hashes.insert(target_key.clone(), new_hash);
            write_utf8_file(&target_path, &markdown)?;
            // Re-record canonical key after file creation so Windows canonicalize matches too.
            let post_key = normalize_path_key(&target_path);
            hashes.insert(post_key, new_hash);
            files_written += 1;
        }

        // Clean up stale filename if the project was renamed inside TaskHUD.
        if let Some(old_path) = existing_by_id.get(&project.id) {
            let old_key = normalize_path_key(old_path);
            let current_key = normalize_path_key(&target_path);
            if old_key != current_key && old_path.exists() {
                let _ = fs::remove_file(old_path);
                hashes.remove(&old_key);
            }
        }
    }

    Ok(files_written)
}

/// Reads a single Markdown file and imports it into SQLite if and only if:
/// 1. It is an existing `.md` file whose `fnv1a64` content hash differs from `hashes` (echo check).
/// 2. It contains valid TaskHUD YAML frontmatter (`id:`).
///
/// Returns `Ok(true)` if SQLite was updated, or `Ok(false)` if ignored (echo or unrelated note).
pub fn sync_file_to_db_once(
    conn: &mut Connection,
    file_path: &Path,
    hashes: &mut HashMap<PathBuf, u64>,
) -> AppResult<bool> {
    if !is_markdown_path(file_path) || !file_path.is_file() {
        return Ok(false);
    }

    let bytes = match fs::read(file_path) {
        Ok(b) => b,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(false),
        Err(e) => {
            return Err(AppError::DbError(format!(
                "Failed to read Markdown file '{}': {e}",
                file_path.display()
            )));
        }
    };

    let hash = fnv1a64(&bytes);
    let key = normalize_path_key(file_path);

    if hashes.get(&key) == Some(&hash) {
        // Echo from our own write or unchanged file — ignore safely.
        return Ok(false);
    }

    let content = String::from_utf8(bytes).map_err(|e| {
        AppError::ValidationError(format!(
            "Markdown file '{}' is not valid UTF-8: {e}",
            file_path.display()
        ))
    })?;

    if !has_taskhud_frontmatter(&content) {
        return Ok(false);
    }

    let parsed = parse_project_markdown(&content)?;
    upsert_parsed_markdown_project(conn, &parsed)?;
    hashes.insert(key, hash);

    Ok(true)
}

/// Live 2-way background mirror between TaskHUD's SQLite WAL database and an Obsidian Vault folder.
pub struct ObsidianMirror {
    vault_dir: PathBuf,
    db_path: PathBuf,
    stop_flag: Arc<AtomicBool>,
    last_hashes: Arc<Mutex<HashMap<PathBuf, u64>>>,
    last_synced_at: Arc<Mutex<Option<i64>>>,
    watcher: Option<RecommendedWatcher>,
    worker_thread: Option<JoinHandle<()>>,
}

impl ObsidianMirror {
    /// Starts the 2-way Obsidian mirror:
    /// 1. Ensures `vault_dir` exists and runs an initial reconciliation pass (importing any
    ///    new/newer TaskHUD `.md` files and exporting DB state to the vault).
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
        let last_hashes = Arc::new(Mutex::new(HashMap::new()));
        let last_synced_at = Arc::new(Mutex::new(None));

        // Initial 2-way reconciliation pass before watching for live deltas.
        {
            let mut hashes = last_hashes
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            initial_reconcile(&mut conn, &vault_dir, &mut hashes)?;
        }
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
                        if is_markdown_path(&path) {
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
        let thread_hashes = Arc::clone(&last_hashes);
        let thread_synced_at = Arc::clone(&last_synced_at);
        let thread_vault = vault_dir.clone();

        let worker_thread = thread::Builder::new()
            .name("taskhud-obsidian-mirror".to_string())
            .spawn(move || {
                run_mirror_loop(
                    conn,
                    thread_vault,
                    rx,
                    thread_stop,
                    thread_hashes,
                    thread_synced_at,
                );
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
            last_hashes,
            last_synced_at,
            watcher: Some(watcher),
            worker_thread: Some(worker_thread),
        })
    }

    /// Signals the background watcher loop to stop cleanly.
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

        ObsidianSyncStatusDto {
            enabled: !self.stop_flag.load(Ordering::SeqCst),
            vault_dir: Some(self.vault_dir.to_string_lossy().to_string()),
            last_synced_at,
            synced_files,
        }
    }

    pub fn vault_dir(&self) -> &Path {
        &self.vault_dir
    }

    pub fn db_path(&self) -> &Path {
        &self.db_path
    }

    /// Forces an immediate DB -> Vault synchronization pass.
    pub fn sync_now(&self) -> AppResult<usize> {
        let conn = open_mirror_connection(&self.db_path)?;
        let written = {
            let mut hashes = self
                .last_hashes
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            sync_db_to_vault_once(&conn, &self.vault_dir, &mut hashes)?
        };
        if written > 0 {
            let mut ts = self
                .last_synced_at
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            *ts = Some(now_ms());
        }
        Ok(written)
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

fn file_mtime_ms(path: &Path) -> i64 {
    fs::metadata(path)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

fn initial_reconcile(
    conn: &mut Connection,
    vault_dir: &Path,
    hashes: &mut HashMap<PathBuf, u64>,
) -> AppResult<()> {
    let db_projects: HashMap<String, i64> = projects_repo::list_project_summaries(conn)?
        .into_iter()
        .map(|p| (p.id, p.updated_at))
        .collect();

    let mut md_paths: Vec<PathBuf> = Vec::new();
    if let Ok(entries) = fs::read_dir(vault_dir) {
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_file() && is_markdown_path(&path) {
                md_paths.push(path);
            }
        }
    }
    md_paths.sort();

    // Import TaskHUD Markdown files that are either missing from SQLite or newer on disk than in SQLite.
    for path in md_paths {
        let Ok(content) = fs::read_to_string(&path) else {
            continue;
        };
        if !has_taskhud_frontmatter(&content) {
            continue;
        }
        let Ok(parsed) = parse_project_markdown(&content) else {
            continue;
        };
        let should_import = match db_projects.get(&parsed.id) {
            None => true,
            Some(&db_updated_at) => file_mtime_ms(&path) > db_updated_at,
        };
        if should_import {
            let _ = sync_file_to_db_once(conn, &path, hashes);
        }
    }

    // Export any remaining/updated DB state to the vault and populate content hashes.
    sync_db_to_vault_once(conn, vault_dir, hashes)?;
    Ok(())
}

fn run_mirror_loop(
    mut conn: Connection,
    vault_dir: PathBuf,
    rx: mpsc::Receiver<PathBuf>,
    stop_flag: Arc<AtomicBool>,
    last_hashes: Arc<Mutex<HashMap<PathBuf, u64>>>,
    last_synced_at: Arc<Mutex<Option<i64>>>,
) {
    let debounce = Duration::from_millis(DEFAULT_DEBOUNCE_MS);
    let db_check_interval = Duration::from_millis(DB_CHECK_INTERVAL_MS);
    let mut pending_files: HashMap<PathBuf, Instant> = HashMap::new();
    let mut last_data_version = db::get_data_version(&conn).unwrap_or(0);
    let mut last_db_check = Instant::now();

    while !stop_flag.load(Ordering::SeqCst) {
        match rx.recv_timeout(Duration::from_millis(POLL_TICK_MS)) {
            Ok(path) => {
                pending_files.insert(path, Instant::now());
                while let Ok(more_path) = rx.try_recv() {
                    pending_files.insert(more_path, Instant::now());
                }
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {}
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
        }

        if stop_flag.load(Ordering::SeqCst) {
            break;
        }

        // Flush debounced file edits into SQLite.
        let now_instant = Instant::now();
        let ready_paths: Vec<PathBuf> = pending_files
            .iter()
            .filter(|(_, ts)| now_instant.duration_since(**ts) >= debounce)
            .map(|(p, _)| p.clone())
            .collect();

        for path in ready_paths {
            pending_files.remove(&path);
            let changed = {
                let mut hashes = last_hashes
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner());
                sync_file_to_db_once(&mut conn, &path, &mut hashes).unwrap_or(false)
            };
            if changed {
                let mut ts = last_synced_at
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner());
                *ts = Some(now_ms());
            }
        }

        // Detect external SQLite WAL commits via `PRAGMA data_version` and push to vault.
        if now_instant.duration_since(last_db_check) >= db_check_interval {
            last_db_check = now_instant;
            if let Ok(current_ver) = db::get_data_version(&conn) {
                if current_ver != last_data_version {
                    last_data_version = current_ver;
                    let written = {
                        let mut hashes = last_hashes
                            .lock()
                            .unwrap_or_else(|poisoned| poisoned.into_inner());
                        sync_db_to_vault_once(&conn, &vault_dir, &mut hashes).unwrap_or(0)
                    };
                    if written > 0 {
                        let mut ts = last_synced_at
                            .lock()
                            .unwrap_or_else(|poisoned| poisoned.into_inner());
                        *ts = Some(now_ms());
                    }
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
}
