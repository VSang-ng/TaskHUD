<div align="center">

# TaskHUD

**A local-first, always-on-top floating Rust/Tauri v2 HUD for multi-project developers.**

[![CI](https://github.com/VSang-ng/TaskHUD/actions/workflows/ci.yml/badge.svg)](https://github.com/VSang-ng/TaskHUD/actions/workflows/ci.yml)
[![Release](https://img.shields.io/github/v/release/VSang-ng/TaskHUD?color=F59E0B&logo=github)](https://github.com/VSang-ng/TaskHUD/releases/latest)
[![Rust](https://img.shields.io/badge/Rust-Workspace-DEA584?logo=rust&logoColor=white)](https://www.rust-lang.org/)
[![Tauri v2](https://img.shields.io/badge/Tauri-v2-24C8D8?logo=tauri&logoColor=white)](https://v2.tauri.app/)
[![SQLite WAL](https://img.shields.io/badge/SQLite-WAL-003B57?logo=sqlite&logoColor=white)](https://www.sqlite.org/wal.html)
[![Platform](https://img.shields.io/badge/Windows-10%20%2F%2011-0078D6?logo=windows&logoColor=white)](#installation--build-from-source)
[![License: MIT](https://img.shields.io/badge/License-MIT-F59E0B.svg)](./LICENSE)

*Pin your active project, single **Next Action**, and `path:line` **Context Note** right over your IDE — zero Alt+Tab, zero cloud, zero telemetry.*

[Why TaskHUD?](#why-taskhud) · [Features](#key-features-v160) · [CLI (`hud`)](#companion-cli-hud) · [MCP Server](#local-mcp-server-taskhud-mcp) · [Shortcuts](#keyboard-shortcuts) · [Installation](#installation--build-from-source) · [Changelog](./CHANGELOG.md)

</div>

---

## Visual Showcase

<table>
  <tr>
    <td align="center" width="33.3%">
      <img src="docs/assets/01-hud-mini-pill-context.png" alt="TaskHUD Mini Pill & Background-Only Alpha" />
      <br />
      <sub><strong>1. Mini Pill (400×46) &amp; Background-Only Alpha</strong></sub>
    </td>
    <td align="center" width="33.3%">
      <img src="docs/assets/02-hud-expanded-card.png" alt="TaskHUD Expanded Card" />
      <br />
      <sub><strong>2. Expanded Card, Next Action &amp; Context Note</strong></sub>
    </td>
    <td align="center" width="33.3%">
      <img src="docs/assets/03-quick-switcher-and-tray.png" alt="TaskHUD Quick Switcher & System Tray" />
      <br />
      <sub><strong>3. In-Place Quick Switcher &amp; System Tray</strong></sub>
    </td>
  </tr>
</table>

---

## Why TaskHUD?

Developers juggling 3–5 concurrent repositories lose minutes of flow every time an interruption hits. Heavy project trackers live in buried browser tabs; sticky notes turn into cluttered walls of text.

**TaskHUD** eliminates context-switching tax with one strict mental model pinned unobtrusively above your editor:

```text
Active Project  ──▶  Single Next Action  ──▶  Context Note (src/auth/token.rs:124)  ──▶  1-Click Copy
```

- **Glanceable, never nagging:** Keep it rolled up as a single `400 × 46 px` **Mini Pill** over your IDE, or turn on **Ghost Click-Through Mode** so mouse clicks pass straight through to code underneath.
- **100% local, offline, and scriptable:** One shared **SQLite WAL** database (`taskhud.db`) powers the desktop HUD, the `hud` terminal CLI, the `taskhud-mcp` AI agent server, and optional 2-way Obsidian Markdown mirroring.

---

## Key Features (v1.6.0)

- **Unified `400px` Tactical Obsidian HUD:** Seamless roll-up between **Mini Pill (`400 × 46 px`)** and **Expanded Card (`400px` adaptive height)** with zero horizontal jump, mixed-DPI physical coordinate persistence, and `Monitor::work_area()` clamping.
- **Background-Only Alpha (`40%–100%`):** Adjust HUD backdrop translucency to read code behind the window while keeping typography at crisp `100%` opacity.
- **Atomic Next Action, 1-Level Subtasks & 4s Undo:** Every project highlights exactly one root Next Action — explicitly pinned (`Pin as Next`, enforced by a SQLite partial unique index) or automatically promoted (`Auto · Top #1`). Break down root tasks into strict 1-level subtasks (with inline management in `TaskDetailView` and progress pills); completing the last open subtask auto-completes its parent, and the **4-second Undo toast (`Ctrl+Z`)** restores both child/parent states and `Pinned` flags atomically.
- **Task Descriptions & In-Place `400px` Task Detail View:** Click any task across **Next Action Hero**, **Up Next**, or **Done** to open an in-place `400px` detail view (zero width jump). Read or edit full multi-line titles, 1-level subtasks, and up to **4,000-character descriptions** with `400ms` debounced auto-save, 1-click Copy, Pin/Complete/Delete actions, and `Esc` to return.
- **Context Breadcrumb (`path:line`) & Activity Log Drawer:** Monospace "where I left off" note with `400ms` debounced auto-save and **1-click Copy** (extracts `file:line` references for instant paste into your editor's Quick Open, or copies the full note), plus a per-project **Activity Log Drawer** tracking manual notes, auto-completions, and AI IDE updates.
- **Opt-In Minimal Focus Timer:** Strictly off by default; start a `15m / 25m / 50m` session from `ExpandedCard` and track progress via a silent `2px` Signal Amber hairline bar along the bottom edge of `MiniPill` (`400 × 46 px` preserved, zero OS popups or focus steal).
- **Focus-Safe Global Hotkeys, Quick Capture Modifiers & Ghost Click-Through Mode:**
  - `Ctrl+Alt+H` shows/hides the HUD via Win32 `SW_SHOWNOACTIVATE` so it **never steals keyboard focus** from your IDE.
  - `Ctrl+Alt+Space` opens the in-place `400px` **Quick Switcher & Quick Capture** (`+ <task>`, `+ !task` to pin immediately as Next Action, `+ @project task` to capture into another project without switching), remembers the previous foreground `HWND`, and restores focus back to your editor on `Enter` / `Esc`.
  - `Ctrl+Alt+G` toggles **Ghost Click-Through Mode** (`WS_EX_TRANSPARENT`) so clicks and scrolling pass through to windows underneath — automatically suspending whenever Quick Switcher opens so you can never get locked out.
  - All three global hotkeys are transactionally live-rebindable with rollback on OS conflict.
- **Companion CLI (`hud`) with Live `< 500ms` Sync:** Manage projects, Next Actions, 1-level subtasks (`hud sub`), workspace bindings (`hud bind`), activity logs (`hud log`), task descriptions (`--desc`), context notes, AI IDE MCP snippets (`hud setup-agent`), and backups directly from your terminal; the desktop HUD watches SQLite `PRAGMA data_version` (`300ms` visible / `2000ms` hidden) via a dedicated read-only connection.
- **Local MCP Server (`taskhud-mcp`, 12 Tools):** Zero-network `stdio` JSON-RPC 2.0 server exposing **12 safe tools** with workspace auto-bind resolution, safe unbound `workspace_path` rejection, `clientInfo.name` activity source attribution, and `expected_project_id` write guards for Claude Code, Codex, Cursor, or Antigravity.
- **Obsidian / Markdown 2-Way Mirror & Validated Backup:** Bi-directional `.md` vault sync with persistent **3-way hash reconciliation (`obsidian_sync_state`)**, non-destructive `*.conflict.md` copies, `.taskhud-archive/` deletion archiving, `  > ` task descriptions, and lossless 1-level indented subtask round-trips, plus schema-validated JSON (v2, backward-compatible with v1) and Markdown export/import.
- **Ultra-Light Footprint, Test Coverage & Strict Offline Security:**
  - **~2.6 MB** NSIS installer / **~3.6 MB** MSI installer
  - **~1.8 MB** `hud` CLI binary / **~1.8 MB** `taskhud-mcp` binary
  - **290 passing automated tests** (**123** frontend Vitest tests + **167** Rust workspace unit, integration & E2E tests)
  - Hidden anti-flash startup (`visible: false`), strict offline Content Security Policy (`default-src 'self'`, `object-src/base-uri/form-action/frame-src 'none'`), minimal WebView2 capabilities, flush-before-quit handshake, single-instance lock, Windows Autostart toggle, and zero telemetry.

---

## Companion CLI (`hud`)

The `hud` binary shares the exact same `taskhud-core` library and SQLite WAL database (`%APPDATA%\com.taskhud.desktop\taskhud.db`, overrideable via `TASKHUD_DATA_DIR`). Any change made in your terminal appears on the floating HUD in `< 500ms`.

```powershell
# Show active project, Next Action, and Context Note (default command)
hud
hud next

# Add a task to the active project (with optional --desc / -d description)
hud add "Fix refresh_token mutex race condition"
hud add "Fix refresh_token mutex race condition" --desc "Guard token refresh path in src/auth/token.rs:124"

# List open tasks in the active or cwd-bound project (with optional subtasks / done)
hud list
hud list --subtasks --cwd

# Bind, inspect, or clear workspace_path on the active project
hud bind
hud bind D:\Projects\TaskHUD
hud bind --show
hud bind --clear

# Create or list 1-level subtasks under a root task (min 4-char parent ID prefix)
hud sub a1b2c3 "Add migration regression tests"
hud sub list a1b2c3

# Show or append project activity logs
hud log --limit 10
hud log "Completed schema v4 migration and verified tests"

# Print MCP configuration snippet & AI IDE workflow instructions
hud setup-agent claude
hud setup-agent codex
hud setup-agent antigravity

# Pin an open root task as Next Action (by 1-based index or 4+ char ID prefix)
hud pin 2

# Mark current Next Action (or matching ID prefix) as done
hud done
hud done a1b2c3

# List projects or switch active project (fuzzy match by name or ID)
hud switch
hud switch "payment"

# Read, update, or clear the active project's Context Note
hud ctx
hud ctx "src/auth/token.rs:124 — unit tests green, adding Mutex guard"
hud ctx --clear

# Export / import full JSON snapshot or Markdown folder (alias: markdown)
hud export json .\taskhud-backup.json
hud import json .\taskhud-backup.json
hud export md .\vault\TaskHUD
hud import md .\vault\TaskHUD

# Structured JSON output on any command for shell pipelines
hud next --json
```

---

## Local MCP Server (`taskhud-mcp`)

`taskhud-mcp` speaks **Model Context Protocol (JSON-RPC 2.0 over `stdio`)** directly against your local `taskhud.db` — no HTTP port, no API key, no cloud relay.

### Exposed Tools (12)

| Tool | Description |
|---|---|
| `list_projects` | List projects with active project ID, status filter (`active` / `paused` / `done`), `workspacePath`, context notes, task counts, and current Next Action. Supports read-only `workspace_path` lookup. |
| `ensure_project` | Idempotently resolve the project bound to `workspace_path`, or create and bind a new project if none is bound yet. |
| `bind_project_workspace` | Explicitly bind a workspace directory path to an existing project, or clear the binding with `workspace_path: null`. |
| `get_next_action` | Fetch summary, current Next Action, context note, and open task queue (including task descriptions) for the bound workspace, explicit project, or active project. |
| `get_project_tasks` | Read-only overview of a bound workspace or project: `contextNote`, `nextAction`, open root tasks with nested 1-level subtasks and descriptions, plus optional completed tasks and recent activity logs. |
| `add_task` | Create a new open root task or 1-level subtask (`parent_task_id`) with an optional `description` (up to 4,000 chars) and optional `pin_as_next: true` (root tasks only). |
| `break_down_task` | Atomically break down an existing root task into 1-level subtasks in a single transaction and record an activity log entry. |
| `update_task` | Update an existing task's `title` and/or detailed `description` notes (up to 4,000 chars; empty string clears). |
| `complete_task` | Mark a task or subtask done (auto-completing the parent when its last open subtask finishes) and return the newly promoted Next Action. |
| `update_context` | Save where you or the AI agent left off (up to 500 chars, or empty string to clear). |
| `log_activity` | Record a project activity log entry (auto-attributing `source` from MCP `clientInfo.name` when omitted). |
| `get_project_log` | Read-only query of recent `activity_logs` for a bound workspace or project, returning both structured entries and formatted Markdown. |

### Configuration (Claude Code / Codex / Cursor / Antigravity)

Run `hud setup-agent <claude|codex|antigravity>` to print ready-to-paste config and workflow instructions, or point your MCP client directly to the binary:

```json
{
  "mcpServers": {
    "taskhud": {
      "command": "C:\\path\\to\\taskhud-mcp.exe",
      "args": []
    }
  }
}
```

> **Tip:** Set `"env": { "TASKHUD_DATA_DIR": "C:\\custom\\path" }` if you want to isolate a portable database.

### Glama MCP Directory

View `taskhud-mcp` on [Glama MCP Servers](https://glama.ai/mcp/servers/VSang-ng/TaskHUD) to browse its exposed tools, inspect its quality score, or test it online with [MCP Inspector](https://glama.ai/mcp/inspector):

<a href="https://glama.ai/mcp/servers/VSang-ng/TaskHUD">
  <img width="380" height="200" src="https://glama.ai/mcp/servers/VSang-ng/TaskHUD/badge" alt="taskhud-mcp MCP server" />
</a>

---

## Obsidian / Markdown 2-Way Mirror

Enable Obsidian Mirror in TaskHUD Settings by selecting a folder inside your Obsidian vault (or any Git-tracked notes directory). Each project maps to a clean `.md` file with YAML frontmatter (`id`, `name`, `status`, `color`, `context_note`), standard Markdown task checklists (`- [ ]` / `- [x]`) with a Next Action marker, 1-level indented subtasks, and optional multi-line task descriptions formatted as `  > ` indented blockquotes beneath each task item. (`workspace_path` and `activity_logs` remain local to SQLite and are not written to `.md` notes.)

- File edits in Obsidian are watched via `notify` with a **`400ms` debounce** and reconciled using persistent **3-way hash tracking (`obsidian_sync_state`)** with non-destructive `*.conflict.md` conflict copies and `.taskhud-archive/` archiving on project deletion.
- Changes in the HUD, `hud` CLI, or `taskhud-mcp` are written back atomically (temp file + `sync_all` + rename).
- Deterministic **64-bit FNV-1a content hashing** prevents echo loops when either side writes.

---

## Keyboard Shortcuts

### Global Hotkeys (Live-Rebindable)

| Default Shortcut | Action | Focus Behavior |
|---|---|---|
| `Ctrl + Alt + H` | Show / Hide TaskHUD | Focus-safe (`SW_SHOWNOACTIVATE` — IDE keeps cursor) |
| `Ctrl + Alt + Space` | Open Quick Switcher & Quick Capture | Auto-suspends Ghost Mode; restores previous `HWND` on close |
| `Ctrl + Alt + G` | Toggle Ghost Click-Through Mode | Clicks & scrolling pass through to windows underneath |

### Inside TaskHUD

| Shortcut | Context | Action |
|---|---|---|
| `Ctrl + Z` | HUD focused (within 4s of completion) | Undo last task completion & restore `Pinned` status |
| `↑` / `↓` | Quick Switcher | Navigate projects |
| `Enter` | Quick Switcher / Quick Add | Switch project or capture task |
| `+ <task title>` + `Enter` | Quick Switcher | Quick-capture a task into the active project & restore focus |
| `+ !<task title>` + `Enter` | Quick Switcher | Quick-capture a task and immediately pin it as Next Action |
| `+ @<project> <task>` + `Enter` | Quick Switcher | Quick-capture a task into a matching project without switching active project |
| `Esc` | Quick Switcher / Task Detail / Activity Drawer | Close active modal/drawer or return from Task Detail View |

---

## Installation & Build from Source

### Option 1 — Install via Scoop (Desktop HUD + `hud` CLI + `taskhud-mcp` on `PATH`)

```powershell
scoop bucket add taskhud https://github.com/VSang-ng/TaskHUD
scoop install taskhud/taskhud
```

### Option 2 — Direct Download (GitHub Releases)

Download the latest Windows installer (`TaskHUD_*_x64-setup.exe` or `.msi`) and optional standalone `hud.exe` / `taskhud-mcp.exe` binaries from **[GitHub Releases](https://github.com/VSang-ng/TaskHUD/releases/latest)**.

> **Windows SmartScreen Notice:** Pre-built GitHub Release installers (`.exe` / `.msi`) are unsigned open-source binaries, so Windows Defender SmartScreen may display *"Windows protected your PC"*. Click **More info → Run anyway** to proceed, verify the download against the release's `SHA256SUMS.txt`, or build directly from source below.

### Prerequisites (Windows 10/11)

- **Rust** (stable toolchain via [rustup](https://rustup.rs/)) + **Visual Studio C++ Build Tools** (MSVC)
- **Node.js 24** and **[pnpm](https://pnpm.io/)**
- **Microsoft Edge WebView2 Runtime** (pre-installed on Windows 11)

### Build Commands

```powershell
# 1. Install frontend dependencies
pnpm install

# 2. Type-check, lint, test, and build frontend (123 Vitest tests)
pnpm typecheck
pnpm lint
pnpm test
pnpm build

# 3. Run the Rust workspace test suite (167 tests)
cargo test --workspace

# 4. Build Desktop HUD installers (NSIS .exe & MSI in target/release/bundle/)
pnpm tauri build

# 5. Build standalone release binaries for the CLI (`hud.exe`) and MCP Server (`taskhud-mcp.exe`)
cargo build --release --bin hud --bin taskhud-mcp
```

Release binaries are emitted to:
- Desktop installers: `target/release/bundle/nsis/` and `target/release/bundle/msi/`
- CLI & MCP binaries: `target/release/hud.exe` and `target/release/taskhud-mcp.exe`

For rapid local development with hot reload:

```powershell
pnpm tauri dev
```

### Data Storage

TaskHUD stores its SQLite WAL database and automatic pre-migration backups locally at:

```text
%APPDATA%\com.taskhud.desktop\taskhud.db
```

Set the `TASKHUD_DATA_DIR` environment variable to override this location for portable usage or isolated testing.

---

## Cargo Workspace Architecture

```text
TaskHUD/
├── crates/
│   ├── taskhud-core/        # Shared domain DTOs, SQLite WAL v4 & migrations, repos, JSON/MD backup & 3-way Obsidian mirror
│   ├── taskhud-cli/         # Companion `hud` CLI binary (~1.8 MB)
│   └── taskhud-mcp/         # Local stdio JSON-RPC 2.0 MCP Server (`taskhud-mcp`, 12 tools, ~1.8 MB)
├── src-tauri/               # Tauri v2 desktop shell: frameless Win32 windowing, tray, hotkeys, DB watcher, IPC commands
├── src/                     # React 19 + TypeScript + Tailwind v4 + Zustand + @dnd-kit Tactical Obsidian UI
└── docs/assets/             # High-DPI showcase screenshots for README
```

---

## Documentation

- [Changelog](./CHANGELOG.md)
- [Contributing Guide](./CONTRIBUTING.md)
- [MIT License](./LICENSE)

---

## License

TaskHUD is open-source software licensed under the [MIT License](./LICENSE).
