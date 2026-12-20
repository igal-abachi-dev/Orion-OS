# AGENTS.md — Orion OS / Quartz

Orion OS is a capability-based OS on the **Quartz** microkernel, written in Rust. Targets: x86_64 Q35 first, AArch64 `virt`
next, real hardware last. `plan.md` is the design, `backlog.md` is the work (one `#### ID ·` card per assignable subtask),
`main-blueprint.md` is the long form, `docs/decisions/` holds the ADRs. `more-ideas/**` holds read-only reference prototypes
(os1–os4): study behaviour, never copy code, never add them to the workspace.

## Current state

- **M0–M2 are done.** Quartz boots on Q35 through Limine, validates the handoff, sets up traps, IST stacks, timer, KASLR and
  CPU mitigations, then runs `init` and one fault-contained child in Ring 3 under capabilities, budgets and W^X.
- **Now: pre-M3 hardening** (`USER-E*`, `USER-F*`). Remaining: E2 (in progress) → E3 → E4 → E5 → F11 → E8.
- **M3 (scheduler and IPC) stays paused** until the owner explicitly resumes it, even after E8.
- **Still lab-sized:** one CPU, one parent plus one child, fixed handle and object limits, no scheduler, IPC, drivers or
  filesystem yet. QEMU only; nothing has run on physical hardware.
- RIG-B2 (Secure Boot VM) and RIG-B3 (TPM) are **Blocked** on missing host tools (`virt-fw-vars`, `sbsign`/`osslsigncode`,
  `swtpm`).
