# AGENTS.md — Orion OS / Quartz

Orion OS is a capability-based OS on the **Quartz** microkernel (x86_64 Q35 first, AArch64 `virt` next, real hardware last).
`plan.md` is the design, `backlog.md` is the work (one `#### ID ·` card per assignable subtask), `main-blueprint.md` is the long
form. `more-ideas/**` holds read-only reference prototypes (os1–os4): study behaviour, never copy code, never add to the workspace.

## Current state

M0 (lab and fixtures) is implemented in `xtask/`, in review. RIG-B2 (Secure Boot VM) and RIG-B3 (TPM) are **Blocked** on missing
host tools (`virt-fw-vars`, `sbsign`/`osslsigncode`, `swtpm`). No Quartz crate exists yet; M1 starts with BOOT cards.

## Commands (always from the repo root, always `--locked`)

| Task | Command |
| --- | --- |
| Environment check | `cargo xtask doctor` |
| One card's host test | `cargo xtask test-host --case <ID>` |
| One card's QEMU test | `cargo xtask test-boot --arch x86_64\|aarch64\|all --case <ID>` |
| Whole host job (what CI runs) | `cargo xtask ci` |
| List cases | `cargo xtask cases` |
| Layering / unsafe inventory | `cargo xtask layering` |
| Credential scan | `cargo xtask secret-scan <path>` |

Exit codes: 0 ok, 1 failed, 2 usage, 3 unknown case, 4 empty selection, **5 blocked**, 6 manifest. Blocked is not a pass.

## Working rules

1. **One card at a time.** Read the card, its parent epic, the linked `plan.md` section and direct dependencies; verify
   dependencies are Done. Search for existing code before creating the card's proposed paths.
2. **Test first, never weaken.** Write the narrow regression test, name it with the lowercase card ID prefix (`boot_a1_…`),
   register the case in `tests/cases.json`. A missing selector must fail. Never relax a test to make it pass.
3. **Evidence in `backlog.md`.** Edit the status in place; add `Owner`, `Started`, `Evidence` (revision, exact command,
   environment, outcome, artifact path) and `Blocker` lines. No secrets or raw private logs. Skipped or blocked checks stay open.
4. **Safety boundaries.** `quartz-core` and `quartz-abi` are safe, portable, `no_std`; unsafe lives only in reviewed boundary
   crates with `// SAFETY:` comments and independent review. Drivers, network, storage, agent policy and UI are isolated user
   processes. No ambient rights, no silent ABI changes.
5. **Never touch real media.** The SK hynix NVMe, Seagate SATA, removable readers and existing ESPs are off limits. QEMU runs use
   private vars copies, read-only code flash, `-nic none` by default and files created under `out/runs/`. Hardware reports
   (`hw-*.xml`/`.XML`) are git-ignored and must never enter a manifest, evidence or CI output.
6. **Synthetic only.** No real accounts, paid providers, uploads, production signing. Lab keys are ephemeral and labelled `lab-`.
7. **No silent downloads, no mixed firmware.** Inputs are verified by SHA-256 against `profiles/lab/inputs.json`; new inputs need a
   row in `docs/decisions/inputs.md` first.
8. **Windows host.** Nested cargo runs use `--target-dir target/host-tests` (the running `xtask.exe` cannot be overwritten). Use
   argv arrays, never shell strings, for child processes.

## Layout

`xtask/` host tool (lib + bin, `#![forbid(unsafe_code)]`) · `profiles/lab/` reviewed inputs and layering classes ·
`tests/cases.json` card→test map · `tests/reference/` baseline catalog · `templates/safe-leaf/` crate template ·
`docs/` (`lab.md`, `decisions/inputs.md`) · `out/` ignored runs and evidence · `.github/workflows/ci.yml`.

## Skills and subagents (`.claude/`)

Skills: `implement-card`, `qemu-boot-test`, `update-backlog-card`, `add-safe-leaf-crate`, `unsafe-boundary-review`,
`abi-registry-change`. Subagents: `card-implementer`, `boot-test-runner`, `unsafe-reviewer`, `abi-guardian`,
`evidence-auditor`, `filesystem-crash-tester`. Other agent tools can read these files as plain Markdown.
