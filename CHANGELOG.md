# Changelog

All notable changes to **TaskHUD** are documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [1.5.0] - 2027-01-01

Reliability, multi-DPI Windows shell, frontend state safety, MCP/CLI hardening, and supply-chain security release.

### Fixed

- **App Shell & Windows Reliability:**
  - Switched window position persistence to mixed-DPI physical coordinates (`Position::Physical`), clamped placement to `Monitor::work_area()` (removing the hardcoded `48px` taskbar margin), and filtered `Shell_TrayWnd` taskbar classes from foreground focus capture/restoration.
  - Moved heavy sync commands onto `spawn_blocking`, decoupled `Arc<ObsidianMirror>` lifecycle from state locks, and added an atomic cached `hud_mode` so UI thread callbacks never block.
  - Made global hotkey rebinding transactional with rollback on conflict so failed bindings leave both OS registrations and database settings unchanged.
  - Added `tauri-plugin-log` file logging, a Win32 `MessageBoxW` fatal error dialog with crash-log fallback, `visible: false` anti-flash startup, and a flush-before-quit handshake (`hud://flush-before-quit` with a `1500ms` watchdog).
- **Frontend Reliability & UX:**
  - Added context-note save error reporting with inline retry instead of silently dropping failed writes.
  - Hardened Zustand store concurrency with `mutationEpoch`, `inFlightMutations`, `activeProjectSeq`, scoped `reorderSeq` rollback, toggle sequence guards, `UndoToast` `expiresAt` key, and `useWindowHeightSync` reset handling.
  - Added `flushRegistry` to await pending and in-flight debounced saves before quitting TaskHUD.
  - Added Quick Switcher focus trapping and unified `Esc` handling via `useEscapeLayer`.
- **MCP Server, CLI & Core Hardening:**
  - Added atomic `create_task_with_options` and idempotent `toggle_task_done` in `taskhud-core`, plus `FromStr` alongside `TryFrom<&str>` on `ProjectStatus` and `HudMode` for Rust `1.101.0` Clippy compatibility.
  - Hardened `taskhud-mcp` with `#[serde(deny_unknown_fields)]`, 1 MiB capped byte framing (`-32700`), `protocolVersion` negotiation (`2024-11-05` / `2025-03-26` / `2025-06-18`), explicit `id: null` vs notification handling, explicit `project_id` on `complete_task`, `expected_project_id` write guards, and `targetProjectId` / `projectSource` response echoes.
  - Hardened `hud` CLI with `BrokenPipe` safety, subcommand-aware `--` / `-h` / `-V` parsing, minimum 4-character UUID prefix matching, and structured exit codes (`0` / `2` / `3` / `4`).

### Security

- **Desktop Surface Hardening:**
  - Trimmed WebView2 capabilities to `core:default` + `allow-start-dragging` and tightened the Content Security Policy.
- **Supply-Chain & CI Security:**
  - Added Dependabot configuration and a dedicated `Dependency Audit` workflow (`pnpm audit` + `cargo audit`), SHA-pinned all GitHub Actions, and pinned `packageManager` (`pnpm@11.23.0`).
  - Applied security and maintenance dependency updates including `rusqlite 0.41` (bundled SQLite `RUSTSEC-2026-0459`), `zbus 5.19.2` (`RUSTSEC-2026-0724`), `minimatch 11.0.31`, `@isaacs/nonrecursive-glob-match 1.1.14`, `windows-sys 0.101.0`, and `thiserror 2.0.27`.

### Changed

- **Verification & CI Stability:**
  - Expanded automated test coverage to **59 frontend Vitest tests** (7 test files) and **123 Rust workspace tests** (`src-tauri`: 29, `taskhud-core`: 59 unit + 6 E2E, `taskhud-cli`: 13 unit + 4 E2E, `taskhud-mcp`: 9 unit + 3 E2E) — **182 total tests**.
  - Increased the live Obsidian archive E2E poll timeout (`3s` → `8s` max) to eliminate intermittent timing flakes on slower Windows CI runners.

## [1.4.1] - 2026-12-23

Data safety, sync reliability, and CI/release hardening patch release.

### Fixed

- **3-Way Obsidian Vault Reconcile (`obsidian_sync_state`, SQLite Schema v3):**
  - Replaced mtime-driven full re-import with persistent 3-way hash reconciliation in `obsidian_sync_state`, eliminating startup re-import loops and concurrent lost updates across Desktop HUD, `hud` CLI, `taskhud-mcp`, and external Obsidian edits.
  - Preserves conflicting concurrent edits by writing non-destructive `*.conflict.md` copies instead of silently overwriting, and applies base-diff deletion semantics so tasks intentionally removed in Markdown are deleted cleanly without wiping newly created local tasks.
- **Non-Destructive Project Deletion Archiving:**
  - Deleting a project now archives its mirrored Markdown note under `.taskhud-archive/` instead of deleting it in place or allowing the watcher to resurrect it on the next sync pass.
- **Atomic File Writes, Mass-Delete Guard & Non-UTF-8 Safety:**
  - Vault `.md` writes now use temp-file + `sync_all` + atomic rename to prevent truncated or corrupted notes on crash.
  - Added mass-delete protection against accidental empty/truncated imports and safe skipping of non-UTF-8 files in the vault folder.
- **Duplicate Task ID & Duplicate Vault Note Guards:**
  - Guarded against cross-project duplicate task IDs and duplicate vault notes targeting the same project ID during import/reconcile.
- **Lossless Markdown Round-Trip (`⚡` Prefix & `sort_order`):**
  - Preserved task titles starting with a literal `⚡` during Markdown export/import round-trips and maintained task `sort_order` across sync updates.