- The backlog is authoritative: read its [M2 → M3 handoff](backlog.md#pre-m3) and card statuses before trusting this summary.

## Commands (always from the repo root, always `--locked`)

| Task | Command |
| --- | --- |
| Environment check | `cargo xtask doctor` |
| One card's host test | `cargo xtask test-host --case <ID>` |
| One card's QEMU test | `cargo xtask test-boot --arch x86_64\|aarch64\|all --case <ID>` |
| Whole host job | `cargo xtask ci` (`--skip-repro` to skip the double build) |
| List cases | `cargo xtask cases` |
| Layering / unsafe inventory | `cargo xtask layering` |
| Build the live image | `cargo xtask image --arch x86_64 --profile live` |
| Reproducibility | `cargo xtask repro-check` |
| Credential scan | `cargo xtask secret-scan <path>` |
| Reference baseline (never a gate) | `cargo xtask reference [--run]` |
| Watch the kernel in a QEMU window | double-click `run-orion.cmd`, or `.\run-orion.cmd -Case USER-F4 [-Rebuild]` |

Exit codes: 0 ok, 1 failed, 2 usage, 3 unknown case, 4 empty selection, **5 blocked**, 6 manifest. Blocked is not a pass.

**`cargo xtask ci` does not check guest code.** It builds for the Windows host, where `quartz-x86` compiles to nothing and
`quartz-image` needs feature `bare`. Until CI gains guest steps, any card touching `kernel/`, `lib/rt` or `user/` must also pass:

```
cargo clippy --locked --target x86_64-unknown-none --target-dir target/guest-clippy -p quartz-image --features bare -- -D warnings
cargo clippy --locked --target x86_64-unknown-none --target-dir target/guest-clippy -p quartz-image --features bare,lab -- -D warnings
cargo clippy --locked --target x86_64-unknown-none --target-dir target/guest-clippy -p quartz-image --features bare,lab-log -- -D warnings
cargo clippy --locked --target x86_64-unknown-none --target-dir target/guest-clippy -p orion-init --features bare -- -D warnings
cargo clippy --locked --target x86_64-unknown-none --target-dir target/guest-clippy -p orion-init --features bare,lab -- -D warnings
```

Boot cases build the real images (`target/guest*`, `target/user*`) and print serial markers: `[QZ:BOOT]`, `[QZ:RING3]`,
`[QZ:USER]` mean progress; `[QZ:HALT]`, `[QZ:FAULT]`, `[QZ:PANIC]` mean failure. Run logs are in
`out/runs/<CASE>/<stamp>/logs/serial.log`.

## Working rules

1. **One card at a time.** Read the card, its parent epic, the linked `plan.md` section and direct dependencies; verify
   dependencies are Done. Search for existing code before creating the card's proposed paths.
2. **Test first, never weaken.** Write the narrow regression test, name it with the lowercase card ID prefix (`user_e2_…`),
   register the case in `tests/cases.json`. A missing selector must fail. Never relax a test to make it pass.
3. **Evidence in `backlog.md`.** Edit the status in place; add `Owner`, `Started`, `Evidence` (revision, exact command,
   environment, outcome, artifact path) and `Blocker` lines. Get an independent review (`out/evidence/review/<ID>.txt`) before
   Done. No secrets or raw private logs. Skipped or blocked checks stay open.
4. **Safety boundaries.** `quartz-core`, `quartz-abi`, `quartz-boot` and `orion-elf` are safe-leaf `no_std` crates
   (`#![forbid(unsafe_code)]`). Unsafe and assembly live only in audited-unsafe crates (see `profiles/lab/layering.json`) with
   `// SAFETY:` comments and independent review. Keep the kernel portable: policy in `quartz-core`, x86 details in `quartz-x86`.
   Malformed user requests return typed errors and never panic the kernel. Drivers, network, storage, agent policy and UI
   are isolated user processes. No ambient rights, no silent ABI changes (`docs/decisions/abi-v0.md`).
5. **Never touch real media.** The SK hynix NVMe, Seagate SATA, removable readers and existing ESPs are off limits. QEMU runs use
   private vars copies, read-only code flash, `-nic none` by default and files created under `out/runs/`. Hardware reports
   (`hw-*.xml`/`.XML`) are git-ignored and must never enter a manifest, evidence or CI output.
6. **Synthetic only.** No real accounts, paid providers, uploads, production signing. Lab keys are ephemeral and labelled `lab-`.
7. **No silent downloads, no mixed firmware.** Inputs are verified by SHA-256 against `profiles/lab/inputs.json`; new inputs need a
   row in `docs/decisions/inputs.md` first.
8. **Windows host.** Nested cargo runs use `--target-dir target/host-tests` (the running `xtask.exe` cannot be overwritten). Use
   argv arrays, never shell strings, for child processes.
9. **Git belongs to the owner.** Do not commit, push, rebase, reset or stash. Leave changes in the working tree and report them.
10. **No personal data.** Keep names, email addresses and machine details out of code, evidence, logs and docs.

## Layout

| Path | Crate | Class | Purpose |
| --- | --- | --- | --- |
| `kernel/core/` | `quartz-core` | safe-leaf | Portable kernel policy: capabilities, budgets, memory objects, syscalls, tasks, trace |
| `kernel/hal/x86_64/` | `quartz-x86` | audited-unsafe | x86 entry, traps, timer, MMU, user copy, serial, execution loop |
| `kernel/image/` | `quartz-image` | audited-unsafe | Kernel binary `quartz` (features `bare`, `lab`, `lab-log`) |
| `os-abi/` | `quartz-abi` | safe-leaf | Syscall numbers, rights, errors, wire formats |
| `boot/` | `quartz-boot` | safe-leaf | Handoff, memory map, ACPI, archive, display, CPU feature policy |
| `lib/elf/` | `orion-elf` | safe-leaf | Shared ELF loader |
| `lib/rt/` | `orion-rt` | audited-unsafe | User runtime and syscall veneers |
| `user/init/` | `orion-init` | audited-unsafe | `init` and test `child` programs |
| `xtask/` | `xtask` | host | Build, image, QEMU lab, CI, evidence (`#![forbid(unsafe_code)]`) |

Also: `tests/cases.json` card→test map · `tests/model/` model tests · `tests/reference/` baseline catalog ·
`templates/safe-leaf/` crate template · `profiles/lab/` reviewed inputs and layering classes · `docs/lab.md` lab quickstart ·
`out/` ignored runs and evidence (`out/evidence/CI/`, `out/evidence/review/`) · `workflows/ci.yml` hosted CI draft (not yet in
`.github/workflows/`, never run on a hosted runner).

## Skills and subagents (`.claude/`)

Skills: `implement-card`, `qemu-boot-test`, `update-backlog-card`, `add-safe-leaf-crate`, `unsafe-boundary-review`,
`abi-registry-change`. Subagents: `card-implementer`, `boot-test-runner`, `unsafe-reviewer`, `abi-guardian`,
`evidence-auditor`, `filesystem-crash-tester`. Other agent tools can read these files as plain Markdown.
