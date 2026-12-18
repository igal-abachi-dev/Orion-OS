---
name: add-safe-leaf-crate
description: Add a new safe no_std Quartz crate from templates/safe-leaf and register its layering class.
---

# New safe leaf crate

1. Copy `templates/safe-leaf/` to `crates/<name>/`, replace `{{name}}` in `Cargo.toml.tmpl`, rename `*.tmpl` files.
2. Add it to workspace `members` in the root `Cargo.toml`; inherit `[workspace.package]` and `[lints] workspace = true`.
3. Register it in `profiles/lab/layering.json` as `safe-leaf` (or `audited-unsafe` for a boundary crate, or `host`).
4. Safe leaves: `#![no_std]`, `#![forbid(unsafe_code)]`, no `std`/`alloc` imports, only allowed dependencies.
5. Verify: `cargo xtask layering`, `cargo xtask test-host --case LAB-A3`, `cargo xtask ci`.
6. An `audited-unsafe` crate needs a `// SAFETY:` comment on every unsafe block and review by `unsafe-reviewer`.
