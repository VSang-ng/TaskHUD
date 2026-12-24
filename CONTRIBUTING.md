# Contributing to TaskHUD

Thank you for your interest in contributing to **TaskHUD**! We welcome bug reports, documentation improvements, and focused pull requests that preserve TaskHUD's lightweight, local-first philosophy.

## Design Principles

Before proposing a feature or large change, please keep our core guardrails in mind:

- **Local-First & Zero Telemetry:** All state lives in local SQLite WAL (`taskhud.db`) and optional local Markdown files. Strict offline CSP — no cloud sync backends, analytics, or outbound network calls.
- **Single Next Action Discipline:** Each project resolves to one atomic **Next Action** (explicitly pinned via a SQLite partial unique index, or automatically promoted to the top open task). Avoid feature bloat that turns the HUD into a heavy project-management suite.
- **Unified `400px` Geometry & Focus Safety:** Mini Pill (`400 × 46 px`), Expanded Card (`400px` width), and Quick Switcher (`400px` in-place) share one width so transitions never jump horizontally. Global visibility toggles must never steal focus from the user's active IDE.
- **Shared Rust Core:** Any business logic, schema migration, repository query, or Markdown/JSON sync logic belongs in `crates/taskhud-core` so the Desktop app, `hud` CLI, and `taskhud-mcp` stay 100% consistent.

## Development Prerequisites

- **OS:** Windows 10/11 (primary target for Win32 frameless, click-through, and focus-preservation APIs)
- **Rust:** Stable toolchain (`rustup`, `cargo`) + MSVC C++ Build Tools
- **Node.js & Package Manager:** Node.js 24 (same as CI) and `pnpm` 11 (pinned via `packageManager` in `package.json`)
- **WebView2 Runtime:** Pre-installed on Windows 11

## Getting Started

1. Fork and clone the repository:
   ```powershell
   git clone https://github.com/VSang-ng/TaskHUD.git
   cd TaskHUD
   ```

2. Install frontend dependencies:
   ```powershell
   pnpm install
   ```

3. Run the desktop app in development mode:
   ```powershell
   pnpm tauri dev
   ```

4. Run the companion CLI or MCP server against an isolated test database:
   ```powershell
   $env:TASKHUD_DATA_DIR = "$env:TEMP\taskhud-dev"
   cargo run --bin hud -- next
   cargo run --bin taskhud-mcp
   ```

## Verification Checklist

Run these checks locally before opening a pull request:

```powershell
# Rust unit & integration tests across core, CLI, MCP, and desktop crate
cargo test --workspace

# Rust lints
cargo clippy --workspace --all-targets

# TypeScript type-check & production frontend bundle
pnpm typecheck
pnpm build
```

When changing SQLite schemas, repository invariants, CLI parsing, or MCP tool contracts, please include targeted unit tests (using in-memory SQLite where possible).

## Pull Request Guidelines

- Keep PRs small, focused, and easy to review.
- Use clear, descriptive commit messages (Conventional Commits style such as `feat:`, `fix:`, `docs:`, `refactor:`, `test:` is appreciated).
- Update [`README.md`](./README.md) and [`CHANGELOG.md`](./CHANGELOG.md) when modifying public IPC commands, CLI flags, MCP tools, or hotkeys.
- Do not commit secrets, local `.db` files, or build artifacts.

## Reporting Issues

When opening a bug report, please include:

- TaskHUD version (`v1.4.0` or commit SHA) and Windows build version
- Steps to reproduce and expected vs. actual behavior
- Whether the issue occurs in the Desktop HUD, `hud` CLI, `taskhud-mcp`, or Obsidian Mirror

## License

By contributing to TaskHUD, you agree that your contributions will be licensed under the [MIT License](./LICENSE).
