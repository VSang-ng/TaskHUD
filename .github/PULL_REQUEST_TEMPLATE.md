## Summary

<!-- Briefly describe what this PR changes and why. -->

## Linked Issue

<!-- Closes #123 (if applicable) -->

## Checklist

- [ ] `cargo test --workspace` passes
- [ ] `cargo clippy --workspace --all-targets -- -D warnings` passes
- [ ] `rustfmt --edition 2021 --check` passes for all `.rs` files in `crates/` and `src-tauri/src/`
- [ ] `pnpm tsc --noEmit` and `pnpm build` pass
- [ ] UI changes checked inside the 400px floating HUD layout (no clipping, overflow, or excess chrome)
- [ ] No secrets, personal paths, or local SQLite database files (`.db`, `-wal`, `-shm`) committed
