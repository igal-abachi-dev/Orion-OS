---
name: implement-card
description: Implement one Orion backlog card (e.g. BOOT-A1) end to end. Use when the user names a card ID or asks for the next eligible card.
---

# Implement one backlog card

1. Extract the card: search `backlog.md` for `#### <ID> ·` (see the One-card handoff snippet). Read its epic, parent objective,
   work area, linked `plan.md` section and every dependency. Stop and report if a dependency is not Done.
2. Inspect the working tree for existing code in the proposed paths. Reuse abstractions; do not duplicate.
3. Write the narrow failing test first. Name test functions with the lowercase ID prefix (`boot_a1_`). Register the case in
   `tests/cases.json` (kind `host` or `boot`).
4. Implement the smallest complete change. Keep `quartz-core`/`quartz-abi` safe `no_std`; no unsafe outside boundary crates.
5. Run, in order: `cargo fmt --all`, `cargo xtask test-host --case <ID>`, the card's named Check, `cargo xtask ci`.
   Boot cards also need `cargo xtask test-boot --arch <a> --case <ID>`.
6. Use `update-backlog-card` to record status and evidence. Report changed paths, commands and real results.
   Never mark Done without independent review for unsafe, trust, credentials, DMA or destructive paths.