- **Crash-Safe Migrations & Atomic Project Switching:**
  - Serialized schema migrations inside `IMMEDIATE` transactions with an inside-transaction `PRAGMA user_version` re-read to prevent concurrent multi-process migration races.
  - Switched pre-migration `.bak` backups to SQLite `VACUUM INTO` for crash-safe, consistent snapshots while in WAL mode.
  - Made `set_active_project` atomic inside an `IMMEDIATE` transaction.
- **JSON Import Local Vault Preservation:**
  - Preserved the existing local `obsidian_vault_dir` setting when importing a JSON backup snapshot so local vault sync configuration is not clobbered.

### Changed

- **Testing, Linting & CI/Release Pipeline:**
  - Tracked **40** Vitest frontend tests and **3** Rust workspace E2E suites in Git, bringing total automated verification to **40 frontend + 99 Rust workspace tests**.
  - Added ESLint flat config (`pnpm lint`) with `typescript-eslint` and `react-hooks`.
  - Upgraded GitHub Actions CI and Release workflows so releases reuse the CI verification gate via `workflow_call` and enforce a tag-vs-version consistency guard across all workspace manifests.

## [1.4.0] - 2026-12-23

Initial public open-source release of **TaskHUD** — a local-first, always-on-top floating Rust/Tauri v2 HUD for multi-project developers on Windows 10/11.

### Added

- **Tactical Obsidian HUD (Unified `400px` Desktop UI):**
  - Seamless roll-up between **Mini Pill (`400 × 46 px`)** and **Expanded Card (`400px` adaptive height)** with zero horizontal jump and multi-monitor safe coordinate clamping.
  - **Background-Only Alpha (`40%–100%`)** backdrop translucency keeping foreground typography at crisp `100%` opacity.
  - **Atomic Single Next Action & 4-Second Undo (`Ctrl+Z`):** Explicit `Pin as Next` or automatic promotion (`Auto · Top #1`), drag-and-drop task reordering, and 4s Undo toast restoring completion state and pinned status.
  - **Context Breadcrumb (`path:line`):** Monospace "where I left off" note with `400ms` debounced auto-save and 1-click Copy (extracts `file:line` references or copies the full note).
  - **In-Place Quick Switcher & Quick Capture (`Ctrl+Alt+Space`):** Switch active project or capture tasks via `+ <title>` inside the unified `400px` shell, restoring focus to the previous foreground `HWND` on `Enter` / `Esc`.
  - **System Tray** integration for quick toggle, Ghost Mode, and app control.

- **SQLite WAL v2 & Shared Rust Core (`taskhud-core`):**
  - Local-first SQLite WAL database (`%APPDATA%\com.taskhud.desktop\taskhud.db`, overrideable via `TASKHUD_DATA_DIR`) with automatic pre-migration backups.
  - Schema v2 migration adding `tasks.description` alongside partial unique index enforcement for one pinned Next Action per project.

- **Ghost Click-Through Mode:**
  - Toggle `WS_EX_TRANSPARENT` click-through (`Ctrl+Alt+G`) so clicks and scrolling pass straight through to editors underneath, automatically suspending when Quick Switcher opens.

- **Windows Autostart & Live-Rebindable Global Hotkeys:**
  - Focus-safe visibility toggle (`Ctrl+Alt+H` via Win32 `SW_SHOWNOACTIVATE`), Quick Switcher (`Ctrl+Alt+Space`), and Ghost Mode (`Ctrl+Alt+G`) — all live-rebindable in Settings with soft OS-conflict warnings.
  - Windows Autostart toggle, single-instance lock, and strict offline Content Security Policy (`default-src 'self'`).

- **Taskbar Icon & In-HUD Quit:**
  - Visible in the Windows Taskbar by default, with a **Show Icon in Taskbar** toggle and a direct **Quit TaskHUD** button inside Settings.

- **Task Descriptions & In-Place `400px` Task Detail View:**
  - Click any task (Next Action Hero, Up Next, or Done) to read/edit full multi-line titles and up to **4,000-character descriptions** with `400ms` debounced auto-save, 1-click Copy, Pin/Complete/Delete controls, and `Esc` back.
  - Optional description toggle inside Quick Add, `hud add --desc` (`-d`) CLI option, and Markdown `  > ` indented blockquote serialization/parsing.

- **Companion CLI (`hud`) with Live `< 500ms` WAL Sync:**
  - Full terminal workflow (`next`, `done`, `add [--desc]`, `switch`, `ctx`, `list`, `pin`, `export`/`import` JSON & Markdown) with structured `--json` output.
  - Desktop HUD polls SQLite `PRAGMA data_version` (`300ms`) for automatic `< 500ms` refresh when external CLI/MCP edits occur.

- **Local MCP Server (`taskhud-mcp`):**
  - Zero-network `stdio` JSON-RPC 2.0 server exposing **6 tools**: `list_projects`, `get_next_action`, `complete_task`, `add_task` (with optional `description` and `pin_as_next`), `update_task`, and `update_context`.

- **Obsidian / Markdown 2-Way Mirror & Validated Backup:**
  - Bi-directional `.md` folder sync driven by `notify` (`400ms` debounce) with deterministic 64-bit FNV-1a content-hash echo-loop prevention and `  > ` indented blockquotes for task descriptions.
  - Schema-validated JSON snapshot and Markdown folder export/import from both Settings UI and `hud` CLI.

- **Verification & Distribution Footprint:**
  - **71 passing** workspace unit and integration tests across `taskhud-core`, `taskhud-cli`, `taskhud-mcp`, and `src-tauri`.
  - Release artifacts: `~2.4 MB` NSIS installer, `~3.3 MB` MSI installer, `~1.5 MB` `hud.exe`, and `~1.4 MB` `taskhud-mcp.exe`.
