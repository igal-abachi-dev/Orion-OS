# CLAUDE.md

@AGENTS.md

## Claude Code specifics

- Prefer the dedicated Read/Edit/Grep/Glob tools over shell. Use the `implement-card` skill to start any backlog card.
- Windows 11 with PowerShell and Git Bash. A very long single Bash command can be rejected: write big files with Write.
- Run `cargo fmt --all` before `cargo xtask ci`; `ci` enforces `fmt --check` and `clippy -D warnings`.
- Do not commit unless asked. If asked, end the message with `Co-Authored-By: Claude Sonnet 5.5 <noreply@anthropic.com>`.
- Stop only processes you started (QEMU children are reaped by `xtask`; do not kill others).
- Delegate with the subagents in `.claude/agents/` when the work matches: `boot-test-runner` for QEMU runs,
  `unsafe-reviewer` before any `unsafe`, `abi-guardian` for ABI or syscall changes, `evidence-auditor` before marking a card Done.
- Treat `more-ideas/`, `out/`, `target/`, hardware reports and `profiles/lab/inputs.json` hashes as protected: no edits without an explicit reason.
