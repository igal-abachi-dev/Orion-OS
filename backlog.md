# Orion OS engineering backlog

**Start with [LAB-A1](#lab-a1)** to establish the root Cargo workspace. [LAB-B1](#lab-b1) can start independently. The first sprint ends when both firmware profiles run under the repository’s own test harness. The first kernel demonstration ends at [IPC-C5](#ipc-c5), when a client can withdraw access from a running server and reconnect after a crash.

This is the working issue register for [Orion OS and Quartz](plan.md). The [main blueprint](main-blueprint.md) supplies the design rationale. Follow the decisions in the plan when an older example differs. Existing example test results are [baseline evidence](plan.md#measurements-from-this-checkout). Every production card starts open.

[Milestones](#milestones) · [Epic index](#epic-index) · [Working agreement](#working-agreement) · [One-card handoff](#one-card-handoff) · [Eligible work](#eligible-work) · [Test conventions](#test-conventions)

## Milestones

**37 epics · 42 stories · 54 enablers · 352 implementation subtasks.** The combined v1 release depends on 321 subtasks, including its own sign-off. Another 31 cover extensions and stretch goals such as AQC107. Counts describe the initial breakdown. The status on each card is the living record.

| Plan | Closing subtask | Evidence required |
|---|---|---|
| M0 | [LAB-C5](#lab-c5) | A clean lab starts and stops both firmware profiles, with reproducible host checks. |
| M1 | [BOOT-C6](#boot-c6) | Q35 validates handoff, traps, timer and display before `[QZ:BOOT]`. |
| M2 | [USER-C5](#user-c5) | A child faults and the parent survives to `[QZ:USER]`. |
| M2 → M3 | [Hardening handoff](#pre-m3) · [USER-E8](#user-e8) | Original verification passed. [USER-E10](#user-e10) covers the follow-up ABI review before IPC-A1. |
| M3 | [IPC-C5](#ipc-c5) | A revoked read-only mapping disappears and a service reconnects before `[QZ:IPC]`. |
| M4 | [CON-C4](#con-c4) | A typed console keeps working when a virtual driver stalls. |
| M5 | [FS-C4](#fs-c4) | A synced project survives cold boot, conflict and torn-root recovery. |
| M6 | [DMA-B5](#dma-b5) · [ARM-C3](#arm-c3) | Separate x86 and Arm tests prove translation, teardown and processor isolation. |
| M7 | [GUI-C5](#gui-c5) | A user signs in, switches windows, edits, locks and recovers focus. |
| v0.1 | [AGT-B6](#agt-b6) | On top of M7, an offline mock patch is reviewed, then accepted or rejected without changing the base. |
| M8 | [SET-C5](#set-c5) | A disposable machine installs, upgrades, rolls back and restores offline. |
| M9 | [NET-C3](#net-c3) | Approved traffic succeeds while DNS, TLS and vault denials hold. |
| M10 | [LINK-C6](#link-c6) · [PAR-A4](#par-a4) | Review and cancel agent work on x86, then repeat with Arm parity evidence. |
| M11 | [LAN-C2](#lan-c2) | Signed physical X570 preview passes using spare storage and a qualified 82574L NIC. |
| M12 | [SHIP-C4](#ship-c4) | Desktop, laptop and server kits qualify independently, then close the combined release. |

The [desktop](#ship-b3), [laptop](#ship-c1) and [server](#ship-c2) each need their own qualifying image plus the [release kit](#ship-c3). A failed laptop qualification holds that SKU and the combined sign-off. A qualified desktop can still ship. No task in the two **Later** epics is a prerequisite for v1.

**v0.1 is the first usable release.** It covers 119 subtasks and runs in a VM with synthetic data only, because DMA confinement, encrypted storage and verified boot arrive at M6 and M8. Install, A/B updates and recovery follow at M8.

### First sprint

| Order | Pull these cards when ready | Outcome |
|---|---|---|
| 1 | [LAB-A1](#lab-a1) and [LAB-B1](#lab-b1) | Clean root workspace and an inventory of acceptable inputs. |
| 2 | [LAB-A2](#lab-a2) and [LAB-A3](#lab-a3), then [LAB-A4](#lab-a4) | Pinned compiler, safety rules and case dispatch. |
| 3 | [LAB-B2](#lab-b2) then [LAB-B3](#lab-b3), alongside [LAB-C3](#lab-c3) | Host preflight, safe temporary media and reference checks. |
| 4 | [LAB-C1](#lab-c1) through [LAB-C5](#lab-c5) as prerequisites clear | QMP supervision, mandatory CI and two observed firmware boots. |

**Until [IPC-C5](#ipc-c5) is Done, pull only its prerequisites** and the paper checks [PC-A1](#pc-a1), [LAN-A1](#lan-a1) and [MOBPC-A1](#mobpc-a1), which can surface hardware blockers early. Other cards wait even when their own prerequisites clear. Start [QA-A1](#qa-a1) as soon as [USER-A3](#user-a3) is Done, since M3 cannot close without it. The index groups work by outcome. **Use the dependency links for execution order**, including links forward to another epic.

## Epic index

| Epic | Target | Parent tasks | Subtasks |
|---|---|---|---:|
| [LAB · A reproducible development lab](#lab) | M0 | [LAB-A](#lab-a) · [LAB-B](#lab-b) · [LAB-C](#lab-c) | 12 |
| [RIG · Reusable integration fixtures](#rig) | M0–M5 | [RIG-A](#rig-a) · [RIG-B](#rig-b) | 8 |
| [BOOT · From UEFI to Quartz on Q35](#boot) | M1 | [BOOT-A](#boot-a) · [BOOT-B](#boot-b) · [BOOT-C](#boot-c) | 13 |
| [MEM · Address spaces and the object ABI](#mem) | M2 | [MEM-A](#mem-a) · [MEM-B](#mem-b) · [MEM-C](#mem-c) | 10 |
| [USER · Start and isolate the first processes](#user) | M2 | [USER-A](#user-a) · [USER-B](#user-b) · [USER-C](#user-c) · [USER-D](#user-d) · [USER-E](#user-e) · [USER-F](#user-f) | 11 + 29 |
| [IPC · Scheduling, IPC and service recovery](#ipc) | M3 | [IPC-A](#ipc-a) · [IPC-B](#ipc-b) · [IPC-C](#ipc-c) | 14 |
| [BUS · Supervised drivers and virtual devices](#bus) | M4 | [BUS-A](#bus-a) · [BUS-B](#bus-b) · [BUS-C](#bus-c) | 10 |
| [CON · An interactive RAM workstation](#con) | M4 | [CON-A](#con-a) · [CON-B](#con-b) · [CON-C](#con-c) | 9 |
| [FS · Persistent OrionFS and project snapshots](#fs) | M5 | [FS-A](#fs-a) · [FS-B](#fs-b) · [FS-C](#fs-c) | 12 |
| [SMP · Multicore memory and CPU confinement](#smp) | M6 | [SMP-A](#smp-a) · [SMP-B](#smp-b) | 9 |
| [DMA · DMA isolation and driver recovery](#dma) | M6 | [DMA-A](#dma-a) · [DMA-B](#dma-b) | 8 |
| [ARM · AArch64 parity through protected I/O](#arm) | M1–M6 | [ARM-A](#arm-a) · [ARM-B](#arm-b) · [ARM-C](#arm-c) | 9 |
| [GUI · A usable graphical session](#gui) | M7 | [GUI-A](#gui-a) · [GUI-B](#gui-b) · [GUI-C](#gui-c) | 13 |
| [TRUST · Authenticated boot and system images](#trust) | M8 | [TRUST-A](#trust-a) · [TRUST-B](#trust-b) | 7 |
| [KEY · Identity, randomness and protected data](#key) | M7–M8 | [KEY-A](#key-a) · [KEY-B](#key-b) · [KEY-C](#key-c) | 10 |
| [SET · Install, update and recover offline](#set) | M8 | [SET-A](#set-a) · [SET-B](#set-b) · [SET-C](#set-c) | 11 |
| [NET · Scoped sockets and trustworthy transport](#net) | M9 | [NET-A](#net-a) · [NET-B](#net-b) · [NET-C](#net-c) | 10 |
| [APP · Native packages and sandboxed apps](#app) | M10 | [APP-A](#app-a) · [APP-B](#app-b) | 9 |
| [API · Native streaming SDK and provider adapters](#api) | M10 | [API-A](#api-a) · [API-B](#api-b) | 8 |
| [AGT · Reviewed actions from Files, shell and Assistant](#agt) | M10 | [AGT-A](#agt-a) · [AGT-B](#agt-b) | 11 |
| [LINK · Codex, Claude and browser companions](#link) | M10 | [LINK-A](#link-a) · [LINK-B](#link-b) · [LINK-C](#link-c) | 12 |
| [PAR · Finish Arm emulator parity](#par) | M7–M10 | [PAR-A](#par-a) | 4 |
| [PC · Safe X570 hardware discovery](#pc) | M11 | [PC-A](#pc-a) · [PC-B](#pc-b) | 6 |
| [USB · Native USB keyboard and pointer](#usb) | M11 | [USB-A](#usb-a) · [USB-B](#usb-b) | 7 |
| [DISK · Native storage controllers](#disk) | M11 | [DISK-A](#disk-a) · [DISK-B](#disk-b) · [DISK-C](#disk-c) | 8 |
| [SCALE · Scale persistent storage beyond test images](#scale) | M11 | [SCALE-A](#scale-a) | 5 |
| [LAN · Wired networking and hardware preview](#lan) | M11 | [LAN-A](#lan-a) · [LAN-B](#lan-b) · [LAN-C](#lan-c) · [LAN-D](#lan-d) | 11 |
| [OPS · Service tooling and observability](#ops) | Pre-M3, M3 and M12 | [OPS-A](#ops-a) · [OPS-B](#ops-b) | 8 |
| [DESK · An accessible everyday desktop](#desk) | M12 | [DESK-A](#desk-a) · [DESK-B](#desk-b) · [DESK-C](#desk-c) | 12 |
| [MEDIA · Sound, playback and calls](#media) | M12 | [MEDIA-A](#media-a) · [MEDIA-B](#media-b) | 7 |
| [MOVE · Migration and software compatibility](#move) | M12 | [MOVE-A](#move-a) · [MOVE-B](#move-b) · [MOVE-C](#move-c) | 11 |
| [MOBPC · Qualify a specific UEFI laptop](#mobpc) | M12 | [MOBPC-A](#mobpc-a) · [MOBPC-B](#mobpc-b) · [MOBPC-C](#mobpc-c) | 11 |
| [SRV · An independently usable headless server](#srv) | M12 | [SRV-A](#srv-a) · [SRV-B](#srv-b) · [SRV-C](#srv-c) | 9 |
| [QA · Continuous verification and ABI stability](#qa) | M3–M12 | [QA-A](#qa-a) · [QA-B](#qa-b) | 8 |
| [SHIP · Integrate and publish a recoverable release](#ship) | M12 | [SHIP-A](#ship-a) · [SHIP-B](#ship-b) · [SHIP-C](#ship-c) | 10 |
| [EVOLVE · Extend the platform after v1](#evolve) | Later | [EVOLVE-A](#evolve-a) · [EVOLVE-B](#evolve-b) · [EVOLVE-C](#evolve-c) · [EVOLVE-D](#evolve-d) | 21 |
| [PHONE · Move from virtual Arm to mobile devices](#phone) | Later | [PHONE-A](#phone-a) · [PHONE-B](#phone-b) · [PHONE-C](#phone-c) | 11 |

## Working agreement

- **Hierarchy** — Each epic contains parent issues. A **Story** delivers an observable user, operator or developer outcome. An **Enabler** establishes an implementation contract, tool or capability. Each fourth-level heading is one assignable **subtask**. In `IPC-B2`, the epic is `IPC` and the parent is `IPC-B`. Preserve IDs when moving work. Never reuse a retired ID.
- **Priority** — P0 protects data, authority or the critical integration path. P1 is required profile or product work. P2 is a planned extension. P3 depends on exploratory hardware or runtime work. Priority breaks ties between eligible cards. A P0 gate can depend on P1 features. Follow all listed prerequisites.
- **Status** — Backlog → Ready → In progress → In review → Done. Use Blocked for a concrete impediment and record what would clear it. Promote a card only when every direct dependency is Done and its required environment is available. Reopen it and review affected downstream evidence on regression. Parent and epic status roll up from their children.
- **Claiming work** — Start one card per implementer. Edit its status in place and add `Owner`, `Started`, `Evidence` and, when relevant, `Blocker` lines beneath it. Keep the header, dependencies and criteria intact. Record the tested revision, exact command, environment, observed outcome and artifact path. Never put credentials or raw private logs here.
- **Scope** — Implement the named behavior in the parent’s proposed paths. Create missing modules and focused tests as needed. Reuse existing abstractions after inspecting the working tree. If a card cannot fit one reviewable change, insert smaller cards with new IDs and make the original depend on them. Preserve the original acceptance test.
- **Done** — Deliver the change, test the expected and failing paths, run the named check and affected earlier checks, review the diff and attach evidence. Pass formatting, lints and locked builds once available. Include safety justification and independent review for unsafe, assembly, credentials, trust, DMA or destructive paths. A gate requires the actual integrated scenario. A parent closes only when its children pass and its stated outcome is demonstrated.

### Rules shared by every card

1. Keep `quartz-core` and `quartz-abi` safe, portable and `no_std`. Confine unsafe operations to reviewed boundary crates. Keep drivers, network, storage, agent policy and UI in isolated user processes. Use the [ABI registry](plan.md#objects-authority-and-abi) and [grant matrix](plan.md#how-a-device-becomes-usable). Add no ambient rights or silent ABI changes.
2. Read relevant examples under `more-ideas/` as references. Keep their builds, caches and recorded test successes separate. Use the [Windows QEMU paths and firmware notes](plan.md#windows-qemu-lab). Never test through an existing installation image. Use private copies of variable stores, marked scratch targets and default-deny networking.
3. Protect the reported SK hynix NVMe, Seagate SATA, removable readers and existing ESPs. No physical modification is authorized by this backlog. Physical writes require an identified spare, verified recovery path and explicit target confirmation. Preserve firmware trust settings. Without the required hardware, record the block and continue independent work.
4. Use synthetic data and local mocks by default. Never use real accounts, paid providers, external uploads, production signing or distribution just because a card mentions them. Require the applicable authorization, context approval and spending limit. A skipped hardware, live or human check remains open.

## One-card handoff

Search for the exact ID. For a small context window, run this from the repository root in PowerShell. It returns the epic references, parent objective, work area and one complete card. Inspect the named dependencies and actual source files before implementing.

```powershell
$id = 'LAB-A1'
$lines = Get-Content -LiteralPath ./backlog.md -Encoding UTF8
$match = $lines | Select-String -Pattern ('^#### ' + [regex]::Escape($id) + ' ')
if (@($match).Count -ne 1) { throw "Expected one card for $id" }
$start = $match.LineNumber - 1
$before = $lines[0..($start - 1)]
$epic = ($before | Select-String '^## Epic ' | Select-Object -Last 1).LineNumber - 1
$parent = ($before | Select-String '^### ' | Select-Object -Last 1).LineNumber - 1
$lines[$epic..($epic + 2)]
$lines[$parent..($parent + 2)]
for ($i = $start; $i -lt $lines.Count; $i++) {
    if ($i -gt $start -and $lines[$i] -match '^<a id=|^#{2,4} ') { break }
    $lines[$i]
}
```

> Implement only the selected Orion subtask. Read the working agreement, parent, linked plan section and direct dependencies. Verify they are Done. Inspect the current code, write the narrow regression test and implement the smallest complete change. Follow the safety rules and never weaken tests to make them pass. Report changed paths, commands, actual results and any remaining block. Update only this card’s status and evidence unless a dependency correction is necessary.

## Eligible work

This read-only PowerShell query lists Ready and Backlog cards whose recorded prerequisites are all Done. Check equipment, authorization and available capacity before claiming one. Until IPC-C5 is Done, also apply the limit under [First sprint](#first-sprint). Keep the status and dependency line in the same format when editing. At kickoff the expected result is LAB-A1 and LAB-B1. When LAB-A1 is Done, LAB-A2 and LAB-A3 become eligible.

```powershell
$cards = [ordered]@{}
$id = $null
foreach ($line in Get-Content -LiteralPath ./backlog.md -Encoding UTF8) {
    if ($line -match '^#### ([A-Z]+-[A-Z][0-9]+) · (.+)$') {
        $id = $Matches[1]
        $title = $Matches[2]
        if ($cards.Contains($id)) { throw "Duplicate ID $id" }
    } elseif ($line -match '^\*\*Priority\*\* (P[0-3]) · \*\*Status\*\* (.+?) · \*\*Depends on\*\* (.+)$') {
        if (-not $id) { throw 'Card header missing' }
        $deps = @([regex]::Matches($Matches[3], '\[([A-Z]+-[A-Z][0-9]+)\]') |
            ForEach-Object { $_.Groups[1].Value })
        if ($Matches[3] -ne 'None' -and !$deps.Count) { throw "Invalid dependencies for $id" }
        $cards[$id] = [pscustomobject]@{
            ID = $id
            Priority = $Matches[1]
            Status = $Matches[2]
            Title = $title
            Needs = $deps
        }
        $id = $null
    }
}
$eligible = foreach ($card in $cards.Values) {
    $waiting = $false
    foreach ($dep in $card.Needs) {
        if (-not $cards.Contains($dep)) { throw "Unknown dependency $dep" }
        if ($cards[$dep].Status -ne 'Done') { $waiting = $true }
    }
    if (!$waiting -and $card.Status -in 'Ready','Backlog') { $card }
}
$eligible | Sort-Object Priority, ID | Format-Table ID, Priority, Status, Title -AutoSize
```

## Test conventions

Commands and paths below are **planned interfaces**. The root build harness starts in [LAB-A4](#lab-a4). Each implementation card owns the matching case or maps its ID to an existing focused test. A missing selector must fail. Tests may share infrastructure. Avoid one binary per card.

| Check | Execution contract |
|---|---|
| Build | Use the card’s exact build checks. Once the harness exists, register the build or CLI regression under its ID. Inspect the outputs as well as exit status. |
| Host | Run the named case on the host with deterministic fixtures and a saved seed. Cross-compilation does not prove execution in a VM. |
| QEMU | Use the selected architecture and the ordered assertions on the card. Capture serial, QMP outcomes, timeout, exit reason and any required screenshots or independent disk hashes. |
| Companion | Use a disposable paired host, fake credentials and an isolated peer. Verify both ends and record the host platform. |
| Hardware | Record the approved target, firmware, peripheral IDs, workload, expected observations and actual results in a sanitized report. |
| Live | Use approved synthetic jobs only. Retain provider mode, redacted request IDs, cost bound and observed effects. |
| Review or qualification | Attach the decision, reviewer, test artifacts and exceptions for each named target. Missing required evidence blocks sign-off. |

Keep per-run files under a local ignored directory such as `out/evidence/<ID>/<run>/`. Link a sanitized summary to the card. A completed test case must assert the specific result below, including failure behavior. Check for existing files before creating the proposed paths.

<a id="lab"></a>
## Epic LAB · A reproducible development lab

**Target** M0 · [Plan · Build and boot](plan.md#build-and-boot) · [Blueprint lines 1582–1602](main-blueprint.md#L1582-L1602) · [Index](#epic-index)

<a id="lab-a"></a>
### LAB-A · Enabler · Make the root workspace buildable

A contributor can build the real tree independently of the examples. **Work area** `Cargo.toml`, `.cargo/`, `xtask/`

<a id="lab-a1"></a>
#### LAB-A1 · Create the Cargo workspace

**Priority** P0 · **Status** Done · **Depends on** None

- **Description** Give host tools and guest code separate build roots.
- **How to implement** Create root Cargo.toml with resolver 3, edition 2024 and explicit members starting with xtask. Add xtask/Cargo.toml and src/main.rs with a dependency-free help command. Add the alias in .cargo/config.toml, generate Cargo.lock and exclude more-ideas and all generated trees.
- **Acceptance criteria** cargo metadata --locked --no-deps lists only xtask. cargo xtask help exits 0 without QEMU. Unknown commands exit nonzero and git status shows no generated cache or changes under more-ideas.
- **Check** Build
- **Owner** Claude Code session (for review by the repository owner)
- **Started** 2026-12-18
- **Evidence** Revision 76d8449 + uncommitted working tree; Windows 11, Rust 1.100.0, QEMU 11.1.94. `cargo xtask test-host --case LAB-A1` (3 tests); `cargo metadata --locked --no-deps` lists only `xtask`; `cargo xtask bogus` exits 2. Deviation: `xtask` already depends on `sha2`, `serde_json`, `getrandom` and `ed25519-dalek` for later M0 cards; `help` itself needs neither them nor QEMU.
- **Evidence** e834a0e clean · Windows 11, Rust 1.100.0 · `cargo xtask test-host --case LAB-A1` · Independent review passed, 3 tests · `out/evidence/review/LAB-A1.txt`

<a id="lab-a2"></a>
#### LAB-A2 · Pin the compiler and target matrix

**Priority** P0 · **Status** Done · **Depends on** [LAB-A1](#lab-a1)

- **Description** Make the compiler choice reproducible on Windows and CI.
- **How to implement** Pin the plan’s tested stable compiler with rustfmt and Clippy. Document the Windows host, x86_64-unknown-none, aarch64-unknown-none-softfloat and both UEFI targets. Add a target preflight to xtask and document the missing-target setup.
- **Acceptance criteria** A clean build reports the pin and required targets. A missing Arm library produces an actionable diagnostic.
- **Check** Build
- **Owner** Claude Code session (for review by the repository owner)
- **Started** 2026-12-18
- **Evidence** Revision 76d8449 + uncommitted working tree; Windows 11, Rust 1.100.0, QEMU 11.1.94. `cargo xtask test-host --case LAB-A2` (6 tests); `cargo xtask doctor` reports the pin and all four targets; a pin missing a target and a missing Arm library produce actionable diagnostics. Quickstart: `docs/lab.md`.
- **Evidence** e834a0e clean · Windows 11, Rust 1.100.0 · `cargo xtask test-host --case LAB-A2` · Independent review passed, 6 tests · `out/evidence/review/LAB-A2.txt`

<a id="lab-a3"></a>
#### LAB-A3 · Set safety and layering checks

**Priority** P0 · **Status** Done · **Depends on** [LAB-A1](#lab-a1)

- **Description** Prevent accidental unsafe or host dependencies in Quartz.
- **How to implement** Define workspace lint policy, a no_std leaf crate template and an allowed dependency graph. Check target-specific cargo metadata and track unsafe crates separately.
- **Acceptance criteria** A fixture importing std or declaring unsafe in a safe leaf fails. An audited HAL fixture passes.
- **Check** Build
- **Owner** Claude Code session (for review by the repository owner)
- **Started** 2026-12-18
- **Evidence** Revision 76d8449 + uncommitted working tree; Windows 11, Rust 1.100.0, QEMU 11.1.94. `cargo xtask test-host --case LAB-A3` (11 tests): std import and unsafe in a safe leaf fail, audited HAL fixture passes, real workspace clean; `cargo xtask layering` ok. Template: `templates/safe-leaf/`.
- **Evidence** e834a0e clean · Windows 11, Rust 1.100.0 · `cargo xtask test-host --case LAB-A3` · Independent review passed, 11 tests · `out/evidence/review/LAB-A3.txt`
- **Evidence** 7d0622d+dirty · Windows 11, Rust 1.100.0 · 2026-12-23 · `cargo xtask test-host --case LAB-A3` (14 tests) and `cargo xtask ci` passed, `out/evidence/CI/20261222T221104Z/job.json`. Follow-up: `quartz-core` and `quartz-abi` may have no external dependency, and kernel-linked crates need a `ring0_external` entry (`sha2` in `quartz-boot` only). Independent review of this follow-up is open.

<a id="lab-a4"></a>
#### LAB-A4 · Dispatch builds and named tests

**Priority** P0 · **Status** Done · **Depends on** [LAB-A2](#lab-a2), [LAB-A3](#lab-a3)

- **Description** Give every later card a stable test selector.
- **How to implement** Add doctor, build, test-host and test-boot with explicit package, target, profile and output paths. Resolve --case IDs from a checked manifest. Permit a case to name an existing test or script. Forward failures and reject unknown or empty selections.
- **Acceptance criteria** Help lists examples. A passing fixture, failing fixture and unknown case return distinct results. Paths with spaces work.
- **Check** Build
- **Owner** Claude Code session (for review by the repository owner)
- **Started** 2026-12-18
- **Evidence** Revision 76d8449 + uncommitted working tree; Windows 11, Rust 1.100.0, QEMU 11.1.94. `cargo xtask test-host --case LAB-A4` (11 tests). FIXTURE-PASS exit 0, FIXTURE-FAIL exit 1, FIXTURE-EMPTY exit 4, unknown case exit 3, paths with spaces covered. Manifest: `tests/cases.json`.
- **Evidence** e834a0e clean · Windows 11, Rust 1.100.0 · `cargo xtask test-host --case LAB-A4` · Independent review passed, 11 tests · `out/evidence/review/LAB-A4.txt`

<a id="lab-b"></a>
### LAB-B · Enabler · Inventory build inputs

A clean checkout reports precisely what is missing without trusting a stale cache. **Work area** `xtask/src/doctor/`, `profiles/lab/`

<a id="lab-b1"></a>
#### LAB-B1 · Record input provenance

**Priority** P0 · **Status** Done · **Depends on** None

- **Description** Separate reference implementations from redistributable inputs.
- **How to implement** Inventory root and example licenses, firmware, Limine, fonts and future vendored code. Define source, version, hash, notices and approval fields in docs/decisions/inputs.md.
- **Acceptance criteria** Each initial artifact has a review state. Unknown rights block inclusion and no private hardware report enters the manifest.
- **Check** Review
- **Owner** Claude Code session (for review by the repository owner)
- **Started** 2026-12-18
- **Evidence** Revision 76d8449 + uncommitted working tree; Windows 11, Rust 1.100.0, QEMU 11.1.94. Review `docs/decisions/inputs.md`: record fields, five review states, every initial artifact has a state; os1/os2-os4 and hardware reports are blocked; no hardware report content in any manifest.
- **Evidence** e834a0e clean · Windows 11, Rust 1.100.0 · `Get-Content docs/decisions/inputs.md,profiles/lab/inputs.json` · Independent review passed, provenance and approval states checked · `out/evidence/review/LAB-B1.txt`

<a id="lab-b2"></a>
#### LAB-B2 · Resolve tools and immutable inputs

**Priority** P0 · **Status** Done · **Depends on** [LAB-A4](#lab-a4), [LAB-B1](#lab-b1)

- **Description** Pin QEMU, loader and firmware identities.
- **How to implement** Prefer explicit paths then the Windows locations in the plan. Verify image sizes and SHA-256 against reviewed pairs, including the local x86 vars exception. Never silently download or mix builds.
- **Acceptance criteria** doctor reports versions on this machine. Substituted code, absent vars and a mismatched architecture fail with exact filenames.
- **Check** `cargo xtask test-host --case LAB-B2`
- **Owner** Claude Code session (for review by the repository owner)
- **Started** 2026-12-18
- **Evidence** Revision 76d8449 + uncommitted working tree; Windows 11, Rust 1.100.0, QEMU 11.1.94. `cargo xtask test-host --case LAB-B2` (8 tests); `cargo xtask doctor` reports QEMU 11.1.94 and verified hashes for both architectures; substituted code, absent vars and wrong architecture fail naming the file. Manifest: `profiles/lab/inputs.json`.
- **Evidence** e834a0e clean · Windows 11, Rust 1.100.0 · `cargo xtask test-host --case LAB-B2` · Independent review passed, 8 tests and both firmware pairs verified · `out/evidence/review/LAB-B2.txt`

<a id="lab-b3"></a>
#### LAB-B3 · Create disposable run directories

**Priority** P0 · **Status** Done · **Depends on** [LAB-B2](#lab-b2)

- **Description** Ensure lab tests cannot mutate source media or another run.
- **How to implement** Generate a unique directory per case. Copy vars, keep code read-only and accept only newly created image files under that directory. Reject aliases, reparse escapes and device paths.
- **Acceptance criteria** Two runs have independent vars and disks. Original hashes match and a path outside the run root is refused.
- **Check** `cargo xtask test-host --case LAB-B3`
- **Owner** Claude Code session (for review by the repository owner)
- **Started** 2026-12-18
- **Evidence** Revision 76d8449 + uncommitted working tree; Windows 11, Rust 1.100.0, QEMU 11.1.94. `cargo xtask test-host --case LAB-B3` (7 tests): independent vars per run, originals hash-checked, outside paths, aliases and device paths refused.
- **Evidence** e834a0e+dirty · Windows 11, Rust 1.100.0 · `cargo xtask test-host --case LAB-B3` · Independent review passed after junction fix, 8 tests including redirected run base · `out/evidence/review/LAB-B3.txt`

<a id="lab-c"></a>
### LAB-C · Story · Boot both virtual boards from one command

A kernel developer can distinguish a firmware failure from a guest regression. **Work area** `xtask/src/qemu/`, `tests/qemu/`

<a id="lab-c1"></a>
#### LAB-C1 · Build the QEMU argument vectors

**Priority** P0 · **Status** Done · **Depends on** [LAB-B3](#lab-b3)

- **Description** Represent the Q35 and Arm virt profiles as typed settings.
- **How to implement** Use TCG, one CPU, 1 GiB, no network or display, separate pflash drives, serial file and QMP stdio. Select max or cortex-a72 with GICv3 per plan.
- **Acceptance criteria** Golden argv tests cover both machines and paths containing spaces. No writable code flash or physical device is present.
- **Check** `cargo xtask test-host --case LAB-C1`
- **Owner** Claude Code session (for review by the repository owner)
- **Started** 2026-12-18
- **Evidence** Revision 76d8449 + uncommitted working tree; Windows 11, Rust 1.100.0, QEMU 11.1.94. `cargo xtask test-host --case LAB-C1` (7 tests): golden x86_64 Q35 and AArch64 virt argument vectors, no writable code flash, no physical device, spaces preserved.
- **Evidence** e834a0e+dirty · Windows 11, Rust 1.100.0 · `cargo xtask test-host --case LAB-C1` · Independent review passed, 7 tests including both boards · `out/evidence/review/LAB-C1.txt`

<a id="lab-c2"></a>
#### LAB-C2 · Implement the QMP supervisor

**Priority** P0 · **Status** Done · **Depends on** [LAB-C1](#lab-c1)

- **Description** Control and stop only the VM belonging to this run.
- **How to implement** Parse greeting, negotiate capabilities, send one ID-tagged command at a time and demultiplex events. Enforce deadlines, capture stderr and reap the child on failure.
- **Acceptance criteria** A fake QMP peer interleaves events, splits JSON, hangs and exits early. All cases terminate with the correct diagnostic.
- **Check** `cargo xtask test-host --case LAB-C2`
- **Owner** Claude Code session (for review by the repository owner)
- **Started** 2026-12-18
- **Evidence** Revision 76d8449 + uncommitted working tree; Windows 11, Rust 1.100.0, QEMU 11.1.94. `cargo xtask test-host --case LAB-C2` (11 tests) against scripted fake QMP peers: split/garbage framing, interleaved events, remote errors, hang and early-exit with child reaped.
- **Evidence** e02891e+dirty · Windows 11, Rust 1.100.0 · `cargo xtask test-host --case LAB-C2` · Independent review passed, 12 tests including new event during wait · `out/evidence/review/LAB-C2.txt`

<a id="lab-c3"></a>
#### LAB-C3 · Preserve the existing regression baseline

**Priority** P0 · **Status** Done · **Depends on** [LAB-A4](#lab-a4)

- **Description** Keep working example behaviors visible while replacing implementations.
- **How to implement** Catalog the os1 host suites and os2 smoke flow with synthetic inputs and expected outcomes. Add a separate reference runner using temporary copies and mock providers.
- **Acceptance criteria** Record 22 os1, eight os2 Rust and four Python checks or explicit unavailable reasons. Reference results cannot satisfy a Quartz gate.
- **Check** `cargo xtask test-host --case LAB-C3`
- **Owner** Claude Code session (for review by the repository owner)
- **Started** 2026-12-18
- **Evidence** Revision 76d8449 + uncommitted working tree; Windows 11, Rust 1.100.0, QEMU 11.1.94. `cargo xtask test-host --case LAB-C3` (5 tests); `cargo xtask reference --run`: os1 22/22 (bootcore 3, disk 3, kcore 11, ofs 5), os2 Rust 8/8, os2 Python 4/4, all on temporary copies, recorded `gate_eligible: false` in `out/evidence/LAB-C3/reference.json`. Catalog: `tests/reference/catalog.json`.
- **Evidence** e02891e+dirty · Windows 11, Rust 1.100.0 · `cargo xtask test-host --case LAB-C3` · Independent review passed, 6 tests. `cargo xtask reference --run` passed 22/8/4 from temporary copies, excluded from gates · `out/evidence/review/LAB-C3.txt`

<a id="lab-c4"></a>
#### LAB-C4 · Run the lab checks in CI

**Priority** P0 · **Status** Done · **Depends on** [LAB-C2](#lab-c2), [LAB-C3](#lab-c3)

- **Description** Enforce formatting, linting and reproducibility from the first commit.
- **How to implement** Add locked host checks, test selection, metadata checks and a no-secret artifact policy. Record tool hashes, seed, command and result per job.
- **Acceptance criteria** An intentional fixture failure fails CI and two clean host builds match or report the exact nonreproducible input. Missing os2 caches affect only the separately labeled reference job.
- **Check** Build
- **Owner** Claude Code session (for review by the repository owner)
- **Started** 2026-12-18
- **Evidence** Revision 76d8449 + uncommitted working tree; Windows 11, Rust 1.100.0, QEMU 11.1.94. `cargo xtask test-host --case LAB-C4` (5 tests); `cargo xtask ci` all steps ok (fmt, clippy -D warnings, locked build, metadata, layering, 122 unit tests, fixture exits, repro, secret scan); `cargo xtask repro-check`: two builds hash identically. Job record `out/evidence/CI/<stamp>/job.json`. Workflow `.github/workflows/ci.yml` has not yet run on a hosted runner.
- **Evidence** e02891e+dirty · Windows 11, Rust 1.100.0 · `cargo xtask test-host --case LAB-C4` · Independent review passed. Local workflow only per owner. 5 tests and `cargo xtask ci` passed, `out/evidence/CI/20261218T142211Z/job.json` · `out/evidence/review/LAB-C4.txt`
- **Evidence** 7d0622d+dirty · Windows 11, Rust 1.100.0 · 2026-12-23 · `cargo xtask test-host --case LAB-C4` (7 tests) and `cargo xtask ci` passed, `out/evidence/CI/20261222T221104Z/job.json`. Follow-up: `ci` now runs x86_64 guest Clippy, AArch64 Clippy on portable crates and guest image builds. In a disposable copy, planted x86-only, Arm-only and inline-assembly errors failed those steps while host Clippy passed. Hosted workflow not run. Independent review of this follow-up is open.

<a id="lab-c5"></a>
#### LAB-C5 · Prove firmware readiness

**Priority** P0 · **Status** Done · **Depends on** [LAB-C4](#lab-c4)

- **Description** Close M0 with two real emulator launches.
- **How to implement** Boot each empty machine, query running status, wait for firmware boot-manager output and quit over QMP. Record Arm RNG and TPM warnings separately.
- **Acceptance criteria** Both logs show firmware running without media. Removing a vars template fails before launch and leaves the template untouched.
- **Check** `cargo xtask test-boot --arch all --case LAB-C5`
- **Owner** Claude Code session (for review by the repository owner)
- **Started** 2026-12-18
- **Evidence** Revision 76d8449 + uncommitted working tree; Windows 11, Rust 1.100.0, QEMU 11.1.94. `cargo xtask test-boot --arch all --case LAB-C5`: PASS on x86_64 (~3.5 s) and aarch64 (~5 s), no media, status running, boot-manager output seen, QMP quit; Arm TPM/RNG warnings recorded separately; missing-vars-template case covered by unit test `lab_c5_missing_vars_template_fails_before_launch_and_leaves_it_untouched`. Run dirs under `out/runs/LAB-C5-*`.
- **Evidence** e02891e+dirty · Windows 11, Rust 1.100.0 · `cargo xtask test-boot --arch all --case LAB-C5` · Independent review passed. QEMU 11.1.94 passed both boards, eight separate Arm warnings. Missing-vars regression passed. `out/runs/LAB-C5-x86_64/20261218T142225Z-52628-b002da4f/evidence` and `out/runs/LAB-C5-aarch64/20261218T142232Z-52628-60e8cec1/evidence` · `out/evidence/review/LAB-C5.txt`

<a id="rig"></a>
## Epic RIG · Reusable integration fixtures

**Target** M0–M5 · [Plan · Windows QEMU lab](plan.md#windows-qemu-lab) · [Blueprint lines 1596–1602](main-blueprint.md#L1596-L1602) · [Index](#epic-index)

<a id="rig-a"></a>
### RIG-A · Enabler · Control the guest from a test

A failure is repeatable from one case name, seed and build ID. **Work area** `xtask/src/qemu/fixtures/`, `tests/qemu/`

<a id="rig-a1"></a>
#### RIG-A1 · Match serial events with deadlines

**Priority** P0 · **Status** Done · **Depends on** [LAB-C2](#lab-c2)

- **Description** Prevent false passes from stale logs and panic text.
- **How to implement** Give each boot a fresh event sink and expected ordered markers. Separate normal and intentional-fault exits. Treat reset loops, stale run IDs and missing progress as failure.
- **Acceptance criteria** Replay split lines, out-of-order markers, duplicate boots and a panic after readiness. Only the intended transcript passes.
- **Check** `cargo xtask test-host --case RIG-A1`
- **Owner** Claude Code session (for review by the repository owner)
- **Started** 2026-12-18
- **Evidence** Revision 76d8449 + uncommitted working tree; Windows 11, Rust 1.100.0, QEMU 11.1.94. `cargo xtask test-host --case RIG-A1` (10 tests): split lines, out-of-order, duplicate boot, reset loop, stale run ID, panic after readiness, intentional-fault exit.
- **Evidence** e02891e+dirty · Windows 11, Rust 1.100.0 · `cargo xtask test-host --case RIG-A1` · Independent review passed, 12 tests · `out/evidence/review/RIG-A1.txt`

<a id="rig-a2"></a>
#### RIG-A2 · Inject input and check screenshots

**Priority** P0 · **Status** Done · **Depends on** [LAB-C2](#lab-c2)

- **Description** Control graphical tests without a human operator.
- **How to implement** Add acknowledged QMP key down/up, pointer and screendump helpers. Mask confidential regions and compare fixed synthetic windows by pixels and semantic state.
- **Acceptance criteria** A fake peer verifies key release on failure. A changed canary fails comparison and protected regions never reach exported images.
- **Check** `cargo xtask test-host --case RIG-A2`
- **Owner** Claude Code session (for review by the repository owner)
- **Started** 2026-12-18
- **Evidence** Revision 76d8449 + uncommitted working tree; Windows 11, Rust 1.100.0, QEMU 11.1.94. `cargo xtask test-host --case RIG-A2` (7 tests) against a scripted QMP peer: key/pointer injection releases held keys on failure, PPM capture, masked compare, state expectations. Not yet exercised against a guest UI (none exists before M1).
- **Evidence** e02891e+dirty · Windows 11, Rust 1.100.0 · `cargo xtask test-host --case RIG-A2` · Independent review passed, 7 tests · `out/evidence/review/RIG-A2.txt`

<a id="rig-a3"></a>
#### RIG-A3 · Provision marked virtual disks

**Priority** P0 · **Status** Done · **Depends on** [LAB-B3](#lab-b3)

- **Description** Make all writable VM tests disposable and inspectable.
- **How to implement** Create exclusive sparse files, put a nonce marker in blank lab targets, keep immutable identities in a sidecar, add secondary canary disks and retain per-case reboot state. Reject existing unowned images.
- **Acceptance criteria** Cold reopening the same run works. Wrong marker, path substitution and concurrent reuse fail without writing an unrelated file.
- **Check** `cargo xtask test-host --case RIG-A3`
- **Owner** Claude Code session (for review by the repository owner)
- **Started** 2026-12-18
- **Evidence** Revision 76d8449 + uncommitted working tree; Windows 11, Rust 1.100.0, QEMU 11.1.94. `cargo xtask test-host --case RIG-A3` (6 tests): marked LBA0 images with sidecar and lock, canary patterns, reboot state, unowned existing images rejected without writes.
- **Evidence** e02891e+dirty · Windows 11, Rust 1.100.0 · `cargo xtask test-host --case RIG-A3` · Independent review passed, 6 tests · `out/evidence/review/RIG-A3.txt`

<a id="rig-a4"></a>
#### RIG-A4 · Create an isolated network fixture

**Priority** P0 · **Status** Done · **Depends on** [LAB-C2](#lab-c2)

- **Description** Exercise packet handlers without using paid or public services.
- **How to implement** Provision one private virtual link and a bounded synthetic peer per case. Record synthetic packet summaries and deny forwarding. Fail setup on unexpected NIC arguments.
- **Acceptance criteria** Parallel jobs cannot exchange packets. An attempted non-fixture destination never leaves the test network.
- **Check** `cargo xtask test-host --case RIG-A4`
- **Owner** Claude Code session (for review by the repository owner)
- **Started** 2026-12-18
- **Evidence** Revision 76d8449 + uncommitted working tree; Windows 11, Rust 1.100.0, QEMU 11.1.94. `cargo xtask test-host --case RIG-A4` (4 tests): loopback-only QEMU socket-netdev fixture, ARP for 10.0.2.2 answered, all other traffic dropped, argument checker rejects host-reaching nets.
- **Evidence** e02891e+dirty · Windows 11, Rust 1.100.0 · `cargo xtask test-host --case RIG-A4` · Independent review passed, 4 tests · `out/evidence/review/RIG-A4.txt`

<a id="rig-a5"></a>
#### RIG-A5 · Store evidence by run

**Priority** P0 · **Status** Done · **Depends on** [RIG-A1](#rig-a1), [RIG-A2](#rig-a2), [RIG-A3](#rig-a3), [RIG-A4](#rig-a4)

- **Description** Turn gate checks into durable test reports.
- **How to implement** Emit one structured record per case including revision, input hashes, command, seed, target, actual assertions and outcome. Redact serial and screenshot evidence and index by subtask.
- **Acceptance criteria** A missing required assertion fails aggregation. A previous revision or mock result cannot satisfy a live case.
- **Check** `cargo xtask test-host --case RIG-A5`
- **Owner** Claude Code session (for review by the repository owner)
- **Started** 2026-12-18
- **Evidence** Revision 76d8449 + uncommitted working tree; Windows 11, Rust 1.100.0, QEMU 11.1.94. `cargo xtask test-host --case RIG-A5` (5 tests): per-case records indexed by subtask, secret and user-path redaction, aggregation fails on missing assertion, previous revision, dirty tree, or mock/reference results offered for a live gate.
- **Evidence** e02891e+dirty · Windows 11, Rust 1.100.0 · `cargo xtask test-host --case RIG-A5` · Independent review passed, 5 tests · `out/evidence/review/RIG-A5.txt`

<a id="rig-b"></a>
### RIG-B · Enabler · Supply the initial trust fixtures

Development keys and firmware state can never be mistaken for shipping credentials. **Work area** `tests/qemu/trust/`, `profiles/lab/`

<a id="rig-b1"></a>
#### RIG-B1 · Generate isolated signing identities

**Priority** P0 · **Status** Done · **Depends on** [LAB-B2](#lab-b2)

- **Description** Test the boot chain without personal keys.
- **How to implement** Create ephemeral test signing and root identities in a private temporary directory. Export only public inputs and fingerprints. Enforce explicit lab labels and cleanup.
- **Acceptance criteria** Two runs use independent keys. Replacing the trusted public key fails verification and the artifact tree contains no private material.
- **Check** `cargo xtask test-host --case RIG-B1`
- **Reopened 2026-12-20** Independent review found persisted seed files and cleanup gaps on failed initialization. Codex to keep secret values in memory and harden export checks.
- **Owner** Claude Code session (for review by the repository owner)
- **Started** 2026-12-18
- **Evidence** Revision 76d8449 + uncommitted working tree; Windows 11, Rust 1.100.0, QEMU 11.1.94. `cargo xtask test-host --case RIG-B1` (5 tests): independent Ed25519 root and signing identities per run, `lab-` labels enforced, domain-separated signatures, replaced trusted key fails, export scan finds no private material, private directory removed on drop.
- **Evidence** b0407bf+dirty · Windows 11, Rust 1.100.0 · `cargo xtask test-host --case RIG-B1` · Independent trust re-review passed after moving ephemeral seeds to memory and guarding the workspace before initialization. Eight tests including failed second seed, non-overwriting exports and replaced trust. `cargo xtask ci` passed (`out/evidence/CI/20261220T072646Z/job.json`). · `out/evidence/review/RIG-B1.txt`

<a id="rig-b2"></a>
#### RIG-B2 · Provision a Secure Boot VM

**Priority** P0 · **Status** Blocked · **Depends on** [RIG-B1](#rig-b1), [LAB-C5](#lab-c5)

- **Description** Prove firmware enforcement before changing Orion.
- **How to implement** Use an isolated secure firmware pair with disposable test variables, enroll only lab trust and exercise a tiny signed EFI fixture plus altered copy. Never modify host firmware.
- **Acceptance criteria** The signed fixture runs and the changed copy is refused. Missing firmware support reports a blocker rather than passing in permissive mode.
- **Check** `cargo xtask test-boot --arch x86_64 --case RIG-B2`
- **Owner** Claude Code session (for review by the repository owner)
- **Started** 2026-12-18
- **Evidence** Revision 76d8449 + uncommitted working tree; Windows 11, Rust 1.100.0, QEMU 11.1.94. `cargo xtask test-boot --arch x86_64 --case RIG-B2` exits 5 (Blocked) and names each missing tool; unit tests `rig_b2_*` (run by `cargo xtask test-host`, whole suite) prove it never passes in permissive mode.
- **Evidence** b0407bf+dirty · Windows 11 · `cargo xtask test-boot --arch x86_64 --case RIG-B2` · Blocked again, exit 5 · `out/evidence/review/M0-M2-20261220.txt`
- **Blocker** missing `virt-fw-vars` (key enrollment), an Authenticode/EFI signer (`sbsign` or `osslsigncode`) and a key-enrolled secure vars template. Clears with: install `virt-firmware` in a venv (`ORION_VIRT_FW_VARS`), install `sbsigntools` or `osslsigncode` (`ORION_SBSIGN`/`ORION_OSSLSIGNCODE`), supply `OVMF_VARS`; or run on a Linux CI runner. The signed-EFI enrollment flow itself is also still to be written.

<a id="rig-b3"></a>
#### RIG-B3 · Attach isolated TPM state

**Priority** P0 · **Status** Blocked · **Depends on** [RIG-B2](#rig-b2)

- **Description** Support measurement and rollback tests.
- **How to implement** Run a local disposable TPM emulator with per-run persistent state or use a documented equivalent controlled fixture. Preserve state across a test reboot only.
- **Acceptance criteria** Two simulated machines have independent measurements. Reboot preserves the test counter and missing TPM is separately detectable.
- **Check** `cargo xtask test-boot --arch x86_64 --case RIG-B3`
- **Owner** Claude Code session (for review by the repository owner)
- **Started** 2026-12-18
- **Evidence** Revision 76d8449 + uncommitted working tree; Windows 11, Rust 1.100.0, QEMU 11.1.94. `cargo xtask test-boot --arch x86_64 --case RIG-B3` exits 5 (Blocked); the swtpm argument builder with per-run state and the missing-TPM probe are covered by unit tests `rig_b3_*` (whole-suite run).
- **Evidence** b0407bf+dirty · Windows 11 · `cargo xtask test-boot --arch x86_64 --case RIG-B3` · Blocked again, exit 5 · `out/evidence/review/M0-M2-20261220.txt`
- **Blocker** missing `swtpm` (no Windows build ships with QEMU) and depends on RIG-B2. Clears with: install swtpm and set `ORION_SWTPM`, or run on a Linux runner. The TPM boot flow itself is also still to be written.

<a id="boot"></a>
## Epic BOOT · From UEFI to Quartz on Q35

**Target** M1 · [Plan · Build and boot](plan.md#build-and-boot) · [Blueprint lines 502–550](main-blueprint.md#L502-L550) · [Index](#epic-index)

<a id="boot-a"></a>
### BOOT-A · Enabler · Define the physical handoff

The first Rust code receives a checked, owned view of the machine. **Work area** `boot/`, `kernel/image/`, `kernel/hal/x86_64/`

<a id="boot-a1"></a>
#### BOOT-A1 · Pin the Limine protocol

**Priority** P0 · **Status** Done · **Depends on** [LAB-B2](#lab-b2)

- **Description** Prevent binding and loader revisions from drifting.
- **How to implement** Record a compatible binary, headers, Rust binding and base revision. Define a BootInfo v0 layout with explicit address kinds. Keep request records in retained linker sections.
- **Acceptance criteria** Layout tests verify offsets and a mock unsupported revision stops before any pointer is followed.
- **Check** `cargo xtask test-host --case BOOT-A1`
- **Owner** Codex
- **Started** 2026-12-18
- **Evidence** e02891e+dirty · Windows 11, Rust 1.100.0 · `cargo xtask test-host --case BOOT-A1` · Independent review passed, two layout and revision tests. All five local input hashes verified. `out/evidence/CI/20261218T142437Z/job.json` · `out/evidence/review/BOOT-A1.txt`

<a id="boot-a2"></a>
#### BOOT-A2 · Link a freestanding kernel

**Priority** P0 · **Status** Done · **Depends on** [BOOT-A1](#boot-a1), [LAB-A3](#lab-a3)

- **Description** Produce a minimal high-half ELF64 image.
- **How to implement** Add a no_std no_main entry, aligned bootstrap stack, panic abort, no red zone and x86 linker script with separate RX, R and RW segments. Check entry alignment before calling Rust.
- **Acceptance criteria** ELF inspection finds the request markers, entry in RX, nonexecutable stack and no overlapping or W+X loads.
- **Check** Build
- **Owner** Codex
- **Started** 2026-12-18
- **Evidence** e02891e+dirty · Windows 11, Rust 1.100.0 · `cargo xtask test-host --case BOOT-A2` · Independent assembly review passed. ELF and corruption test passed, RX/R/RW, NX stack, no relocations. `out/evidence/CI/20261218T142716Z/job.json` · `out/evidence/review/BOOT-A2.txt`

<a id="boot-a3"></a>
#### BOOT-A3 · Normalize the memory map

**Priority** P0 · **Status** Done · **Depends on** [BOOT-A1](#boot-a1)

- **Description** Prevent allocations from firmware and boot data.
- **How to implement** Convert checked base plus length ranges into sorted page spans. Subtract kernel, tables, stacks, archive, framebuffer, loader and reserved memory. Validate direct-map arithmetic.
- **Acceptance criteria** Overlaps, holes, wraparound and memory above 4 GiB have fixtures. No usable span intersects a reservation.
- **Check** `cargo xtask test-host --case BOOT-A3`
- **Owner** Codex
- **Started** 2026-12-18
- **Evidence** e02891e+dirty · Windows 11, Rust 1.100.0 · `cargo xtask test-host --case BOOT-A3` · Independent review passed. Two tests passed, Arm compile passed. `out/evidence/CI/20261218T142813Z/job.json` · `out/evidence/review/BOOT-A3.txt`

<a id="boot-a4"></a>
#### BOOT-A4 · Copy optional platform records

**Priority** P0 · **Status** Done · **Depends on** [BOOT-A3](#boot-a3)

- **Description** Remove dependence on transient firmware pointers.
- **How to implement** Bound module and CPU counts, classify RSDP or FDT, validate pitch times height and channel masks. Retain parked CPU records until release.
- **Acceptance criteria** Missing graphics allows serial boot. A truncated module, duplicate CPU or overflowing framebuffer is rejected.
- **Check** `cargo xtask test-host --case BOOT-A4`
- **Owner** Codex
- **Started** 2026-12-18
- **Evidence** e02891e+dirty · Windows 11, Rust 1.100.0 · `cargo xtask test-host --case BOOT-A4` · Independent review passed. Two tests passed including overlap regression. `out/evidence/CI/20261218T143001Z/job.json` · `out/evidence/review/BOOT-A4.txt`

<a id="boot-b"></a>
### BOOT-B · Enabler · Assemble immutable live media

One deterministic artifact loads the kernel and the first userspace files. **Work area** `boot/archive/`, `xtask/src/image/`

<a id="boot-b1"></a>
#### BOOT-B1 · Encode the boot archive

**Priority** P0 · **Status** Done · **Depends on** [LAB-A4](#lab-a4)

- **Description** Make bootstrap files available before disk drivers.
- **How to implement** Implement a sorted name, offset, length and digest table with alignment and total-size bounds. Add a tiny init fixture. Keep parsing allocation-free.
- **Acceptance criteria** Round trips produce identical bytes. Duplicate names, overlapping ranges and a corrupted digest fail.
- **Check** `cargo xtask test-host --case BOOT-B1`
- **Owner** Codex
- **Started** 2026-12-18
- **Evidence** e02891e+dirty · Windows 11, Rust 1.100.0 · `cargo xtask test-host --case BOOT-B1` · Independent review passed. Archive roundtrip and malformed inputs passed. Both bare targets compile. `out/evidence/CI/20261218T143149Z/job.json` · `out/evidence/review/BOOT-B1.txt`

<a id="boot-b2"></a>
#### BOOT-B2 · Build the GPT and FAT32 image

**Priority** P0 · **Status** Done · **Depends on** [LAB-B3](#lab-b3)

- **Description** Create removable UEFI media without host disk utilities.
- **How to implement** Use file-backed sector I/O, protective MBR, mirrored GPT with CRCs and a FAT32 ESP. Write deterministic lab GUIDs and read the result through a separate verifier.
- **Acceptance criteria** Both GPT copies validate. An independent reader lists the EFI tree and catches a truncated FAT chain.
- **Check** `cargo xtask test-host --case BOOT-B2`
- **Owner** Codex
- **Started** 2026-12-18
- **Evidence** e02891e+dirty · Windows 11, Rust 1.100.0 · `cargo xtask test-host --case BOOT-B2` · Independent review and GPT CRC cross-check passed. Both GPT and FAT mutation tests passed. `out/evidence/CI/20261218T143344Z/job.json` · `out/evidence/review/BOOT-B2.txt`

<a id="boot-b3"></a>
#### BOOT-B3 · Package the loader and kernel

**Priority** P0 · **Status** Done · **Depends on** [BOOT-A2](#boot-a2), [BOOT-B1](#boot-b1), [BOOT-B2](#boot-b2)

- **Description** Wire cargo xtask image to the build outputs.
- **How to implement** Place BOOTX64.EFI, adjacent limine.conf, quartz.elf and archive into the live ESP. Use explicit module paths, deterministic timestamps and read-only attachment.
- **Acceptance criteria** Two identical input sets produce the same image hash. A missing loader or module stops assembly.
- **Check** Build
- **Owner** Codex
- **Started** 2026-12-18
- **Evidence** e02891e+dirty · Windows 11, Rust 1.100.0 · `cargo xtask test-host --case BOOT-B3` · Independent review passed. `cargo xtask image --arch x86_64 --profile live` twice produced c905c3fa477339f8b8be9074ad26c42ec6372b5f60d9f91cf6c7297daf36a5b3. `out/runs/BOOT-B3/20261218T143439Z-15960-ff20b42c/evidence/live.sha256` · `out/evidence/review/BOOT-B3.txt`

<a id="boot-c"></a>
### BOOT-C · Story · Diagnose early boot failures

A developer sees the last successful boot stage even without graphics. **Work area** `kernel/hal/x86_64/`, `tests/qemu/entry/`

<a id="boot-c1"></a>
#### BOOT-C1 · Print the first entry marker

**Priority** P0 · **Status** Done · **Depends on** [BOOT-B3](#boot-b3), [LAB-C5](#lab-c5), [RIG-A1](#rig-a1)

- **Description** Prove control reaches the new ELF.
- **How to implement** Configure COM1 with bounded polling, add an allocation-free panic writer and emit a unique marker before requesting services. Attach the live image with virtio-blk-pci.
- **Acceptance criteria** Serial shows Quartz entry exactly once. Removing the ELF never counts as successful entry.
- **Check** `cargo xtask test-boot --arch x86_64 --case BOOT-C1`
- **Owner** Codex
- **Started** 2026-12-18
- **Evidence** e02891e+dirty · Windows 11, Rust 1.100.0 · `cargo xtask test-boot --arch x86_64 --case BOOT-C1` · Independent safety review passed. QEMU 11.1.94 single entry and missing ELF passed. `out/evidence/BOOT-C1/20261218T143637Z-49184-94ced2d3` and `out/evidence/BOOT-C1/20261218T143645Z-49184-6fa688b6` · `out/evidence/review/BOOT-C1.txt`

<a id="boot-c2"></a>
#### BOOT-C2 · Consume the real BootInfo

**Priority** P0 · **Status** Done · **Depends on** [BOOT-C1](#boot-c1), [BOOT-A4](#boot-a4)

- **Description** Transfer loader responses through one audited adapter.
- **How to implement** Check negotiated revision, validate mapped ranges, call the host-tested normalizer and copy into reserved storage. Set a diagnostic code on each failure.
- **Acceptance criteria** Log usable page count and archive digest. An injected bad range halts before heap use.
- **Check** `cargo xtask test-boot --arch x86_64 --case BOOT-C2`
- **Owner** Codex
- **Started** 2026-12-18
- **Evidence** e02891e+dirty · Windows 11, Rust 1.100.0 · `cargo xtask test-boot --arch x86_64 --case BOOT-C2` · Independent safety review passed. QEMU 11.1.94 valid digest, page count and injected bad range passed. `out/evidence/BOOT-C2/20261218T144016Z-44724-b466409b` and `out/evidence/BOOT-C2/20261218T144024Z-44724-063e3ce4` · `out/evidence/review/BOOT-C2.txt`

<a id="boot-c3"></a>
#### BOOT-C3 · Install exception handling

**Priority** P0 · **Status** Done · **Depends on** [BOOT-C2](#boot-c2)

- **Description** Get actionable failures instead of silent resets.
- **How to implement** Load GDT, TSS, separate double-fault IST and IDT stubs. Normalize error codes and save registers before a Rust handler. Keep ordinary IRQs masked.
- **Acceptance criteria** Breakpoint returns once. Deliberate early page fault logs vector and build-relative PC with no reboot loop.
- **Check** `cargo xtask test-boot --arch x86_64 --case BOOT-C3`
- **Owner** Codex
- **Started** 2026-12-18
- **Evidence** e02891e+dirty · Windows 11, Rust 1.100.0 · `cargo xtask test-boot --arch x86_64 --case BOOT-C3` · Independent assembly review passed. QEMU 11.1.94 breakpoint returned once, page fault PC +196f confirmed by disassembly. `out/evidence/BOOT-C3/20261218T144215Z-13092-c6248516` and `out/evidence/BOOT-C3/20261218T144222Z-13092-1244ddba` · `out/evidence/review/BOOT-C3.txt`

<a id="boot-c4"></a>
#### BOOT-C4 · Drive a local APIC deadline

**Priority** P0 · **Status** Done · **Depends on** [BOOT-C3](#boot-c3)

- **Description** Establish a monotonic preemption source.
- **How to implement** Validate minimal ACPI headers and MADT checksums. Select a supported calibration source, mask unused lines, arm one-shot interrupts, acknowledge and rearm. Keep periodic scheduler policy out of this driver.
- **Acceptance criteria** Three deadlines arrive in order. Invalid timer calibration reports failure without busy looping.
- **Check** `cargo xtask test-boot --arch x86_64 --case BOOT-C4`
- **Owner** Codex
- **Started** 2026-12-18
- **Evidence** e02891e+dirty · Windows 11, Rust 1.100.0 · `cargo xtask test-boot --arch x86_64 --case BOOT-C4` · Independent safety review passed. QEMU 11.1.94 three deadlines and calibration failure passed. `out/evidence/BOOT-C4/20261218T144434Z-48124-6b2041b2` and `out/evidence/BOOT-C4/20261218T144441Z-48124-e3fa1a68` · `out/evidence/review/BOOT-C4.txt`

<a id="boot-c5"></a>
#### BOOT-C5 · Render a diagnostic framebuffer

**Priority** P0 · **Status** Done · **Depends on** [BOOT-C2](#boot-c2), [RIG-A2](#rig-a2)

- **Description** Keep physical boot diagnosable without COM1.
- **How to implement** Wrap the validated linear framebuffer in a bounded pixel writer using pitch and masks. Draw a small status line and preserve serial fallback.
- **Acceptance criteria** A QMP screenshot shows the line. Odd pitch, missing GOP and unsupported formats leave guard bytes intact.
- **Check** `cargo xtask test-boot --arch x86_64 --case BOOT-C5`
- **Owner** Codex
- **Started** 2026-12-18
- **Evidence** e02891e+dirty · Windows 11, Rust 1.100.0 · `cargo xtask test-boot --arch x86_64 --case BOOT-C5` · Independent safety review passed. QEMU 11.1.94 verified glyphs and serial fallback with display hidden after validation. `out/runs/BOOT-C5/20261218T144616Z-49744-cf57dc85/evidence/status.ppm` and `out/evidence/BOOT-C5/20261218T144624Z-49744-79be5bb3` · `out/evidence/review/BOOT-C5.txt`

<a id="boot-c6"></a>
#### BOOT-C6 · Certify first instruction and handoff

**Priority** P0 · **Status** Done · **Depends on** [BOOT-C4](#boot-c4), [BOOT-C5](#boot-c5)

- **Description** Close M1 with an ordered boot test.
- **How to implement** Emit [QZ:BOOT] after reservations, trap setup and timer proof. Match serial events by build ID and run malformed-handoff variants separately.
- **Acceptance criteria** Good Q35 reaches the marker. Bad handoff stops with its expected reason and never reaches the marker.
- **Check** `cargo xtask test-boot --arch x86_64 --case BOOT-C6`
- **Owner** Codex
- **Started** 2026-12-18
- **Evidence** e02891e+dirty · Windows 11, Rust 1.100.0 · `cargo xtask test-boot --arch x86_64 --case BOOT-C6` · Independent review passed. QEMU 11.1.94 build 282a785e84d499ca reached all ten ordered events through [QZ:BOOT]. Corrupt handoff stopped at [QZ:HALT] range. `out/evidence/BOOT-C6/20261218T144815Z-20712-07de8a46` and `out/evidence/BOOT-C6/20261218T144823Z-20712-507bdd6d`. Local CI passed `out/evidence/CI/20261218T144859Z/job.json` · `out/evidence/review/BOOT-C6.txt`

<a id="mem"></a>
## Epic MEM · Address spaces and the object ABI

**Target** M2 · [Plan · Quartz](plan.md#quartz) · [Blueprint lines 1683–1736](main-blueprint.md#L1683-L1736) · [Index](#epic-index)

<a id="mem-a"></a>
### MEM-A · Enabler · Stabilize the first wire contracts

Guest libraries and kernel agree on a small checked interface. **Work area** `os-abi/`, `tests/abi/`

<a id="mem-a1"></a>
#### MEM-A1 · Encode the syscall registry

**Priority** P0 · **Status** Done · **Depends on** [LAB-A4](#lab-a4)

- **Description** Give every planned operation a checked integer tag.
- **How to implement** Copy plan v0 numbers 0–31 and rights bits 0–11 into one no_std registry. Use checked conversions, per-kind masks, stable errors and an unsupported fallback.
- **Acceptance criteria** Golden numeric table matches the plan. Unknown tags, unknown flags and reserved bits never reach dispatch.
- **Check** `cargo xtask test-host --case MEM-A1`
- **Owner** Codex
- **Started** 2026-12-18
- **Evidence** e02891e+dirty · Windows 11, Rust 1.100.0 · `cargo xtask test-host --case MEM-A1` · Independent review passed, 3 host tests.  Both bare targets and `cargo xtask ci` passed. `out/evidence/CI/20261218T192239Z/job.json` · `out/evidence/review/MEM-A1.txt`

<a id="mem-a2"></a>
#### MEM-A2 · Lock down ABI data layouts

**Priority** P0 · **Status** Done · **Depends on** [MEM-A1](#mem-a1)

- **Description** Prevent implicit padding and pointer-sized fields crossing privilege levels.
- **How to implement** Define fixed-width repr(C) bootstrap, syscall result and registered IPC page structures. Specify version, size, features and zeroed padding. Publish register clobbers for each target.
- **Acceptance criteria** Compile-time layout assertions pass on both targets. Truncated and incompatible major versions fail decoding.
- **Check** `cargo xtask test-host --case MEM-A2`
- **Owner** Codex
- **Started** 2026-12-18
- **Evidence** e02891e+dirty · Windows 11, Rust 1.100.0 · `cargo xtask test-host --case MEM-A2` · Independent review passed, 4 host tests. Zero-generation, reserved bit and truncation regressions included. Both bare targets and `cargo xtask ci` passed. `out/evidence/CI/20261218T192546Z/job.json` · `out/evidence/review/MEM-A2.txt`

<a id="mem-a3"></a>
#### MEM-A3 · Model the platform boundary

**Priority** P0 · **Status** Done · **Depends on** [MEM-A2](#mem-a2)

- **Description** Keep page policy independent of CPU register types.
- **How to implement** Create quartz-core traits for frame access, mapping changes, interrupts and monotonic ticks. Add a fake HAL recording ownership transitions and injected failures.
- **Acceptance criteria** Host tests run without architecture imports. A failed map leaves the fake allocation ledger unchanged.
- **Check** `cargo xtask test-host --case MEM-A3`
- **Owner** Codex
- **Started** 2026-12-18
- **Evidence** e02891e+dirty · Windows 11, Rust 1.100.0 · `cargo xtask test-host --case MEM-A3` · Independent review passed, 2 host tests.  Both bare targets and `cargo xtask ci` passed. `out/evidence/CI/20261218T192658Z/job.json` · `out/evidence/review/MEM-A3.txt`

<a id="mem-b"></a>
### MEM-B · Enabler · Allocate and account for frames

Every physical page has one owner and a charge. **Work area** `kernel/core/src/mem/`, `tests/model/memory/`

<a id="mem-b1"></a>
#### MEM-B1 · Implement the frame bitmap

**Priority** P0 · **Status** Done · **Depends on** [MEM-A3](#mem-a3), [BOOT-A3](#boot-a3)

- **Description** Allocate only complete available 4 KiB pages.
- **How to implement** Seed a fixed-capacity bitmap from normalized spans. Reserve bitmap storage first. Use checked frame numbers and reject free of reserved or unowned frames.
- **Acceptance criteria** A sparse 32 GiB fixture exhausts exactly the usable set. Double free fails and high frames round-trip.
- **Check** `cargo xtask test-host --case MEM-B1`
- **Owner** Codex
- **Started** 2026-12-18
- **Evidence** e02891e+dirty · Windows 11, Rust 1.100.0 · `cargo xtask test-host --case MEM-B1` · Independent review passed, 2 host tests. Sparse 32 GiB map and BOOT-A3 passed. Both bare targets and `cargo xtask ci` passed. `out/evidence/CI/20261218T192804Z/job.json` · `out/evidence/review/MEM-B1.txt`

<a id="mem-b2"></a>
#### MEM-B2 · Zero and budget allocations

**Priority** P0 · **Status** Done · **Depends on** [MEM-B1](#mem-b1)

- **Description** Prevent stale data and unbounded kernel resource growth.
- **How to implement** Add hierarchical resource reservations with rollback and protected recovery capacity. Zero a page before exposing it to another principal.
- **Acceptance criteria** A reused page contains zeros. Failed child and partial allocations restore parent totals without spending the recovery reserve.
- **Check** `cargo xtask test-host --case MEM-B2`
- **Owner** Codex
- **Started** 2026-12-18
- **Evidence** e02891e+dirty · Windows 11, Rust 1.100.0 · `cargo xtask test-host --case MEM-B2` · Independent review passed, 2 host tests. Zeroing, nested quotas, partial rollback and independent pool reserve verified. Both bare targets and `cargo xtask ci` passed. `out/evidence/CI/20261218T192943Z/job.json` · `out/evidence/review/MEM-B2.txt`

<a id="mem-b3"></a>
#### MEM-B3 · Implement typed object storage

**Priority** P0 · **Status** Done · **Depends on** [MEM-B2](#mem-b2)

- **Description** Keep kernel references valid through slot recycling.
- **How to implement** Use bounded typed slabs with generations, references and deferred destruction until pins drain. Charge objects and table pages at insertion.
- **Acceptance criteria** Wrong types and stale IDs fail. A pinned object survives close and is freed exactly once after unpin.
- **Check** `cargo xtask test-host --case MEM-B3`
- **Owner** Codex
- **Started** 2026-12-18
- **Evidence** e02891e+dirty · Windows 11, Rust 1.100.0 · `cargo xtask test-host --case MEM-B3` · Independent review passed, 3 host tests. Wrong-slab pin retry and delayed reclamation verified. Both bare targets and `cargo xtask ci` passed. `out/evidence/CI/20261218T193119Z/job.json` · `out/evidence/review/MEM-B3.txt`

<a id="mem-c"></a>
### MEM-C · Enabler · Replace the loader mappings

The processor enforces the permissions approved by the portable core. **Work area** `kernel/hal/x86_64/src/mmu/`, `kernel/core/src/vm/`

<a id="mem-c1"></a>
#### MEM-C1 · Track frame access across aliases

**Priority** P0 · **Status** Done · **Depends on** [MEM-B2](#mem-b2)

- **Description** Make writable and executable aliases mutually exclusive.
- **How to implement** Record writable, executable and DMA-write counts per frame. Centralize permission changes and maximum rights. Roll back reservations on errors.
- **Acceptance criteria** Separate address spaces cannot create RW and RX aliases. Permission reduction succeeds and restoration above the ceiling fails.
- **Check** `cargo xtask test-host --case MEM-C1`
- **Owner** Codex
- **Started** 2026-12-18
- **Evidence** e02891e+dirty · Windows 11, Rust 1.100.0 · `cargo xtask test-host --case MEM-C1` · Independent review passed, 2 host tests. CPU and DMA-write conflicts, ceilings and rollback verified. Both bare targets and `cargo xtask ci` passed. `out/evidence/CI/20261218T193223Z/job.json` · `out/evidence/review/MEM-C1.txt`

<a id="mem-c2"></a>
#### MEM-C2 · Construct private x86 page tables

**Priority** P0 · **Status** Done · **Depends on** [MEM-C1](#mem-c1), [BOOT-C6](#boot-c6)

- **Description** Map only checked kernel regions.
- **How to implement** Build four levels with NX and supervisor write protection, guarded stacks and typed MMIO attributes. Split the RAM direct map to protect executable pages. Switch CR3 only after checking live stack and PC.
- **Acceptance criteria** Page walk confirms RX text, RO/NX constants and RW/NX data. Guard and writable text-alias probes trap.
- **Check** `cargo xtask test-boot --arch x86_64 --case MEM-C2`
- **Owner** Codex
- **Started** 2026-12-18
- **Evidence** e02891e+dirty · Windows 11, Rust 1.100.0 · `cargo xtask test-boot --arch x86_64 --case MEM-C2` · Independent review passed. QEMU 11.1.94 Q35 passed private CR3, permissions, UC framebuffer, guard #PF 0 and text alias #PF 3. Records under `out/evidence/MEM-C2/` (20261218T193604Z-40876-e25249f5, 20261218T193611Z-40876-0a15c34e, 20261218T193618Z-40876-c0ba52c7). `cargo xtask ci` passed `out/evidence/CI/20261218T193703Z/job.json`. · `out/evidence/review/MEM-C2.txt`

<a id="mem-c3"></a>
#### MEM-C3 · Expose eager VmObjects

**Priority** P0 · **Status** Done · **Depends on** [MEM-C2](#mem-c2), [MEM-B3](#mem-b3)

- **Description** Back user mappings with quota-charged memory.
- **How to implement** Implement create, map, protect and unmap for operations 11 and 13–15 behind typed authorizers. Check offsets, alignment and overlap. Invalidate translations before reuse.
- **Acceptance criteria** Two mappings share bytes as requested. Partial failure unwinds and access after unmap faults.
- **Check** `cargo xtask test-boot --arch x86_64 --case MEM-C3`
- **Owner** Codex
- **Started** 2026-12-18
- **Evidence** e02891e+dirty · Windows 11, Rust 1.100.0 · `cargo xtask test-boot --arch x86_64 --case MEM-C3` · Independent review passed. QEMU 11.1.94 Q35 passed shared bytes, protection, overlap rollback and #PF 0 on unmap. Two host regressions passed `cargo test --locked --target-dir target/host-tests -p quartz-core --test vmo`. Records under `out/evidence/MEM-C3/` (20261218T194027Z-46932-1eba739f, 20261218T194036Z-46932-23c12dad). `cargo xtask ci` passed `out/evidence/CI/20261218T194108Z/job.json`. · `out/evidence/review/MEM-C3.txt`

<a id="mem-c4"></a>
#### MEM-C4 · Implement fault-aware user copies

**Priority** P0 · **Status** Done · **Depends on** [MEM-C3](#mem-c3)

- **Description** Keep untrusted ranges out of ordinary Rust references.
- **How to implement** Validate all pages, privilege bits, wrap and access direction. Pin a bounded range while copying through the HAL. Limit SMAP exceptions to that window on supported CPUs.
- **Acceptance criteria** A cross-page valid copy passes. Overflow, guard, kernel and concurrent unmap cases return a controlled error and release pins.
- **Check** `cargo xtask test-boot --arch x86_64 --case MEM-C4`
- **Owner** Codex
- **Started** 2026-12-18
- **Evidence** e02891e+dirty · Windows 11, Rust 1.100.0 · `cargo xtask test-boot --arch x86_64 --case MEM-C4` · Independent review passed. QEMU 11.1.94 Q35 passed cross-page copy, invalid addresses and competing unmap under a single BSP lock. Reviewed SMAP assembly. Seven tests passed `cargo test --locked -p quartz-core --target-dir target/host-tests --test usercopy`. BOOT-C3 and MEM-C2/C3 QEMU regressions passed. Records under `out/evidence/MEM-C4/` (20261218T194344Z-12308-69daa86b). `cargo xtask ci` passed `out/evidence/CI/20261218T194454Z/job.json`. · `out/evidence/review/MEM-C4.txt`

<a id="user"></a>
## Epic USER · Start and isolate the first processes

**Target** M2 · [Plan · Objects authority and ABI](plan.md#objects-authority-and-abi) · [Blueprint lines 1947–2011](main-blueprint.md#L1947-L2011) · [Index](#epic-index)

<a id="user-a"></a>
### USER-A · Enabler · Enforce per-process authority

A handle grants only the rights recorded in its caller’s table. **Work area** `kernel/core/src/cap/`, `tests/model/cspace/`

<a id="user-a1"></a>
#### USER-A1 · Implement CapId lookup and close

**Priority** P0 · **Status** Done · **Depends on** [MEM-B3](#mem-b3)

- **Description** Reject stale, mistyped and foreign handles.
- **How to implement** Encode a nonzero 64-bit slot and generation. Resolve exclusively in the caller CSpace. Retire exhausted slots and charge each insertion. Implement CapClose.
- **Acceptance criteria** A reused slot cannot revive a stale ID. Force generation exhaustion with a tiny test counter. Closing twice cannot leak or double-release.
- **Check** `cargo xtask test-host --case USER-A1`
- **Owner** Codex
- **Started** 2026-12-18
- **Evidence** e02891e+dirty · Windows 11, Rust 1.100.0 · `cargo xtask test-host --case USER-A1` · Independent review passed, 3 host tests. Caller-local slots, tiny generation counter, stale close and reference balance. Both bare targets and `cargo xtask ci` passed. `out/evidence/CI/20261218T194626Z/job.json` · `out/evidence/review/USER-A1.txt`

<a id="user-a2"></a>
#### USER-A2 · Derive attenuated capabilities

**Priority** P0 · **Status** Done · **Depends on** [USER-A1](#user-a1)

- **Description** Track who can delegate or revoke a resource.
- **How to implement** Require DERIVE, intersect rights with parent and valid object mask, bound depth and keep assigned badges immutable. Implement CapDerive with fallible insertion.
- **Acceptance criteria** Random derivations never add authority. An attempt to change an assigned badge or exceed depth fails without allocating.
- **Evolution** [USER-E3](#user-e3) replaces the original eight-level bound with charged storage limits. The regression now fills all 16 fixture slots and rejects the next derivation.
- **Check** `cargo xtask test-host --case USER-A2`
- **Owner** Codex
- **Started** 2026-12-18
- **Evidence** e02891e+dirty · Windows 11, Rust 1.100.0 · `cargo xtask test-host --case USER-A2` · Independent review passed, 3 host tests. 4,096 derivations, depth, slot pressure and immutable endpoint badges. Both bare targets and `cargo xtask ci` passed. `out/evidence/CI/20261218T194739Z/job.json` · `out/evidence/review/USER-A2.txt`

<a id="user-a3"></a>
#### USER-A3 · Invalidate descendants

**Priority** P0 · **Status** Done · **Depends on** [USER-A2](#user-a2)

- **Description** Define CapRevoke independently of closing a handle.
- **How to implement** Require REVOKE, retain lineage nodes across parent close and mark descendants dead before cleanup. Provide invalidation hooks for mappings, transfers and waits.
- **Acceptance criteria** Revoking one branch preserves siblings and parent. Traversal through a closed intermediate works and repeated cleanup is safe.
- **Check** `cargo xtask test-host --case USER-A3`
- **Owner** Codex
- **Started** 2026-12-18
- **Evidence** e02891e+dirty · Windows 11, Rust 1.100.0 · `cargo xtask test-host --case USER-A3` · Independent review passed, 1 host tests. Generation-stamped paths, sibling preservation, closed intermediates, repeated invalidation and synchronous cleanup hooks. Both bare targets and `cargo xtask ci` passed. `out/evidence/CI/20261218T194922Z/job.json` · `out/evidence/review/USER-A3.txt`

<a id="user-b"></a>
### USER-B · Enabler · Load the minimal runtime

The same checked ELF policy boots init and later serves the user loader. **Work area** `lib/rt/`, `kernel/core/src/elf/`, `user/init/`

<a id="user-b1"></a>
#### USER-B1 · Validate static ELF64

**Priority** P0 · **Status** Done · **Depends on** [BOOT-B1](#boot-b1), [MEM-A2](#mem-a2)

- **Description** Limit initial execution to simple loadable files.
- **How to implement** Check class, endianness, machine, segment counts, file and memory ranges, alignments and RX entry. Reject dynamic dependencies and overlapping page permissions.
- **Acceptance criteria** A valid two-segment fixture produces a load plan. Truncated, W+X and non-executable entry fixtures fail.
- **Check** `cargo xtask test-host --case USER-B1`
- **Owner** Codex
- **Started** 2026-12-18
- **Evidence** e02891e+dirty · Windows 11, Rust 1.100.0 · `cargo xtask test-host --case USER-B1` · Independent review passed, 4 host tests. All truncations, corrupt headers, overlap and W+X rejected. Arm also requires a complete aligned entry instruction. Both bare targets and `cargo xtask ci` passed. `out/evidence/CI/20261218T195258Z/job.json` · `out/evidence/review/USER-B1.txt`

<a id="user-b2"></a>
#### USER-B2 · Build the guest runtime and init

**Priority** P0 · **Status** Done · **Depends on** [USER-B1](#user-b1)

- **Description** Provide a bootable process independent of host libc.
- **How to implement** Write a user linker script, no_std entry, abort path, bounded heap and thread-local bootstrap. Build a static init with a separate target directory and add it to the archive.
- **Acceptance criteria** Inspector accepts the init ELF and verifies zero-fill metadata. No host runtime or kernel addresses are linked.
- **Check** Build
- **Owner** Codex
- **Started** 2026-12-18
- **Evidence** e02891e+dirty · Windows 11, Rust 1.100.0 · `cargo xtask test-host --case USER-B2` · Independent safety and ELF review passed, ET_EXEC 0x400000, RX/R/RW, BSS 8168 bytes, no relocations or dynamic section. `cargo test --locked -p orion-rt --target-dir target/host-tests`, BOOT-B3 and BOOT-C6 passed. `cargo xtask ci` passed `out/evidence/CI/20261218T195554Z/job.json`. `target/user/x86_64-unknown-none/release/init`. · `out/evidence/review/USER-B2.txt`

<a id="user-b3"></a>
#### USER-B3 · Construct init’s process

**Priority** P0 · **Status** Done · **Depends on** [USER-B2](#user-b2), [USER-A3](#user-a3), [MEM-C4](#mem-c4)

- **Description** Grant only initial inventory and bootstrap data.
- **How to implement** Load from archive into zeroed frames, finalize protections before launch and create a guarded stack, read-only bootstrap page, empty CSpace and explicit root grants.
- **Acceptance criteria** Inspected mappings match the load plan and BSS is zero. A failed load returns all frames and caps.
- **Check** `cargo xtask test-boot --arch x86_64 --case USER-B3`
- **Owner** Codex
- **Started** 2026-12-18
- **Evidence** e02891e+dirty · Windows 11, Rust 1.100.0 · `cargo xtask test-boot --arch x86_64 --case USER-B3` · Independent review passed. QEMU 11.1.94 Q35 passed ELF bytes, BSS and protections, guard pages, TLS, read-only archive and bootstrap. Second grant quota failure and normal teardown restored page and budget counts. Records under `out/evidence/USER-B3/` (20261218T195750Z-38984-f2af4ec6). `cargo xtask ci` passed `out/evidence/CI/20261218T195823Z/job.json`. · `out/evidence/review/USER-B3.txt`

<a id="user-c"></a>
### USER-C · Story · Run a fault-contained child

A broken program cannot stop its parent. **Work area** `kernel/hal/x86_64/src/trap/`, `user/init/`, `lib/rt/`

<a id="user-c1"></a>
#### USER-C1 · Enter Ring 3 and return safely

**Priority** P0 · **Status** Done · **Depends on** [USER-B3](#user-b3)

- **Description** Cross the privilege boundary on one core.
- **How to implement** Install user selectors and kernel stacks. Program STAR, LSTAR and SFMASK. Save user SP before switching stacks and discipline swapgs. Validate canonical PC, SP, selectors and flags before iretq.
- **Acceptance criteria** A user fixture runs at CPL3, traps and returns. Invalid return state kills only that task.
- **Check** `cargo xtask test-boot --arch x86_64 --case USER-C1`
- **Owner** Codex
- **Started** 2026-12-18
- **Evidence** e02891e+dirty · Windows 11, Rust 1.100.0 · `cargo xtask test-boot --arch x86_64 --case USER-C1` · Independent review passed. QEMU 11.1.94 Q35 passed five invalid live SP, PC, CS, SS and IOPL cases, cleanup, fresh CPL3 task, syscall and IRETQ return. BOOT-C3 regression passed. Records under `out/evidence/USER-C1/` (20261218T200122Z-3572-6170eab5). `cargo xtask ci` passed `out/evidence/CI/20261218T200216Z/job.json`. · `out/evidence/review/USER-C1.txt`

<a id="user-c2"></a>
#### USER-C2 · Dispatch checked syscall frames

**Priority** P0 · **Status** Done · **Depends on** [USER-C1](#user-c1)

- **Description** Connect ABI v0 to authorized handlers.
- **How to implement** Map RAX and six argument registers per plan. Wire capability and VMO handlers, rate-limited DebugLog and user veneers. Validate object and address-space rights separately.
- **Acceptance criteria** init logs a bounded string. Invalid pointer, missing right and unknown operation yield typed errors. Production profile grants no logging.
- **Check** `cargo xtask test-boot --arch x86_64 --case USER-C2`
- **Owner** Codex
- **Started** 2026-12-18
- **Evidence** e02891e+dirty · Windows 11, Rust 1.100.0 · `cargo xtask test-boot --arch x86_64 --case USER-C2` · Independent review passed. QEMU 11.1.94 Q35 passed Ring 3 ABI checks, attenuated mappings, live revocation, missing rights and bounded logging. Default kernel has no log grant. USER-C1 passed again. Records under `out/evidence/USER-C2/` (20261218T200548Z-13356-c55a6241, 20261218T200557Z-13356-227fba92). `cargo xtask ci` passed `out/evidence/CI/20261218T200635Z/job.json`. · `out/evidence/review/USER-C2.txt`

<a id="user-c3"></a>
#### USER-C3 · Create and start child tasks

**Priority** P0 · **Status** Done · **Depends on** [USER-C2](#user-c2)

- **Description** Support suspended creation from the process manager.
- **How to implement** Implement ProcCreate, ThreadCreate and ThreadStart with construction-only destination slots and explicit bootstrap handles. Reuse the ELF planner in Ring 3. Use cooperative handoff until IPC-A2 supplies preemption.
- **Acceptance criteria** A second static program starts under its own root and stack. Starting twice or inheriting undeclared hardware access fails.
- **Check** `cargo xtask test-boot --arch x86_64 --case USER-C3`
- **Owner** Codex
- **Started** 2026-12-18
- **Evidence** e02891e+dirty · Windows 11, Rust 1.100.0 · `cargo xtask test-boot --arch x86_64 --case USER-C3` · Independent review passed. QEMU 11.1.94 Q35 passed both log profiles, user ELF planner, separate CR3, child WAIT-only grant, denied DeviceControl and TaskStop, exit 42 and double-start rejection. Records under `out/evidence/USER-C3/` (20261218T201134Z-40484-48f004a7, 20261218T201144Z-40484-22e23c3e). `cargo xtask ci` passed `out/evidence/CI/20261218T201218Z/job.json`. · `out/evidence/review/USER-C3.txt`

<a id="user-c4"></a>
#### USER-C4 · Handle exit, fault and teardown

**Priority** P0 · **Status** Done · **Depends on** [USER-C3](#user-c3)

- **Description** Resolve task death without reboot.
- **How to implement** Implement ThreadExit, TaskStop and TaskWait. Deliver faults to an authorized supervisor with one-use FaultReply or terminate by default. Reclaim objects after switching stacks.
- **Acceptance criteria** Stop and wait return the right reason. A guard fault and stale fault reply cannot kill the parent. Object totals return to baseline.
- **Check** `cargo xtask test-boot --arch x86_64 --case USER-C4`
- **Owner** Codex
- **Started** 2026-12-18
- **Evidence** e02891e+dirty · Windows 11, Rust 1.100.0 · `cargo xtask test-boot --arch x86_64 --case USER-C4` · Initial regression on QEMU 11.1.94 Q35 reached the child checkpoint and failed on the missing `[QZ:EXIT]` marker as expected. `out/evidence/USER-C4/20261218T201238Z-3924-d8cf8fde/record.json`. The later process-first close regression failed before the fix. `out/evidence/USER-C4/20261219T102215Z-47760-9c33115f/record.json`.
- **Evidence** e02891e+dirty · Windows 11, Rust 1.100.0 · `cargo xtask test-boot --arch x86_64 --case USER-C4` · Independent review passed. QEMU 11.1.94 Q35 passed six child lifecycles, exit 42, suspended stop, both handle close orders, supervised and default guard faults, stale and abandoned replies. All four `cargo test --locked -p quartz-core --target-dir target/host-tests --test task` tests and both USER-C3 profiles passed. Records under `out/evidence/USER-C4/` (20261219T102250Z-40016-8e00f70f). `cargo xtask ci` passed `out/evidence/CI/20261219T102412Z/job.json`. · `out/evidence/review/USER-C4.txt`

<a id="user-c5"></a>
#### USER-C5 · Prove user isolation

**Priority** P0 · **Status** Done · **Depends on** [USER-C4](#user-c4)

- **Description** Close M2 with an actual faulting guest.
- **How to implement** Launch a normal child, then fixtures touching kernel memory, guard pages and unauthorized devices. Require a parent heartbeat after each exit before [QZ:USER].
- **Acceptance criteria** Only the offending child exits. Serial shows all reasons, surviving init and no leaked pages.
- **Check** `cargo xtask test-boot --arch x86_64 --case USER-C5`
- **Owner** Codex
- **Started** 2026-12-19
- **Evidence** e02891e+dirty · Windows 11, Rust 1.100.0 · `cargo xtask test-boot --arch x86_64 --case USER-C5` · Independent review passed. QEMU 11.1.94 Q35 passed both logging profiles with 38 ordered markers each. Nine child outcomes each required a fresh Ring 3 init heartbeat and restored frames, tables and budget. Guard #PF 4, supervisor text #PF 5, I/O #GP 0, final exit 42 and `[QZ:USER]` confirmed. `cargo test --locked -p xtask --lib --target-dir target/host-tests user_c5_` passed. BOOT-C3, USER-B3 and USER-C1 through C4 boot regressions passed. Records under `out/evidence/USER-C5/` (20261219T102653Z-49888-c3bc85fa, 20261219T102700Z-49888-085255f8). `cargo xtask ci` passed `out/evidence/CI/20261219T102850Z/job.json`. · `out/evidence/review/USER-C5.txt`

<a id="pre-m3"></a>
### M2 → M3 handoff · 2026-12-30

**Local regression audit · 2026-12-20** Windows 11, Rust 1.100.0, QEMU 11.1.94, b0407bf+dirty before the dd3fc17 checkpoint. Exact commands, outcomes and run IDs are in `out/evidence/review/M0-M2-20261220.txt`. 52 selectors passed, including LAB-C5 on x86 and Arm and both USER-C5 log profiles. LAB-B1 is a provenance review.

| Scope | Completed | Remaining |
| --- | --- | --- |
| M0 LAB | 12/12 | None in original scope |
| Shared RIG fixtures | A1–A5 and B1 | B2 secure firmware and B3 TPM return 5. Both require host tools and integration work before TRUST. Neither gates M3. |
| M1 BOOT | 13/13 | None in original scope |
| M2 | 21/21, MEM-A1–A3, B1–B3, C1–C4 and USER-A1–A3, B1–B3, C1–C5 | None in original scope. QA-A1 also passed. |
| Hardening | D1–D9, E1–E10, F1–F11, OPS-A1 and OPS-A4 | None (32/32) |
| Additional hardening | 10/10, G6 indexing and capacity, G1 archive binding, G2 lineage cleanup, G7 cancellation, G3 CPU checks, G4 restricted boot, G5 independent processes, G8 ProcLoad migration, G9 workers and G10 asynchronous supervision | None in this pass. |
| M3 | 14/15, IPC-A1–A3, OPS-A5, IPC-B1–B5, IPC-C1–C4 and IPC-C6 | IPC-C5 |
| M4 | 0/19 | BUS-A1–A3, B1–B4, C1–C3 supervision and drivers. CON-A1–A3, B1–B2, C1–C4 block, input and rescue shell |

**Checkpoint 2026-12-28** G9 and both G10 revisions passed independent reviews, host regressions, QEMU and local CI. One scheduler runs bare init and the 13-child isolation suite. Thread exit preserves siblings. Faults end the whole process. The reviewed G10 baseline admitted four of eight slots per payer. G6 expands this to a maximum of 16 of 32, subject to each budget and a recovery reserve. Supervised starts return immediately. The parent can stop a running child. The child runs preemptibly on a refilling quota. TaskWait still polls for child status. IPC-A3 adds separate event waits. Bare init has no launch grant. The supervised profile still allows one outstanding child.

**Earlier checkpoint** [USER-E8](#user-e8) passed at 097762b. [USER-E10](#user-e10) and [IPC-A1](#ipc-a1) code were captured in 579cf20. Independent reviews passed. The owner authorized M3 and requested a stop before M4. Preserve local edits and check the working tree on resume. Run local locked tests only. No GitHub Actions, real media or hardware.

- **Resume at** [IPC-C5](#ipc-c5). IPC-C6 passed independent review. Preserve working changes, follow AGENTS.md and stop before M4.
- **Latest verification · 2027-01-02** IPC-C6 approved. 1,000 revocations and restarts, two omission controls, 49 host IPC tests and IPC-B4/C3/C4 regression boots passed. [IPC timings](docs/decisions/ipc-recovery.md). M2 21/21, hardening 42/42, M3 14/15.
- **Security review** Use synthetic denial tests only. The supplied threat examples motivate USER-G1, IPC-C6 and NET-C3. Ordinary handles cannot turn data into code. Interpreters can still process hostile data and authorized network grants can still be misused. M3 does not establish complete malware prevention. Verify release provenance, confined services, secret separation and egress later. See [ABI and security ownership](#abi-security-followup).
- **G2 integration** Mappings retain their original issuers. For IPC-A3, B2 and C3, acquire a lineage hold for each pending transfer or wait and separately retain the object. Release the hold on its issuing directory on completion and teardown. On revoke, return every cancelled operation’s holds through Invalidate::cancelled_holds, including off-branch grants. G7 automatically retires matching holds. The G2 and G7 tests model these lifetimes. IPC-B1–B3 exercise real queues and delivery. IPC-C3 still covers end-to-end revocation.
- **Remaining M3** IPC-C5. M4 remains outside this pass.
- **Limits** G6 replaces the static 4 MiB arena with a permanent boot reservation in 2 MiB chunks, capped at 64 MiB. Fragmentation can still cause a charged request to fail. QEMU TCG results establish behavior only. The required independent review is described in AGENTS.md; the guest Clippy checks now run inside `cargo xtask ci`. RIG-B2/B3 remain separate blocked fixtures.
- **Known limits** D5 tested synthetic 32 GiB and Q35 2 GiB layouts. E1 draws lower-level tables from the frame pool, with two reserved bootstrap roots. D4 recovers precise copy faults on the BSP. IPC-A1 saves x87, SSE, AVX and TLS or traps without XSAVE. Real SMP, CET, AVX-512, AMX and physical CPU qualification remain open.
- **Later backlog** [Crypto services](docs/decisions/crypto-services.md) are design only. KEY-A3, KEY-B1, KEY-C4, NET-C1 and APP-A5 cover M7–M10. No new crypto dependencies.

<a id="abi-security-followup"></a>
**Owner review follow-up · ABI and isolation · 2026-12-22**

The two owner reviews are tracked below. A number reservation does not activate a handler. ABI v1 freeze stays with [QA-B1](#qa-b1) and [QA-B2](#qa-b2) after conformance on both architectures.

| ABI recommendation | Decision and verification owner |
| --- | --- |
| Reserved inputs and error growth | [USER-E10](#user-e10) Done. Zero reserved inputs on implemented paths, Unsupported on absent handlers, lossless CallError::Other, NotReady 16 for new polling operations. Preserve v0 TaskWait Busy and strict wire results. See the [authority table](docs/decisions/abi-v0.md#pre-scheduler-validation-user-e10). |
| Stack, TLS, scheduling | [IPC-A2](#ipc-a2) owns ThreadYield 87, versioned priority, weight and CPU affinity for 68, and negotiated stack/TLS words 5–6. Keep zero defaults for legacy construction. Each extra thread needs independent guards, state and quota. |
| Reusable wait sets | [IPC-A3](#ipc-a3) owns 70/85/86. Charge registrations, batch keys with generations, recheck readiness and use absolute deadlines. Cover IRQs, exits, timers and future VM signals. No separate sleep syscall. |
| Short, medium and large transfers | [IPC-B1](#ipc-b1) keeps four register words plus badge and reply, adds up to 1 KiB via a negotiated snapshot and retains shared VMOs for bulk. Test overflow, aliasing, truncation and deadlines. [IPC-B3](#ipc-b3) must never restart committed work implicitly. |
| Handle metadata | [IPC-B2](#ipc-b2) owns ObjectQuery 84 with local type, effective rights and permitted extent. BudgetQuery 66 remains separate unless equivalence and authorization are demonstrated. No global enumeration. |
| Explicit startup grants | [IPC-C4](#ipc-c4) uses bounded named grants before restarting services. [USER-G8](#user-g8) migrates archive launches to 82/83 and retires ProcCreate 16. Never reuse 16. |
| Debuggers | [OPS-A5](#ops-a5) reviews INSPECT bit 12 on explicit kinds separately from MANAGE. For later ThreadSuspend 73, close the final revocable token to resume, including debugger death. Require separate authority for 74. Defer ThreadWriteRegisters and process-memory read/write until a separate debug review. |
| VMO lifetime and pager | Require opt-in at creation before VmoResize 71, fixed size by default. Reject shrinking across pins, mappings or live deliveries. Review VmoRestrict 91 for irreversible write/resize removal before sharing immutable data in M4–M7. [SMP-B3](#smp-b3) owns PagerCreate 88, VmoCreatePaged 89 and PagerSupply 90. |
| Decisions held open | Review guest backing for AddressSpaceCreate 67 separately with host NX and DMA isolation. Review SystemControl versus typed DeviceControl for power. Review DmaSync on non-coherent Arm with [ARM-C2](#arm-c2). Keep POSIX emulation, pipes, files and sockets in services. Use KEY-A1 for entropy. Any startup seed needs private single-use delivery, no shared reusable secret. |

| Isolation recommendation | Evidence or remaining work |
| --- | --- |
| Code authority and provenance | [USER-D9](#user-d9), MEM-C1/C3 and E10 cover factory authority, permanent sealing, RWX denial, RX upgrades, aliases and exact extent. The trusted loader seals private staging directly. Archive bounds alone do not verify signatures. [TRUST-A1](#trust-a1)–A4, TRUST-B3 and APP-A1/A2 must bind executable provenance to signed measured inputs, reject unsigned release mappings and side-loaded dependencies, and reproduce kernel and critical service builds. No developer bypass in release images. |
| Handle and VM regressions | USER-A1–A3, D4, E3, F5–F7 and QA-A1 cover stale generations, attenuation, ordered invalidation, copy faults and rollback. [IPC-C6](#ipc-c6) must exercise revocation while in use, unsealed execution, failed RW→RX and sealed write attempts across roots, duplicate and delegated replies, guard overlap and stale grants. SMP-A1/A3/B4 and QA-A2 own true concurrent derive/revoke and shootdown races. |
| Compromised service containment | [IPC-C4](#ipc-c4) and BUS-A2 document and test init → service → app grant attenuation and restart. No ambient code, debug, device or vault rights. Direct syscall entry must enforce the same checks. [NET-B1](#net-b1)–B3 mediate destinations without raw NIC access. [KEY-C3](#key-c3)–C4 keep credentials offline and keys non-exportable. APP-A3/B3 keep sandbox and WASI boundaries. A compromised process can still misuse its existing rights. |
| Hardware and trust limits | USER-F8 split fatal IST stacks. [BUS-B4](#bus-b4) is lab-only DMA. Require verified VT-d/AMD-Vi or SMMUv3 isolation before physical bus mastering, including reset, revoke, quarantine and peer DMA tests under PC-B2/B3 and ARM-C2/C3. Revisit CET and shadow stacks with loader/toolchain support in [EVOLVE-A2](#evolve-a2). Keep [CPU qualification](docs/decisions/cpu-isolation.md) separate from TCG. No comparative security claim. |

<a id="feedback-audit"></a>
**Conversation audit · 2026-12-20**

The following map records the implementation requests and follow-up suggestions across the usage-limit interruptions. The linked card statuses and run records remain authoritative. The comparison with desktop systems is a design goal. No existing evidence establishes a malware-resistance ranking.

| Request | Implementation or remaining verification |
| --- | --- |
| Finish USER-C4 and USER-C5 | [C4](#user-c4) and [C5](#user-c5) passed before hardening. Original nine-child evidence is historical. Current gate has 13 outcomes, 12 blocks and resumptions and 36 child traps. Keep the guard faults, IST, stop, stale reply and healthy final child. |
| Reduce unsafe and keep required assembly | [D1](#user-d1) typed timer ports/MSRs and safe ACPI. [D2](#user-d2) shared entry, typed runtime veneers, zero unsafe in init and gated crash probes. [D3](#user-d3) safe archive and checked entry. [F3](#user-f3) excludes lab observers and fault scenarios from bare builds. |
| Revocation and nested exceptions | [F7](#user-f7) synchronous teardown before reference release and [F8](#user-f8) separate IST stacks. Retain both guarantees through [E3](#user-e3) and [SMP-A3](#smp-a3). |
| Isolation and user copies | [D4](#user-d4) precise supervisor copy fixup and bounded 4 KiB cross-root bounce, verified on the BSP. Recheck cross-core invalidation under [SMP-A3](#smp-a3) and [SMP-B4](#smp-b4). Independently test each guard under [F5](#user-f5). |
| Scale memory, capabilities and accounting | [D5](#user-d5) aligned 2 MiB leaves, all usable regions, scratch writes, sized bitmaps and range charges. [E1](#user-e1)–[E5](#user-e5) cover the remaining fixed tables, storage ceilings, lineage, empty-process lifecycle and spent CPU quotas. |
| Kernel structure and service boundaries | [D6](#user-d6) one dispatch loop. [D7](#user-d7) portable dispatch and fake-machine tests. [F2](#user-f2)–[F6](#user-f6) cover shared ELF, observers, x86 HAL, fault injection and transaction rollback. [BUS-A1](#bus-a1) and [BUS-A2](#bus-a2) own generated protocols, retry rules, vertical slices and supervision by trust and restart boundary. |
| ABI evolution | [F1](#user-f1) reserves 65–80 and [F9](#user-f9) reserves IpcReplyRecv at 81. Track resource calls with [E2](#user-e2), [E4](#user-e4), [E5](#user-e5) and [IPC-A2](#ipc-a2), combined waits with [IPC-A3](#ipc-a3), VMO resize and decommit with [SMP-B1](#smp-b1), debugger authority with [OPS-A3](#ops-a3). One-way messages and virtual CPUs remain later proposals. Review a vDSO and extensible length/version negotiation at [QA-B2](#qa-b2). No reservation is an implemented call. |
| CPU follow-up | [F10](#user-f10) adds AMD enumeration and dual-vendor emulation. [SMP-A1](#smp-a1) owns the KPTI and predictor qualification gate, [IPC-A1](#ipc-a1) XSAVE and [ARM-A3](#arm-a3) page geometry including a separate x86 LA57 evaluation. Current x86 user addresses remain below 2^47. |
| Execution and CPU protection | [D8](#user-d8) checked release arithmetic, [D9](#user-d9) separate code authority and permanent sealing. [E6](#user-e6) KASLR covers the kernel only. [E7](#user-e7) feature selection and emulated fallback only. Before SMP qualify advertised IBPB and MD_CLEAR paths, SMT and return prediction on capable hosts. [IPC-A1](#ipc-a1) now saves the supported FP state. Review CET earlier with that state design and retain [EVOLVE-A2](#evolve-a2) for full qualification. |
| Authorization, zero-day response and recovery | Explicit per-app file grants [GUI-C3](#gui-c3), separate capture/device/network permission [DESK-B2](#desk-b2) and [NET-B3](#net-b3), offline vault [KEY-C3](#key-c3), agent snapshots and reviewed publish [AGT-B3](#agt-b3), recovery [FS-C4](#fs-c4), rapid signed fix [SET-C2](#set-c2). Evaluate hypervisor-backed separation as research. Dedicated malware detection is post-v1. |

**Architecture follow-up · 2026-12-20**

- Before M3, track allocation ownership in [E2](#user-e2), budget membership in [E4](#user-e4), refills in [E5](#user-e5), bounded tracing in [OPS-A1](#ops-a1) and panic reachability in [F11](#user-f11). [OPS-A4](#ops-a4) adds lab panic diagnostics. All three gate [E8](#user-e8). [OPS-A5](#ops-a5) adds the basic decoder and qdbg in M3.
- M3 owns checked interrupt duration, priority hints, reusable keyed waits with batched results and authorized subtree stop. Review the wait contract before IPC-A3 coding. [BUS-A1](#bus-a1) and [BUS-A2](#bus-a2) apply the [service design](plan.md#service-boundaries-and-recovery) before M4 drivers. [BUS-C3](#bus-c3) exercises lab-only driver failures.
- Later, [SMP-B3](#smp-b3) unifies file reads and mappings, [SET-C2](#set-c2) stages updates, [APP-A2](#app-a2) and [DESK-A3](#desk-a3) isolate settings, [OPS-A2](#ops-a2) covers hardware errors and [QA-B2](#qa-b2) retains old clients. Keep drivers and graphics in user space, transactions in OrionFS and authority in explicit grants.

**Later work, outside this checkpoint**

- M3 should unify message, interrupt, timer and client-exit waits, notify the server on last-client loss and benchmark IPC-B1. Evaluate direct handoff at [IPC-B5](#ipc-b5) immediately after IPC-B4. Track [PCID](#smp-a5) before SMP-A3 and [Linux driver VMs](#evolve-d) after v1. Keep device protocols asynchronous and generate validated wire bindings before M4.
- Track [x86 HAL](#user-f4), [page geometry](#arm-a3), [DMA allocation](#bus-b4), [memory pressure](#user-e2), [denial records](#ops-a1), [capability proofs](#qa-a3), [scheduler fairness](#smp-a4), [program ASLR](#key-a1) and [CET](#evolve-a2).
- M5/M8 should test recovery after damage within granted files, rapid signed security updates, revocation, safe service restart, reboot fallback and rollback. Preserve explicit authority for files, vault, devices, capture and network access. Consider hypervisor isolation separately. A kernel compromise remains a system-wide risk. Additional malware detection is post-v1.

<a id="user-d"></a>
### USER-D · Enabler · Harden M2 before scheduling

**Target** M2 follow-up · [Plan](plan.md#memory-ipc-and-scheduling-invariants) · **Work area** boot, Quartz, runtime and fixtures. Each card requires independent review.

<a id="user-d1"></a>
#### USER-D1 · Constrain timer I/O and parse ACPI safely

**Priority** P0 · **Status** Done · **Depends on** [USER-C5](#user-c5)

- **Description** Constrain timer I/O and parse ACPI safely.
- **Acceptance criteria** Check RSDP/XSDT/MADT in quartz-boot with malformed and disabled CPU fixtures. Restrict MSRs and ports by type and rerun the timer.
- **Check** `cargo xtask test-host --case USER-D1`
- **Owner** Codex
- **Started** 2026-12-19
- **Evidence** e02891e+dirty · Windows 11, Rust 1.100.0 · `cargo xtask test-host --case USER-D1` · Passed independent review. Host ACPI regression passed. `cargo xtask test-boot --arch x86_64 --case BOOT-C4` passed both timer variants (out/evidence/BOOT-C4/20261219T105119Z-54432-e3285c9e and 20261219T105107Z-54432-648f04a0). USER-C5 passed both profiles. · `out/evidence/review/USER-D1.txt`

<a id="user-d2"></a>
#### USER-D2 · Consolidate runtime entry and isolate lab probes

**Priority** P0 · **Status** Done · **Depends on** [USER-C5](#user-c5)

- **Description** Consolidate runtime entry and isolate lab probes.
- **Acceptance criteria** Share startup and checked runtime calls, forbid unsafe in both programs. Limit negative probes to explicit lab builds and verify both profiles.
- **Check** `cargo xtask test-boot --arch x86_64 --case USER-D2`
- **Owner** Codex
- **Started** 2026-12-19
- **Evidence** e02891e+dirty · Windows 11, Rust 1.100.0 · `cargo xtask test-boot --arch x86_64 --case USER-D2` · Passed independent review. Q35 passed bare with poisoned stamps (20261219T105527Z-54780-c4263797), lab and lab-log. BOOT-C3, MEM-C2 and MEM-C3 probes passed. Review caught and verified removal of a long-lived mailbox borrow. Records under `out/evidence/USER-D2/` (20261219T105545Z-54780-d79c5c31, 20261219T105536Z-54780-ecdf6343). · `out/evidence/review/USER-D2.txt`

<a id="user-d3"></a>
#### USER-D3 · Centralize checked Ring 3 entry

**Priority** P0 · **Status** Done · **Depends on** [USER-C5](#user-c5)

- **Description** Centralize checked Ring 3 entry.
- **Acceptance criteria** Enforce active mappings and return state for every entry, preserve archive ownership, enable supported UMIP and trap floating point before switching.
- **Check** `cargo xtask test-boot --arch x86_64 --case USER-D3`
- **Owner** Codex
- **Started** 2026-12-19
- **Evidence** e02891e+dirty · Windows 11, Rust 1.100.0 · `cargo xtask test-boot --arch x86_64 --case USER-D3` · Passed independent review. Both Q35 profiles verified x87 and SSE #NM and SGDT #GP with 12 fresh parent heartbeats. Initial SSE failure resolved by explicitly setting OSFXSR with TS/MP. Records under `out/evidence/USER-D3/` (20261219T105734Z-48616-561e1167, 20261219T105724Z-48616-d7e53d74). · `out/evidence/review/USER-D3.txt`

<a id="user-d4"></a>
#### USER-D4 · Recover faults during user access

**Priority** P0 · **Status** Done · **Depends on** [USER-C5](#user-c5)

- **Description** Recover faults during user access.
- **Acceptance criteria** Recover only the bounded copy instruction and verify cross-root transfers and restoration under faults.
- **Check** `cargo xtask test-boot --arch x86_64 --case USER-D4`
- **Owner** Codex
- **Started** 2026-12-19
- **Evidence** e02891e+dirty · Windows 11, Rust 1.100.0 · `cargo xtask test-boot --arch x86_64 --case USER-D4` · Passed independent review. Both Q35 profiles recovered real supervisor read/write faults after withdrawing a pinned CHILD leaf. Root, AC, IF, pin counts, subsequent copy, 12 child outcomes and heartbeat checks passed. Records under `out/evidence/USER-D4/` (20261219T110014Z-24020-6a254d7e, 20261219T110004Z-24020-2c2b2108). · `out/evidence/review/USER-D4.txt`

<a id="user-d5"></a>
#### USER-D5 · Scale the physical RAM map

**Priority** P0 · **Status** Done · **Depends on** [USER-C5](#user-c5)

- **Description** Scale the physical RAM map.
- **Acceptance criteria** Use large aligned leaves with protected exceptions, size bitmap storage from spans and test a 32 GiB layout.
- **Check** `cargo xtask test-host --case USER-D5`
- **Owner** Codex
- **Started** 2026-12-19
- **Evidence** e02891e+dirty · Windows 11, Rust 1.100.0 · `cargo xtask test-host --case USER-D5` · Passed independent review. Two host tests passed for a 32 GiB usable layout with a hole, >2 MiB bitmap, aligned 2 MiB leaves and range-based table charge. `cargo xtask test-boot --arch x86_64 --case USER-D4` passed both 2048 MiB Q35 profiles (out/evidence/USER-D4/20261219T110320Z-43176-79d4612c and 20261219T110331Z-43176-58b3de94). All usable spans seeded. Bootstrap and user table arena still fixed, tracked separately. · `out/evidence/review/USER-D5.txt`

<a id="user-d6"></a>
#### USER-D6 · Represent suspended execution as data

**Priority** P0 · **Status** Done · **Depends on** [USER-D5](#user-d5)

- **Description** Represent suspended execution as data.
- **Acceptance criteria** Dispatch parent and child from one loop with explicit saved state. Recheck exit, fault and resource recovery.
- **Check** `cargo xtask test-boot --arch x86_64 --case USER-D6`
- **Owner** Codex
- **Started** 2026-12-19
- **Evidence** e02891e+dirty · Windows 11, Rust 1.100.0 · `cargo xtask test-boot --arch x86_64 --case USER-D6` · Passed independent review. Kernel initializes typed tables in place after an initial oversized stack frame faulted. Both Q35 profiles passed with 11 parent blocks, 11 resumptions, 33 child traps and 12 outcomes. `cargo test --locked -p xtask --lib --target-dir target/host-tests user_d6_` passed. Records under `out/evidence/USER-D6/` (20261219T161931Z-19592-e7f65856, 20261219T161923Z-19592-3234a408). · `out/evidence/review/USER-D6.txt`

<a id="user-d7"></a>
#### USER-D7 · Host-test syscall policy

**Priority** P0 · **Status** Done · **Depends on** [USER-D6](#user-d6)

- **Description** Host-test syscall policy.
- **Acceptance criteria** Move dispatch to safe quartz-core with deterministic randomized fake machine checks and repeat the isolation gate.
- **Check** `cargo xtask test-host --case USER-D7`
- **Owner** Codex
- **Started** 2026-12-19
- **Evidence** e02891e+dirty · Windows 11, Rust 1.100.0 · `cargo xtask test-host --case USER-D7` · Passed independent review. Passed 16,384 fixed-seed invalid requests across 256 VMO lifetimes, checking zeroed error outputs, authority and accounting. `cargo xtask test-boot --arch x86_64 --case USER-C5` passed 12 child outcomes with both profiles (out/evidence/USER-C5/20261219T162211Z-54596-f07b8d5a and 20261219T162223Z-54596-d65fb972). · `out/evidence/review/USER-D7.txt`

<a id="user-d8"></a>
#### USER-D8 · Enable checked release arithmetic

**Priority** P0 · **Status** Done · **Depends on** [USER-D5](#user-d5)

- **Description** Enable checked release arithmetic.
- **How to implement** Set release overflow checks for kernel and user builds. Audit intentional wrapping in paging, counters and timers.
- **Acceptance criteria** Run release boundary fixtures and both USER-C5 profiles. Invalid lengths or charges fail without exposing a partial object.
- **Check** `cargo xtask test-host --case USER-D8`
- **Owner** Codex
- **Started** 2026-12-19
- **Evidence** e02891e+dirty · Windows 11, Rust 1.100.0 · `cargo xtask test-host --case USER-D8` · Passed independent review. Host check and `cargo test --locked --release -p quartz-core --target-dir target/host-tests --test arithmetic` passed, verifying checked release overflow and quota exhaustion. `cargo xtask test-boot --arch x86_64 --case USER-C5` passed both logging profiles, out/evidence/USER-C5/20261219T162338Z-46496-6aaf7103 and 20261219T162355Z-46496-d6c735cd. · `out/evidence/review/USER-D8.txt`

<a id="user-d9"></a>
#### USER-D9 · Require authority to create executable code

**Priority** P0 · **Status** Done · **Depends on** [USER-D7](#user-d7)

- **Description** Require authority to create executable code.
- **How to implement** Remove EXECUTE from ordinary VMO creation. Document and review the explicit code grant and one-way object sealing protocol before changing the ABI.
- **Acceptance criteria** Deny execute by default, including through derived or transferred handles. Refuse sealing while writable aliases exist and refuse writes after sealing. Retest loader W^X.
- **Check** `cargo xtask test-host --case USER-D9`
- **Owner** Codex
- **Started** 2026-12-19
- **Evidence** e02891e+dirty · Windows 11, Rust 1.100.0 · `cargo xtask test-host --case USER-D9` · Passed independent review. ABI guardian approved extension 64. Non-executable creation, explicit code factory, sealed VMO write denial, quota rollback and RX lineage passed. `cargo xtask test-boot --arch x86_64 --case USER-C5` passed both profiles (out/evidence/USER-C5/20261219T162544Z-44324-7f6bb40b and 20261219T162557Z-44324-badcc59f). Seven MEM-C4 fixtures passed after separating RX backing. `cargo xtask ci` passed `out/evidence/CI/20261219T162832Z/job.json`. · `out/evidence/review/USER-D9.txt`

<a id="user-e"></a>
### USER-E · Enabler · Remove lab limits and harden the trust boundary

**Target** Before M3 · [Trust boundary](plan.md#trust-boundary) · [ABI](plan.md#objects-authority-and-abi) · **Work area** Quartz, boot, runtime and xtask. Register each proposed check test-first when starting the card.

<a id="user-e1"></a>
#### USER-E1 · Allocate user page tables from the frame pool

**Priority** P0 · **Status** Done · **Depends on** [USER-D5](#user-d5)

- **Description** Allocate user page tables from the frame pool.
- **How to implement** Keep a bounded early boot arena. Allocate and zero subsequent tables from owned frames, debit actual growth and release empty tables after invalidation.
- **Acceptance criteria** Exercise more than 640 tables, holes and quota rollback. Reclaim all child tables without crossing into the emergency reserve.
- **Check** `cargo xtask test-boot --arch x86_64 --case USER-E1`
- **Owner** Codex
- **Started** 2026-12-20
- **Evidence** dd3fc17+dirty · Windows 11, Rust 1.100.0 · `cargo xtask test-boot --arch x86_64 --case USER-E1` · Independent review passed after an expired-lease probe reproduced the missing check (20261220T212314Z-58132-ecb25c74). On Q35 TCG 11.1.94 the final run `out/evidence/USER-E1/20261220T212355Z-54196-b2f5bd14/` rejected expired and live-table frames, grew 645 shared lower-level tables, rolled back a partial walk and reclaimed before all 13 child outcomes. Boot arena retains two roots. `cargo test --locked --target-dir target/host-tests -p quartz-core --test table_frames` passed 2 tests including 796 leases over holes with 3 reserved frames. `cargo xtask test-host --case USER-D5`, `cargo xtask test-boot --arch x86_64 --case USER-C5` and the same boot command for USER-D4 and MEM-C3 passed. Bare and lab-log HAL Clippy, `cargo xtask layering` and `cargo xtask ci` passed (`out/evidence/CI/20261220T212544Z/job.json`). · `out/evidence/review/USER-E1.txt`

<a id="user-e2"></a>
#### USER-E2 · Grow budgeted object and handle storage

**Priority** P0 · **Status** Done · **Depends on** [USER-E1](#user-e1)

- **Description** Grow budgeted object and handle storage.
- **Additional acceptance** Distinguish guaranteed reservations from maximum usage. Define pressure thresholds and notification behavior with OPS-B3. Keep fault and recovery reserves available.
- **How to implement** Use charged slab pages for processes, CSpaces, VMOs, mappings and threads. Remove the two-process, 12-slot and 64 KiB object ceilings from policy.
- **Acceptance criteria** Grow across slabs and test larger VMOs and fragmented RAM. Exhaust each budget, roll back and reuse slots safely.
- **Accounting** Attribute each allocation to its budget and kind. Track live counts, payload bytes, slab overhead and peaks. Count shared frames once. Check denial, rollback and zero residuals. Review BudgetCreate and BudgetQuery authority before activation.
- **Checkpoint** 035450c includes nested guarantees and maximums, pressure hysteresis, typed accounting, growable tables and VMO backing. On Windows 11, Rust 1.100.0, `cargo xtask test-host --case USER-E2` passed 7 tests, USER-F6 passed 4 and `cargo xtask test-boot --arch x86_64 --case USER-C5` passed both profiles (`out/evidence/USER-C5/` 20261220T214332Z-20928-72e23a21, 20261220T214344Z-20928-658b9337). The reserve callback and mixed handle payer regressions failed before their fixes. Independent re-review followed the metadata and mapping corrections below.
- **Check** `cargo xtask test-host --case USER-E2`
- **Owner** Codex
- **Started** 2026-12-20
- **Evidence** 035450c+dirty · Windows 11, Rust 1.100.0 · `cargo xtask test-host --case USER-E2` · Independent reviews passed after fixes for reserve reentry, per-payer handles, charged, reclaimable mapping and slab storage, and exact-space revocation. Windows host passed 11 tests including 1,024 objects, 128 handles, a fragmented 512 KiB VMO and 128 mappings. `cargo xtask test-host --case USER-F5` and USER-F6, `cargo xtask layering`, target and workspace Clippy and `cargo xtask ci` passed (`out/evidence/CI/20261221T050315Z/job.json`). `cargo xtask test-boot --arch x86_64 --case USER-C5` passed (`out/evidence/USER-C5/20261221T050302Z-57700-3e0ccf00/`, `20261221T050310Z-57700-5e94e39b/`), as did USER-E1, USER-F3 and OPS-A4. Current x86 metadata heap is 4 MiB, up to 256 KiB per allocation. The live dispatcher reserves one directory page and grants 128 slots. Dynamic storage does not imply concurrent children. Two boot roots remain. BudgetCreate and BudgetQuery remain reserved. · `out/evidence/review/USER-E2.txt`

<a id="user-e3"></a>
#### USER-E3 · Separate revocation identity from handle slots

**Priority** P0 · **Status** Done · **Depends on** [USER-E2](#user-e2)

- **Description** Separate revocation identity from handle slots.
- **How to implement** Use unique non-recycled lineage IDs and an indexed derivation tree. Fail closed on ID exhaustion and remove the eight-level limit.
- **Acceptance criteria** Revoke a deep subtree across processes with equal local handles. Preserve siblings, reject stale reuse and visit only affected descendants.
- **Check** `cargo xtask test-host --case USER-E3`
- **Owner** Codex
- **Started** 2026-12-21
- **Evidence** 035450c+dirty · Windows 11, Rust 1.100.0 · `cargo xtask test-host --case USER-E3` · 4 tests passed after red missing APIs. Two reviewers signed off after combining rows into one billed allocation. Equal local IDs, 128 links, 128 closed-path cycles, root promotion, stale snapshots and permanent exhaustion covered. `cargo xtask test-host --case <ID>` passed USER-A1–A3, QA-A1, USER-E2, USER-F5 and USER-F7. Locked workspace Clippy passed with existing host manifest warnings. `cargo xtask test-boot --arch x86_64 --case USER-C5` passed both profiles under out/evidence/USER-C5/20261221T051308Z-56292-b3076b76 and 20261221T051321Z-56292-2b5489be. `cargo xtask ci` passed `out/evidence/CI/20261221T051414Z/job.json`. · `out/evidence/review/USER-E3.txt`

<a id="user-e4"></a>
#### USER-E4 · Decouple process creation from the archive

**Priority** P0 · **Status** Done · **Depends on** [USER-D9](#user-d9)

- **Description** Decouple process creation from the archive.
- **Additional acceptance** Name or type startup grants. Validate major version, negotiated features and bounded lengths. Preserve strict v0 parsing and test incompatible records.
- **How to implement** Specify an explicit versioned ABI for empty suspended process creation, authorized mapping of supplied VMOs and typed startup grants. Keep ELF parsing in user space. Review registry, wire lengths and compatibility first.
- **Acceptance criteria** Launch a child from a synthetic non-archive VMO. Deny ambient grants, invalid stacks, overlapping mappings and double start. Prove partial construction fully unwinds.
- **Supervision** Bind each suspended process to its authorized budget subtree before start. Prevent escape during teardown. Preserve this identity through IPC-C4. Review AddressSpaceCreate with the process ABI.
- **Checkpoint** Registered test first. On 035450c+dirty Windows 11 the boot selector failed as expected at unknown isolation stage. Resume after USER-E9.
- **Check** `cargo xtask test-boot --arch x86_64 --case USER-E4`
- **Owner** Codex
- **Started** 2026-12-21
- **Evidence** cc0b117+dirty · Windows 11, Rust 1.100.0 · `cargo xtask test-boot --arch x86_64 --case USER-E4` · ABI pre-review and independent implementation and runtime safety reviews passed. Sealed synthetic VMO child, typed startup readback, overlap and invalid stack denials, both denied child operations, exit 42, repeated start rejected and cleanup passed in `out/evidence/USER-E4/20261221T214204Z-58624-04d40653`. `cargo test --locked --target-dir target/host-tests -p quartz-abi -p quartz-core -p orion-rt user_e4_` passed 5 tests including rollback and entry revocation. USER-F6, USER-D9, OPS-A1, USER-F1 host cases and both USER-C5 boot profiles passed (214218Z-54472-b77c681f, 214225Z-54472-a470f2e7). AGENTS guest Clippy matrix, workspace Clippy and `cargo xtask ci` passed `out/evidence/CI/20261221T214341Z/job.json`. AddressSpaceCreate remains reserved. One live child on BSP. · `out/evidence/review/USER-E4.txt`

<a id="user-e5"></a>
#### USER-E5 · Account for consumed CPU time

**Priority** P0 · **Status** Done · **Depends on** [USER-D7](#user-d7)

- **Description** Account for consumed CPU time.
- **How to implement** Define a safe replenishing quota with a fake monotonic clock. Keep CPU consumption separate from refundable page and slot leases. Wire into timer preemption only in IPC-A2.
- **Acceptance criteria** Test 5 ms per 20 ms, boundary crossings, idle periods, exhaustion, parent limits and overflow. Closing handles cannot refund spent time.
- **Check** `cargo xtask test-host --case USER-E5`
- **Owner** Codex
- **Started** 2026-12-21
- **Evidence** cc0b117+dirty · Windows 11, Rust 1.100.0 · `cargo xtask test-host --case USER-E5` · 5 tests passed after a red missing scheduler. Independent review passed. Aligned monotonic windows, parental caps, atomic stale-sample rejection, 9,900 intervals against a per-tick oracle, idle, late interrupts, handle close and u64 bounds. Removed refundable cpu_ns. Timer wiring belongs to IPC-A2. MEM-B2, USER-F5, USER-E9 host selectors passed. AGENTS.md five guest profiles and locked workspace Clippy passed. `cargo check --locked --target aarch64-unknown-none-softfloat -p quartz-core --target-dir target/host-tests` passed. `cargo xtask test-boot --arch x86_64 --case USER-E4` passed `out/evidence/USER-E4/20261221T214544Z-55784-d69aea0e`. USER-C5 passed both profiles (214557Z-50064-380fafc6 and 214604Z-50064-947e14a5). · `out/evidence/review/USER-E5.txt`

<a id="user-e6"></a>
#### USER-E6 · Randomize the kernel load address

**Priority** P0 · **Status** Done · **Depends on** [USER-D8](#user-d8)

- **Description** Randomize the kernel load address.
- **How to implement** Evaluate Limine relocatable ELF and explicit KASLR. Validate relocation kinds, targets and W^X. Replace fixed-base assumptions in lab probes and fault formatting without exposing addresses to user code.
- **Acceptance criteria** Observe distinct placements across fresh Q35 boots of the same image. Reject malformed relocations and repeat BOOT-C6, MEM-C2 and USER-C5. Record entropy assumptions and fallback.
- **Check** `cargo xtask test-boot --arch x86_64 --case USER-E6`
- **Owner** Codex
- **Started** 2026-12-19
- **Evidence** 78d3ea2+dirty · Windows 11, Rust 1.100.0 · `cargo xtask test-boot --arch x86_64 --case USER-E6` · Passed independent review. Two fresh Q35 boots of identical disks (SHA-256 prefix 470de320) had distinct nonzero slides and completed isolation. `cargo test --locked -p xtask --lib --target-dir target/host-tests user_e6_` rejected malformed relocation metadata. `cargo xtask test-boot --arch x86_64 --case USER-C5` passed (20261219T163230Z-21460-cbf8cc86 and 20261219T163237Z-21460-f4d41328), as did BOOT-C6 and MEM-C2. Relies on loader entropy. Records under `out/evidence/USER-E6/` (20261219T163219Z-55700-53e0e3b5, 20261219T163212Z-55700-d967361e). · `out/evidence/review/USER-E6.txt`

<a id="user-e7"></a>
#### USER-E7 · Apply and test CPU side-channel mitigations

**Priority** P0 · **Status** Done · **Depends on** [USER-D6](#user-d6)

- **Description** Apply and test CPU side-channel mitigations.
- **How to implement** Document the threat model and CPU support matrix. Review speculation barriers on user access and privilege transitions, predictor and buffer isolation between domains, timer exposure and SMT policy before multicore.
- **Acceptance criteria** Exercise supported and unsupported feature paths. Confirm correct placement and readback where available, measure overhead and document residual risks. QEMU cannot prove physical side-channel resistance.
- **Check** `cargo xtask test-boot --arch x86_64 --case USER-E7`
- **Owner** Codex
- **Started** 2026-12-19
- **Evidence** f904dbd+dirty · Windows 11, Rust 1.100.0 · `cargo xtask test-boot --arch x86_64 --case USER-E7` · Independent boundary review passed. Q35 TSD and PCE readback, RDTSC #GP and all 13 child outcomes passed in out/evidence/USER-E7/20261219T163600Z-14744-a5d4fdd9. Fallback mask 0, 93,388 gross guest ticks for 64 pairs. `cargo test --locked -p quartz-boot --target-dir target/host-tests --lib user_e7_` exercised supported and unsupported policy selection. IBPB and MD_CLEAR hardware behavior remains unverified. `cargo xtask test-boot --arch x86_64 --case USER-C5` passed both profiles (20261219T163624Z-52492-70983474 and 20261219T163636Z-52492-931f2a7d). After PIE verifier lint fixes, `cargo xtask ci` passed out/evidence/CI/20261220T004745Z/job.json. · `out/evidence/review/USER-E7.txt`

<a id="user-e9"></a>
#### USER-E9 · Require a payer for all dynamic core storage

**Priority** P0 · **Status** Done · **Depends on** [USER-E3](#user-e3)

- **Description** Audit every production allocation in quartz-core before adding new kernel paths.
- **How to implement** Use a single fallible, precharged reservation path for variable metadata. Keep the steady-state trap, lookup, copy and revocation paths free of growth. Remove unbilled constructors and charge CPU and DMA alias bookkeeping.
- **Acceptance criteria** Exercise exhausted budgets, independent payers, rollback, page rounding and release. Document the allocation inventory and test it against code drift. Require review for new allocation sites.
- **Check** `cargo xtask test-host --case USER-E9`
- **Owner** Codex
- **Started** 2026-12-21
- **Evidence** 035450c+dirty · Windows 11, Rust 1.100.0 · `cargo xtask test-host --case USER-E9` · 5 tests passed. Two independent reviewers signed off after moving supervised reply allocation to ThreadStart. The zero-headroom fault regression failed before the fix and passed afterward. Checked rounding, overflow, inventory, cleanup, DMA and CPU payer isolation. `cargo test --locked -p quartz-core --target-dir target/host-tests` and `cargo xtask test-host --case <ID>` passed USER-F6, USER-E3, USER-E2, MEM-C1, QA-A1 and USER-F5. `cargo clippy --workspace --all-targets --locked --target-dir target/host-tests --message-format short -- -D warnings` passed with existing host manifest warnings. `cargo xtask test-boot --arch x86_64 --case USER-C5` passed both profiles under out/evidence/USER-C5/20261221T052106Z-58588-d03100b5 and 20261221T052117Z-58588-849f3ac6. `cargo xtask ci` passed `out/evidence/CI/20261221T052204Z/job.json`. See [allocation inventory and limits](docs/decisions/core-storage.md). · `out/evidence/review/USER-E9.txt`

<a id="user-e8"></a>
#### USER-E8 · Revalidate the pre-M3 baseline

**Priority** P0 · **Status** Done · **Depends on** [USER-D7](#user-d7), [USER-D8](#user-d8), [USER-D9](#user-d9), [USER-E1](#user-e1), [USER-E2](#user-e2), [USER-E3](#user-e3), [USER-E4](#user-e4), [USER-E5](#user-e5), [USER-E9](#user-e9), [USER-E6](#user-e6), [USER-E7](#user-e7), [USER-F1](#user-f1), [USER-F2](#user-f2), [USER-F3](#user-f3), [USER-F4](#user-f4), [USER-F5](#user-f5), [USER-F6](#user-f6), [USER-F7](#user-f7), [USER-F8](#user-f8), [USER-F9](#user-f9), [USER-F10](#user-f10), [USER-F11](#user-f11), [OPS-A1](#ops-a1), [OPS-A4](#ops-a4)

- **Description** Revalidate the pre-M3 baseline.
- **How to implement** Audit unsafe inventory, ABI changes and independent reviews. Run formatting, locked Clippy, layering, local CI and all affected boot cases.
- **Acceptance criteria** Reproduce isolation, resource recovery and bare versus lab separation. Record fresh evidence before IPC-A1. The user authorized M3 on 2026-12-21.
- **Check** `cargo xtask test-boot --arch x86_64 --case USER-E8`
- **Evidence (partial)** cc0b117+dirty, Windows 11, Rust 1.100.0, Q35 TCG, 2026-12-21. The named check failed initially with unknown isolation stage, then passed 4/4. Under `out/evidence/USER-E8/` the runs were bare 20261221T215137Z-23964-6730f523, VMO child 20261221T215144Z-23964-e0aa4503, isolation with log 20261221T215151Z-23964-719b1f52 and without log 20261221T215158Z-23964-b55a9e20. `cargo fmt --all -- --check`, `git -c core.safecrlf=false diff --check` and `cargo xtask layering` passed. Unsafe inventory occurrences were init 0, runtime 19, image 8, x86 HAL 81. All 24 direct prerequisites are Done with local review files.
- **Prior checkpoint (superseded)** Review the ABI changes and unsafe inventory against the actual diff. Revalidate locked workspace Clippy, all five AGENTS.md guest Clippy commands and `cargo xtask ci`. Run the full affected x86_64 boot sweep (MEM-C2–C4, USER-B3, USER-C1–C5, USER-D2/D3/D4/D6, USER-E1/E4/E6/E7/E8, USER-F3/F4/F8/F10/F11, OPS-A4) with fresh run IDs. Obtain independent E8 review, record final evidence, then begin IPC-A1. Pause requested by owner. No technical blocker.
- **Owner** Codex
- **Started** 2026-12-21
- **Evidence** 097762b · Windows 11, Rust 1.100.0 · `cargo xtask test-boot --arch x86_64 --case USER-E8` · 2026-12-22 Q35 TCG. 4/4 focused profiles passed including bare BOOT, sealed child and both lab log modes with 13 death/heartbeat pairs each. All 24 affected cases passed (47 runs). Exact commands and stamps in `out/evidence/review/USER-E8-097762b-boots.txt`. Two independent code reviews of cc0b117..097762b verified the heap boundary, 82/83 and all 24 prerequisite reviews. Fresh evidence audit passed. `cargo fmt --all -- --check`, `git -c core.safecrlf=false diff --check`, `cargo xtask layering` (0/19/8/81 init/runtime/image/HAL), all five AGENTS.md guest Clippy commands, `cargo clippy --workspace --all-targets --locked --target-dir target/host-tests --message-format short -- -D warnings` (existing unused host manifest dependencies), `cargo check --locked --target aarch64-unknown-none-softfloat -p quartz-core --target-dir target/host-tests` and `cargo xtask ci` passed. See `out/evidence/CI/20261222T090344Z/job.json`. `cargo xtask test-host --case QA-A1` passed 3/3 on isolated retry after Windows LNK1104. · `out/evidence/review/USER-E8.txt`

<a id="user-e10"></a>
#### USER-E10 · Close ABI gaps before scheduling

**Priority** P0 · **Status** Done · **Depends on** [USER-E8](#user-e8)

- **Description** Enforce zero unused inputs on implemented calls and retain future status words in the runtime. Preserve existing v0 results and register a distinct NotReady for new polling operations.
- **How to implement** Validate before lookup or mutation, preserve Unsupported for absent handlers, test both caller paths and audit lab veneers. Reserve reviewed names separately from callable numbers. See [ABI](docs/decisions/abi-v0.md).
- **Acceptance criteria** Reject each nonzero reserved argument with Invalid and cleared outputs. No side effects. Unknown status survives exactly. Registry golden tests distinguish reservations, handlers and v0.
- **Check** `cargo xtask test-host --case USER-E10`
- **Owner** Codex
- **Started** 2026-12-22
- **Evidence** 097762b+dirty · Windows 11, Rust 1.100.0 · `cargo xtask test-host --case USER-E10` · 2026-12-22. Initially failed on absent status and narrow child interface. Passed both focused tests and `cargo test --locked -p orion-rt -p quartz-abi --target-dir target/host-tests user_e10_`. Independent ABI and unsafe review passed including malformed exit tracing, sparse diagnostics, USER-F7 sibling cleanup after invalid reserved input, and USER-D9 RX/RWX denials. `cargo xtask test-host --case <ID>` passed USER-A1–A3, USER-D7/D9, MEM-C1, USER-F5–F7, QA-A1. Five AGENTS.md guest Clippy profiles and locked workspace Clippy passed. `cargo xtask ci` passed `out/evidence/CI/20261222T091228Z/job.json` after fixing a nonzero reserved argument in the F7 test. `cargo xtask test-boot --arch x86_64 --case USER-E8` passed 4/4 on Q35 TCG, `out/evidence/USER-E8/20261222T091150Z-43508-a99a0376` through `20261222T091219Z-43508-6888f126`. USER-C5 both log profiles passed, 091232Z-37868-1e4a9425 and 091239Z-37868-429bf18a. · `out/evidence/review/USER-E10.txt`

<a id="user-f"></a>
### USER-F · Enabler · Enforce boundaries before IPC

**Target** Before M3 · [Plan](plan.md#objects-authority-and-abi) · **Work area** ABI, core, HAL, shared libraries, init and xtask. Register each proposed check test-first and obtain independent review.

<a id="user-f1"></a>
#### USER-F1 · Reserve syscall extensions

**Priority** P0 · **Status** Done · **Depends on** [USER-D9](#user-d9)

- **Description** Reserve syscall extensions.
- **How to implement** Allocate stable numbers for BudgetCreate, BudgetQuery, AddressSpaceCreate, ThreadSetPriority, CpuQuotaSet, WaitMany, VmoResize, VmoDecommit, ThreadSuspend, ThreadReadRegisters, IpcSend and virtual CPU operations. Preserve v0, 32–63 and VmoSeal at 64.
- **Acceptance criteria** Golden tests verify each reservation, no dispatch or authority, and Unsupported until a separately reviewed implementation.
- **Check** `cargo xtask test-host --case USER-F1`
- **Owner** Codex
- **Started** 2026-12-20
- **Evidence** 63254dc+dirty · Windows 11, Rust 1.100.0 · `cargo xtask test-host --case USER-F1` · Passed independent review. Independent ABI review confirmed all 16 reservations 65–80 reject dispatch. No new callable operations or startup grants. `cargo xtask test-host --case MEM-A1` passed three original registry checks and `cargo xtask ci` passed out/evidence/CI/20261220T004931Z/job.json. · `out/evidence/review/USER-F1.txt`

<a id="user-f2"></a>
#### USER-F2 · Extract the shared ELF loader

**Priority** P0 · **Status** Done · **Depends on** [USER-D7](#user-d7)

- **Description** Extract the shared ELF loader.
- **How to implement** Move static ELF planning to a safe no_std lib/elf. Use it directly in init, the kernel and xtask. Add a layering rule for user/ crates and kernel dependencies.
- **Acceptance criteria** A deliberately forbidden dependency fails. All ELF fixtures, layering, lab boot and bare build pass without init depending on quartz-core.
- **Check** `cargo xtask test-host --case USER-F2`
- **Owner** Codex
- **Started** 2026-12-20
- **Evidence** 63254dc+dirty · Windows 11, Rust 1.100.0 · `cargo xtask test-host --case USER-F2` · Passed independent review. 2 host regressions including relative workspace root. `cargo xtask test-host --case USER-B1` (4), `cargo xtask test-host --case LAB-A3` (11), `cargo xtask layering` and `cargo xtask ci` passed (`out/evidence/CI/20261220T005425Z/job.json`). `cargo xtask test-boot --arch x86_64 --case USER-D2` passed bare and lab ± log under `out/evidence/USER-D2/` (20261220T005112Z-35144-c104556c, 20261220T005122Z-35144-488354ff, 20261220T005137Z-35144-9da8c183). · `out/evidence/review/USER-F2.txt`

<a id="user-f3"></a>
#### USER-F3 · Exclude test observers from normal builds

**Priority** P0 · **Status** Done · **Depends on** [USER-D7](#user-d7)

- **Description** Exclude test observers from normal builds.
- **How to implement** Gate process/checks.rs, boot scenarios and syscall observation counters under lab. Use a no-op observer or omit observation in the normal profile.
- **Acceptance criteria** Bare code cannot call evidence or fault helpers. Lab evidence and fault coverage still pass in both log profiles.
- **Check** `cargo xtask test-boot --arch x86_64 --case USER-F3`
- **Owner** Codex
- **Started** 2026-12-20
- **Evidence** 63254dc+dirty · Windows 11, Rust 1.100.0 · `cargo xtask test-boot --arch x86_64 --case USER-F3` · Passed independent review. Bare omitted observer markers and ignored stamped probes. Lab with and without logging each completed 13 child outcomes, 12 resumptions and 36 traps. Records under `out/evidence/USER-F3/` (20261220T005613Z-43568-c411e38e, 20261220T005622Z-43568-f0be0f69, 20261220T005632Z-43568-b24fb529). Guest Clippy and `cargo xtask ci` passed (`out/evidence/CI/20261220T005713Z/job.json`). · `out/evidence/review/USER-F3.txt`

<a id="user-f4"></a>
#### USER-F4 · Separate the x86 HAL from boot and policy

**Priority** P0 · **Status** Done · **Depends on** [USER-F2](#user-f2), [USER-F3](#user-f3)

- **Description** Separate the x86 HAL from boot and policy.
- **How to implement** Move architecture entry, traps, timer, CPU controls, copies and page tables into kernel/hal/x86_64 behind reviewed traits. Keep boot/linking in kernel/image and process policy outside mmu/.
- **Acceptance criteria** Audit all unsafe boundaries, repeat host, bare and Q35 checks, preserve private roots and KASLR.
- **Check** `cargo xtask test-boot --arch x86_64 --case USER-F4`
- **Owner** Codex
- **Started** 2026-12-20
- **Evidence** c79a474+dirty · Windows 11, Rust 1.100.0 · `cargo xtask test-boot --arch x86_64 --case USER-F4` · Independent unsafe review passed for quartz-x86 loader bridge, guarded stacks and safe execution module outside mmu. Bare and lab ± log under `out/evidence/USER-F4/` (20261220T010547Z-21908-2193b3c9, 20261220T010555Z-21908-4272d2b5, 20261220T010605Z-21908-917faf41). `cargo xtask layering`, `cargo xtask test-host --case LAB-A3` (12), target Clippy for quartz-x86 and quartz-image, and `cargo xtask ci` passed (`out/evidence/CI/20261220T010626Z/job.json`). `cargo xtask test-boot --arch x86_64 --case <ID>` passed USER-F8 (20261220T010616Z-13116-4f907fa5), USER-E6 (20261220T010624Z-57884-573f815b and 20261220T010632Z-57884-311f1594), USER-E7 (20261220T010639Z-10548-2bc6f287), BOOT-C6 (20261220T010647Z-56436-334a0f09 and 20261220T010654Z-56436-b0258457), USER-C5 (20261220T010702Z-50992-c5b8099a and 20261220T010709Z-50992-5c8a87bc). · `out/evidence/review/USER-F4.txt`

<a id="user-f5"></a>
#### USER-F5 · Test each isolation guard independently

**Priority** P0 · **Status** Done · **Depends on** [USER-D9](#user-d9), [USER-E7](#user-e7)

- **Description** Test each isolation guard independently.
- **How to implement** Extend QA-A1 with safe host models and isolated test-only mutations of W^X, budgets, generations, copy validation and user entry. Never enable mutations in deployable binaries.
- **Acceptance criteria** Each deliberately omitted guard fails its own targeted test even when a second guard masks it. Save replay seeds and run clean controls.
- **Check** `cargo xtask test-host --case USER-F5`
- **Owner** Codex
- **Started** 2026-12-20
- **Evidence** b0407bf+dirty · Windows 11, Rust 1.100.0 · `cargo xtask test-host --case USER-F5` · Passed independent review. Six clean controls and twelve isolated omissions (both W^X directions, quota, generation, copy permissions and verification, PC/SP, CS/SS and flags). Each omission failed only its own assertion. `out/runs/USER-F5/20261220T070847Z-53696-46a91af1/guards.txt` (seed 62721), repeated with ORION_TEST_SEED=991 (20261220T070858Z-23044-5f795e6f). `cargo xtask test-boot --arch x86_64 --case USER-C5` passed both profiles (20261220T070737Z-55620-5f4177d1, 20261220T070751Z-55620-daf34852), target Clippy and `cargo xtask ci` passed (`out/evidence/CI/20261220T070942Z/job.json`). · `out/evidence/review/USER-F5.txt`
- **Evidence** 7d0622d+dirty · Windows 11, Rust 1.100.0 · 2026-12-23 · `cargo xtask test-host --case USER-F5` passed. It had failed with fixture drift since 8d5c080 changed the RFLAGS mask to 0xed7; the mutation now targets the current guard and is still detected. Independent review of this follow-up and of the wider mask is open.

<a id="user-f6"></a>
#### USER-F6 · Consolidate rollback and lifecycle transitions

**Priority** P0 · **Status** Done · **Depends on** [USER-D7](#user-d7)

- **Description** Consolidate rollback and lifecycle transitions.
- **How to implement** Separate live execution, reported death and notification delivery. Validate a request before mutation and share commit and rollback paths for staged process resources.
- **Acceptance criteria** Inject failure after each reservation. No leaked references, frames, running child or lost termination report. Preserve stale-reply handling.
- **Check** `cargo xtask test-host --case USER-F6`
- **Owner** Codex
- **Started** 2026-12-20
- **Evidence** b0407bf+dirty · Windows 11, Rust 1.100.0 · `cargo xtask test-host --case USER-F6` · Passed independent review. Independent transaction review passed. Four host tests cover preflight overlap rejection, per-step failure and retry, post-switch failure, slot/object/thread/reply exhaustion and repeatable delivery. All four `cargo test --locked -p quartz-core --target-dir target/host-tests --test task` controls passed. `cargo xtask test-boot --arch x86_64 --case USER-C5` passed both profiles (20261220T071312Z-34728-07904653, 20261220T071322Z-34728-6c107f09). `cargo xtask ci` passed (`out/evidence/CI/20261220T071453Z/job.json`). An impossible failure restoring the parent root still halts. · `out/evidence/review/USER-F6.txt`

<a id="user-f7"></a>
#### USER-F7 · Finish revocation before releasing slot references

**Priority** P0 · **Status** Done · **Depends on** [USER-A3](#user-a3), [MEM-C3](#mem-c3), [USER-D7](#user-d7)

- **Description** Close the gap between marking leases dead and actually removing translations.
- **How to implement** Mark descendants under exclusive access, synchronously invalidate dependent mappings through an allocation-free teardown path, cancel transfers and waits, then release references. Keep ordinary user unmap fallible.
- **Acceptance criteria** Inject a failed ordinary unmap. Verify multiple ranges and pages disappear before any descendant slot is released. Test a closed source handle, both authorities, repeated revoke and an unaffected sibling. Extend to remote TLB acknowledgements at SMP-A3.
- **Check** `cargo xtask test-host --case USER-F7`
- **Owner** Codex
- **Started** 2026-12-20
- **Evidence** c79a474+dirty · Windows 11, Rust 1.100.0 · `cargo xtask test-host --case USER-F7` · Passed independent review. Before fix, injected ordinary unmap failure also failed revoke. After fix both authority paths synchronously invalidate four leaves under the original slot charge, including a closed handle, then release and preserve a sibling. `cargo xtask test-host --case USER-A3`, `cargo xtask test-host --case QA-A1`, `cargo xtask test-host --case USER-D9` and `cargo xtask ci` passed (`out/evidence/CI/20261220T010048Z/job.json`). `cargo xtask test-boot --arch x86_64 --case USER-C5` passed both profiles under `out/evidence/USER-C5/` (20261220T005959Z-57052-fdb104f0, 20261220T010009Z-57052-a2f42efb). Fixed-size test trace rechecked after review. BSP only. · `out/evidence/review/USER-F7.txt`

<a id="user-f8"></a>
#### USER-F8 · Separate NMI and machine-check stacks

**Priority** P0 · **Status** Done · **Depends on** [BOOT-C6](#boot-c6), [USER-E6](#user-e6)

- **Description** Prevent a machine check from overwriting a live NMI frame.
- **How to implement** Give double fault, NMI and machine check distinct IST entries and disjoint protected stacks. Verify the IDT and TSS installed in the guest before interrupts. Preserve terminal handlers.
- **Acceptance criteria** Check alignment, guard mappings and distinct stack bounds in Q35. Retest private roots and KASLR. No claim of physical machine-check testing.
- **Check** `cargo xtask test-boot --arch x86_64 --case USER-F8`
- **Owner** Codex
- **Started** 2026-12-20
- **Evidence** c79a474+dirty · Windows 11, Rust 1.100.0 · `cargo xtask test-boot --arch x86_64 --case USER-F8` · Passed independent unsafe-boundary review. TSS/IDT and three guarded stacks verified, nested software INT 2 then INT 18 on private root (`out/evidence/USER-F8/20261220T010238Z-27744-173e4551`). Physical machine checks untested. `cargo xtask test-boot --arch x86_64 --case USER-E6` passed both placements (20261220T010249Z-24588-76ef6ca9, 20261220T010258Z-24588-4e1b479e). `cargo xtask test-boot --arch x86_64 --case USER-F3` passed all three profiles (20261220T010306Z-55940-57d9cb4f, 20261220T010313Z-55940-f7fd4c71, 20261220T010320Z-55940-b07bc4dc). Guest Clippy and `cargo xtask ci` passed (`out/evidence/CI/20261220T010310Z/job.json`). · `out/evidence/review/USER-F8.txt`

<a id="user-f9"></a>
#### USER-F9 · Reserve combined reply and receive

**Priority** P0 · **Status** Done · **Depends on** [USER-F1](#user-f1)

- **Description** Reserve IpcReplyRecv at 81 without activating IPC.
- **How to implement** Extend the inert registry and document register proposals for IPC-B1 separately from the current v0 wire format.
- **Acceptance criteria** Preserve all earlier numbers. No handler or grant. Return Unsupported for 81 until explicit negotiation and review.
- **Check** `cargo xtask test-host --case USER-F9`
- **Owner** Codex
- **Started** 2026-12-20
- **Evidence** b0407bf+dirty · Windows 11, Rust 1.100.0 · `cargo xtask test-host --case USER-F9` · Passed independent review. Slot 81 is reserved only. `cargo xtask test-host --case USER-F1` and `cargo xtask test-host --case MEM-A1` passed, prior numbers unchanged. `cargo xtask ci` passed (`out/evidence/CI/20261220T010939Z/job.json`). Receive registers and deadline are proposals for IPC-B1. · `out/evidence/review/USER-F9.txt`

<a id="user-f10"></a>
#### USER-F10 · Detect AMD and Intel speculation controls

**Priority** P0 · **Status** Done · **Depends on** [USER-E7](#user-e7), [USER-F4](#user-f4)

- **Description** Cover AMD extended IBPB enumeration and preserve the existing architectural feature path without vendor or model assumptions about optional instructions.
- **How to implement** Check vendor and CPUID bounds before consuming AMD 8000_0008 EBX bit 12. Keep the existing transition barriers and MD_CLEAR policy. Exercise both vendors on synthetic CPUs and qualify real hardware separately.
- **Acceptance criteria** Test absent, truncated, mixed, Intel and AMD leaves including AMD-only IBPB. Boot modern AMD and Intel Q35 models through all isolation checks. TCG cannot certify physical mitigation or latency.
- **Check** `cargo xtask test-boot --arch x86_64 --case USER-F10`
- **Owner** Codex
- **Started** 2026-12-20
- **Evidence** b0407bf+dirty · Windows 11, Rust 1.100.0 · `cargo xtask test-boot --arch x86_64 --case USER-F10` · Independent review passed. Q35 TCG EPYC-Milan-v4 and EPYC-Turin-v2 with explicit x2apic=on plus GraniteRapids-v7 each reached all 13 outcomes, mask 0 (`out/evidence/USER-F10/` 20261220T071905Z-55816-3a0b2ab2, 20261220T071913Z-55816-67706745, 20261220T071923Z-55816-8522ddd1). Stock Milan lacks the required x2APIC and halted. `cargo test --locked --target-dir target/host-tests -p quartz-boot --lib user_f10_` passed 2 tests including AMD-only IBPB. `cargo test --locked -p xtask --lib --target-dir target/host-tests user_f10_`, target Clippy, `cargo xtask test-boot --arch x86_64 --case USER-E7` (20261220T071931Z-54464-9721f0ad) and `cargo xtask ci` (`out/evidence/CI/20261220T071953Z/job.json`) passed. Physical protection and timing remain open at SMP-A1 and PC-B2. · `out/evidence/review/USER-F10.txt`

<a id="user-f11"></a>
#### USER-F11 · Audit panic paths reachable from user requests

**Priority** P0 · **Status** Done · **Depends on** [USER-E2](#user-e2), [USER-E3](#user-e3), [USER-E4](#user-e4), [USER-E5](#user-e5), [OPS-A1](#ops-a1)

- **Description** Keep malformed requests and resource exhaustion recoverable. Keep fail-stop behavior for violated internal invariants.
- **How to implement** Inventory explicit panics, unwraps, assertions, indexing and checked arithmetic along syscall, rollback and return paths. Replace user-triggerable failures with typed errors. Document each remaining invariant and its enforcement. Add boundary and fault-injection tests plus a review check for new sites.
- **Acceptance criteria** Host adversarial sequences preserve accounting and return errors or terminate only the offending task. A lab-only injected panic prints a bounded source basename and line with the build ID. Exclude host paths, arguments, raw addresses and user data. Check bare exclusion and retain independent safety review. Record any gaps in proof.
- **Check** `cargo xtask test-boot --arch x86_64 --case USER-F11`
- **Owner** Codex
- **Started** 2026-12-21
- **Evidence** cc0b117+dirty · Windows 11, Rust 1.100.0 · `cargo xtask test-boot --arch x86_64 --case USER-F11` · Two independent reviews passed. [Audit scope, explicit inventory and proof limits](docs/decisions/panic-paths.md). `cargo test --locked --target-dir target/host-tests -p quartz-core --test syscalls --test transactions --test vmo` passed 16 tests including malformed ranges, zero headroom and fault injection. `cargo test --locked --target-dir target/host-tests -p xtask --test panic_sites` passed. `cargo test --locked --target-dir target/host-tests -p xtask --lib user_f11_` failed before closing the unmarked-output gap then passed. Lab and bare QEMU passed under `out/evidence/USER-F11/` (20261221T215031Z-47476-43865197 and 20261221T215038Z-47476-3b110edd), AGENTS guest Clippy matrix, workspace Clippy, USER-E4 and both USER-C5 boot profiles also passed. · `out/evidence/review/USER-F11.txt`

<a id="user-g"></a>
### USER-G · Enabler · Close isolation and scaling gaps found during M3

**Target** M3 integration and pre-M4 scaling · [Plan](plan.md#memory-ipc-and-scheduling-invariants). Work in the safe core, x86 adapter and existing lab. These follow-ups are separate from the completed 32-card pre-M3 baseline. Register proposed checks test-first.

<a id="user-g1"></a>
#### USER-G1 · Bind archive execution to the approved child image

**Priority** P0 · **Status** Done · **Depends on** [USER-D9](#user-d9), [USER-E4](#user-e4), [USER-E10](#user-e10), [IPC-A2](#ipc-a2)

- **Description** Bind archive execution to the approved child image.
- **How to implement** Compare the complete legacy descriptor snapshot and entry against an immutable boot-authorized plan before creating anything. Check exact init and child grants. Test writable CPU/DMA aliases, reseal, revoked authority, cross-root use and ProcLoad. No kernel parser for client-provided binaries.
- **Acceptance criteria** Altered source, entry, extent, protection or extra row fails closed. A sealed object stays immutable. Direct calls cannot acquire a factory or debug rights. Preserve bare/lab separation, rollback and USER-C5.
- **Check** `cargo xtask test-host --case USER-G1`
- **Owner** Codex
- **Started** 2026-12-27
- **Evidence** 57b7602+dirty · Windows 11, Rust 1.100.0 · `cargo xtask test-host --case USER-G1` · 2026-12-27 PASS. First test reproduced unauthorized offset acceptance, then 3 host tests passed with exact boot plan, grants, stale factory, CPU/DMA writers, reseal and ProcLoad rollback/revoke. `cargo xtask test-host --case USER-F6` and `cargo xtask test-host --case USER-D9` passed. Q35 TCG `cargo xtask test-boot --arch x86_64 --case USER-C5` (both controls), `cargo xtask test-boot --arch x86_64 --case USER-E4` and `cargo xtask test-boot --arch x86_64 --case IPC-A2` passed under `out/runs/` at 120934Z, 120949Z, 121006Z and 121015Z. `cargo xtask ci` passed `out/evidence/CI/20261227T121042Z/job.json`. Independent guardian and review approved. No release provenance or live DMA claim. · `out/evidence/review/USER-G1.txt`

<a id="user-g2"></a>
#### USER-G2 · Reclaim closed capability lineage without losing revocation

**Priority** P0 · **Status** Done · **Depends on** [USER-E3](#user-e3), [USER-F7](#user-f7)

- **Description** Reclaim closed capability lineage without losing revocation.
- **How to implement** Retain a closed lineage node only while descendants or dependent resources need it. Account for live mappings through closed handles, pending grants and waits. Prune iteratively after the final reference. Do not recycle identities.
- **Acceptance criteria** Run at least 65,538 root → A → B close cycles in both orders with bounded metadata. Revoke a root after both children close and prove an outstanding mapping still disappears. Test siblings and generation exhaustion.
- **Check** `cargo xtask test-host --case USER-G2`
- **Blocker** None.
- **Owner** Codex
- **Started** 2026-12-27
- **Evidence** 0953e7d · Windows 11, Rust 1.100.0 · `cargo xtask test-host --case USER-G2` · 2026-12-27 PASS. Reproduced extra metadata charges, then passed 3 G2 tests including 65,538 cycles per close order, mapping teardown by unmap and either authority, sibling isolation and resource holds for simulated transfers and waits. Independent guardian and review identified a stale issuer after root promotion. The regression failed before the ticket check and passed with vacant and reused issuer pages. Both reviewers approved the fix. Host regressions passed with `cargo xtask test-host --case USER-A1`, `cargo xtask test-host --case USER-A3`, `cargo xtask test-host --case USER-E3`, `cargo xtask test-host --case USER-F7`, `cargo xtask test-host --case QA-A1` and `cargo xtask test-host --case USER-G1` including generation and ticket exhaustion. `cargo xtask ci` passed `out/evidence/CI/20261227T173413Z/job.json`. Q35 TCG `cargo xtask test-boot --arch x86_64 --case USER-C5` (2), `cargo xtask test-boot --arch x86_64 --case USER-E4` (1), `cargo xtask test-boot --arch x86_64 --case IPC-A1` (4), `cargo xtask test-boot --arch x86_64 --case IPC-A2` (1) passed, logs under `out/runs/<case>/20261227T1733*` and `20261227T1734*`. · `out/evidence/review/USER-G2.txt`

<a id="user-g7"></a>
#### USER-G7 · Reclaim queued holds during revocation

**Priority** P0 · **Status** Done · **Depends on** [USER-G2](#user-g2)

- **Description** Close the cancellation leak before adding queued IPC.
- **How to implement** Have revoke retire outstanding holds issued by the affected branch and consume holds returned from cancelled operations. Preserve unrelated holds and make late releases harmless. Keep queue storage bounded and allocation-free during teardown.
- **Acceptance criteria** Test at least 500 cancellations of waits and transfers, issuer survival, mixed-authority cancellation, stale releases after reissue, siblings and page refunds. Keep mapping invalidation before slot release.
- **Check** `cargo xtask test-host --case USER-G7`
- **Owner** Codex
- **Started** 2026-12-27
- **Evidence** 0953e7d+dirty · Windows 11, Rust 1.100.0 · `cargo xtask test-host --case USER-G7` · 2026-12-27 PASS. Reproduced one leaked metadata page on round zero. Both 500-round tests passed after retiring revoked holds, filtering late releases by ticket and draining mixed-authority cancellations. Host `cargo xtask test-host --case USER-G2`, `cargo xtask test-host --case USER-F7`, `cargo xtask test-host --case USER-E3`, `cargo xtask test-host --case USER-A3` and `cargo xtask test-host --case QA-A1` passed. Q35 TCG `cargo xtask test-boot --arch x86_64 --case USER-C5` and `cargo xtask test-boot --arch x86_64 --case IPC-A2` passed under `out/runs/` at 173820Z, 173833Z and 173842Z. `cargo xtask ci` passed `out/evidence/CI/20261227T173904Z/job.json`. Independent guardian and review approved. IPC queue adapters must drain cancelled off-branch grants. Blocker none. · `out/evidence/review/USER-G7.txt`

<a id="user-g3"></a>
#### USER-G3 · Cache CPU checks and avoid redundant address-space switches

**Priority** P0 · **Status** Done · **Depends on** [IPC-A1](#ipc-a1), [IPC-A2](#ipc-a2)

- **Description** Cache CPU checks and avoid redundant address-space switches.
- **How to implement** Validate the XSAVE layout at CPU install, migration and resume. Cache the approved profile per executing CPU. Skip CR3 reload only for the same active root with coherent invalidation. Keep independent entry, user-copy and speculation checks.
- **Acceptance criteria** Count CPUID and CR3 operations on repeated returns and actual root changes. Test incompatible CPUs, invalidations and both vendors. Keep TCG observations separate from hardware timing.
- **Check** `cargo xtask test-boot --arch x86_64 --case USER-G3`
- **Owner** Codex
- **Started** 2026-12-27
- **Evidence** 0953e7d+dirty · Windows 11, Rust 1.100.0 · `cargo xtask test-boot --arch x86_64 --case USER-G3` · 2026-12-27 PASS Q35 TCG Milan, Turin and Granite Rapids. New exact marker absent before implementation. Each final boot measured 4,096 entries, no XSAVE profile queries inside the loop, 2,048 CR3 writes and a successful same-root remap retaining the old frame. `out/runs/USER-G3/20261227T1743*/logs/serial.log`. `cargo test --locked --target-dir target/host-tests -p quartz-boot --test xstate` passed both tests including incompatible profiles and live control changes. `cargo xtask test-boot --arch x86_64 --case IPC-A1`, `cargo xtask test-boot --arch x86_64 --case IPC-A2` and `cargo xtask test-boot --arch x86_64 --case USER-C5` passed 7 boots at 174340Z–174428Z. `cargo xtask ci` passed `out/evidence/CI/20261227T174424Z/job.json`. Independent guardian and review approved BSP scope. Real migration and suspend/resume require fresh per-CPU installation and later hardware tests. Blocker none. · `out/evidence/review/USER-G3.txt`

<a id="user-g4"></a>
#### USER-G4 · Boot a restricted init outside the lab

**Priority** P0 · **Status** Done · **Depends on** [USER-G1](#user-g1), [USER-G3](#user-g3)

- **Description** Boot a restricted init outside the lab.
- **How to implement** Remove test-stage dependence from mandatory paging, SMEP/SMAP, copy recovery and init setup. Keep assertions and injected failures lab-only. Require verified RDCL immunity or reviewed KPTI before untrusted execution outside the synthetic lab. Fail closed on unknown production CPUs with a bounded reason.
- **Acceptance criteria** Prove a no-probe image runs init on a qualified virtual profile. Verify control bits before entry, default-deny grants and clean halt on missing qualification. Preserve historical bare and lab selectors with explicit expectations.
- **Check** `cargo xtask test-boot --arch x86_64 --case USER-G4`
- **Owner** Codex
- **Started** 2026-12-27
- **Evidence** 0953e7d+dirty · Windows 11, Rust 1.100.0 · `cargo xtask test-boot --arch x86_64 --case USER-G4` · 2026-12-27 PASS 4 TCG boots, bare Milan/Turin ran zero-grant init to exit 0, unknown and unqualified Intel halted before entry. No positive Intel hardware evidence. Independent guardian and review approved after exact exit marker regression. `cargo test --locked --target-dir target/host-tests -p quartz-boot --test xstate`, `cargo test --locked -p xtask --target-dir target/host-tests --lib user_g4_exact_boot_outcomes`, same boot command for USER-E8, OPS-A4, USER-F3, USER-C5, IPC-A2 and `cargo xtask ci` PASS on stable rerun. `out/runs/USER-G4/20261227T1750*`, `out/evidence/CI/20261227T175053Z/job.json`. Blocker none. · `out/evidence/review/USER-G4.txt`

<a id="user-g5"></a>
#### USER-G5 · Dispatch two independent processes from charged tables

**Priority** P0 · **Status** Done · **Depends on** [USER-G2](#user-g2), [USER-G4](#user-g4)

- **Description** Give each process a private address space, caller identity, CSpace, budget and runnable context.
- **How to implement** Replace LAB/CHILD scheduling assumptions with charged process and thread tables and a run queue. Start with one independently scheduled thread per process. Stage the launch migration under USER-G8.
- **Acceptance criteria** Two real processes run concurrently on the BSP and both make progress before either exits. Block or fault one and verify continued execution, isolated grants and cleanup. Inject allocation failures throughout construction.
- **Check** `cargo xtask test-boot --arch x86_64 --case USER-G5`
- **Owner** Codex
- **Started** 2026-12-27
- **Evidence** 0953e7d+dirty · Windows 11, Rust 1.100.0 · `cargo test --locked --target-dir target/host-tests -p quartz-core --test processes` · 2026-12-27 PAUSED. Two host regressions passed after implementing safe Registry, charged process/thread slabs, scheduler admission rollback, context isolation and stale ID rejection on reuse. `cargo test --locked --target-dir target/host-tests -p quartz-core --quiet` PASS. Registered `cargo xtask test-boot --arch x86_64 --case USER-G5` RED (unknown isolation stage, no guest run). No independent G5 review or full CI yet. No external blocker. · `out/evidence/review/USER-G5.txt`
- **Evidence** 47f620f+dirty · Windows 11, Rust 1.100.0 · `cargo xtask test-boot --arch x86_64 --case USER-G5` · 2026-12-28 PASS on Windows Q35 TCG. Two independent Ring 3 init instances, private roots and process payers. Denied foreign close, peer #UD after both yielded, survivor completed 64 yields then exited 0. Per-reap refunds and successive boot heap failures verified. `out/runs/USER-G5/20261227T231538Z-22256-7d607274/logs/serial.log`. `cargo test --locked --target-dir target/host-tests -p quartz-core --test processes`, `cargo test --locked --target-dir target/host-tests -p quartz-core --test syscalls user_g5`, same boot command for USER-G4, USER-C5, IPC-A1, IPC-A2 and `cargo xtask ci` passed (`out/evidence/CI/20261227T231637Z/job.json`). Independent guardian and review approved after borrowing caller across live registry access, testing absent syscall precedence and checking immediate per-process refund. Bare boot admits one restricted init. Legacy launcher remains for G8. · `out/evidence/review/USER-G5.txt`

- **Blocker** None.

<a id="user-g8"></a>
#### USER-G8 · Move child launches to ProcCreateEmpty and ProcLoad

**Priority** P0 · **Status** Done · **Depends on** [USER-G5](#user-g5)

- **Description** Keep the init bootstrap trusted and remove the secondary ELF parser from kernel launch.
- **How to implement** Package approved segments and an authenticated layout in the boot image. Have the user manager plan launches via 82/83 with explicitly granted sealed executable VMOs, immutable data and fresh writable data per child. Keep CodeFactory away from init. Review any wire change independently and account for every startup grant. Retain the G1 check until migration passes, then retire 16 with Unsupported and never reuse it.
- **Acceptance criteria** Migrate the legacy positive and negative boot cases, preserve their isolation evidence, reject altered images, unsealed code and overbroad grants. Verify revocation, budget rollback, private BSS and repeated launches. Confirm that the kernel parses only the bootstrap ELF.
- **Check** `cargo xtask test-boot --arch x86_64 --case USER-G8`
- **Owner** Codex
- **Started** 2026-12-28
- **Evidence** 47f620f+dirty · Windows 11, Rust 1.100.0 · `cargo xtask test-boot --arch x86_64 --case USER-G8` · 2026-12-28 PASS Windows Q35 TCG after retiring 16. 13 child reports and heartbeats including private initialized data and BSS, overbroad/altered request rejection. `out/runs/USER-G8/20261227T232352Z-56948-d44182e7/logs/serial.log`. Same boot command for USER-E8, USER-C5, USER-G5, USER-G4 passed. `cargo test --locked --target-dir target/host-tests -p quartz-core --test transactions` PASS 9 including unsealed template rejection and derived grant revocation. `cargo test --locked --target-dir target/host-tests -p xtask --test user user_g8`, `cargo test --locked --target-dir target/host-tests -p quartz-abi --test registry`, `cargo xtask ci` PASS `out/evidence/CI/20261227T232637Z/job.json`. Independent review and guardian approved. The host now pins the archive digest in the kernel. Trust in the kernel remains a separate TRUST gate. · `out/evidence/review/USER-G8.txt`
- **Blocker** None.

<a id="user-g9"></a>
#### USER-G9 · Give each thread its own guarded stack and TLS

**Priority** P0 · **Status** Done · **Depends on** [USER-G8](#user-g8)

- **Description** Support multiple independently scheduled threads in one process.
- **How to implement** Reserve private stack extents with guard pages, TLS and saved register state. Charge and unwind each resource independently. Review ThreadCreate semantics and reject overlapping or foreign contexts. Scope TLS and heap lifetimes to entry. Bound each paying budget’s share of registry slots, including suspended workers. Normal exit retires one thread. A fault stops all siblings and retires the process.
- **Acceptance criteria** Two threads in one process survive repeated preemption with independent TLS and register contents. Exercise guard faults, slot reuse, partial allocation failure and reclaim.
- **Check** `cargo xtask test-boot --arch x86_64 --case USER-G9`
- **Owner** Codex
- **Started** 2026-12-28
- **Evidence** b16b062+dirty · Windows 11, Rust 1.100.0 · `cargo xtask test-boot --arch x86_64 --case USER-G9` · 2026-12-28 PASS QEMU TCG out/runs/20261228T063238Z-61376-2c11959f and cargo xtask ci out/evidence/CI/20261228T063315Z/job.json. PASS cargo test --locked --target-dir target/host-tests -p quartz-core --test processes, cargo test --locked --target-dir target/host-tests -p quartz-core --test transactions user_g9 and cargo test --locked --target-dir target/host-tests -p orion-rt --doc. Four slots per paying budget maximum, worker exit preserves siblings, faults retire the whole process. Independent review and guardian approved. · `out/evidence/review/USER-G9.txt`
- **Blocker** None.

<a id="user-g10"></a>
#### USER-G10 · Replace dispatcher pass limits with budget enforcement

**Priority** P0 · **Status** Done · **Depends on** [USER-G9](#user-g9)

- **Description** Complete multi-process scheduling and remove the 192/64 script ceilings from real execution.
- **How to implement** Remove the old lab-only Kernel::dispatch and its 192/64 pass limits. Route ProcCreateEmpty, ProcLoad and supervised starts through the same registry and scheduling loop as bare init. Keep zero ambient authority. Enforce refillable CPU quotas and resource limits across blocking, cancellation, faults and teardown.
- **Acceptance criteria** Re-run the full 13-child isolation suite through the production dispatcher, with no test-only alternate scheduler. Three processes and two threads in one process make independent progress past both script limits. Block one, stop another and fault a third without stale authority, register leakage or leaked budget.
- **Check** `cargo xtask test-boot --arch x86_64 --case USER-G10`
- **Owner** Codex
- **Started** 2026-12-28
- **Evidence** b16b062+dirty (captured in 6d4ba66) · Windows 11, Rust 1.100.0 · `cargo xtask test-boot --arch x86_64 --case USER-G10` · 2026-12-28 PASS Q35 TCG out/runs/20261228T064214Z-35984-52826bb9 and cargo xtask ci out/evidence/CI/20261228T064328Z/job.json. PASS cargo test --locked --target-dir target/host-tests -p quartz-core --test processes user_g10 (2). Same boot command also passed USER-G4/G5/G8/G9, USER-C5 and IPC-A1/A2. Both independent reviewers approved. G10 combines three-process progress and a separate full 13-child run through one scheduler. The host test blocks, stops and faults distinct participants together, checks stale identities, survivor registers, service charges and reclamation. · `out/evidence/review/USER-G10.txt`
- **Blocker** None. The follow-up below supersedes the original synchronous behavior.
- **Evidence** 6d4ba66+dirty · Windows 11, Rust 1.100.0 · `cargo xtask test-boot --arch x86_64 --case USER-G10` · 2026-12-28 PASS both Q35 TCG variants out/evidence/USER-G10/20261228T114452Z-10828-7874838a and 20261228T114506Z-10828-8a759346. ThreadStart returns on admission, local handles and VMO rights checked, early SELF_WAIT close safe, spinning child preempted and stopped, invalid stack rejected, parent survives both 13-child runs. PASS cargo test --locked --target-dir target/host-tests -p quartz-core --test transactions user_g10 and cargo xtask ci out/evidence/CI/20261228T114625Z/job.json (rerun after edits during repro). USER-E8 and USER-G4 all four boots each passed. Both independent reviewers approved the corrected error path. · `out/evidence/review/USER-G10.txt`

<a id="user-g6"></a>
#### USER-G6 · Index mappings, aliases and caller-local handles

**Priority** P0 · **Status** Done · **Depends on** [USER-G2](#user-g2)

- **Pre-M4 capacity gate** Replace eight global BSP slots, the four-per-payer ceiling and the 16 MiB user mapping window with charged, configurable limits. Demonstrate simultaneous driver and service admission while preserving a recovery reserve, cross-payer isolation and runtime guards. Verify larger user mappings against page-table and rollback tests.
- **Description** Index mappings, aliases and caller-local handles.
- **How to implement** Before M4 index aliases by physical frame and mappings by address range, index handle pages per caller and bound time spent with interrupts masked. Pack small objects and aligned extended state into precharged slabs. Measure actual occupancy and fragmentation separately from quota charges. Scale the 4 MiB arena and single-allocation ceiling through charged frame-backed chunks. Keep invalidation fail-closed.
- **Revocation** Replace collect_lineage and per-issuer region scans with exact counts for both original mapping issuers and targeted pruning. Account for unmap failure, construction rollback, cross-authority revoke and process exit. Verify one revoke with 8,000 unrelated pinned mappings by counting visited nodes and mappings and measuring interrupt-off time. Avoid scanning all handles or mappings for unrelated issuers.
- **Acceptance criteria** Measure work counts for 8, 64 and 256 MiB, plus lookup with 60,000 unrelated handles. Check cancellation, quota rollback, DMA exclusion, cross-root revoke and bounded scheduler latency. Verify heap limits using actual accounting.
- **Check** `cargo xtask test-host --case USER-G6`
- **Owner** Codex
- **Started** 2026-12-28
- **Checkpoint 2026-12-28** In progress on 6d4ba66+dirty, Windows 11, Rust 1.100.0. Caller-local handle directory, packed charged indexes for aliases, exact regions and original issuers, targeted retirement, packed thread/XSAVE storage, cross-word arena allocation, 32 BSP slots with recovery reservation and 0x03000000..0x40000000 mapping window implemented in the working tree. Capacity tests use synthetic payers. No M4 drivers have been started.
- **Evidence** PASS `cargo xtask test-host --case USER-G6` (6 tests including recovery and fragmentation). PASS `cargo test --locked --target-dir target/host-tests -p quartz-core --release --lib user_g6_ -- --nocapture` (4 tests, `out/evidence/review/USER-G6-counts.txt`). For 8, 64 and 256 MiB, 268306, 2785011 and 12843771 alias comparisons respectively. 13 handle comparisons beside 60000 foreign handles. One revoke beside 8000 unrelated pins used 117 region comparisons and 3864 directory walks.
- **Guest evidence** PASS `cargo xtask test-boot --arch x86_64 --case USER-G5` before the final recovery-slot edit, Q35 TCG `out/evidence/USER-G5/20261228T120031Z-65228-e0ad3a34` and `out/evidence/USER-G5/20261228T120048Z-65228-84e6a961`. Scale variant checked 8000 unrelated mappings, removal under quota pressure and full refund. Sample 2077167 ns interrupt-off revoke, 1634 arena pages in use, 1652 table charges, largest free run 12702 pages. One cold sample cannot establish a scheduler latency bound.
- **Completed follow-up** Upper-window and overflow syscall tests, quota and peer progress, packed readback, work bounds, documentation and panic inventory reviewed.
- **Verification scope** Synthetic payers and Q35 TCG. Multi-core and actual device behavior remain outside this gate.
- **Review follow-up** Resumed on 4d6511a. Both reviewers flagged a one-page handle directory that could not serve 32 independent owners. The new 32 × 128 simultaneous grant test reproduced Quota. The BSP now precharges whole directory pages per owner and rejects each 129th grant without reducing another owner's capacity. Init occupies its payer's dedicated recovery slot. Both reviewers approved the correction for the single-core synthetic profile.
- **Evidence** 4d6511a+dirty · Windows 11, Rust 1.100.0 · PASS `cargo test --locked --target-dir target/host-tests -p quartz-core --no-fail-fast` and `cargo test --locked --target-dir target/host-tests -p xtask --test panic_sites` after reviewing the inventory. PASS `cargo xtask test-boot --arch x86_64 --case USER-G5`, Q35 TCG, `out/evidence/USER-G5/20261228T194449Z-13672-e4c30884` and `out/evidence/USER-G5/20261228T194504Z-13672-4053e167`. All 129 pages read back. Cold revoke 1930352 ns, maximum of eight warm samples 246201 ns. Peer selected immediately after delayed service in the scheduler model. The bounds are on work and dispatch order. No physical real-time guarantee.
- **Blocker** None.
- **Evidence** 4d6511a+dirty · Windows 11, Rust 1.100.0 · `cargo xtask test-host --case USER-G6` · 2026-12-28 PASS 9 tests. PASS cargo xtask test-host --case <ID> for USER-D5, USER-E9, USER-F5. PASS cargo xtask test-boot --arch x86_64 --case <ID> for USER-G5, USER-G9, USER-G10, USER-G4, USER-E8, USER-F10, USER-G3, IPC-A1, IPC-A2, MEM-C2, MEM-C4. Per-case records under out/evidence/<ID>/20261228T194449Z through 194915Z. Removed host std prints after the first layering failure. Retained work assertions and added exact page and walk bounds. PASS cargo xtask layering and cargo xtask ci out/evidence/CI/20261228T194900Z/job.json. Independent core and ABI/unsafe reviewers approved after the 32-owner directory fix. The time samples do not establish physical deadlines. · `out/evidence/review/USER-G6.txt`

<a id="ipc"></a>
## Epic IPC · Scheduling, IPC and service recovery

The IPC subsystem is named `stardust-ipc`. Retain the IPC card IDs and ABI operation names.

**Target** M3 · [Plan · Memory IPC and scheduling invariants](plan.md#memory-ipc-and-scheduling-invariants) · [Blueprint lines 1865–1933](main-blueprint.md#L1865-L1933) · [Index](#epic-index)

<a id="ipc-a"></a>
### IPC-A · Enabler · Schedule bounded work

Blocking and preemption preserve process state and service availability. Before IPC-A1, review the CPU transition policy, register assignments, timer freshness and accounting rules below. Keep one reference scheduler and a shared set of failure tests for every optimization. **Work area** `kernel/core/src/sched/`, `kernel/hal/x86_64/`

<a id="ipc-a1"></a>
#### IPC-A1 · Save complete thread state

**Priority** P0 · **Status** Done · **Depends on** [USER-C5](#user-c5), [USER-E8](#user-e8), [USER-E10](#user-e10)

- **Description** Avoid cross-task register and vector leakage.
- **Additional acceptance** Require AMD and Intel fixtures, per-CPU feature compatibility on migration, and x87/SSE/AVX zeroing and restore before enabling user or guest SIMD. For x86 use CPUID-sized, aligned XSAVE storage and validated XCR0 masks. Budget AVX-512 and AMX state before enabling them or keep those features disabled. Review CET shadow stacks and extended state with loader/toolchain compatibility before enabling either. Exercise missing-feature fallback.
- **How to implement** Add per-thread integer, TLS and FP/vector storage with validated CPU masks. Save before switching address spaces and restore or initialize every enabled register class.
- **Acceptance criteria** Two alternating tasks preserve distinct patterns across thousands of interrupts. A new task sees no previous values.
- **Check** `cargo xtask test-boot --arch x86_64 --case IPC-A1`
- **Owner** Codex
- **Started** 2026-12-22
- **Evidence** 097762b+dirty · Windows 11, Rust 1.100.0 · `cargo xtask test-boot --arch x86_64 --case IPC-A1` · 2026-12-22, 097762b+dirty (subsequently captured in 579cf20), Q35 TCG. Initial selector failed with unknown isolation stage, host fixture with missing Layout. Two independent reviewers found fresh TLS/stack reuse in the probe. Strengthened checks failed before remapping at 20261222T091846Z-44096-76caaaea. Both reviewers passed the corrected gate. Four passing records under `out/evidence/IPC-A1/` with build f6921fc07e132e5d. Milan 20261222T091925Z-13788-1bc9798f, Turin 20261222T091937Z-13788-74329586 and Granite Rapids 20261222T091947Z-13788-3158807d each alternated roots across 4,096 software interrupts. 20261222T091955Z-13788-7766ca26 trapped #NM without XSAVE. `cargo test --locked -p quartz-boot --target-dir target/host-tests --test xstate`, all five AGENTS.md guest Clippy profiles, locked workspace Clippy, `cargo xtask layering` and `cargo xtask ci` passed (`out/evidence/CI/20261222T092023Z/job.json`). `cargo xtask test-boot --arch x86_64 --case <ID>` also passed USER-E8, USER-C5, USER-F10 before the test-only probe correction. No hardware or SMP qualification. · `out/evidence/review/IPC-A1.txt`

<a id="ipc-a2"></a>
#### IPC-A2 · Preempt on timer expiry

**Priority** P0 · **Status** Done · **Depends on** [IPC-A1](#ipc-a1)

- **Description** Keep runnable tasks progressing.
- **ABI** Implement ThreadYield (87). Negotiate ThreadCreate words five and six as guarded stack top and private TLS before scheduling multiple threads per process. Retain v0 zero defaults. Validate ownership, alignment, guards, overlap, per-thread charges and teardown. Specify ThreadSetPriority (68) with a versioned weight, priority and affinity record constrained by authority and online CPU compatibility.
- **Additional acceptance** Charge elapsed CPU time against refilling limits and constrain priority changes by capability. Preserve an extension point for fair sharing and heterogeneous CPUs.
- **How to implement** Implement ready, running, blocked and dying transitions with fixed-priority FIFO queues, round robin within a band and an idle path. Charge each slice. Reserve fixed-priority bands for admitted input, audio and display work. Cap each reservation and guarantee ordinary work a bounded opportunity to run. Make accounting hooks common to preemption, blocking, voluntary yield and direct handoff.
- **Acceptance criteria** A spinning peer cannot freeze equal-priority workers. A blocked thread consumes no slices and a stopped one never requeues.
- **Interrupt limit** Mask or acknowledge, signal and defer service work. In checked builds measure handler duration and test a synthetic overrun with a bounded report. Charge deferred work. Treat interactive and background labels as hints within authorized limits. Test forged priority escalation.
- **Check** `cargo xtask test-boot --arch x86_64 --case IPC-A2`
- **Owner** Codex
- **Started** 2026-12-22
- **Evidence** 57b7602+dirty · Windows 11, Rust 1.100.0 · `cargo xtask test-boot --arch x86_64 --case IPC-A2` · 2026-12-27 Q35 TCG. Initial unknown-stage selector and missing host scheduler failed. First boot halted on interrupt RF. Normalized captured RF, TF, AC and ID only, validated spurious IRQ returns, charged deferred service before a switch. Independent scheduler and boundary reviewers approved. `cargo test --locked -p quartz-core --target-dir target/host-tests --test scheduler` passed 3/3 and `cargo test --locked -p xtask --test return_flags --target-dir target/host-tests` passed. `out/evidence/IPC-A2/20261227T120043Z-22636-3bb15dd0` passed 32 timer preemptions, two workers, voluntary yield, spurious retry, blocking, stop, idle and watchdog. `cargo xtask test-boot --arch x86_64 --case USER-C5` passed both profiles 120056Z-49976-3fc5b8a0 and 120103Z-49976-b1fbbbfc. USER-E4 explicit context and negative pairs passed 120112Z-65236-3028321b. Earlier same-day USER-E8 4/4, IPC-A1 4/4, BOOT-C4 2/2. `cargo xtask ci` passed `out/evidence/CI/20261227T120134Z/job.json`. Existing child construction remains single-threaded and parks the parent. Priority 68 is specified only. No hardware timing claim. · `out/evidence/review/IPC-A2.txt`

<a id="ipc-a3"></a>
#### IPC-A3 · Deliver time and events

**Priority** P0 · **Status** Done · **Depends on** [IPC-A2](#ipc-a2), [USER-G7](#user-g7)

- **Scheduler follow-up** Idle with interrupts enabled when every participant waits, including no timed deadline. Close the check-to-sleep race. Test an interrupt just before halt, an early stale timer from the preceding syscall, a genuine expiry and a late expiry across refill. Recheck the active absolute deadline and rearm any remaining interval without charging a fresh slice. Exercise Intel and AMD feature and timer profiles.
- **Description** Support deadlines without polling. Specify clock-page freshness and a bounded fallback. Review revocable direct counter access for trusted audio only, including migration and restoration of TSD. Keep the default denial. Include VM signals alongside messages, IRQs, timers and client exit in the wait design.
- **Additional acceptance** Coalesce repeated notifications. Wait with a deadline, recheck authoritative state on every wake and recover after a lost signal.
- **How to implement** Implement ClockRead, read-only sequence-counter time page, timer queue and EventCreate, EventSignal, EventWait. Serialize registration and signal consumption.
- **Acceptance criteria** Expired waits return once. Signal-before-wait is preserved. Reader retries on a torn time-page sample. State a maximum publication interval, bound retries and use ClockRead for fresh time or stalled updates. If approved, a non-delegable counter grant may clear TSD only for its holder. Test alternating trusted and untrusted threads, revocation before the next return to user mode, CPU migration, discontinuity after suspend and denial of RDTSC and RDTSCP to other tasks.
- **ABI review before implementation** Specify a reusable, capability-owned wait set for WaitMany (70), WaitSetCreate (85) and WaitSetControl (86). Charge registrations. Return bounded batches of user keys, registration generations and readiness flags. Define attach, rearm, remove, deadlines, overflow and fair draining before activation. Test signal during registration, revoke during dequeue, key reuse, short output, saturation and peer death. Keys carry no authority.
- **Check** `cargo xtask test-boot --arch x86_64 --case IPC-A3`
- **Owner** Codex
- **Started** 2026-12-28
- **Blocker** None.
- **Evidence** d0e42a1+dirty · Windows 11, Rust 1.100.0 · `cargo xtask test-boot --arch x86_64 --case IPC-A3` · 2026-12-29 verified d0e42a1 with a stronger validation-order test. PASS Q35 TCG AMD Turin out/evidence/IPC-A3/20261228T200235Z-30344-2e239029 and Intel Granite Rapids 20261228T200250Z-30344-e6eacd3c. Before implementation the new case failed with unknown isolation stage. Both reviewers approved after fixes for deferred CPU debits, expiry before entry, clock fallback, control validation and teardown under pressure. PASS cargo test --locked --target-dir target/host-tests -p quartz-core --test syscalls ipc_a3_ and cargo xtask ci out/evidence/CI/20261228T200436Z/job.json. PASS cargo xtask test-boot --arch x86_64 --case <ID> for IPC-A2, USER-G10, USER-G4 and USER-E8. No user counter grant. SMP migration and resume are future platform work. · `out/evidence/review/IPC-A3.txt`

<a id="ipc-b"></a>
### IPC-B · Enabler · Transfer messages and capabilities atomically

A server can answer one client without borrowing unrelated authority. **Work area** `kernel/core/src/ipc/`, `lib/ipc/`

<a id="ipc-b1"></a>
#### IPC-B1 · Implement synchronous rendezvous

**Priority** P0 · **Status** Done · **Depends on** [IPC-A3](#ipc-a3), [USER-G10](#user-g10), [USER-G6](#user-g6)

- **Review requirement** Benchmark basic IPC after removing redundant CPUID and same-root CR3 reloads. Keep the existing predictor protection pending separate review.

- **Description** Deliver small control messages with trustworthy sender identity.
- **Regression requirements** Before closing, run USER-G10 and IPC-A3 at least 50 times each. Retain every result, identify failed checks and collect bounded guest thread and timer diagnostics on hangs. Test that a bad format or oversized send fails only its sender, independent medium senders can queue, and ReplyRecv exposes which half failed. Exercise close, recycle, revoke, death, expiry and forged badges on the host. Refresh local CI including OPS-A5.
- **ABI** Keep the short path register-only. Negotiate a bounded medium payload up to 1024 bytes in a versioned IPC page, independent of the transfer count. Snapshot declared bytes once, validate offsets and receiver capacity before commit, clear unused outputs and test alias, truncation and stale-tail cases. Keep large payloads in shared VMOs.
- **Additional acceptance** Resolve the [register proposal](docs/decisions/abi-v0.md#m3-proposal-pending-abi-review) before implementation. Cover R8/R9 badge and reply, a register deadline without a page, bounded snapshots of only used descriptor bytes in a negotiated format, and IpcReplyRecv (81). Test timeout after reply commit, no duplicate delivery, error clearing and the original v0 decoder.
- **Additional acceptance** Benchmark with realistic delayed work as well as immediate replies. Alternate run order, measure both warm and cold runs and report tail latency.
- **Additional acceptance** Support one wait for messages and IRQ notifications. Test simultaneous delivery without losing either event and bounded cross-address-space copies.
- **How to implement** Bind endpoint creation, call, receive and reply to rights. Copy four words and a kernel badge. Bind a one-shot reply ID to the specific caller and transaction.
- **Acceptance criteria** Round-trip four distinct nonzero payloads with a distinct badge in R8 and one-use handle in R9. Check all six outputs across preemption, retry, failure and the runtime veneer. No IPC page access on the short path. A forged badge, wrong recipient or duplicate reply fails. Verify two kernel entries per steady-state call and combined reply/receive, excluding setup and interrupts.
- **Prerequisite** Move the portable dispatcher and scheduling decisions into quartz-core before rendezvous, with host fake-machine tests. Isolate lab probes in a separate module. Keep register entry, timer programming and hardware state in the HAL.
- **Check** `cargo xtask test-boot --arch x86_64 --case IPC-B1`
- **Owner** Codex
- **Started** 2026-12-29
- **Checkpoint** 2026-12-29, 3622ad4+dirty, Windows 11, Rust 1.100.0, Q35 TCG. Portable dispatcher, charged per-thread snapshots, sender-only format errors, active-root restoration, one-use replies, committed reply status, event and endpoint readiness, IRQ and guest probes implemented. No B2 work yet.
- **Benchmark evidence** `cargo xtask test-boot --arch x86_64 --case IPC-B1` passed both orders, `out/runs/IPC-B1/20261229T200731Z-9036-e219166d` and `20261229T200747Z-9036-b8ebffdb`. The old 70 count included two setup calls after the final reply. The probe now checks 34 alternating pairs, exactly 68 entries. Samples span trap observation to client redispatch before its return switch. Cold means first in each batch. TCG does not establish hardware latency.
- **Regression evidence** `cargo test --locked --target-dir target/host-tests -p quartz-core --lib --test ipc --test syscalls --test scheduler ipc_b1` passed 12 tests, then `cargo test --locked --target-dir target/host-tests -p quartz-core --test ipc` passed all 10 IPC tests including the added expiry debit, post-idle, stack and revoke-under-pressure tests. Layering passed. Both independent reviewers approved the revised ABI, core and boundary. Recheck the follow-up fixture changes before closure.
- **Diagnosis** `cargo xtask test-boot --arch x86_64 --case USER-G10` initially passed 44/50. In `out/runs/USER-G10/20261229T124449Z-7716-29f363f6`, 672/785 child selections expired before entry. Start the user quantum after switch and clock publication, retaining the original quota, period, wake ceiling and setup charge. The parent now parks across refill windows before stopping the spinner. Preserve per-operation lab denial samples alongside the trace ring. Reserve one wait registration per BSP payer with 32 shared extras.
- **Stress evidence** Final builds only, both variants per invocation. USER-G10 3333987bafe1d1de passed 52/55. Three host QMP screendump timeouts after [QZ:USER] remain failures (201018Z-39948-0156a5fb, 201020Z-53032-dc268885, 201020Z-64212-582b0d27). No final guest stalls. IPC-A3 0a5c633e943042f5 passed 53/53. Earlier 200731Z-57244-213e46d9 hit idle=false when a 10 ms wait missed the next quota window. The fixture now spans five windows, checks real idle and early IRQ, and uses elapsed time for the IRR probe. A2 only counts hardware IRQs. See `out/evidence/review/IPC-B1-stress.csv` and per-run record.json, including mixed builds separately. Both reviewers approved final fixture and host additions.
- **Affected regressions** `cargo xtask test-boot --arch x86_64 --case <ID>` passed IPC-B1 (201355Z-55436-c0f59c92 and 201509Z-55436-0736aed2), IPC-A2, OPS-A5, USER-G4, USER-E8 and USER-G9 under `out/evidence/<ID>/20261229T20*`. `cargo xtask test-host --case <ID>` passed USER-F5, USER-E9, USER-D5 and USER-G6.
- **Blocker** None. Loaded QMP failures remain recorded separately from guest results.
- **Evidence** 3622ad4+dirty · Windows 11, Rust 1.100.0 · `cargo xtask test-boot --arch x86_64 --case IPC-B1` · PASS on Q35 TCG, 34 paired calls, 68 entries, both test orders. PASS cargo xtask ci out/evidence/CI/20261229T201853Z/job.json. Independent read-only reviews by guardian (ABI and boundary) and review (core and scheduler) approved, including follow-up IRQ, deadline and accounting fixes. See out/evidence/review/IPC-B1-stress.csv for all final series outcomes, including three failed QMP captures after guest completion. No hardware latency claim. · `out/evidence/review/IPC-B1.txt`

<a id="ipc-b2"></a>
#### IPC-B2 · Commit grants with delivery

**Priority** P0 · **Status** Done · **Depends on** [IPC-B1](#ipc-b1)

- **Description** Remove cap duplication and partial transfer races.
- **ABI** Implement ObjectQuery (84) for a live caller-local handle. Return stable wire kind, effective rights and permitted extent with no kernel identifiers or addresses. Test denied fields and stale or revoked handles. Budget internals require separate authority.
- **Additional acceptance** Validate first and use a single commit or rollback path. Inject failure after every reservation.
- **How to implement** Extend the construction-only grant path to CapGrant and IPC. Snapshot up to two descriptors, reserve consenting slots, reject duplicate sources, revalidate and commit moves atomically. Require GRANT.
- **Acceptance criteria** A full receiver or revoked source rolls back both moves. Committed handles resolve only in the receiver.
- **Check** `cargo xtask test-boot --arch x86_64 --case IPC-B2`
- **Owner** Codex
- **Started** 2026-12-29
- **Blocker** None. The guest now closes the client handle before auditing endpoint reclamation.
- **Evidence** 9078e4e+dirty · Windows 11, Rust 1.100.0 · `cargo xtask test-boot --arch x86_64 --case IPC-B2` · 2026-12-30 PASS Q35 TCG out/runs/IPC-B2/20261230T105433Z-63584-50132b0f, endpoint move, duplicate rejection, stale generation, peer exit, query and revocation. PASS cargo test --locked --target-dir target/host-tests -p quartz-core --test ipc (15 including paired reservation and copy rollback, reply retry, hidden fault token and queued VMO sealing). Same boot command passed IPC-B1, USER-G10 and IPC-A3, two variants each under out/runs/<ID>/20261230T105*. PASS cargo xtask ci out/evidence/CI/20261230T105708Z/job.json. Independent review and guardian approved core and ABI including follow-ups. · `out/evidence/review/IPC-B2.txt`

<a id="ipc-b3"></a>
#### IPC-B3 · Unwind cancelled requests

**Priority** P0 · **Status** Done · **Depends on** [IPC-B2](#ipc-b2)

- **Description** Handle timeout or peer death at each delivery state.
- **Additional acceptance** Notify the server exactly once when its last client disappears, including transfer, revocation and peer death.
- **How to implement** Separate pending, delivered, completed and cancelled states. Wake blocked peers, remove queue links and track request IDs for uncertain mutations. Reject late replies.
- **Acceptance criteria** Kill either side before and after commit. One terminal result occurs, with no replay or lost authority.
- **Check** `cargo xtask test-boot --arch x86_64 --case IPC-B3`
- **Owner** Codex
- **Started** 2026-12-30
- **Blocker** None. The survivor owns endpoint storage in these BSP fixtures. Service-side durable deduplication remains BUS-A1.
- **Evidence** 9078e4e+dirty · Windows 11, Rust 1.100.0 · `cargo xtask test-boot --arch x86_64 --case IPC-B3` · 2026-12-30 PASS Q35 TCG out/runs/IPC-B3/20261230T110132Z-35664-e25aec5d, 20261230T110151Z-35664-0a9a72cf and 20261230T110159Z-35664-5495dc2e. Lost acknowledgement and status query, stale reply, last-client edge and receiver death before/after delivery. First host runs reproduced repeated notifications and overwritten cancellation. PASS cargo test --locked --target-dir target/host-tests -p quartz-core --test ipc (22 including surviving receiver after revocation, worker exit, pending and committed moves). PASS cargo test --locked --target-dir target/host-tests -p orion-rt ipc_b3. PASS same boot command for IPC-B2, IPC-B1, IPC-A3 under out/runs/<ID>/20261230T1102*. Host and guest clippy, cargo xtask layering and cases passed. Both independent reviewers approved including follow-up tests. · `out/evidence/review/IPC-B3.txt`

<a id="ipc-b4"></a>
#### IPC-B4 · Bound priority inheritance

**Priority** P0 · **Status** Done · **Depends on** [IPC-B3](#ipc-b3)

- **Description** Prevent a slow callee from starving a foreground caller. Reserve bounded server time for completion or cancellation on donor exhaustion. Debit a separately replenished, non-lendable server reserve. Admit no new work from that reserve. Exhaust a malicious caller mid-chain, including at commit, verify one terminal result and bound disruption to a second client. Test reserve depletion and recovery without unbounded overdraft.
- **How to implement** Donate priority on blocking calls, charge the donor budget and cap traversal depth. Detect cycles and undo donations on every terminal path.
- **Acceptance criteria** A three-task inversion fixture meets its bound. Cyclic calls return an error and timeout restores priorities.
- **Check** `cargo xtask test-boot --arch x86_64 --case IPC-B4`
- **Owner** Codex
- **Started** 2026-12-30
- **Evidence** 9078e4e+dirty · Windows 11, Rust 1.100.0, Q35 TCG · `cargo xtask test-boot --arch x86_64 --case IPC-B4` PASS variant 46 in `out/runs/IPC-B4/20261230T110933Z-60336-19531ba4`. Three roles, actual boosted selection, rejected back-call and display yields. Initial four focused tests passed. New reviewer regression tests added before pausing. `cargo test --locked --target-dir target/host-tests -p quartz-core --test ipc ipc_b4` FAIL 4/8, exit 101, `out/evidence/review/IPC-B4-host.txt`. Formatting completed.
- **Earlier regression** `cargo xtask test-boot --arch x86_64 --case IPC-B1` FAIL on B4, `out/runs/IPC-B1/20261230T111000Z-10068-6f18c884/logs/serial.log`, owner 0 exit 11 during ReplyReceive. Inspect exact returned status and whether donor exhaustion trips the post-reply Quota path. Preserve the 34-pair, 68-entry check, no replay after reply commit and no new work paid from reserve. Regression sequence stopped at B1.
- **Initial findings** Independent reviewers review and guardian withheld B4 approval. Resolve all four red tests. Boost a sole eligible receiver while the call is pending. Bind priority to the actual admitted payer so ordinary donations cannot fund Input priority, including through an intermediary. Recompute definite queued edges when recipients close, transfer, revoke or exit and break newly exposed cycles deterministically. Protect a separately replenished completion allowance within the admitted budget even after ordinary depletion. Charge the correct reserve and ancestors when a donor expires between finish and reply service.
- **Corrections · 2026-12-31** Rebuild pending and delivered dependencies on each pick, check single-reader cycles, bound depth and fund service at the donor's admitted band. Only accepted edges propagate funding. Charge separate non-lendable completion time inside the admitted ceiling, bind it to the selected transaction and account across deferred wakes. Both independent reviewers approved the code after these fixes. All 36 IPC host tests passed. The allocation inventory mistook a method named reserve for a collection allocation. Renamed it completion_slice. The reviewed panic inventory additions are host tests only.
- **Guest diagnosis** IPC-B1 20261230T235351Z-71108-31498978 reported Stale before reply commit. 20261230T235653Z-52052-26a37e46 double-faulted at Registry::insert+0x75 in a stack write. The BSP stack is now 512 KiB with the original guard and an explicit linker assertion. Cold TCG translation also exhausted donated time during the cycle and grant fixtures (B4 20261231T000127Z-57960-df1da70b, B2 20261231T000414Z-73192-1adf49a4). B1 uses 2 s windows for 34 pairs, B2–B4 ordering tests use 200 ms, all at the same admission fractions. B4 scenario 47 deliberately exhausts time on the regular 20 ms period and checks Quota, stale reply and PeerGone. See docs/decisions/abi-v0.md.
- **Evidence** 4f39aca+dirty · Windows 11, Rust 1.100.0 · `cargo xtask test-boot --arch x86_64 --case IPC-B4` · 2026-12-31 PASS Q35 TCG out/runs/IPC-B4/20261231T000538Z-70100-c91e5864 and 20261231T000546Z-70100-b60cb8bf (three-party inheritance and cycle rejection, separate reserve exhaustion and stale reply). PASS cargo test --locked --target-dir target/host-tests -p quartz-core --test ipc (36), full quartz-core and cargo xtask ci out/evidence/CI/20261231T000516Z/job.json (17/17). Both reviewers approved the timing, graph, guarded stack and quota fixes, guardian also reviewed final window adjustment. Final same-command guest regressions under out/runs/<ID>/20261231T000* passed IPC-B1 (both 34-pair orders), B2, B3, A3 and USER-G10. · `out/evidence/review/IPC-B4.txt`
- **Blocker** None. Earlier failures are retained above.

<a id="ipc-b5"></a>
#### IPC-B5 · Measure and validate direct server handoff

**Priority** P0 · **Status** Done · **Depends on** [IPC-B4](#ipc-b4)

- **Description** Measure and validate direct server handoff. Compare separate event signal and wait with an atomic combined prototype at the empty-ring transition. Check no lost wakes. Evaluate eager XSAVEOPT or XSAVEC only with CPU qualification and isolation proofs. Never expose lazy vector state. Keep entry barriers and conservative exit fallback until vendor review.
- **How to implement** Compare the reference scheduler with a direct switch after IPC-B4. Check rights, priority, affinity, cancellation, donation, quotas and revocation. Fall back on ambiguity. Compare current barriers with a candidate that issues IBPB at changes of mutually untrusted protection domains. Preserve kernel-entry protection independently. Require vendor-specific review of eIBRS, BHI, return prediction, SMT and microcode before reducing IBPB. Retain conservative fallback on unknown features. Benchmark same-domain, cross-domain, interrupted and nested calls with identical rights checks.
- **Acceptance criteria** Differential traces match. Simulate expired quotas, higher priority ready tasks, cancellation and endpoint revocation at each handoff boundary. Record p50/p95/p99, switch count, barrier count, payload length, clock source, warm-up and alternating test order. TCG validates behavior only. Under 2,000 cycles on a 5900X is an unverified warm call/reply target. Record CPU, microcode, enabled protections and measured costs separately.
- **VM readiness** Record trust-domain boundaries and the cost of predictor barriers with the XSAVE policy. Document how future host and guest transitions will be covered. Never infer coverage from TCG latency.
- **Driver gate** Publish the baseline and regression thresholds before M4. Measure the complete user-visible round trip separately from B1's trap-to-redispatch interval. Include idle wakeups, CPU time per request and a saturated batch. Keep whole-core polling disabled by default. Investigate regressions before increasing driver load.
- **Check** `cargo xtask test-boot --arch x86_64 --case IPC-B5`
- **Owner** Codex
- **Started** 2026-12-31
- **Evidence** 4d9f27b+dirty · Windows 11, Rust 1.100.0 · `cargo xtask test-boot --arch x86_64 --case IPC-B5` · 2026-12-31 PASS Q35 TCG both orders `out/runs/IPC-B5/20261231T095343Z-73012-3760e79e` and `20261231T095401Z-73012-16a610a1` confirmed 256 switches, 385 pairs and 256/0 direct selections. Repeated 095624Z and 095642Z plus the same command for IPC-B1–B4, IPC-A3 and USER-G10 passed all 14 scenarios. `cargo test --locked --target-dir target/host-tests -p quartz-core --test ipc ipc_b5 -- --nocapture --test-threads=1` 6 passed (`out/evidence/review/IPC-B5-host.txt`), `cargo test --locked --target-dir target/host-tests -p xtask --lib ipc_b5 --quiet` 1 passed. `cargo xtask ci` passed `out/evidence/CI/20261231T095911Z/job.json`. Independent review and guardian approved after fixing initial switch count, reply-side fallback and domain accounting. [Baseline](docs/decisions/ipc-handoff.md) includes thresholds and host signal/wait prototype. Mask zero, physical cycle target unverified, no barrier or vector policy changes. · `out/evidence/review/IPC-B5.txt`
- **Blocker** None.

<a id="ipc-c"></a>
### IPC-C · Story · Share a buffer and withdraw it

A client can revoke a running server’s data access and reconnect after a crash. **Work area** `kernel/core/src/wait/`, `lib/ipc/`, `tests/qemu/isolation/`

<a id="ipc-c1"></a>
#### IPC-C1 · Park and wake on shared words

**Priority** P0 · **Status** Done · **Depends on** [IPC-B3](#ipc-b3)

- **Description** Implement FutexWait and FutexWake across different virtual addresses. Reserve a zero-required owner field for future validated lock-owner donation. Reject unknown flags and nonzero owners until negotiated.
- **How to implement** Key queues by VMO generation and aligned offset. Compare and register atomically. Cancel on unmap or death and let callers retry spurious wakes.
- **Acceptance criteria** Different aliases wake the same waiter. A changed value prevents sleeping. Unmap races finish without lost wakes.
- **Check** `cargo xtask test-boot --arch x86_64 --case IPC-C1`
- **Owner** Codex
- **Started** 2026-12-31
- **Evidence** 4d9f27b+dirty · Windows 11, Rust 1.100.0 · `cargo xtask test-boot --arch x86_64 --case IPC-C1` · 2026-12-31 PASS Q35 TCG `out/runs/IPC-C1/20261231T100559Z-12708-81026bb8/logs/serial.log` verified cross-address wake, compare, read-only denial, deadline and peer exit. Same command for IPC-B3, IPC-A3 and IPC-B5 passed 7 regression boots. `cargo test --locked --target-dir target/host-tests -p quartz-core --test ipc --quiet` passed 46 including 4 new C1 tests for LE word, offset and object isolation, stale mapping after remap, teardown, deadlines, validation and wake-before-unmap. `cargo test --locked --target-dir target/host-tests -p xtask --test panic_sites --quiet` passed. Core and guest Clippy passed. Both reviewers approved after validating zero count before checking mapping rights. [ABI](docs/decisions/abi-v0.md) defines weak mapping subscriptions, with BSP serialization until SMP. · `out/evidence/review/IPC-C1.txt`
- **Blocker** None.

<a id="ipc-c2"></a>
#### IPC-C2 · Publish bounded shared rings

**Priority** P0 · **Status** Done · **Depends on** [IPC-C1](#ipc-c1)

- **Doorbells** Use event notifications and WaitMany across ring clients and interrupts. Test a hostile producer changing a descriptor after its single private snapshot. Exhaustively model arming, recheck, publish, wait, signal and peer death. Never spin on one CPU. Any future multicore spin must be bounded and billed to the caller.
- **Description** Move bulk data without extending the syscall payload. Batch completions and signal only sleeping peers. Recheck after arming to avoid lost wakes. Test batches of 1 and 64, packet sizes, wake counts and tail latency.
- **How to implement** Use one producer and consumer, sequence numbers, release/acquire publication, credits and checked copied descriptors. Sleep on bounded waits when full.
- **Acceptance criteria** Wraparound preserves order and unread data. Invalid peer indices cannot cause an out-of-range access.
- **Check** `cargo xtask test-boot --arch x86_64 --case IPC-C2`
- **Owner** Codex
- **Started** 2026-12-31
- **Evidence** 0416587+dirty · Windows 11, Rust 1.100.0 · `cargo xtask test-boot --arch x86_64 --case IPC-C2` · 2027-01-01 PASS Q35 TCG `out/runs/IPC-C2/20270101T142530Z-59316-27686439` and `20270101T142557Z-59316-f8c6723c`. 16 batches of 1×64 and 64×1500 bytes, data/credit signals 2/0 and 16/13, p99 1727317 and 12950927 ns. [Method](docs/decisions/stardust-rings.md). Same command for IPC-C1 and IPC-B5 passed. `cargo test --locked --target-dir target/host-tests -p stardust-ipc --quiet` 6 passed including 54 model paths and all 64 credit thresholds. `cargo test --locked --target-dir target/host-tests -p quartz-core --test ipc ipc_c2 --quiet` and `cargo test --locked --target-dir target/host-tests -p xtask --lib ipc_c2 --quiet` passed multiplex and metrics checks. `cargo xtask layering`, `cargo xtask test-host --case LAB-A3` and `cargo xtask ci` passed `out/evidence/CI/20270101T143016Z/job.json` after correcting the safety comment, workspace inventory and test lint. Independent safety and code reviewers approved, including the correction to wake only at the requested credit threshold. · `out/evidence/review/IPC-C2.txt`
- **Blocker** None.

<a id="ipc-c3"></a>
#### IPC-C3 · Connect revocation to users

**Priority** P0 · **Status** Done · **Depends on** [IPC-C1](#ipc-c1), [IPC-B2](#ipc-b2)

- **Description** Revoke more than table entries.
- **How to implement** Index descendant CPU mappings, transfers and waits by lineage. Mark unavailable, cancel pending work and unmap before reporting success. Leave a fence hook for DMA. Recheck all live aliases, including data mappings created by IPC.
- **Acceptance criteria** A read-only child loses active and queued access after revocation. A sibling mapping survives and its charge remains.
- **Check** `cargo xtask test-boot --arch x86_64 --case IPC-C3`
- **Owner** Codex
- **Started** 2027-01-01
- **Evidence** 0416587+dirty · Windows 11, Rust 1.100.0 · `cargo xtask test-boot --arch x86_64 --case IPC-C3` · 2027-01-01 PASS Q35 TCG initial 143315Z exit 97 in Grant.transfer did not distinguish the status. Added typed error diagnostics, 143355Z passed at 20 ms. Matched B2's 200 ms lab period to isolate revocation from cold translation. Five final runs passed under `out/runs/IPC-C3/` from `20270101T143442Z-75304-79194d8e` through `20270101T143534Z-76680-e937b669`, same command passed IPC-B2, IPC-B4 and IPC-C1. Both leaves observed, revoked leaf gone, queued move cancelled and sibling usable. `cargo test --locked --target-dir target/host-tests -p quartz-core --quiet` passed including 48 IPC tests and sibling table charges, futex cancellation, fence before unmap. `cargo test --locked --target-dir target/host-tests -p xtask --test panic_sites --quiet` passed, guest and host Clippy passed. Independent code and safety reviews approved. DMA hook only, no assigned devices. [Withdrawal semantics](docs/decisions/stardust-rings.md). · `out/evidence/review/IPC-C3.txt`
- **Blocker** None.

<a id="ipc-c4"></a>
#### IPC-C4 · Restart a failed service

**Priority** P0 · **Status** Done · **Depends on** [IPC-C3](#ipc-c3)

- **Description** Give init a generation-aware service registry.
- **Concurrent supervision** Replace the single outstanding child with independently charged records. Keep at least two children running under one supervisor, restart one without interrupting its sibling, check independent wait, stop and fault tokens, and prove that exhausted admission cannot consume recovery capacity.
- **ABI** Negotiate bounded named startup handles before launching services. Require explicit grants, reject duplicate tags and excess rights, unwind all on failure. Keep v0 and v1 startup decoders distinct. Verify legacy ProcCreate (16) stays retired following USER-G8. Never reuse its number.
- **Additional acceptance** Log and discard late results from an old generation. Re-read authoritative state on restart before retrying work.
- **How to implement** Start a test server with a private endpoint. On death invalidate its generation, wake callers, respawn within a restart budget and issue a fresh endpoint.
- **Acceptance criteria** Old endpoints return PeerGone. A new call succeeds and repeated failures stop at the restart ceiling.
- **Subtree stop** Require explicit supervisor authority over a budget subtree. Close admission first, cancel waits and replies, stop descendants and reclaim after invalidation. Test concurrent creation, repeated stop, an unaffected sibling and an unauthorized caller. Account for quarantined device leases.
- **Check** `cargo xtask test-boot --arch x86_64 --case IPC-C4`
- **Owner** Codex
- **Started** 2027-01-01
- **Evidence** 0416587+dirty · Windows 11, Rust 1.100.0 · `cargo xtask test-boot --arch x86_64 --case IPC-C4` · 2027-01-02 PASS Q35 TCG `out/runs/IPC-C4/20270102T024932Z-76264-979e87cb` and `20270102T025004Z-72776-f59f6bbe` (build b0257dd679be9e62). Named startup rollback, separate siblings, pre/post-delivery faults, three failures and denied fourth launch with an open budget, one stale result discarded, repeated subtree stop. `cargo test --locked --target-dir target/host-tests -p stardust-ipc -p quartz-core --quiet` passed. Same test-boot command passed USER-G10, USER-C5, USER-G8, IPC-C3, IPC-C2 and IPC-B4. Initial local CI flagged the inline stopped-ancestor test assertions. Reviewed the inventory including removal of the old rollback expect. `cargo test --locked --target-dir target/host-tests -p xtask --test panic_sites --quiet` and `cargo xtask ci` passed (`out/evidence/CI/20270102T025329Z/job.json`). Independent lifecycle and ABI reviews approved after restart admission, callback, budget and grant fixes. Pin retention uses synthetic host charges only. · `out/evidence/review/IPC-C4.txt`
- **Blocker** None.

<a id="ipc-c5"></a>
#### IPC-C5 · Prove two-process recovery

**Priority** P0 · **Status** In progress · **Depends on** [IPC-B5](#ipc-b5), [IPC-C2](#ipc-c2), [IPC-C4](#ipc-c4), [RIG-A5](#rig-a5), [IPC-C6](#ipc-c6), [QA-A1](#qa-a1), [OPS-A5](#ops-a5)

- **Description** Close M3 with the plan’s opening demonstration.
- **How to implement** Transfer a read-only VMO, verify denied write and disk access, revoke while waiting, kill the server and reconnect. Check budgets and emit [QZ:IPC].
- **Acceptance criteria** The guest completes in bounded time, a missing negative check fails the harness and all temporary grants are gone.
- **Check** `cargo xtask test-boot --arch x86_64 --case IPC-C5`
- **Owner** Codex
- **Started** 2027-01-02

<a id="ipc-c6"></a>
#### IPC-C6 · Stress revocation and restart

**Priority** P0 · **Status** Done · **Depends on** [IPC-C2](#ipc-c2), [IPC-C4](#ipc-c4)

- **Description** Show that revocation and recovery hold under load, beyond one scripted pass.
- **Security regression** Interleave derive, transfer and revoke at dispatcher boundaries. Try forwarding a reply, escalating startup rights, executing unsealed data, changing RW to RX and writing to sealed code from a different process. Check authority after each denial. Document the init → service → app grant tree and withhold code creation, debug, raw NIC and vault authority by default. Repeat concurrent derive/revoke with SMP-A3/B4.
- **How to implement** Run several clients on the preemptive single-core scheduler. Over at least 1,000 seeded rounds, revoke access and kill the server at varied points while grants, calls and waits are in flight. Time each kill to the first successful call on the new endpoint. Cross-CPU races belong to [SMP-A3](#smp-a3) and [SMP-B4](#smp-b4).
- **Acceptance criteria** After each revoke, the old handle, its descendants, queued transfers, shared mappings and futex aliases are all denied while a sibling still works. Object and page budgets return to baseline. The reconnect time distribution is recorded and later runs fail beyond the bound set from the first baseline. Removing the unmap step or the generation check makes the case fail.
- **Check** `cargo xtask test-boot --arch x86_64 --case IPC-C6`
- **Owner** Codex
- **Started** 2027-01-02
- **Evidence** 0416587+dirty · Windows 11, Rust 1.100.0 · `cargo xtask test-boot --arch x86_64 --case IPC-C6` · 2027-01-02 PASS Q35 TCG `out/runs/IPC-C6/20270102T143609Z-66192-cb5c93e1` build 815a7bc2f73d8db0. [Benchmarks and grant tree](docs/decisions/ipc-recovery.md). Seed 0x6c31, 1,000 balanced rounds and unmaps, 333 queued, 328 delivered, 339 replied at stop. Reconnect µs p50 6498, p95 8377, p99 8827, max 15777. The earlier 200 ms fixture hit completion-only reserve, so this case uses one 240 s accounting window. Both separate IPC-B4 depletion and donation boots passed as did IPC-C3 and IPC-C4. Boot case includes isolated host omission tests for unmap and generation checks, `out/runs/IPC-C6-controls/20270102T143557Z-75520-71a897ea/guards.txt`. `cargo test --locked --target-dir target/host-tests -p quartz-core --test ipc --quiet` 49 passed including caller-paid shared mapping pressure, red before fix. `cargo test --locked --target-dir target/host-tests -p xtask --lib ipc_c6` passed. Clippy and independent accounting, ABI and lifecycle reviews approved. SMP interleavings remain for SMP-A3/B4. · `out/evidence/review/IPC-C6.txt`
- **Blocker** None.

<a id="bus"></a>
## Epic BUS · Supervised drivers and virtual devices

**Target** M4 · [Plan · Drivers and hardware](plan.md#drivers-and-hardware) · [Blueprint lines 619–662](main-blueprint.md#L619-L662) · [Index](#epic-index)

<a id="bus-a"></a>
### BUS-A · Enabler · Bootstrap a service graph

Only declared services and budgets reach a process. **Work area** `user/init/`, `lib/protocol/`, `profiles/`

<a id="bus-a1"></a>
#### BUS-A1 · Encode service protocols

**Priority** P0 · **Status** Backlog · **Depends on** [MEM-A2](#mem-a2), [USER-G6](#user-g6)

- **Generated clients** Choose register IPC, a bounded descriptor, an event-backed shared ring or a shared VMO from the operation schema, payload bounds and granted rights. Never silently broaden access.
- **Review requirement** Keep the driver contract typed. Require handles for device-group DMA leases, no raw physical ranges. Start with bounce buffers across trust domains.

- **Description** Version Ring 3 interfaces independently.
- **Additional acceptance** Use one versioned definition per protocol to generate Rust codecs, validation and fuzz cases in lib/protocol. Encode request IDs, retry safety and outcome unknown. Prove a lost reply cannot repeat non-idempotent work.
- **How to implement** Define service, version, opcode, request ID, length and capability-count fields. Decode bounded bytes without Rust enum casts. Specify a major-version handshake.
- **Acceptance criteria** Unknown major and inconsistent descriptor counts fail. Old peers ignore an optional newer field.
- **Driver contract** Before any driver, generate Stop, Suspend, Resume and DeviceGone transitions with generation checks and idempotent teardown. Test removal during suspend and stale completions. Specify asynchronous submission, completion, cancellation, bounded credits and batched wakeups for disk, networking and graphics. Keep descriptor parsing in user processes. Platform power ordering follows in M12.
- **Check** `cargo xtask test-host --case BUS-A1`

<a id="bus-a2"></a>
#### BUS-A2 · Launch the dependency graph

**Priority** P0 · **Status** Backlog · **Depends on** [IPC-C5](#ipc-c5), [BUS-A1](#bus-a1)

- **Review requirement** Publish a one-page capability budget and code size per service. List startup, delegation and restart rights. Test confused deputy requests, stale grants and excessive derivation. Rebuild minimal grants on restart. Persist recovery state outside process heaps.

- **Description** Turn init into a least-privilege supervisor.
- **Additional acceptance** Split processes by trust, crash risk and restart needs. Use direct capability endpoints with no central message bus. Keep the vault offline, separate trusted UI and policy, and supervise each driver group. Organize service code by operation. Reject bad grants, versions or dependencies at startup with a specific reason.
- **How to implement** Validate an acyclic manifest of programs, budgets, dependencies and injected rights. Use a fixed lab manifest until signature verification lands. Start RAM rescue first and drop surplus grants.
- **Acceptance criteria** Startup order matches the graph. A cyclic graph or excessive grant fails before launch. A disconnected service can be replaced.
- **Configuration** Supply a bounded, typed and versioned configuration per service through a private grant. Validate before activation. Test bad versions, rollback to last known good and sibling isolation. Use synthetic snapshots until durable storage exists.
- **Check** `cargo xtask test-boot --arch x86_64 --case BUS-A2`

<a id="bus-a3"></a>
#### BUS-A3 · Separate platform discovery

**Priority** P0 · **Status** Backlog · **Depends on** [BUS-A2](#bus-a2)

- **Description** Give user mode bounded access to hardware facts.
- **How to implement** Publish read-only ACPI records. Validate checksums and lengths, decode MCFG, FADT and interrupt overrides and expose typed resources to the broker.
- **Acceptance criteria** Q35 reports expected buses. A corrupt table leaves the rescue console usable without providing a raw memory handle.
- **Check** `cargo xtask test-boot --arch x86_64 --case BUS-A3`

<a id="bus-b"></a>
### BUS-B · Enabler · Assign one PCI function

A lab driver obtains a bounded device lease. **Work area** `user/platform/`, `kernel/core/src/device/`, `lib/driver/`

<a id="bus-b1"></a>
#### BUS-B1 · Walk PCI configuration space

**Priority** P0 · **Status** Backlog · **Depends on** [BUS-A3](#bus-a3)

- **Description** Match devices without enabling them.
- **How to implement** Enumerate ECAM by segment, bridge and function with visited sets. Check capabilities, BAR widths and occupied ranges. Leave unassigned bus mastering off.
- **Acceptance criteria** QEMU inventory matches configured devices. A cyclic capability list and RAM-overlapping BAR are rejected.
- **Check** `cargo xtask test-boot --arch x86_64 --case BUS-B1`

<a id="bus-b2"></a>
#### BUS-B2 · Mediate register and port access

**Priority** P0 · **Status** Backlog · **Depends on** [BUS-B1](#bus-b1)

- **Description** Implement the restricted DeviceControl path.
- **How to implement** Mint range-scoped leases. Put volatile width and alignment checks in the driver adapter. Mediate configuration writes, MSI tables and port I/O through closed operations.
- **Acceptance criteria** A driver reads its own status. Adjacent ports, other BARs, arbitrary config writes and IRQ programming fail.
- **Closed interface** Reject unknown DeviceControl operations and unsupported widths before any side effect. Avoid catch-all commands and opaque driver buffers.
- **Check** `cargo xtask test-boot --arch x86_64 --case BUS-B2`

<a id="bus-b3"></a>
#### BUS-B3 · Route interrupts to events

**Priority** P0 · **Status** Backlog · **Depends on** [BUS-B2](#bus-b2)

- **Description** Wake only the owning service.
- **How to implement** Bind IRQ events to the owner, mask level lines until acknowledgement and reclaim routes on driver exit. Test IOAPIC now and verify MSI-X delivery on the first VirtIO queue in BUS-C2.
- **Acceptance criteria** A test interrupt wakes its owner. A wrong badge cannot acknowledge. Repeated unhandled interrupts are masked.
- **Interrupt limit** Apply the IPC-A2 checked-build time limit. Inject an overrun and a late IRQ. Mask and defer without blocking, allocating or notifying a replacement owner.
- **Check** `cargo xtask test-boot --arch x86_64 --case BUS-B3`

<a id="bus-b4"></a>
#### BUS-B4 · Expose a lab DMA allocator

**Priority** P0 · **Status** Backlog · **Depends on** [BUS-B2](#bus-b2)

- **Description** Permit virtual device development before remapping.
- **Additional acceptance** Reject writable DMA to sealed objects even with zero current RX mappings. Test contiguous pinned requests and fragmentation. Compare buddy allocation and bounded caches before real DMA. Never relax isolation for hardware.
- **How to implement** Provide a pinned pool and direction-aware lease API only in the explicit trusted-QEMU build. Keep raw addresses behind the adapter and charge every page.
- **Acceptance criteria** A test lease pins and releases pages. Untrusted, physical and release profiles reject untranslated leases.
- **Check** `cargo xtask test-boot --arch x86_64 --case BUS-B4`

<a id="bus-c"></a>
### BUS-C · Enabler · Use modern VirtIO queues

Block, input, network and display drivers reuse the same queue ownership rules. **Work area** `user/drivers/virtio/`, `lib/driver/`

<a id="bus-c1"></a>
#### BUS-C1 · Model split virtqueues

**Priority** P0 · **Status** Backlog · **Depends on** [IPC-C2](#ipc-c2)

- **Description** Validate device-owned completions. Design disk, network and display protocols for asynchronous submission and completion from their first versions. Test delayed and out-of-order responses.
- **How to implement** Implement descriptor free lists, avail and used rings, memory barriers and bounded chains. Keep submitted ranges in private memory.
- **Acceptance criteria** Wrap indices repeatedly. Duplicate completion, cyclic chain and oversized length terminate the queue without freeing unrelated buffers.
- **Check** `cargo xtask test-host --case BUS-C1`

<a id="bus-c2"></a>
#### BUS-C2 · Negotiate a PCI transport

**Priority** P0 · **Status** Backlog · **Depends on** [BUS-C1](#bus-c1), [BUS-B3](#bus-b3), [BUS-B4](#bus-b4)

- **Description** Bring one modern VirtIO function online.
- **How to implement** Parse mandatory PCI capability regions, reset, negotiate supported features and VERSION_1, allocate queues, configure notifications and verify DRIVER_OK.
- **Acceptance criteria** A device reaches ready with MSI-X delivery to its owner only. Missing features, stuck reset and malformed regions time out into a safe error.
- **Check** `cargo xtask test-boot --arch x86_64 --case BUS-C2`

<a id="bus-c3"></a>
#### BUS-C3 · Reset and replace a lab driver

**Priority** P0 · **Status** Backlog · **Depends on** [BUS-C2](#bus-c2)

- **Review requirement** Test mid-request death and late completions. Return an explicit unknown outcome where completion cannot be proved. Fence or quarantine outstanding DMA before reassigning frames.

- **Description** Avoid stale completions after restart.
- **How to implement** Stop submissions, fail waiters, mask interrupts and confirm reset before releasing buffers. Use the supervisor generation on every completion and quarantine on timeout.
- **Acceptance criteria** A forced crash reconnects once. A late completion cannot finish a new request and failed reset retains its buffers.
- **Driver stress mode** Lab-only, seed-replayable injection of late and duplicate IRQs, lost replies, allocation failure at each step, detach while busy and reset timeout. Require bounded recovery, balanced charges or explicit quarantine and no stale completion or post-revoke DMA reuse. Check production exclusion.
- **Check** `cargo xtask test-boot --arch x86_64 --case BUS-C3`

<a id="con"></a>
## Epic CON · An interactive RAM workstation

**Target** M4 · [Plan · Drivers and hardware](plan.md#drivers-and-hardware) · [Blueprint lines 749–769](main-blueprint.md#L749-L769) · [Index](#epic-index)

<a id="con-a"></a>
### CON-A · Enabler · Expose a block device

A client can issue checked I/O to one selected range. **Work area** `lib/protocol/block/`, `user/drivers/virtio-blk/`

<a id="con-a1"></a>
#### CON-A1 · Specify block requests

**Priority** P0 · **Status** Backlog · **Depends on** [BUS-A1](#bus-a1)

- **Description** Separate transfer completion from durable completion.
- **How to implement** Define geometry, u64 LBA and count, scatter ranges, direction, request ID, deadline, flush and uncertain result. Use checked arithmetic over bytes and sectors.
- **Acceptance criteria** Exercise 512, 512e, 4Kn and over-4-GiB offsets. Overflow and short buffers fail before submission.
- **Check** `cargo xtask test-host --case CON-A1`

<a id="con-a2"></a>
#### CON-A2 · Read and write VirtIO blocks

**Priority** P0 · **Status** Backlog · **Depends on** [CON-A1](#con-a1), [BUS-C3](#bus-c3), [RIG-A3](#rig-a3)

- **Description** Provide the first real disk endpoint.
- **How to implement** Map headers, data and status with correct directions, negotiate capacity and flush, drain used entries and report errors. Limit writes to the marked scratch image.
- **Acceptance criteria** Read a known sector and verify a written pattern after flush. Read-only media and an unsupported durability request fail safely.
- **Check** `cargo xtask test-boot --arch x86_64 --case CON-A2`

<a id="con-a3"></a>
#### CON-A3 · Slice disks into partitions

**Priority** P0 · **Status** Backlog · **Depends on** [CON-A1](#con-a1), [BOOT-B2](#boot-b2)

- **Description** Keep callers within their assigned range.
- **How to implement** Validate mirrored GPT headers and entries, detect conflicts, map relative offsets to absolute LBAs and expose read-only recovery on disagreement.
- **Acceptance criteria** Boundary writes cannot change adjacent canaries. Broken primary uses a verified backup for diagnosis only.
- **Check** `cargo xtask test-host --case CON-A3`

<a id="con-b"></a>
### CON-B · Story · Type into the shell

Physical key and pointer events have one normalized representation. **Work area** `user/drivers/input/`, `lib/protocol/input/`

<a id="con-b1"></a>
#### CON-B1 · Handle VirtIO input

**Priority** P0 · **Status** Backlog · **Depends on** [BUS-C2](#bus-c2)

- **Description** Deliver keyboard, pointer and synchronization reports.
- **How to implement** Negotiate event bits, post receive buffers and translate pressed, released and relative events into device-tagged messages. Reset modifiers on device loss.
- **Acceptance criteria** QMP typing and pointer movement arrive in order. Unsupported codes and a disconnect cannot leave a key stuck.
- **Check** `cargo xtask test-boot --arch x86_64 --case CON-B1`

<a id="con-b2"></a>
#### CON-B2 · Add PS/2 fallback

**Priority** P1 · **Status** Backlog · **Depends on** [BUS-B3](#bus-b3)

- **Description** Support the classic x86 VM keyboard.
- **How to implement** Check controller presence before claiming ports. Bound initialization waits and decode make, break and extended sequences. Suppress duplicate sources.
- **Acceptance criteria** A PS/2-only VM types mixed-case text. Missing hardware causes no startup hang.
- **Check** `cargo xtask test-boot --arch x86_64 --case CON-B2`

<a id="con-c"></a>
### CON-C · Story · Edit a file before disk mount

A user can inspect devices and edit a RAM file even during a driver failure. **Work area** `user/vfs/`, `user/shell/`, `tests/qemu/console/`

<a id="con-c1"></a>
#### CON-C1 · Resolve rooted file requests

**Priority** P0 · **Status** Backlog · **Depends on** [BUS-A1](#bus-a1)

- **Description** Keep file policy outside Quartz.
- **How to implement** Implement endpoint-local directory roots and rights for lookup, create, list, replace and unlink. Reject absolute names, parent traversal, malformed UTF-8 and links initially.
- **Acceptance criteria** Two clients can have different roots for the same name. Escape and read-only mutation fail.
- **Check** `cargo xtask test-host --case CON-C1`

<a id="con-c2"></a>
#### CON-C2 · Serve RAM files and boot files

**Priority** P0 · **Status** Backlog · **Depends on** [CON-C1](#con-c1), [BUS-A2](#bus-a2)

- **Description** Offer volatile writes and immutable boot data.
- **How to implement** Back the protocol with quota-bounded in-memory nodes and a read-only boot archive mount. Scope open file IDs to client badges.
- **Acceptance criteria** Create, rename and reopen preserve bytes. Archive writes and use of another client’s ID fail.
- **Check** `cargo xtask test-boot --arch x86_64 --case CON-C2`

<a id="con-c3"></a>
#### CON-C3 · Implement the rescue shell

**Priority** P0 · **Status** Backlog · **Depends on** [CON-C2](#con-c2), [CON-B1](#con-b1)

- **Description** Provide a usable diagnostic path without the desktop.
- **How to implement** Connect serial input or normalized keys. Implement structured devices, list, read, edit and service status commands with explicit injected endpoints.
- **Acceptance criteria** Serial and keyboard fixtures create and reopen a note. Missing grants yield precise errors without crashing.
- **Check** `cargo xtask test-boot --arch x86_64 --case CON-C3`

<a id="con-c4"></a>
#### CON-C4 · Exercise the virtual console

**Priority** P0 · **Status** Backlog · **Depends on** [CON-A2](#con-a2), [CON-A3](#con-a3), [CON-B2](#con-b2), [CON-C3](#con-c3)

- **Description** Close M4 on the trusted lab profile.
- **How to implement** Run a boot with input, disk and RAM services. Stall the block driver during a shell command and require restart with a fresh endpoint.
- **Acceptance criteria** The shell lists devices, preserves the RAM note and reports an uncertain write without replaying it.
- **Check** `cargo xtask test-boot --arch x86_64 --case CON-C4`

<a id="fs"></a>
## Epic FS · Persistent OrionFS and project snapshots

**Target** M5 · [Plan · Storage and installation](plan.md#storage-and-installation) · [Blueprint lines 805–858](main-blueprint.md#L805-L858) · [Index](#epic-index)

<a id="fs-a"></a>
### FS-A · Enabler · Define the disk format

Every on-disk reference is checked before use. **Work area** `user/orionfs/src/format/`, `tests/model/orionfs/`

<a id="fs-a1"></a>
#### FS-A1 · Model a power-cutting disk

**Priority** P0 · **Status** Backlog · **Depends on** [CON-A1](#con-a1)

- **Description** Make crash tests reproducible on the host.
- **How to implement** Build a memory-backed block endpoint with durable and pending sets. Inject short transfers, reordering, torn sectors and a cut at each flush. Record the seed and sequence.
- **Acceptance criteria** A flushed page survives every simulated cut. An unflushed page can be absent or torn. A saved sequence reproduces byte for byte.
- **Check** `cargo xtask test-host --case FS-A1`

<a id="fs-a2"></a>
#### FS-A2 · Encode versioned blocks

**Priority** P0 · **Status** Backlog · **Depends on** [FS-A1](#fs-a1)

- **Description** Define the metadata representation.
- **How to implement** Specify little-endian 4 KiB blocks, typed headers, generation, lengths, digest, two superblock positions and feature flags. Check counts before allocation.
- **Acceptance criteria** Golden images decode identically. Bit flips, out-of-range pointers and unknown incompatible flags disable writable mounting.
- **Check** `cargo xtask test-host --case FS-A2`

<a id="fs-a3"></a>
#### FS-A3 · Reserve and reclaim free space

**Priority** P0 · **Status** Backlog · **Depends on** [FS-A2](#fs-a2)

- **Description** Never overwrite a reachable generation.
- **How to implement** Implement checked allocation and a visited-set walk from both roots, snapshots and open object pins. Defer retired blocks until unreachable. Bound traversal.
- **Acceptance criteria** Small-disk tests recover space after the last pin. A cycle, duplicate ownership or exhaustion returns an error without overwriting live data.
- **Check** `cargo xtask test-host --case FS-A3`

<a id="fs-b"></a>
### FS-B · Enabler · Commit a tree transaction

A power failure leaves a whole reachable tree. **Work area** `user/orionfs/src/tree/`, `user/orionfs/src/txn/`

<a id="fs-b1"></a>
#### FS-B1 · Build a path-copy tree

**Priority** P0 · **Status** Backlog · **Depends on** [FS-A3](#fs-a3)

- **Description** Represent sorted keys with immutable roots.
- **How to implement** Implement bounded node search, insert, split and deletion by copying modified paths. Keep parent digests and child generation checks.
- **Acceptance criteria** Random inserts, deletes and lookups match an ordered map. Holding an old root preserves its contents across splits.
- **Check** `cargo xtask test-host --case FS-B1`

<a id="fs-b2"></a>
#### FS-B2 · Map file offsets to extents

**Priority** P0 · **Status** Backlog · **Depends on** [FS-B1](#fs-b1)

- **Description** Implement sparse and partial file operations.
- **How to implement** Store inode size, extent keys and content checksums. Copy only touched blocks, zero holes and handle truncation including tail bytes.
- **Acceptance criteria** Unaligned overwrites and truncate-regrow match a byte model. Damaged data yields an integrity error.
- **Check** `cargo xtask test-host --case FS-B2`

<a id="fs-b3"></a>
#### FS-B3 · Transact directory changes

**Priority** P0 · **Status** Backlog · **Depends on** [FS-B2](#fs-b2)

- **Description** Make namespace updates atomic.
- **How to implement** Index parent and name to inode. Serialize one writer. Stage create, replace, unlink and cross-directory rename with cycle checks and open-file pins.
- **Acceptance criteria** A failed rename leaves both names unchanged. An unlinked open file stays readable until final close.
- **Check** `cargo xtask test-host --case FS-B3`

<a id="fs-b4"></a>
#### FS-B4 · Publish a durable root

**Priority** P0 · **Status** Backlog · **Depends on** [FS-B3](#fs-b3)

- **Description** Implement the two-barrier commit protocol.
- **How to implement** Write new data and metadata, flush, write the alternate superblock with next generation, flush again and then acknowledge sync. Treat ambiguous flushes as needing remount.
- **Acceptance criteria** A trace verifies exact order. Failure at either flush never returns a durable success.
- **Check** `cargo xtask test-host --case FS-B4`

<a id="fs-b5"></a>
#### FS-B5 · Recover after interrupted commits

**Priority** P0 · **Status** Backlog · **Depends on** [FS-B4](#fs-b4)

- **Description** Select only a complete reachable generation.
- **How to implement** Validate each superblock and its reachable metadata in descending generation order. Rebuild allocation state. Return recovery-only on total failure.
- **Acceptance criteria** Cut each write in a small transaction. Remount yields old or complete new state. Dual corruption never formats the disk.
- **Check** `cargo xtask test-host --case FS-B5`

<a id="fs-c"></a>
### FS-C · Story · Branch and publish a project

A user can recover a previous state and review proposed changes. **Work area** `user/orionfs/src/snapshot/`, `user/vfs/`, `tests/qemu/storage/`

<a id="fs-c1"></a>
#### FS-C1 · Mount a scratch volume

**Priority** P0 · **Status** Backlog · **Depends on** [FS-B5](#fs-b5), [CON-C4](#con-c4)

- **Description** Connect the native store to VFS in Ring 3.
- **How to implement** Bind a marked partition through the block service. Format only on an explicit test creation request. Expose file and directory sync. Advertise durable mode only with working flush.
- **Acceptance criteria** A cold restart reads a synced note. Unknown media, a missing marker and failed flush cannot trigger initialization.
- **Check** `cargo xtask test-boot --arch x86_64 --case FS-C1`

<a id="fs-c2"></a>
#### FS-C2 · Pin snapshots and branch roots

**Priority** P0 · **Status** Backlog · **Depends on** [FS-B5](#fs-b5)

- **Description** Provide bounded isolated working trees.
- **How to implement** Add named immutable root records and child writable heads with separate allocation quotas. Pin on open and track retained space on delete.
- **Acceptance criteria** A branch edit leaves the base checksum unchanged. Reboot retains the snapshot and a full branch cannot consume the reserved root space.
- **Check** `cargo xtask test-host --case FS-C2`

<a id="fs-c3"></a>
#### FS-C3 · Offer scoped branch operations

**Priority** P0 · **Status** Backlog · **Depends on** [FS-C1](#fs-c1), [FS-C2](#fs-c2)

- **Description** Expose snapshot, diff, discard and publish via badged endpoints.
- **How to implement** Require snapshot rights and a distinct publish grant. Compute paths and content digests from pinned heads. Recheck base and proposed generations in the commit transaction.
- **Acceptance criteria** Selected files merge atomically. An edited base, changed proposal or missing publish grant leaves originals intact.
- **Check** `cargo xtask test-boot --arch x86_64 --case FS-C3`

<a id="fs-c4"></a>
#### FS-C4 · Verify persistent project recovery

**Priority** P0 · **Status** Backlog · **Depends on** [FS-C3](#fs-c3)

- **Description** Close M5 with independent disk evidence.
- **Additional acceptance** Exercise a synthetic hostile app overwriting its granted files. Verify unrelated files and recovery snapshots stay inaccessible and restore a known-good version.
- **How to implement** Save and sync, stop the VM, reopen the same raw image in a new process, branch, cause a conflict and corrupt the newest test root on a copy.
- **Acceptance criteria** Recorded hashes match after cold boot. The conflict is visible and the damaged copy falls back with a diagnostic.
- **Check** `cargo xtask test-boot --arch x86_64 --case FS-C4`

<a id="smp"></a>
## Epic SMP · Multicore memory and CPU confinement

**Target** M6 · [Plan · Quartz](plan.md#quartz) · [Blueprint lines 1914–1933](main-blueprint.md#L1914-L1933) · [Index](#epic-index)

<a id="smp-a"></a>
### SMP-A · Enabler · Bring processors online once

Each CPU owns initialization state before sharing the scheduler. **Work area** `kernel/core/src/smp/`, `kernel/hal/x86_64/src/smp/`

<a id="smp-a1"></a>
#### SMP-A1 · Make ownership transitions concurrent

**Priority** P0 · **Status** Backlog · **Depends on** [IPC-C5](#ipc-c5), [QA-A2](#qa-a2)

- **Description** Specify lock order and CPU-local state.
- **Hardware gate** Before untrusted native workloads on Zen 3 and related CPUs, verify vendor microcode policy and return-prediction coverage, implement and test required return-stack filling, and exercise nonzero barrier paths on a qualified CPU or feature-exposing VM. A zero mask in TCG does not exercise IBPB. Keep the conservative path and reject unqualified configurations. See also per-CPU entry state in SMP-A2.
- **Additional acceptance** Qualify transient execution controls by CPU, microcode and guest exposure before production use. Require KPTI or verified RDCL immunity for shared supervisor mappings. Treat unknown as unqualified. Evaluate eIBRS, BHI mitigation and return-stack stuffing separately. Measure IBPB on entry, exit and protection-domain changes with IPC-B1, preserving protection when features are absent. No inference from motherboard model or QEMU.
- **How to implement** Start with a bounded kernel lock, per-CPU trap stacks and interrupt masking guards. Model lock acquisition, nested interrupts and exits with a fake HAL.
- **Acceptance criteria** Checked builds catch reversed acquisition or sleep under lock. Two interleaved task exits free resources once.
- **Check** `cargo xtask test-host --case SMP-A1`

<a id="smp-a2"></a>
#### SMP-A2 · Release parked APs

**Priority** P0 · **Status** Backlog · **Depends on** [SMP-A1](#smp-a1)

- **Review requirement** Before AP user entry replace the BSP TSS, GS anchor and IST storage with per-CPU equivalents. Verify RSP0 on each dispatch. Inject asynchronous NMI and machine-check cases around both SWAPGS windows. Fatal paths must not depend on GS. Require a verified base and correct restoration before any returning handler. USER-F8 software interrupts alone cannot establish this. Recheck SMT isolation and per-CPU controls.

- **Description** Move from one to multiple CPUs.
- **Additional acceptance** Require a CPU mitigation matrix before AP release. Test advertised IBPB and MD_CLEAR, no-feature fallback, SMT policy and domain transitions. Record unsupported targets as open.
- **How to implement** Assign stacks, GDT, TSS, local timers and root tables per CPU. Release each Limine record once with a barrier. Retain records until every active AP acknowledges.
- **Acceptance criteria** One, two and four CPUs report unique IDs. A missing acknowledgement times out without reusing its bootstrap memory.
- **Check** `cargo xtask test-boot --arch x86_64 --case SMP-A2`

<a id="smp-a5"></a>
#### SMP-A5 · Qualify PCID and tagged translation invalidation

**Priority** P1 · **Status** Backlog · **Depends on** [SMP-A2](#smp-a2)

- **Description** Qualify PCID and tagged translation invalidation. Evaluate caching entry validation against a root and mapping generation. Invalidate on all translation, permission and revocation changes, including rollback.
- **How to implement** Model per-CPU tags, reuse generations, KPTI pairs, migration and feature fallback. Keep flushing until SMP-A3 remote invalidation and revocation tests pass.
- **Acceptance criteria** Compare PCID enabled and disabled. A recycled tag cannot see old mappings. Require remote acknowledgement before reuse and retain the full-flush fallback.
- **Check** `cargo xtask test-host --case SMP-A5`

<a id="smp-a3"></a>
#### SMP-A3 · Shoot down stale mappings

**Priority** P0 · **Status** Backlog · **Depends on** [SMP-A5](#smp-a5)

- **Description** Delay physical reuse until remote access ends. Extend USER-F7 to delay revocation completion, slot release and unpin until all relevant CPU acknowledgements arrive.
- **How to implement** Track CPUs per address space and invalidation generations. Send IPIs on unmap and protect. Serialize migration with acknowledgement collection.
- **Acceptance criteria** A running peer faults after revoke. Delayed acknowledgement prevents frame reuse and a lost CPU triggers containment.
- **Check** `cargo xtask test-boot --arch x86_64 --case SMP-A3`

<a id="smp-a4"></a>
#### SMP-A4 · Coordinate scheduling budgets

**Priority** P0 · **Status** Backlog · **Depends on** [SMP-A3](#smp-a3)

- **Idle capacity** Allow eligible ordinary work to borrow idle capacity up to its hard maximum. Test a lone init above its 50% reservation and prompt return of capacity to waking peers. Never bypass an explicit hard quota or carry idle credit across periods.
- **Description** Keep foreground and recovery work runnable. Use EEVDF-style eligibility and earliest virtual deadline selection for ordinary tasks while retaining admitted, capped fixed priorities for audio, input and UI. Test weighted shares, sleep/wake lag, fork and yield gaming, bounded starvation, migration and conservation of service across capacity classes. Test fair sharing between ordinary tasks and account for different core capacities. Replace coarse locking in measured stages at SMP bring-up.
- **How to implement** Implement per-CPU queues, safe wake migration, bounded idle stealing and affinity. Admit capped low-latency work and charge nested IPC against the original budget.
- **Acceptance criteria** A saturated background client cannot starve a reserved input task. No thread runs concurrently on two CPUs.
- **Check** `cargo xtask test-boot --arch x86_64 --case SMP-A4`

<a id="smp-b"></a>
### SMP-B · Enabler · Handle deferred page ownership

Fault handling preserves the same quotas and rights as eager mappings. **Work area** `kernel/core/src/vm/`, `user/vfs/src/pager/`

<a id="smp-b1"></a>
#### SMP-B1 · Fault in zeroed pages

**Priority** P0 · **Status** Backlog · **Depends on** [SMP-A3](#smp-a3)

- **Description** Separate reservations from resident memory.
- **How to implement** Represent lazy entries explicitly. Reserve budget first and arbitrate concurrent first faults with one publish step and failed-allocation cleanup.
- **Acceptance criteria** Concurrent first reads see zeros and a single charge. An unreserved guard access still terminates the caller.
- **Check** `cargo xtask test-boot --arch x86_64 --case SMP-B1`

<a id="smp-b2"></a>
#### SMP-B2 · Implement VmoClone

**Priority** P0 · **Status** Backlog · **Depends on** [SMP-B1](#smp-b1)

- **Description** Separate per-page copy on write from filesystem snapshots.
- **How to implement** Protect both mappings before returning, invalidate prior translations and copy on first authorized write. Preserve maximum rights and forbid pinned DMA aliases.
- **Acceptance criteria** Parent and child diverge only where written. Allocation failure preserves both old values.
- **Check** `cargo xtask test-boot --arch x86_64 --case SMP-B2`

<a id="smp-b3"></a>
#### SMP-B3 · Page immutable file data

**Priority** P1 · **Status** Backlog · **Depends on** [SMP-B1](#smp-b1), [FS-C4](#fs-c4)

- **Description** Allow memory-limited readers to reuse verified storage.
- **How to implement** Use an isolated file pager with reserved resident buffers, generation-bound requests and clean-page eviction. Recheck authority on completion.
- **Acceptance criteria** Evicted data reloads with the same verified hash. A stale callback after unmap cannot reinstall the page.
- **Cache coherence** Serve ordinary reads and mappings from the same verified VMO pages keyed by file identity, immutable generation and offset. Test one fill, independent grants, concurrent read and map, eviction and snapshot isolation across versions. Recheck access on cache hits.
- **Check** `cargo xtask test-boot --arch x86_64 --case SMP-B3`

<a id="smp-b4"></a>
#### SMP-B4 · Stress cross-core teardown

**Priority** P0 · **Status** Backlog · **Depends on** [SMP-A4](#smp-a4), [SMP-B2](#smp-b2), [SMP-B3](#smp-b3)

- **Review requirement** Stress concurrent derive, seal, map, close and revoke. Ensure stale handles stay dead across cores and coordinate device invalidation before frame reuse.

- **Description** Verify scheduler and memory under contention.
- **How to implement** Interleave fork-like VMO clones, revoke, fault, task death, migration and quota exhaustion on four CPUs. Capture invariant counters and seed.
- **Acceptance criteria** No stale translations, duplicate runners or leaked pages remain. A supervisor runs throughout the pressure test.
- **Check** `cargo xtask test-boot --arch x86_64 --case SMP-B4`

<a id="dma"></a>
## Epic DMA · DMA isolation and driver recovery

**Target** M6 · [Plan · How a device becomes usable](plan.md#how-a-device-becomes-usable) · [Blueprint lines 2065–2085](main-blueprint.md#L2065-L2085) · [Index](#epic-index)

<a id="dma-a"></a>
### DMA-A · Enabler · Decide which devices can be separated

A driver can own a complete isolation group or remain unbound. **Work area** `user/platform/src/groups/`, `kernel/core/src/dma/`

<a id="dma-a1"></a>
#### DMA-A1 · Parse remapping topology

**Priority** P0 · **Status** Backlog · **Depends on** [BUS-B1](#bus-b1)

- **Description** Describe platform-specific translation resources.
- **How to implement** Decode bounded IVRS and DMAR records into units, requester IDs, aliases and reserved ranges. Validate segment coverage against the enumerated PCI graph.
- **Acceptance criteria** Synthetic overlapping tables, bad lengths and missing requesters all produce explicit unsupported states.
- **Check** `cargo xtask test-host --case DMA-A1`

<a id="dma-a2"></a>
#### DMA-A2 · Build assignment groups

**Priority** P0 · **Status** Backlog · **Depends on** [DMA-A1](#dma-a1)

- **Description** Keep peer paths and shared resets inside one trust domain.
- **How to implement** Union aliases, inseparable bridge paths, multifunction and reset dependencies. Deny ambiguous coverage or split ownership. Record a reason for each decision.
- **Acceptance criteria** A shared group cannot be split. Independent devices receive separate domains and unknown topology stays quarantined.
- **Check** `cargo xtask test-host --case DMA-A2`

<a id="dma-a3"></a>
#### DMA-A3 · Implement IOVA lease accounting

**Priority** P0 · **Status** Backlog · **Depends on** [DMA-A2](#dma-a2), [MEM-C1](#mem-c1)

- **Review requirement** Operations 24 and 26 are already numbered. Require device-group and VMO authority, never raw addresses. Start with empty domains, reject kernel and unrelated frames and all writable DMA to sealed pages. Track lease lineage through death and revoke.

- **Description** Track every authorized device mapping.
- **How to implement** Bind IommuMap and IommuUnmap to group, owner, VMO generation, direction, aligned interval and quota. Keep pin, map and invalidate states distinct.
- **Acceptance criteria** Wrong group, executable DMA write and overlapping IOVAs fail. Pages stay pinned until invalidation completes.
- **Check** `cargo xtask test-host --case DMA-A3`

<a id="dma-b"></a>
### DMA-B · Enabler · Program translation and interrupts

An invalid transaction cannot touch a protected page. **Work area** `kernel/hal/x86_64/src/iommu/`, `tests/qemu/dma/`

<a id="dma-b1"></a>
#### DMA-B1 · Enable AMD-Vi translation

**Priority** P0 · **Status** Backlog · **Depends on** [DMA-A3](#dma-a3), [SMP-A3](#smp-a3)

- **Description** Support the reference desktop’s remapping architecture.
- **How to implement** Initialize deny-by-default device entries, translation tables, completion and fault reporting before bus mastering. Integrate invalidation barriers. Use a lab device with controlled IOVA requests and a dedicated test buffer.
- **Acceptance criteria** On Q35 AMD-Vi a permitted transfer succeeds. An unmapped address faults with the correct requester and leaves guard bytes unchanged.
- **Check** `cargo xtask test-boot --arch x86_64 --case DMA-B1`

<a id="dma-b2"></a>
#### DMA-B2 · Enable Intel VT-d translation

**Priority** P0 · **Status** Backlog · **Depends on** [DMA-A3](#dma-a3), [SMP-A3](#smp-a3)

- **Description** Provide the alternate x86 platform backend.
- **How to implement** Populate root and context tables only from validated DMAR coverage. Enable translation and synchronize context and IOTLB invalidation through the same lease interface. Drive a controlled test buffer on an isolated lab device.
- **Acceptance criteria** The Intel Q35 job passes the same permitted, out-of-range and stale-mapping fixtures.
- **Check** `cargo xtask test-boot --arch x86_64 --case DMA-B2`

<a id="dma-b3"></a>
#### DMA-B3 · Remap interrupts per requester

**Priority** P0 · **Status** Backlog · **Depends on** [DMA-B1](#dma-b1), [DMA-B2](#dma-b2), [BUS-B3](#bus-b3)

- **Description** Prevent driver-chosen vectors.
- **How to implement** Install backend-specific remapping entries, restrict MSI programming to the broker and block access to mixed control pages. Refuse assignment if routing cannot be protected.
- **Acceptance criteria** Both backends deliver an authorized interrupt. A mismatched requester is denied and revoked vectors remain silent.
- **Check** `cargo xtask test-boot --arch x86_64 --case DMA-B3`

<a id="dma-b4"></a>
#### DMA-B4 · Fence restart and rebind

**Priority** P0 · **Status** Backlog · **Depends on** [DMA-B3](#dma-b3), [BUS-C3](#bus-c3)

- **Description** Connect driver death to revoke completion.
- **How to implement** Require translated VirtIO negotiation. Stop submissions, mask routes, disable mastering, isolate the domain, reset, invalidate and only then unpin. Quarantine any uncertain group.
- **Acceptance criteria** A driver crash under I/O cannot corrupt another domain. A missing reset acknowledgement prevents reuse and emits a recovery reason.
- **Check** `cargo xtask test-boot --arch x86_64 --case DMA-B4`

<a id="dma-b5"></a>
#### DMA-B5 · Certify confinement

**Priority** P0 · **Status** Backlog · **Depends on** [SMP-B4](#smp-b4), [DMA-B4](#dma-b4)

- **Review requirement** Require a verified enforcing domain before enabling any physical driver for bus mastering. Test isolation against kernel and peer canaries. Gate AHCI, NVMe, xHCI, GPU and NIC use on this path or the corresponding ARM-C3 gate. Lab-only VirtIO is never production evidence.

- **Description** Close the x86 M6 gate with evidence of actual faults.
- **How to implement** Exercise both remappers and the no-remapper negative profile. Correlate IOMMU fault records, canary hashes, restart generations and live CPU budgets.
- **Acceptance criteria** Both translated jobs preserve an unrelated workload. Disabled remapping rejects untrusted binding and secure images omit lab DMA.
- **Check** `cargo xtask test-boot --arch x86_64 --case DMA-B5`

<a id="arm"></a>
## Epic ARM · AArch64 parity through protected I/O

**Target** M1–M6 · [Plan · Windows QEMU lab](plan.md#windows-qemu-lab) · [Blueprint lines 2065–2085](main-blueprint.md#L2065-L2085) · [Index](#epic-index)

<a id="arm-a"></a>
### ARM-A · Enabler · Reach the same boot contract at EL1

An Arm virt guest starts without x86 assumptions. **Work area** `kernel/hal/aarch64/`, `boot/`, `xtask/`

<a id="arm-a1"></a>
#### ARM-A1 · Build and enter the Arm kernel

**Priority** P0 · **Status** Backlog · **Depends on** [BOOT-C6](#boot-c6)

- **Description** Boot a real second ELF via BOOTAA64.EFI.
- **How to implement** Select the soft-float kernel target, Arm linker and Limine binary. Reuse BootInfo validation. Check CurrentEL, handle EL1 first and print bounded PL011 diagnostics.
- **Acceptance criteria** The virt board reports a validated archive. Unsupported EL and mismatched ELF produce distinct errors.
- **Check** `cargo xtask test-boot --arch aarch64 --case ARM-A1`

<a id="arm-a2"></a>
#### ARM-A2 · Install vectors and timers

**Priority** P0 · **Status** Backlog · **Depends on** [ARM-A1](#arm-a1)

- **Description** Implement interrupt delivery on Arm.
- **How to implement** Set VBAR_EL1 and exception stacks. Locate GICv3 and generic timer via validated tables or FDT. Initialize distributor and redistributor and acknowledge timer interrupts.
- **Acceptance criteria** The guest handles a synchronous exception and three timer expiries before [QZ:BOOT]. Invalid device ranges fail closed.
- **Check** `cargo xtask test-boot --arch aarch64 --case ARM-A2`

<a id="arm-a3"></a>
#### ARM-A3 · Implement the Arm MMU adapter

**Priority** P0 · **Status** Backlog · **Depends on** [ARM-A2](#arm-a2), [MEM-C4](#mem-c4)

- **Description** Honor the same frame and user-copy rules.
- **Additional acceptance** Move page size and user address geometry behind HAL profiles. Evaluate x86 LA57 separately with loader negotiation, four-level fallback, upper-half exclusion, canonicality and copy/return checks at both widths. Test 4 KiB and proposed 16 KiB configurations with their own ELF alignment constraints.
- **How to implement** Use 4 KiB tables, MAIR normal and device types, PXN, UXN, guarded stacks and PAN when supported. Apply required barriers and TLBI on updates.
- **Acceptance criteria** Run permission, alias and user-copy fixtures on Arm. A writable executable alias and kernel pointer are denied.
- **Check** `cargo xtask test-boot --arch aarch64 --case ARM-A3`

<a id="arm-b"></a>
### ARM-B · Story · Run isolated Arm services

The same user programs and ABI operate at EL0. **Work area** `kernel/hal/aarch64/`, `lib/rt/`, `tests/qemu/arm/`

<a id="arm-b1"></a>
#### ARM-B1 · Enter EL0 and dispatch svc

**Priority** P0 · **Status** Backlog · **Depends on** [ARM-A3](#arm-a3), [USER-C5](#user-c5)

- **Description** Port the guest ABI without duplicating kernel policy.
- **How to implement** Build the Arm guest entry, pass X8 and X0–X5, save TLS and validated exception state and use checked eret. Validate the ELF machine in the shared planner.
- **Acceptance criteria** ARM init and a faulting child produce [QZ:USER]. Invalid state cannot return privileged.
- **Check** `cargo xtask test-boot --arch aarch64 --case ARM-B1`

<a id="arm-b2"></a>
#### ARM-B2 · Preserve Arm thread state

**Priority** P0 · **Status** Backlog · **Depends on** [ARM-B1](#arm-b1), [IPC-C5](#ipc-c5)

- **Description** Enable service preemption and floating-point users.
- **How to implement** Save and restore FP/NEON, TLS and flags. Switch user libraries to the matching floating-point ABI only after register tests. Exercise release/acquire rings.
- **Acceptance criteria** Distinct vector patterns survive preemption. The same IPC, futex and revoke demonstration reaches [QZ:IPC].
- **Check** `cargo xtask test-boot --arch aarch64 --case ARM-B2`

<a id="arm-b3"></a>
#### ARM-B3 · Release Arm CPUs and synchronize mappings

**Priority** P0 · **Status** Backlog · **Depends on** [ARM-B2](#arm-b2), [SMP-B4](#smp-b4)

- **Description** Port multicore invalidation and wakeups.
- **How to implement** Use Limine parked CPUs, local timer setup, SGIs and ASID lifetime tracking. Route shootdown acknowledgements through the shared scheduler.
- **Acceptance criteria** Four vCPUs complete the migration and revoke stress. Delayed TLBI acknowledgement keeps the frame pinned.
- **Check** `cargo xtask test-boot --arch aarch64 --case ARM-B3`

<a id="arm-c"></a>
### ARM-C · Enabler · Qualify Arm devices

Arm runs the same storage and network fixtures with isolated queues. **Work area** `user/platform/src/arm/`, `kernel/hal/aarch64/src/smmu/`

<a id="arm-c1"></a>
#### ARM-C1 · Discover virt PCI and MSI

**Priority** P0 · **Status** Backlog · **Depends on** [ARM-B2](#arm-b2), [CON-C4](#con-c4)

- **Description** Reuse modern PCI VirtIO drivers.
- **How to implement** Decode ECAM and interrupt routing from the selected firmware description. Connect GIC ITS where present and expose the common broker resources.
- **Acceptance criteria** Arm enumerates input, block and net. Missing routing denies the affected device without hanging the console.
- **Check** `cargo xtask test-boot --arch aarch64 --case ARM-C1`

<a id="arm-c2"></a>
#### ARM-C2 · Isolate streams with SMMUv3

**Priority** P0 · **Status** Backlog · **Depends on** [ARM-C1](#arm-c1), [ARM-B3](#arm-b3), [DMA-A3](#dma-a3)

- **Description** Protect physical memory on the Arm profile.
- **How to implement** Map IORT or FDT requester relationships to stream IDs. Configure default-deny streams, per-group tables, command synchronization, cache ownership and fault events.
- **Acceptance criteria** SMMUv3 permits the assigned buffer and faults on an adjacent page. Uncovered streams cannot start.
- **Check** `cargo xtask test-boot --arch aarch64 --case ARM-C2`

<a id="arm-c3"></a>
#### ARM-C3 · Certify protected Arm I/O

**Priority** P0 · **Status** Backlog · **Depends on** [FS-C4](#fs-c4), [DMA-B5](#dma-b5), [NET-A2](#net-a2), [ARM-C2](#arm-c2)

- **Description** Close the Arm M6 checkpoint.
- **How to implement** Run the console, cold-storage, translated networking, reset and multi-CPU tests on virt with SMMUv3 and separate VM state.
- **Acceptance criteria** An Arm reboot verifies persisted hashes, a local packet crosses the virtual NIC and an invalid DMA leaves the canary intact.
- **Check** `cargo xtask test-boot --arch aarch64 --case ARM-C3`

<a id="gui"></a>
## Epic GUI · A usable graphical session

**Target** M7 · [Plan · Desktop and identity](plan.md#desktop-and-identity) · [Blueprint lines 697–724](main-blueprint.md#L697-L724) · [Index](#epic-index)

<a id="gui-a"></a>
### GUI-A · Enabler · Composite untrusted client buffers

Only the window server can paint the final display. **Work area** `user/compositor/`, `lib/protocol/window/`

<a id="gui-a1"></a>
#### GUI-A1 · Transfer framebuffer ownership

**Priority** P0 · **Status** Backlog · **Depends on** [IPC-A1](#ipc-a1), [BUS-A2](#bus-a2), [BOOT-C5](#boot-c5)

- **Description** Move display output to a dedicated process.
- **How to implement** Inject only the validated framebuffer handle and mode. Retire kernel drawing after transfer and supply a software back buffer with clipped integer blits.
- **Acceptance criteria** Color bars match reference pixels at two pitches. A second client cannot map scanout and serial rescue survives missing graphics.
- **Check** `cargo xtask test-boot --arch x86_64 --case GUI-A1`

<a id="gui-a2"></a>
#### GUI-A2 · Define surface state transitions

**Priority** P0 · **Status** Backlog · **Depends on** [BUS-A1](#bus-a1)

- **Description** Prevent stale buffer submissions.
- **How to implement** Encode create, configure, attach, commit, present and release with generation, size, stride, damage and frame serial. Limit client buffers and outstanding commits.
- **Acceptance criteria** A legal double-buffer sequence succeeds. Wrong owner, stale size, overflow and reuse before release are rejected.
- **Check** `cargo xtask test-host --case GUI-A2`

<a id="gui-a3"></a>
#### GUI-A3 · Composite committed frames

**Priority** P0 · **Status** Backlog · **Depends on** [GUI-A1](#gui-a1), [GUI-A2](#gui-a2), [IPC-C3](#ipc-c3)

- **Description** Prevent a client changing pixels during composition.
- **Desktop sequence** Land the Wayland-inspired surface protocol and user-mode compositor before desktop effects. Follow [desktop-ui.md](desktop-ui.md) for Spatial Glass & Matte-Surface, high-contrast vector geometry, optional frosted layers and spring motion. Nebula and Aurora are candidates. No desktop name has been selected.
- **Effects** Default to opaque surfaces on the CPU compositor. If a backdrop is needed, cache a wallpaper-only blur per session and invalidate it on lock or wallpaper change. Keep trusted labels opaque. Never sample another client's pixels for effects.
- **How to implement** Start with a bounded immutable copy of submitted pixels. Clip damage and alpha blend by z order. Draw trusted label and border in a final protected pass. Release buffers on death.
- **Acceptance criteria** Three moving windows match a reference screenshot. A malicious stride, hung client or forged border leaves other windows usable.
- **Check** `cargo xtask test-boot --arch x86_64 --case GUI-A3`

<a id="gui-a4"></a>
#### GUI-A4 · Present through VirtIO GPU

**Priority** P1 · **Status** Backlog · **Depends on** [GUI-A3](#gui-a3), [BUS-C2](#bus-c2)

- **Description** Provide an alternative to firmware scanout.
- **How to implement** Negotiate 2D resources, attach backing, set scanout, transfer damaged rectangles and flush. Invalidate client generation on display loss.
- **Acceptance criteria** A test frame appears on the virtual display. Failed reconfiguration restores software recovery without stale mappings.
- **Check** `cargo xtask test-boot --arch x86_64 --case GUI-A4`

<a id="gui-b"></a>
### GUI-B · Story · Control focus and trusted prompts

A person can tell which program receives input. **Work area** `user/seat/`, `user/compositor/src/focus/`, `user/login/`

<a id="gui-b1"></a>
#### GUI-B1 · Route input by seat and focus

**Priority** P0 · **Status** Backlog · **Depends on** [GUI-A3](#gui-a3), [CON-B1](#con-b1)

- **Description** Give ordinary events only to the focused client.
- **How to implement** Handle hit testing, keyboard focus, click, drag, resize, capture and release on disconnect. Isolate physical events from application synthesis.
- **Acceptance criteria** Clicking between overlapping surfaces changes the key recipient. An unfocused client receives no text and cannot retain a grab after death.
- **Check** `cargo xtask test-boot --arch x86_64 --case GUI-B1`

<a id="gui-b2"></a>
#### GUI-B2 · Implement secure attention

**Priority** P0 · **Status** Backlog · **Depends on** [GUI-B1](#gui-b1)

- **Review requirement** Protect origin indicators and approval prompts from client drawing, spoofing and input redirection. No raw GPU authority for apps.

- **Description** Make authentication and consent distinguishable.
- **How to implement** Reserve a physical chord and trust strip outside client geometry. Cancel grabs, freeze overlays and block capture and injected keys while trusted surfaces own the seat.
- **Acceptance criteria** A full-screen client cannot cover a permission prompt. Simulated app input cannot confirm it and losing the trusted process blanks the display.
- **Check** `cargo xtask test-boot --arch x86_64 --case GUI-B2`

<a id="gui-b3"></a>
#### GUI-B3 · Create the offline greeter

**Priority** P0 · **Status** Backlog · **Depends on** [GUI-B2](#gui-b2), [KEY-B2](#key-b2), [GUI-C1](#gui-c1)

- **Description** Start an isolated session after login.
- **How to implement** Load trusted greeter before apps. Submit a masked password only to auth, clear input on errors and pass the new root to a per-session launcher. Use disposable homes at this gate.
- **Acceptance criteria** Wrong input yields no desktop. A correct local login produces a fresh session with networking disabled.
- **Check** `cargo xtask test-boot --arch x86_64 --case GUI-B3`

<a id="gui-b4"></a>
#### GUI-B4 · Lock and tear down sessions

**Priority** P0 · **Status** Backlog · **Depends on** [GUI-B3](#gui-b3)

- **Description** Stop access across lock, logout and compositor crash.
- **How to implement** On lock gate display and input, invalidate approvals and pause sensitive jobs. On logout revoke the tree, close mounts and clear buffers. Restart a crashed compositor at a blank greeter.
- **Acceptance criteria** Lock blocks synthetic unlock. A second user sees no prior window or clipboard. A crashed compositor never exposes the old desktop.
- **Check** `cargo xtask test-boot --arch x86_64 --case GUI-B4`

<a id="gui-c"></a>
### GUI-C · Story · Open and edit local files

An offline user can complete a familiar desktop workflow. **Work area** `lib/ui/`, `user/apps/`, `user/shell/`

<a id="gui-c1"></a>
#### GUI-C1 · Provide shared controls

**Priority** P0 · **Status** Backlog · **Depends on** [MEM-A2](#mem-a2)

- **Description** Avoid duplicating widget logic across privileged screens.
- **How to implement** Build a small font, layout, text field, button, list and focus traversal layer over a software canvas. Cross-build the tiny-skia path and retain integer recovery rendering.
- **Toolkit decision** Prefer a declarative Rust view tree with Avalonia-style layouts, bindings and styles. Compare it with Qt-style widgets and a Tauri/Svelte-style isolated web view on the same form. Assess Skia versus tiny-skia separately as renderers. Measure startup, memory, binary size, keyboard navigation, accessibility, text quality and CPU frame time. Count runtime dependencies, review bridge permissions and choose one supported toolkit. Keep rendering and app logic in user mode.
- **Acceptance criteria** Golden controls render with clipped bounds at two scales. Keyboard-only navigation can activate and cancel dialogs.
- **Check** `cargo xtask test-host --case GUI-C1`

<a id="gui-c2"></a>
#### GUI-C2 · Launch and arrange applications

**Priority** P1 · **Status** Backlog · **Depends on** [GUI-C1](#gui-c1), [GUI-B3](#gui-b3), [GUI-B4](#gui-b4)

- **Description** Give users a shell with application identities.
- **How to implement** Implement launcher, task switcher, close, minimize, snap and workspace switching. Request app launches through the session manager with explicit initial handles.
- **Acceptance criteria** Three clients launch, move and close. Switching workspaces hides input as well as pixels and a crashed app disappears.
- **Check** `cargo xtask test-boot --arch x86_64 --case GUI-C2`

<a id="gui-c3"></a>
#### GUI-C3 · Edit through a file picker

**Priority** P0 · **Status** Backlog · **Depends on** [GUI-C2](#gui-c2), [FS-C4](#fs-c4)

- **Description** Expose directory browsing and a small text editor.
- **How to implement** Grant Files a scoped home view. Forward only a selected file endpoint to the editor. Use a staged save, sync and atomic replace with conflict reporting.
- **Acceptance criteria** Edit a note, close and reopen after cold boot. A concurrent change prompts conflict and an unselected sibling is inaccessible.
- **Check** `cargo xtask test-boot --arch x86_64 --case GUI-C3`

<a id="gui-c4"></a>
#### GUI-C4 · Run a terminal session

**Priority** P1 · **Status** Backlog · **Depends on** [GUI-C2](#gui-c2), [CON-C3](#con-c3)

- **Description** Expose the structured shell graphically.
- **How to implement** Implement a PTY pair, line discipline, bounded escape parser, scrolling and resize. Spawn the shell with explicitly delegated descriptors.
- **Acceptance criteria** A command runs interactively and survives resizing. Malformed control sequences stay bounded and child exit releases the PTY.
- **Check** `cargo xtask test-boot --arch x86_64 --case GUI-C4`

<a id="gui-c5"></a>
#### GUI-C5 · Certify the desktop workflow

**Priority** P0 · **Status** Backlog · **Depends on** [GUI-A4](#gui-a4), [GUI-B4](#gui-b4), [GUI-C3](#gui-c3), [GUI-C4](#gui-c4)

- **Description** Close M7 in a graphical VM.
- **How to implement** Drive login, focus, save, lock, denial, compositor restart and relaunch through QMP. Capture selected screenshots and independent disk hashes.
- **Acceptance criteria** The saved note survives, all three clients were isolated and no typed secret appears in traces or screenshots.
- **Check** `cargo xtask test-boot --arch x86_64 --case GUI-C5`

<a id="trust"></a>
## Epic TRUST · Authenticated boot and system images

**Target** M8 · [Plan · Installer updates and rescue](plan.md#installer-updates-and-rescue) · [Blueprint lines 1827–1838](main-blueprint.md#L1827-L1838) · [Index](#epic-index)

<a id="trust-a"></a>
### TRUST-A · Enabler · Bind the boot chain to one release

A change to any executable input is detected. **Work area** `boot/signing/`, `xtask/src/release/`, `profiles/secure/`

<a id="trust-a1"></a>
#### TRUST-A1 · Produce a signed release manifest

**Priority** P0 · **Status** Backlog · **Depends on** [BOOT-B3](#boot-b3), [LAB-B1](#lab-b1), [RIG-B1](#rig-b1)

- **Description** Bind system contents and boot inputs together.
- **How to implement** Canonicalize architecture, generation, schema range, artifact hashes, profile grants and system root hash. Sign synthetic release fixtures with a reviewed library and separate production signer interface. TRUST-A4 supplies the full block tree.
- **Acceptance criteria** An unchanged manifest verifies. A changed grant, version, target or artifact fails. No private key is packaged.
- **Check** `cargo xtask test-host --case TRUST-A1`

<a id="trust-a2"></a>
#### TRUST-A2 · Verify the service manifest before delegation

**Priority** P0 · **Status** Backlog · **Depends on** [TRUST-A1](#trust-a1), [BUS-A2](#bus-a2)

- **Description** Prevent an image from expanding service authority.
- **How to implement** Pass the signed manifest through the authenticated archive to init. Check release identity and program hashes before consuming the service graph. Remove lab overrides in secure builds.
- **Acceptance criteria** A replaced driver and altered init grant list are refused before launch. Only the explicitly built lab image accepts lab inputs.
- **Check** `cargo xtask test-boot --arch x86_64 --case TRUST-A2`

<a id="trust-a3"></a>
#### TRUST-A3 · Sign a complete Limine bundle

**Priority** P0 · **Status** Backlog · **Depends on** [TRUST-A1](#trust-a1), [RIG-B2](#rig-b2)

- **Description** Cover configuration and every module under Secure Boot.
- **How to implement** Build a minimal signed smoke bundle for the pinned loader. Include kernel and module hashes in the slot configuration, enroll its digest before signing and boot under the test trust chain. Exercise fallback substitution.
- **Acceptance criteria** The signed VM boots. Modified config, swapped module and unsigned EFI each fail before [QZ:USER].
- **Check** `cargo xtask test-boot --arch x86_64 --case TRUST-A3`

<a id="trust-a4"></a>
#### TRUST-A4 · Verify immutable system blocks

**Priority** P0 · **Status** Backlog · **Depends on** [TRUST-A1](#trust-a1), [FS-C1](#fs-c1)

- **Description** Authenticate reads of installed software.
- **How to implement** Build a block hash tree, bind the root in the release manifest and verify each read in an early user service before execution. Key caches by release identity.
- **Acceptance criteria** One modified executable block fails to load. An authentic neighboring block remains readable and mixed-slot caches fail.
- **Check** `cargo xtask test-boot --arch x86_64 --case TRUST-A4`

<a id="trust-b"></a>
### TRUST-B · Enabler · Choose and recover a boot slot

A bad trial cannot strand a machine on a broken release. **Work area** `boot/selector/`, `lib/protocol/bootctl/`

<a id="trust-b1"></a>
#### TRUST-B1 · Model redundant boot records

**Priority** P0 · **Status** Backlog · **Depends on** [FS-A1](#fs-a1)

- **Description** Survive torn boot-control updates.
- **How to implement** Store two checksummed sequence records with active, candidate, last-good, attempts and health. Treat these fields only as hints. Decrement tries durably before transfer.
- **Acceptance criteria** Every simulated interruption selects a valid record or recovery. Two failed trials select the allowed previous generation.
- **Check** `cargo xtask test-host --case TRUST-B1`

<a id="trust-b2"></a>
#### TRUST-B2 · Implement the signed EFI selector

**Priority** P0 · **Status** Backlog · **Depends on** [TRUST-B1](#trust-b1), [TRUST-A2](#trust-a2), [TRUST-A3](#trust-a3), [TRUST-A4](#trust-a4)

- **Description** Boot the permitted bundle for the chosen slot.
- **How to implement** Read bounded metadata, verify signature and generation compatibility, then chainload the chosen EFI image through firmware. Refuse unsafe downgrades. Keep separate signed rescue.
- **Acceptance criteria** A bad candidate falls back and two invalid bundles reach recovery. Editing the hint cannot select an unsigned payload.
- **Check** `cargo xtask test-boot --arch x86_64 --case TRUST-B2`

<a id="trust-b3"></a>
#### TRUST-B3 · Measure boot and enforce a security floor

**Priority** P1 · **Status** Backlog · **Depends on** [TRUST-B2](#trust-b2), [RIG-B3](#rig-b3)

- **Description** Distinguish measured from verified boot.
- **How to implement** Record firmware measurements and verify event-log replay against test TPM readings. Persist an authenticated minimum generation on supported hardware after confirming fallback compatibility.
- **Acceptance criteria** A below-floor image is refused. Missing TPM yields an explicit reduced-assurance result and never a measured-boot success.
- **Check** `cargo xtask test-boot --arch x86_64 --case TRUST-B3`

<a id="key"></a>
## Epic KEY · Identity, randomness and protected data

**Target** M7–M8 · [Plan · Desktop and identity](plan.md#desktop-and-identity) · [Blueprint lines 849–851](main-blueprint.md#L849-L851) · [Index](#epic-index)

<a id="key-a"></a>
### KEY-A · Enabler · Establish independent time and random sources

Secret-dependent features refuse to run before prerequisites are healthy. **Work area** `user/platform/src/time/`, `user/vault/src/random/`

<a id="key-a1"></a>
#### KEY-A1 · Provide a seeded random service

**Priority** P0 · **Status** Backlog · **Depends on** [BUS-C2](#bus-c2)

- **Description** Separate synthetic test randomness from real cryptographic use. For program ASLR, integrate the loader once PIE and relocation checks are available. Verify different user placements across boots and fail closed when required entropy is missing. Kernel randomization alone does not cover userspace.
- **How to implement** Use reviewed system RNG components seeded from validated firmware or CPU sources and VirtIO RNG in the VM. Handle source failures, reseed after resume or clone and never treat the Arm firmware warning as successful entropy.
- **Acceptance criteria** Known-answer fixtures pass. Missing sources block key creation and test seeds cannot be selected in release builds.
- **Check** `cargo xtask test-boot --arch x86_64 --case KEY-A1`

<a id="key-a2"></a>
#### KEY-A2 · Separate civil time from scheduling

**Priority** P0 · **Status** Backlog · **Depends on** [IPC-A3](#ipc-a3)

- **Description** Provide a confidence-qualified wall clock for certificates and updates.
- **How to implement** Combine a checked RTC reading with monotonic deltas and a stored lower bound. Support an explicit trusted correction path. Reject unreasonable jumps.
- **Acceptance criteria** Deadlines survive a clock correction. Invalid RTC, rollback or missing confidence disables protected network and update actions.
- **Check** `cargo xtask test-boot --arch x86_64 --case KEY-A2`

<a id="key-a3"></a>
#### KEY-A3 · Qualify a small user-space crypto library

**Priority** P0 · **Status** Backlog · **Depends on** [KEY-A1](#key-a1), [MEM-A2](#mem-a2)

- **Description** Implement the [crypto service design](docs/decisions/crypto-services.md) in safe Rust under `lib/crypto`. Keep key custody outside Quartz.
- **How to implement** Pin and review providers for hashing, authenticated encryption, public verification and private auth helpers. Use fixed versioned profiles, canonical key import, bounded allocations, the random service and explicit secret cleanup.
- **Acceptance criteria** Both target builds and independent vectors pass. Reject inconsistent key parameters, bad tags, malformed records and unavailable entropy. Verify no partial plaintext, secret logs or production test seeds. Document audit scope and require independent sign-off.
- **Check** `cargo xtask test-host --case KEY-A3`

<a id="key-b"></a>
### KEY-B · Story · Provision a local account

An owner can sign in offline and recover after losing a password. **Work area** `user/auth/`, `user/vault/src/wrap/`

<a id="key-b1"></a>
#### KEY-B1 · Define password records

**Priority** P0 · **Status** Backlog · **Depends on** [KEY-A1](#key-a1), [KEY-A3](#key-a3)

- **Description** Make guessing expensive and verification bounded.
- **Policy** Apply the [NIST enrollment and OWASP storage guidance](docs/decisions/crypto-services.md#login-and-at-rest-data). Test the local blocklist, length boundaries, concurrent attempt ceilings and independence of the verifier and home-key wrapping secret.
- **How to implement** Use a reviewed Argon2id library with random salts, versioned parameters and memory ceilings. Calibrate a profile and wipe temporary buffers.
- **Acceptance criteria** Reference vectors pass. Equal passwords yield different records and oversized parameters cannot exhaust the verifier.
- **Check** `cargo xtask test-host --case KEY-B1`

<a id="key-b2"></a>
#### KEY-B2 · Authenticate a session

**Priority** P0 · **Status** Backlog · **Depends on** [KEY-B1](#key-b1), [BUS-A2](#bus-a2)

- **Description** Issue fresh session roots only after verification.
- **How to implement** Run auth behind a private greeter endpoint. Rate-limit failures on monotonic time. Mint a new user-scoped session and revocation root per successful login.
- **Acceptance criteria** Wrong credentials and a forged badge yield no root. Two sign-ins have different generations and retry limits apply offline.
- **Check** `cargo xtask test-boot --arch x86_64 --case KEY-B2`

<a id="key-b3"></a>
#### KEY-B3 · Wrap a random home key

**Priority** P0 · **Status** Backlog · **Depends on** [KEY-B2](#key-b2)

- **Description** Separate password rotation from bulk re-encryption.
- **How to implement** Use a reviewed authenticated wrapping library and independent password and recovery slots. Confirm recovery secret once, store only wrapped material and update slots transactionally.
- **Acceptance criteria** Changing the password preserves data access. Old credentials, tampered envelopes and incorrect recovery secrets fail.
- **Check** `cargo xtask test-boot --arch x86_64 --case KEY-B3`

<a id="key-c"></a>
### KEY-C · Enabler · Protect home data and API credentials

Offline storage never contains reusable plaintext keys. **Work area** `user/vault/`, `user/orionfs/src/crypto/`

<a id="key-c1"></a>
#### KEY-C1 · Select the encrypted-volume format

**Priority** P0 · **Status** Backlog · **Depends on** [KEY-B3](#key-b3), [FS-B5](#fs-b5)

- **Description** Resolve crash and rollback behavior before writing private bytes.
- **How to implement** Document a reviewed implementation, key hierarchy, metadata coverage, authentication unit and nonce uniqueness across interrupted writes, restored snapshots and cloned volumes. Record independent review.
- **Acceptance criteria** The decision includes test vectors, restore/key-rotation steps and resolved review findings. Missing rollback guarantees block private-data use.
- **Check** Review

<a id="key-c2"></a>
#### KEY-C2 · Integrate encrypted storage

**Priority** P0 · **Status** Backlog · **Depends on** [KEY-C1](#key-c1), [FS-C3](#fs-c3), [DMA-B5](#dma-b5)

- **Description** Authenticate blocks before exposing contents to OrionFS.
- **How to implement** Implement the reviewed volume adapter with authenticated metadata and durable key generation handling. Mount the selected home after unlock, flush and invalidate all decrypted cache entries on close.
- **Acceptance criteria** Power-cut and restore fixtures retain valid data. A changed tag exposes no plaintext and raw-image scans find no test secret.
- **Check** `cargo xtask test-boot --arch x86_64 --case KEY-C2`

<a id="key-c3"></a>
#### KEY-C3 · Run the offline vault

**Priority** P0 · **Status** Backlog · **Depends on** [KEY-C2](#key-c2)

- **Description** Authorize signing and narrowly delegated API use.
- **How to implement** Start a networkless process with encrypted records, rotate and revoke by key generation. Allow fixed signing purposes and short-lived provider-bound credential leases only.
- **Acceptance criteria** A signing client gets a signature without private bytes. An ordinary agent cannot read a key, a rotated lease fails and the vault cannot open a socket.
- **Check** `cargo xtask test-boot --arch x86_64 --case KEY-C3`

<a id="key-c4"></a>
#### KEY-C4 · Delegate scoped operations on non-exportable keys

**Priority** P0 · **Status** Backlog · **Depends on** [KEY-C3](#key-c3), [BUS-A1](#bus-a1)

- **Description** Add private vault bindings for app-scoped key creation, seal, open, sign and public export.
- **How to implement** Bind rights to application, session, purpose and generation. Freeze inputs before consent and recheck authority before publication. Enforce nonce uniqueness across restore and concurrent use. Follow the [application contract](docs/decisions/crypto-services.md#application-contract).
- **Acceptance criteria** Synthetic clients cannot cross scopes, reuse revoked grants or access home, recovery or release keys. Test lock, logout, crash, rollback, replay, tamper and cancellation without leaking plaintext or overwriting existing output.
- **Check** `cargo xtask test-boot --arch x86_64 --case KEY-C4`

<a id="set"></a>
## Epic SET · Install, update and recover offline

**Target** M8 · [Plan · Installer updates and rescue](plan.md#installer-updates-and-rescue) · [Blueprint lines 805–833](main-blueprint.md#L805-L833) · [Index](#epic-index)

<a id="set-a"></a>
### SET-A · Story · Select a safe installation target

The owner sees exactly what will change before any write. **Work area** `user/installer/`, `tests/model/install/`

<a id="set-a1"></a>
#### SET-A1 · Calculate the install layout

**Priority** P0 · **Status** Backlog · **Depends on** [CON-A3](#con-a3), [TRUST-A1](#trust-a1)

- **Description** Use one sector-aware planner for dry run and execution.
- **How to implement** Compute aligned regions from the plan for the ESP, boot control, two padded system images, encrypted data and backup GPT. Include actual artifact sizes and reject overflow.
- **Acceptance criteria** 512-byte and 4Kn layouts fit both GPTs. Undersized disks, overlapping partitions and an oversized boot bundle fail without I/O.
- **Check** `cargo xtask test-host --case SET-A1`

<a id="set-a2"></a>
#### SET-A2 · Reject protected media

**Priority** P0 · **Status** Backlog · **Depends on** [SET-A1](#set-a1)

- **Description** Require positive identification of an expendable target.
- **How to implement** Bind candidate to device identity, attachment generation, capacity and current layout digest. Reject boot, mounted, populated, ambiguous, reference-PC and unmarked VM disks. Default discovery to read-only.
- **Acceptance criteria** An explicitly marked blank VM disk qualifies. Every rejected fixture records zero writes including a same-name hot swap.
- **Check** `cargo xtask test-host --case SET-A2`

<a id="set-a3"></a>
#### SET-A3 · Display Try, Install and Recover

**Priority** P0 · **Status** Backlog · **Depends on** [SET-A2](#set-a2), [GUI-C5](#gui-c5)

- **Description** Provide a keyboard-accessible destructive-action boundary.
- **How to implement** Show live mode first, disk identity, affected ranges, power and backup checks. Bind physical confirmation on a trusted surface to the exact plan digest and one-use target lease.
- **Acceptance criteria** Cancel and simulated input grant nothing. Changed geometry invalidates confirmation. Try mode cannot obtain a writable target.
- **Check** `cargo xtask test-boot --arch x86_64 --case SET-A3`

<a id="set-b"></a>
### SET-B · Story · Complete an independent cold install

An installed machine boots without the installer or a network. **Work area** `user/installer/src/writer/`, `boot/live/`, `user/login/`

<a id="set-b1"></a>
#### SET-B1 · Stage the offline payload

**Priority** P0 · **Status** Backlog · **Depends on** [TRUST-B2](#trust-b2), [SET-A1](#set-a1)

- **Description** Make all required files available before native USB storage.
- **How to implement** Load signed bounded modules from the live image. Check total RAM, chunk lengths and digest while streaming decompression. Provide only a verified source endpoint.
- **Acceptance criteria** Installation source remains available after source device removal. A damaged chunk or insufficient headroom aborts before writing.
- **Check** `cargo xtask test-boot --arch x86_64 --case SET-B1`

<a id="set-b2"></a>
#### SET-B2 · Write and verify the selected image

**Priority** P0 · **Status** Backlog · **Depends on** [SET-B1](#set-b1), [SET-A3](#set-a3), [DMA-B5](#dma-b5)

- **Description** Confine writes to one confirmed disk.
- **How to implement** Revalidate the lease and geometry immediately before use. Stage GPT, boot records, system slots and ESP contents, read back hashes, checkpoint progress and delay publishing the bootable entry.
- **Acceptance criteria** All writes match the approved ranges. Inject a cut at each stage. Resume only the matching plan after new confirmation and keep unrelated media identical.
- **Check** `cargo xtask test-boot --arch x86_64 --case SET-B2`

<a id="set-b3"></a>
#### SET-B3 · Provision and unlock the first home

**Priority** P0 · **Status** Backlog · **Depends on** [SET-B2](#set-b2), [KEY-C3](#key-c3)

- **Description** Finish installation without reusable plaintext credentials.
- **How to implement** Create the account and recovery envelope, format encrypted OrionFS, test unlock and bind the session home. Publish the signed boot entry last, flush and drop the disk lease.
- **Acceptance criteria** Fresh QEMU without media boots offline. The wrong password fails and a correct one opens the saved file. Disk and log scans contain no fixture password.
- **Check** `cargo xtask test-boot --arch x86_64 --case SET-B3`

<a id="set-c"></a>
### SET-C · Story · Roll back and restore user data

An owner can recover from an unbootable update or a lost drive. **Work area** `user/update/`, `user/recovery/`, `tests/qemu/upgrade/`

<a id="set-c1"></a>
#### SET-C1 · Verify update metadata

**Priority** P0 · **Status** Backlog · **Depends on** [TRUST-A1](#trust-a1), [KEY-A2](#key-a2)

- **Description** Separate vendor policy from an untrusted download.
- **How to implement** Use a reviewed TUF client with pinned root, threshold roles, version, expiry and length checks. Start with signed offline fixtures and persist trusted versions durably.
- **Acceptance criteria** Rotated roots and valid metadata pass. Expired, replayed, mixed or truncated metadata fails without touching a slot.
- **Check** `cargo xtask test-host --case SET-C1`

<a id="set-c2"></a>
#### SET-C2 · Stage a trial upgrade

**Priority** P0 · **Status** Backlog · **Depends on** [SET-C1](#set-c1), [SET-B3](#set-b3), [TRUST-B3](#trust-b3)

- **Description** Preserve the active release until its replacement is healthy.
- **Additional acceptance** Measure time to apply a synthetic emergency fix. Test signed service replacement with restart when compatible, reboot for kernel changes, health checks and rollback without bypassing security floors.
- **How to implement** Write only inactive system and boot assets, verify and flush, then request a trial. Require storage and session health before promotion. Block incompatible irreversible migrations.
- **Acceptance criteria** A healthy trial promotes once. Two failed boots roll back with home data intact. A cut before activation keeps the old selection.
- **Rollout** Advance a synthetic canary cohort only after health checks. Inject a regression, halt promotion and exercise automatic rollback before wider deployment.
- **Check** `cargo xtask test-boot --arch x86_64 --case SET-C2`

<a id="set-c3"></a>
#### SET-C3 · Back up a consistent snapshot

**Priority** P0 · **Status** Backlog · **Depends on** [SET-B3](#set-b3), [FS-C3](#fs-c3)

- **Description** Move recoverable data off the system disk.
- **How to implement** Export a pinned snapshot to a separate encrypted target with authenticated manifests and an independently recoverable key. Verify all chunks before marking complete.
- **Acceptance criteria** Restoring to a blank VM matches file and metadata hashes. Missing chunks, interrupted export and incorrect recovery material fail safely.
- **Check** `cargo xtask test-boot --arch x86_64 --case SET-C3`

<a id="set-c4"></a>
#### SET-C4 · Build signed rescue media

**Priority** P0 · **Status** Backlog · **Depends on** [SET-C2](#set-c2), [SET-C3](#set-c3)

- **Description** Recover when the installed ESP or login cannot start.
- **How to implement** Include read-only diagnostics, verified export, recovery-key unlock, restore and boot repair as separate trusted actions. Keep destructive writer access scoped per operation.
- **Acceptance criteria** A damaged ESP can be repaired offline. A bad recovery key, corrupted backup or cancelled repair produces zero unintended writes.
- **Check** `cargo xtask test-boot --arch x86_64 --case SET-C4`

<a id="set-c5"></a>
#### SET-C5 · Rehearse the full disk lifecycle

**Priority** P0 · **Status** Backlog · **Depends on** [SET-C4](#set-c4)

- **Description** Close M8 with an isolated multi-disk fixture.
- **How to implement** Automate install, eject, fresh boot, login, update failure, rollback, lost disk and restore. Compare outside-range and full-file hashes from the host.
- **Acceptance criteria** No secondary disk changes, all expected generations match and the restored account opens the original note.
- **Check** `cargo xtask test-boot --arch x86_64 --case SET-C5`

<a id="net"></a>
## Epic NET · Scoped sockets and trustworthy transport

**Target** M9 · [Plan · Network and secrets](plan.md#network-and-secrets) · [Blueprint lines 1482–1498](main-blueprint.md#L1482-L1498) · [Index](#epic-index)

<a id="net-a"></a>
### NET-A · Enabler · Move local packets through sys-net

A guest reaches a controlled peer through a supervised driver. **Work area** `user/drivers/virtio-net/`, `user/net/stack/`

<a id="net-a1"></a>
#### NET-A1 · Exchange Ethernet frames

**Priority** P0 · **Status** Backlog · **Depends on** [BUS-C3](#bus-c3), [RIG-A4](#rig-a4)

- **Description** Implement one RX and TX queue without offloads.
- **How to implement** Post bounded buffers, validate used lengths and headers, replenish credits and signal link changes. Keep driver and stack in separate processes.
- **Acceptance criteria** A local fixture exchanges packets in both directions. Short completions and saturated TX return bounded errors.
- **Check** `cargo xtask test-boot --arch x86_64 --case NET-A1`

<a id="net-a2"></a>
#### NET-A2 · Integrate smoltcp

**Priority** P0 · **Status** Backlog · **Depends on** [NET-A1](#net-a1), [CON-C4](#con-c4)

- **Description** Provide a repeatable IP test without internet.
- **How to implement** Adapt the queue to a bounded packet pool, monotonic poll deadlines and an event loop. Configure a static lab address, ARP, UDP echo and TCP connection.
- **Acceptance criteria** The isolated peer observes the expected payload. Packet loss triggers retransmission and disconnect releases the socket.
- **Check** `cargo xtask test-boot --arch x86_64 --case NET-A2`

<a id="net-a3"></a>
#### NET-A3 · Acquire IPv4 configuration

**Priority** P0 · **Status** Backlog · **Depends on** [NET-A2](#net-a2)

- **Description** Move from fixtures to leased addresses.
- **How to implement** Add DHCP address, route and DNS lifetimes with renewal, expiry and link-change handling. Keep a static recovery profile separate.
- **Acceptance criteria** A short lease renews. Expiry removes routes and a new link cannot inherit the old DNS server.
- **Check** `cargo xtask test-boot --arch x86_64 --case NET-A3`

<a id="net-a4"></a>
#### NET-A4 · Support IPv6 interfaces

**Priority** P1 · **Status** Backlog · **Depends on** [NET-A3](#net-a3)

- **Description** Apply the same gateway policy on both families.
- **How to implement** Add neighbor discovery, address validity, scope IDs and path MTU handling. Bind sockets and routes to the selected interface.
- **Acceptance criteria** A dual-stack fixture survives an MTU reduction. A stale interface and scoped link-local address cannot bypass policy.
- **Check** `cargo xtask test-boot --arch x86_64 --case NET-A4`

<a id="net-b"></a>
### NET-B · Story · Delegate only a permitted connection

An app can use an approved service without seeing raw networking. **Work area** `user/net/gateway/`, `lib/protocol/net/`

<a id="net-b1"></a>
#### NET-B1 · Define destination grants

**Priority** P0 · **Status** Backlog · **Depends on** [BUS-A1](#bus-a1)

- **Description** Represent an app’s permitted egress.
- **How to implement** Bind a badged request to principal, allowed host, protocol, port, direction, TTL and byte quota. Normalize literal IPs and names before matching.
- **Acceptance criteria** A permitted request yields one limited grant. Alternate ports, expired grants, loopback and private addresses fail by default.
- **Check** `cargo xtask test-host --case NET-B1`

<a id="net-b2"></a>
#### NET-B2 · Resolve through the gateway

**Priority** P0 · **Status** Backlog · **Depends on** [NET-B1](#net-b1), [NET-A4](#net-a4)

- **Description** Prevent untrusted DNS and destination changes.
- **How to implement** Keep DNS sockets in sys-net. Bound response parsing, follow limited aliases, validate every answer, pin the chosen IP and repeat checks on reconnect or redirect.
- **Acceptance criteria** A changing answer to a denied address opens no socket. DNS timeout releases the request and a valid name connects.
- **Check** `cargo xtask test-boot --arch x86_64 --case NET-B2`

<a id="net-b3"></a>
#### NET-B3 · Expose revocable sockets

**Priority** P0 · **Status** Backlog · **Depends on** [NET-B2](#net-b2), [DMA-B5](#dma-b5)

- **Description** Give apps a stream with backpressure.
- **How to implement** Broker connect, read, write, shutdown and readiness with byte accounting and cancellation. Keep listeners and raw endpoint handles out of the default namespace.
- **Acceptance criteria** A scoped client transfers the allowed bytes. Revocation wakes waiters, excess data and unsolicited listen fail.
- **Check** `cargo xtask test-boot --arch x86_64 --case NET-B3`

<a id="net-c"></a>
### NET-C · Enabler · Validate the TLS boundary

Clients can distinguish a real service from an untrusted endpoint. **Work area** `user/net/tls/`, `tests/qemu/tls/`

<a id="net-c1"></a>
#### NET-C1 · Port rustls with explicit providers

**Priority** P0 · **Status** Backlog · **Depends on** [NET-B3](#net-b3), [KEY-A2](#key-a2), [KEY-A1](#key-a1), [RIG-B1](#rig-b1)

- **Description** Drive TLS records over the socket endpoint.
- **Post-quantum trial** Exercise a reviewed rustls X25519MLKEM768 integration against a synthetic peer on both targets. Check resource limits, entropy failure, interoperability and rejection of fallback when hybrid is required. Record unsupported targets explicitly.
- **How to implement** Cross-build the unbuffered API and reviewed crypto provider. Supply validated time, entropy and signed roots. Bound input buffers and honor partial writes and cancellation.
- **Acceptance criteria** A local test chain negotiates the configured protocol. Unknown CA, bad hostname, expiry or unset time fails before sending application data.
- **Check** `cargo xtask test-boot --arch x86_64 --case NET-C1`

<a id="net-c2"></a>
#### NET-C2 · Bind credentials to verified peers

**Priority** P0 · **Status** Backlog · **Depends on** [NET-C1](#net-c1), [KEY-C3](#key-c3)

- **Description** Keep bearer headers inside one provider-specific service.
- **How to implement** Pass a vault lease to the credential service. Allow fixed operation schemas, host and path only. Inject authorization after handshake and prohibit redirect forwarding.
- **Acceptance criteria** A synthetic token reaches just the expected TLS peer. App memory, logs, denied handshakes and redirected requests contain no token.
- **Check** `cargo xtask test-boot --arch x86_64 --case NET-C2`

<a id="net-c3"></a>
#### NET-C3 · Certify scoped connectivity

**Priority** P0 · **Status** Backlog · **Depends on** [NET-C2](#net-c2)

- **Review requirement** Test denied background connection attempts, destination substitution, post-revocation sends and direct NIC requests. Allow only gateway-authorized destinations. Test that the vault has no network grant.

- **Description** Close M9 against isolated fixtures.
- **How to implement** Trace DNS and gateway decisions while revoking an active stream, rotating a test key and killing sys-net. Reconnect explicitly under a fresh grant.
- **Acceptance criteria** Only approved packets appear, old credentials fail and the client receives a bounded error without duplicate submission.
- **Check** `cargo xtask test-boot --arch x86_64 --case NET-C3`

<a id="app"></a>
## Epic APP · Native packages and sandboxed apps

**Target** M10 · [Plan · Applications](plan.md#applications) · [Blueprint lines 1947–2011](main-blueprint.md#L1947-L2011) · [Index](#epic-index)

<a id="app-a"></a>
### APP-A · Story · Install, launch and roll back apps

Users can install signed software without silently expanding access. **Work area** `user/pkg/`, `lib/rt/`, `user/apps/settings/`

<a id="app-a1"></a>
#### APP-A1 · Define application bundles

**Priority** P0 · **Status** Backlog · **Depends on** [TRUST-A1](#trust-a1), [MEM-A2](#mem-a2)

- **Description** Give each package an identity and declared needs.
- **Execution profiles** Native Rust ELF and portable Wasm are first-class user-mode packages. Keep unmodified Linux programs in the separate optional compatibility path [EVOLVE-D6](#evolve-d6). Never silently route a package into another profile.
- **How to implement** Encode publisher, digest, kind, target, ABI, dependencies, capability reasons, state schema and rollback metadata. Validate lengths and deterministic serialization.
- **Acceptance criteria** A signed ELF and Wasm package round-trip. Bad target, duplicate path, incompatible ABI and altered permissions fail.
- **Check** `cargo xtask test-host --case APP-A1`

<a id="app-a2"></a>
#### APP-A2 · Install by content hash

**Priority** P0 · **Status** Backlog · **Depends on** [APP-A1](#app-a1), [SET-C1](#set-c1), [FS-C3](#fs-c3)

- **Description** Maintain atomic versions under storage quotas.
- **How to implement** Resolve pinned dependencies, stage and verify blobs, switch one activation root and retain previous state. Keep active generations pinned until exit.
- **Acceptance criteria** An interrupted upgrade keeps the old version. A running process survives replacement and unreferenced blobs are reclaimed later.
- **Private settings** Use one bundle format. Remove app-owned settings on uninstall while preserving user documents. Test rollback of incompatible migrations and deny cross-app writes.
- **Check** `cargo xtask test-boot --arch x86_64 --case APP-A2`

<a id="app-a3"></a>
#### APP-A3 · Broker launch and consent

**Priority** P0 · **Status** Backlog · **Depends on** [APP-A2](#app-a2), [GUI-B2](#gui-b2)

- **Description** Apply only the intersection of approved rights.
- **How to implement** Present changes in Settings. Bind grants to publisher and package digest, intersect with session and parent authority and inject endpoints at launch. Sandbox migrations.
- **Acceptance criteria** A selected directory works. A new permission blocks unattended launch until approved. Removing a grant revokes the running app’s endpoint.
- **Check** `cargo xtask test-boot --arch x86_64 --case APP-A3`

<a id="app-a4"></a>
#### APP-A4 · Ship a native developer example

**Priority** P1 · **Status** Backlog · **Depends on** [APP-A3](#app-a3)

- **Description** Let a developer build a program outside the OS tree.
- **Native sample** Build the note reader as a Rust ELF using orion-rt and GUI-C1. Run in a separate user process with a surface and a picked file only.
- **How to implement** Package runtime stubs, ABI headers, debug symbols, manifest tooling and an isolated development signing profile. Build and launch a sample note reader.
- **Acceptance criteria** The sample reads only a picked file. Production refuses its development signature and an incompatible runtime reports the needed ABI.
- **Check** Build

<a id="app-a5"></a>
#### APP-A5 · Expose the app crypto SDK and test post-quantum profiles

**Priority** P1 · **Status** Backlog · **Depends on** [APP-A3](#app-a3), [KEY-C4](#key-c4)

- **Description** Provide typed local verify and granted seal, open and sign operations under the [provider gates](docs/decisions/crypto-services.md#post-quantum-transition-and-provider-gates).
- **How to implement** Use generated vault bindings. Test ML-DSA signatures and ML-KEM key establishment within a reviewed protocol with independent synthetic fixtures. Keep unqualified providers lab-only.
- **Acceptance criteria** Both profiles handle known vectors and deny wrong purpose, malformed encodings, silent downgrade, stale grants and cross-app requests. Validate safe file publication under cancellation and interrupted writes.
- **Check** `cargo xtask test-boot --arch all --case APP-A5`

<a id="app-b"></a>
### APP-B · Story · Execute a constrained Wasm tool

Untrusted tools cannot escape the authority and resources granted for a run. **Work area** `user/wasm/`, `lib/protocol/wasm/`, `tests/model/wasm/`

<a id="app-b1"></a>
#### APP-B1 · Evaluate the interpreter on both targets

**Priority** P0 · **Status** Backlog · **Depends on** [MEM-A2](#mem-a2)

- **Description** Keep dynamic executable mappings unnecessary.
- **How to implement** Build wasmi against the guest allocation layer. Validate modules, restrict features and allowlist imports before instantiation. Record dependency size and unsupported instructions.
- **Language checks** Use equivalent Rust, C# and Go fixtures. Record compiler and runtime requirements, WASI imports, GC, threading, size and cold start. Distinguish supported combinations from ones needing an unavailable runtime. Never add ambient host access to make a module run.
- **Acceptance criteria** A tiny arithmetic module runs on the host and cross-builds for both guests. A malformed module and undeclared import fail validation.
- **Check** `cargo xtask test-host --case APP-B1`

<a id="app-b2"></a>
#### APP-B2 · Isolate each runner

**Priority** P0 · **Status** Backlog · **Depends on** [APP-B1](#app-b1), [APP-A3](#app-a3), [SMP-A4](#smp-a4)

- **Description** Charge interpreter and host calls to the same budget.
- **How to implement** Spawn a user process per trust domain. Bound fuel, memory, tables, recursion, output and host work. Interrupt blocked calls on deadline and reclaim the process.
- **Acceptance criteria** Infinite loops, allocation storms and blocked imports time out without starving the desktop. No per-run objects remain.
- **Check** `cargo xtask test-boot --arch x86_64 --case APP-B2`

<a id="app-b3"></a>
#### APP-B3 · Expose a small WASI surface

**Priority** P0 · **Status** Backlog · **Depends on** [APP-B2](#app-b2), [CON-C1](#con-c1), [GUI-A3](#gui-a3)

- **Description** Make selected files and a single drawing surface useful.
- **How to implement** Implement explicit Preview 1 imports for bounded I/O, preopened descriptors and monotonic time. Check guest ranges before copying. Back each descriptor with one handle held by the runner and add no second permission table. Isolate drawing in a versioned custom interface.
- **Acceptance criteria** A signed viewer reads a chosen file. Missing preopens, forged descriptors, out-of-bounds memory, sibling files and sockets are denied. The same denial fixtures return the same errors from a native client and a Wasm client.
- **Check** `cargo xtask test-boot --arch x86_64 --case APP-B3`

<a id="app-b4"></a>
#### APP-B4 · Verify package portability

**Priority** P1 · **Status** Backlog · **Depends on** [ARM-C3](#arm-c3), [APP-A4](#app-a4), [APP-A5](#app-a5), [APP-B3](#app-b3), [PAR-A1](#par-a1)

- **Description** Run the same Wasm bytes across the two emulator profiles.
- **How to implement** Build a small portable guest in the SDK, package once and run the same input, resource limits and negative cases on each compatible guest image.
- **Acceptance criteria** Both results match by digest. Unsupported imports and over-budget modules give the same errors.
- **Check** `cargo xtask test-boot --arch all --case APP-B4`

<a id="api"></a>
## Epic API · Native streaming SDK and provider adapters

**Target** M10 · [Plan · Native protocol implementation](plan.md#native-protocol-implementation) · [Blueprint lines 1568–1581](main-blueprint.md#L1568-L1581) · [Index](#epic-index)

<a id="api-a"></a>
### API-A · Enabler · Build an offline-testable protocol stack

Network framing and tool arguments are validated before use. **Work area** `lib/agent-sdk/`, `user/provider/src/wire/`, `host/mock-providers/`

<a id="api-a1"></a>
#### API-A1 · Type the public SDK

**Priority** P0 · **Status** Backlog · **Depends on** [BUS-A1](#bus-a1)

- **Description** Keep apps independent of vendor message formats.
- **How to implement** Define start, next_event, cancel, review, apply and discard. Send attachment handles separately and normalize text, usage, proposal, error and terminal events. Include request IDs and limits.
- **Acceptance criteria** An app fixture streams a response then cancels. Embedded handle numbers and forged approval fields grant nothing.
- **Check** `cargo xtask test-host --case API-A1`

<a id="api-a2"></a>
#### API-A2 · Implement bounded HTTP/1.1

**Priority** P0 · **Status** Backlog · **Depends on** [API-A1](#api-a1)

- **Description** Submit structured JSON through one authenticated origin.
- **How to implement** Encode fixed POST targets and validated headers. Parse status, partial headers, content length and chunked bodies incrementally. Limit bytes, header count and time.
- **Acceptance criteria** Split a response at every byte. Conflicting lengths, malformed chunks, header injection, redirects and early EOF produce no executable event.
- **Check** `cargo xtask test-host --case API-A2`

<a id="api-a3"></a>
#### API-A3 · Parse server-sent events

**Priority** P0 · **Status** Backlog · **Depends on** [API-A2](#api-a2)

- **Description** Preserve stream semantics across arbitrary read boundaries.
- **How to implement** Buffer UTF-8 incrementally, normalize line endings, combine data lines and bound each event and total response. Track terminal versus truncated streams.
- **Acceptance criteria** Multibyte splits, comments and pings preserve text. A missing terminator, oversized payload and malformed JSON fail without a tool invocation.
- **Check** `cargo xtask test-host --case API-A3`

<a id="api-a4"></a>
#### API-A4 · Create deterministic mock providers

**Priority** P0 · **Status** Backlog · **Depends on** [API-A3](#api-a3)

- **Description** Support integration tests with no external credentials.
- **How to implement** Store synthetic transcripts under versioned fixtures. Serve success, refusal, throttling, delayed events, duplicate calls, TLS errors and disconnects through a controlled peer.
- **Acceptance criteria** Fixtures replay identically under several chunk schedules. A network trace proves offline tests never contact vendor services.
- **Check** `cargo xtask test-host --case API-A4`

<a id="api-b"></a>
### API-B · Story · Use either provider over native HTTPS

A user can distinguish a model call from a full agent runtime. **Work area** `user/provider/src/adapters/`, `profiles/providers/`

<a id="api-b1"></a>
#### API-B1 · Adapt Claude Messages

**Priority** P0 · **Status** Backlog · **Depends on** [API-A4](#api-a4)

- **Description** Translate tool requests without executing untrusted fragments.
- **How to implement** Map the plan’s Messages route, signed API version, model, messages, max tokens and tool schema. Assemble indexed content and partial JSON. Match tool_result to tool_use only after message completion.
- **Acceptance criteria** The fixture produces ordered text and one validated tool proposal. Refusal, truncated input and wrong IDs never issue a call.
- **Check** `cargo xtask test-host --case API-B1`

<a id="api-b2"></a>
#### API-B2 · Adapt OpenAI Responses

**Priority** P0 · **Status** Backlog · **Depends on** [API-A4](#api-a4)

- **Description** Implement the independent Orion tool loop.
- **How to implement** Encode input, model, tools and streaming with storage disabled where supported. Accumulate by item and call ID, retain required prior items and correlate function_call_output on successful completion.
- **Acceptance criteria** Interleaved tool deltas stay separate. Failed or incomplete responses yield no executable proposals and the UI labels this Responses.
- **Check** `cargo xtask test-host --case API-B2`

<a id="api-b3"></a>
#### API-B3 · Send requests through the credential service

**Priority** P0 · **Status** Backlog · **Depends on** [API-B1](#api-b1), [API-B2](#api-b2), [NET-C3](#net-c3)

- **Description** Keep model selection and TLS policy outside app control.
- **How to implement** Validate signed provider profiles, available models, fixed destinations and allowed headers. Pass typed requests through the gateway with bounded event buffering and deadlines.
- **Acceptance criteria** Both mock TLS peers stream into the SDK. An unauthorized model, changed host and invalid chain fail before disclosing any secret.
- **Check** `cargo xtask test-boot --arch x86_64 --case API-B3`

<a id="api-b4"></a>
#### API-B4 · Make cost and retry behavior explicit

**Priority** P0 · **Status** Backlog · **Depends on** [API-B3](#api-b3)

- **Description** Prevent silent duplicate spend or tool effects.
- **How to implement** Reserve turn, token, output and spend limits before dispatch. Enforce cancellation and bounded retry guidance only on known-safe failures. Store uncertain request status for reconciliation.
- **Acceptance criteria** Rate limits back off within budget. A lost response never replays a billable operation and cancellation ends local consumption.
- **Check** `cargo xtask test-boot --arch x86_64 --case API-B4`

<a id="agt"></a>
## Epic AGT · Reviewed actions from Files, shell and Assistant

**Target** M10 · [Plan · One complete workflow](plan.md#one-complete-workflow) · [Blueprint lines 852–867](main-blueprint.md#L852-L867) · [Index](#epic-index)

<a id="agt-a"></a>
### AGT-A · Enabler · Authorize exactly one job

An untrusted model can propose actions without gaining authority. **Work area** `user/agent/src/policy/`, `lib/protocol/intent/`

<a id="agt-a1"></a>
#### AGT-A1 · Define typed intents

**Priority** P0 · **Status** Backlog · **Depends on** [API-A1](#api-a1)

- **Description** Reduce provider requests to a closed set of local actions.
- **How to implement** Specify read, chart, patch and allowlisted test schemas with bounds and explicit targets. Reject unknown properties, untyped shell strings and implicit destinations.
- **Acceptance criteria** Valid fixtures produce typed proposals. Instructions embedded in filenames or page text cannot add a grant.
- **Check** `cargo xtask test-host --case AGT-A1`

<a id="agt-a2"></a>
#### AGT-A2 · Mint trusted approval receipts

**Priority** P0 · **Status** Backlog · **Depends on** [AGT-A1](#agt-a1), [GUI-B2](#gui-b2), [KEY-B2](#key-b2)

- **Review requirement** Scope approval to the authorized branch and paths. Deny whole-volume snapshot traversal and stale approval after a restart.

- **Description** Prevent forged, stale and replayed consent.
- **How to implement** Have trusted UI issue one-use receipts bound to principal, session, operation, destination, target identity, generations, digest and expiry. Revalidate at use and invalidate on lock.
- **Acceptance criteria** Changed bytes, navigation, a second use or a locked session denies execution. An exact approved action works once.
- **Check** `cargo xtask test-boot --arch x86_64 --case AGT-A2`

<a id="agt-a3"></a>
#### AGT-A3 · Prepare an export preview

**Priority** P0 · **Status** Backlog · **Depends on** [AGT-A2](#agt-a2), [FS-C3](#fs-c3)

- **Description** Separate local read permission from cloud disclosure.
- **How to implement** Pin selected files, build a bounded context manifest, exclude secrets and hidden metadata by default and show exact bytes, recipient and estimated spend. Bind transfer to preview hash.
- **Acceptance criteria** A read-only local task emits no traffic. Changing a file requires fresh consent and a declined export sends zero bytes.
- **Check** `cargo xtask test-boot --arch x86_64 --case AGT-A3`

<a id="agt-a4"></a>
#### AGT-A4 · Own the agent session

**Priority** P0 · **Status** Backlog · **Depends on** [AGT-A2](#agt-a2), [KEY-C3](#key-c3), [API-B4](#api-b4)

- **Description** Coordinate subagents, cancellation and redacted history.
- **How to implement** Keep a job state machine in the broker. Allocate strict child subsets and cumulative limits. On cancel or logout revoke handles, stop children, expire approvals and record encrypted decision metadata.
- **Acceptance criteria** Nested budgets cannot exceed the parent. Lock prevents late execution and an audit scan finds no raw prompt, attachment or key.
- **Check** `cargo xtask test-boot --arch x86_64 --case AGT-A4`

<a id="agt-a5"></a>
#### AGT-A5 · Make the decision log tamper-evident

**Priority** P1 · **Status** Backlog · **Depends on** [AGT-A4](#agt-a4)

- **Description** Let a user detect later edits to the record of agent activity.
- **How to implement** Append encrypted records for each grant, branch path touched and publish decision. Include the previous record’s hash in each one and anchor the chain head in the vault. Show verification status in the job history.
- **Acceptance criteria** Editing, dropping, reordering or truncating records is detected. A normal restart verifies cleanly and no prompt, file content or key appears. Documentation states that a compromised kernel or vault is outside this guarantee.
- **Check** `cargo xtask test-boot --arch x86_64 --case AGT-A5`

<a id="agt-b"></a>
### AGT-B · Story · Produce a chart or a reviewed code change

A user can safely get useful work from untrusted input. **Work area** `user/tools/`, `user/agent/src/jobs/`, `user/apps/assistant/`

<a id="agt-b1"></a>
#### AGT-B1 · Render a CSV locally

**Priority** P0 · **Status** Backlog · **Depends on** [AGT-A4](#agt-a4), [APP-B3](#app-b3)

- **Description** Exercise a useful no-network tool.
- **How to implement** Spawn a signed Wasm chart helper with one read descriptor and one surface. Bound row count, fields and layout. Treat formula-like values as data.
- **Acceptance criteria** A fixture renders expected bars. A malformed CSV yields an error. The helper cannot read siblings or open a socket.
- **Check** `cargo xtask test-boot --arch x86_64 --case AGT-B1`

<a id="agt-b2"></a>
#### AGT-B2 · Prepare an isolated code branch

**Priority** P0 · **Status** Backlog · **Depends on** [AGT-A3](#agt-a3), [AGT-A4](#agt-a4), [APP-B2](#app-b2)

- **Description** Run edits and tests without touching the actual checkout.
- **How to implement** Create a disposable project head with secret and hook exclusions, limited writable paths and explicit read-only tools. Launch approved test executables using argument arrays, clean environment and bounded output.
- **Acceptance criteria** A passing and failing test are reported. A hook, undeclared program or path escape cannot mutate the base tree. Unrelated processes cannot list or open the branch.
- **Check** `cargo xtask test-boot --arch x86_64 --case AGT-B2`

<a id="agt-b3"></a>
#### AGT-B3 · Review and publish selected changes

**Priority** P0 · **Status** Backlog · **Depends on** [AGT-B2](#agt-b2), [AGT-A5](#agt-a5), [AGT-B6](#agt-b6)

- **Description** Protect against changes between review and commit.
- **How to implement** Extend the isolated reviewer from [AGT-B6](#agt-b6) to show file diffs, deletes, binary and mode changes. Bind selected changes to an approved digest and both generations. Use one VFS transaction for apply or drop the branch on discard.
- **Acceptance criteria** A subset applies atomically. Concurrent edits, reordered proposals, denied changes and cancellation leave the base unchanged.
- **Check** `cargo xtask test-boot --arch x86_64 --case AGT-B3`

<a id="agt-b4"></a>
#### AGT-B4 · Connect the provider tool loop

**Priority** P0 · **Status** Backlog · **Depends on** [AGT-B3](#agt-b3), [AGT-B1](#agt-b1)

- **Description** Return only approved bounded results.
- **How to implement** Correlate completed call IDs and validated intents, reserve each effect once, request separate outbound approval and encode provider-specific results. Stop at budget, denial or terminal error.
- **Acceptance criteria** A duplicate provider event runs the tool once. A webpage instruction and an interrupted stream cannot cause a second action.
- **Check** `cargo xtask test-boot --arch x86_64 --case AGT-B4`

<a id="agt-b5"></a>
#### AGT-B5 · Ship the Assistant experience

**Priority** P0 · **Status** Backlog · **Depends on** [AGT-B4](#agt-b4), [GUI-C4](#gui-c4)

- **Description** Let users start and stop jobs from everyday apps.
- **How to implement** Connect a desktop window, Files selection and shell command to the same SDK. Show provider, mode, context, costs, status, cancellation and review. Provide an honest offline fixture mode and a switch to disable all agent services.
- **Acceptance criteria** All three surfaces complete a local chart and a mock reviewed patch. Denial or disconnection preserves edits and cannot silently change provider.
- **Check** `cargo xtask test-boot --arch x86_64 --case AGT-B5`

<a id="agt-b6"></a>
#### AGT-B6 · Review an offline mock patch

**Priority** P0 · **Status** Backlog · **Depends on** [GUI-C5](#gui-c5), [AGT-A2](#agt-a2), [API-A4](#api-a4), [FS-C3](#fs-c3)

- **Description** Close v0.1 with a complete reviewed edit that needs no network or vault.
- **How to implement** Place a recorded mock proposal on a private branch. Run the diff reviewer as its own process with read-only handles to both pinned heads and one surface. Have trusted UI issue the receipt and a separate service holding the publish grant apply it. Run no provider call, Wasm module or project command.
- **Acceptance criteria** Accept publishes exactly the reviewed digest. Reject, a changed base, self-approval by the coordinator and a write by the reviewer leave the base unchanged. No other process can list or open the branch before acceptance. Evidence is labelled mock and uses synthetic data only.
- **Check** `cargo xtask test-boot --arch x86_64 --case AGT-B6`

<a id="link"></a>
## Epic LINK · Codex, Claude and browser companions

**Target** M10 · [Plan · Chrome and other applications](plan.md#chrome-and-other-applications) · [Blueprint lines 435–461](main-blueprint.md#L435-L461) · [Index](#epic-index)

<a id="link-a"></a>
### LINK-A · Enabler · Pair an isolated companion

External runtimes receive only a specifically exported workspace. **Work area** `host/companion/`, `user/agent/src/bridge/`

<a id="link-a1"></a>
#### LINK-A1 · Pair a host identity

**Priority** P0 · **Status** Backlog · **Depends on** [AGT-A3](#agt-a3), [NET-C3](#net-c3)

- **Description** Authenticate both sides without an open command port.
- **How to implement** Implement local confirmation of a pairing fingerprint, mutually authenticated transport and expiring scope records. Bind channel messages to session and sequence. Include unpair and rotation.
- **Acceptance criteria** A paired peer receives a synthetic message. Unknown peers, stale sequences and revoked connections fail closed.
- **Check** Companion

<a id="link-a2"></a>
#### LINK-A2 · Confine the external worker

**Priority** P0 · **Status** Backlog · **Depends on** [LINK-A1](#link-a1), [AGT-B2](#agt-b2)

- **Description** Make a disposable OS sandbox the execution boundary.
- **How to implement** Materialize only the approved snapshot in a fresh guest or restricted host account with an enforced filesystem boundary. Isolate provider authentication, restrict egress, remove hooks and forbid ambient host devices.
- **Acceptance criteria** A sentinel outside the export is unreadable. The worker cannot write the original or contact an unapproved peer. Unsupported confinement blocks startup.
- **Check** Companion

<a id="link-a3"></a>
#### LINK-A3 · Import companion results

**Priority** P0 · **Status** Backlog · **Depends on** [LINK-A2](#link-a2), [AGT-B3](#agt-b3)

- **Description** Handle remote output like any untrusted proposal.
- **How to implement** Accept bounded event streams and patches against a pinned base. Validate paths, digest, mode changes and sequence. Route all effects through local policy and trusted review.
- **Acceptance criteria** A remote patch is reviewable and discardable. A forged receipt, absolute path or changed base cannot apply.
- **Check** Companion

<a id="link-b"></a>
### LINK-B · Story · Control official agent runtimes

A user deliberately chooses where the agent executes. **Work area** `host/companion/src/providers/`, `user/apps/assistant/`

<a id="link-b1"></a>
#### LINK-B1 · Integrate the Codex SDK

**Priority** P0 · **Status** Backlog · **Depends on** [LINK-A3](#link-a3)

- **Description** Run supported coding tasks in the paired worker.
- **How to implement** Pin the supported TypeScript runtime and official SDK, open an isolated thread on the exported tree and map progress, cancellation and results to Orion events. Use mock SDK transcripts first.
- **Acceptance criteria** One thread yields a reviewable diff. Cancellation stops the worker. Missing SDK or pairing reports unavailable without substituting Responses.
- **Check** Companion

<a id="link-b2"></a>
#### LINK-B2 · Support interactive Codex sessions

**Priority** P1 · **Status** Backlog · **Depends on** [LINK-B1](#link-b1)

- **Description** Carry thread events and approvals across a local app server.
- **How to implement** Launch the pinned app server on private stdio. Negotiate protocol, track thread and turn IDs and mediate approval requests via the existing receipt service.
- **Acceptance criteria** A recorded two-turn exchange resumes the right thread. Restart, stale approval and unknown message fail closed.
- **Check** Companion

<a id="link-b3"></a>
#### LINK-B3 · Integrate the Claude Agent SDK

**Priority** P1 · **Status** Backlog · **Depends on** [LINK-A3](#link-a3)

- **Description** Offer a distinct official companion mode.
- **How to implement** Pin the supported SDK and restrict available tools to policy-mediated actions. Translate progress and denial events. Keep companion authentication separate from native provider keys.
- **Acceptance criteria** A mock session yields a bounded patch. An undeclared tool is denied and the client distinguishes SDK mode from Messages.
- **Check** Companion

<a id="link-c"></a>
### LINK-C · Story · Send an explicit selection from Chrome or another app

People can invoke Orion without giving a page authority. **Work area** `host/chrome-extension/`, `host/companion/src/native/`, `tests/companion/`

<a id="link-c1"></a>
#### LINK-C1 · Register the native messaging host

**Priority** P0 · **Status** Backlog · **Depends on** [LINK-A1](#link-a1)

- **Description** Expose a narrow local client protocol.
- **How to implement** Install per-user manifests with an exact extension ID allowlist. Decode length-prefixed JSON with limits. Offer the same scoped protocol to one sample native app through authenticated local IPC.
- **Acceptance criteria** The paired native client can submit a selected snippet. Wrong extension IDs, excessive lengths and unpaired local processes fail.
- **Check** Companion

<a id="link-c2"></a>
#### LINK-C2 · Wire the extension gesture

**Priority** P0 · **Status** Backlog · **Depends on** [LINK-C1](#link-c1), [AGT-B5](#agt-b5)

- **Description** Accept only selected content with a known origin.
- **How to implement** Use a Manifest V3 action or context menu, minimal active-tab access and a service worker. Capture tab, frame, URL and selection hash and revalidate on consent and response.
- **Acceptance criteria** A confirmed selection reaches the preview. A navigation, frame swap, page-generated event or injected instruction cannot trigger export.
- **Check** Companion

<a id="link-c3"></a>
#### LINK-C3 · Package desktop companion installers

**Priority** P1 · **Status** Backlog · **Depends on** [LINK-C2](#link-c2)

- **Description** Make the bridge reproducible on Windows, macOS and Linux.
- **How to implement** Implement platform-specific per-user registration and removal. Run the same synthetic selection, unpair and removal checks on each named platform.
- **Acceptance criteria** Each supported platform has an install and removal transcript. Missing platforms stay unqualified and no credentials remain after removal.
- **Check** Companion

<a id="link-c4"></a>
#### LINK-C4 · Run the negative agent suite

**Priority** P0 · **Status** Backlog · **Depends on** [AGT-B5](#agt-b5), [SET-C5](#set-c5)

- **Description** Prove the same restrictions across service boundaries.
- **How to implement** Replay the plan’s prompt-injection, secret, valid/invalid receipt, DNS, blocked TLS, throttle, duplicate, cancellation, malicious module and changed-diff fixtures. Compare egress and filesystem traces.
- **Acceptance criteria** Every denied case produces zero unauthorized bytes and modifications. A permitted fixture succeeds once.
- **Check** `cargo xtask test-boot --arch x86_64 --case LINK-C4`

<a id="link-c5"></a>
#### LINK-C5 · Exercise authorized provider accounts

**Priority** P0 · **Status** Backlog · **Depends on** [LINK-B2](#link-b2), [LINK-B3](#link-b3), [LINK-C3](#link-c3), [LINK-C4](#link-c4)

- **Description** Validate live protocols separately from offline coverage.
- **How to implement** Use only explicit test accounts and a capped synthetic workspace. Record redacted outcomes for Messages, Responses, official Codex, Claude companion and one browser interaction. Stop on missing authorization or budget.
- **Acceptance criteria** Per-mode evidence shows actual provider completion and one reviewed result with no key disclosure. Unavailable, mocked and skipped modes cannot pass the live gate.
- **Check** Live

<a id="link-c6"></a>
#### LINK-C6 · Certify integrated apps and agents

**Priority** P0 · **Status** Backlog · **Depends on** [LINK-C5](#link-c5), [APP-A4](#app-a4)

- **Description** Close M10 on the primary VM.
- **How to implement** Combine signed Wasm, local chart, two cloud paths, paired workers and Chrome results for the same release. Repeat the user journey with networking disabled.
- **Acceptance criteria** Artifacts demonstrate acceptance, rejection and cancellation. Offline login, shell and documents remain functional with every AI service disabled.
- **Check** Qualification

<a id="par"></a>
## Epic PAR · Finish Arm emulator parity

**Target** M7–M10 · [Plan · Delivery sequence](plan.md#delivery-sequence) · [Blueprint lines 1416–1426](main-blueprint.md#L1416-L1426) · [Index](#epic-index)

<a id="par-a"></a>
### PAR-A · Story · Repeat the desktop lifecycle on Arm

An Arm user can boot, install, update and use the same interfaces. **Work area** `profiles/arm/`, `boot/selector/`, `tests/qemu/arm/`

<a id="par-a1"></a>
#### PAR-A1 · Run the Arm graphical seat

**Priority** P0 · **Status** Backlog · **Depends on** [ARM-C3](#arm-c3), [GUI-C5](#gui-c5)

- **Description** Make the shared desktop usable without PS/2.
- **How to implement** Bind VirtIO GPU, keyboard and pointer to the same seat protocol. Confirm mode selection and ARM guest FP support without depending on GOP.
- **Acceptance criteria** Three clients, login denial, lock and a saved note pass on virt. Missing GPU falls back to serial.
- **Check** `cargo xtask test-boot --arch aarch64 --case PAR-A1`

<a id="par-a2"></a>
#### PAR-A2 · Install an authenticated Arm system

**Priority** P0 · **Status** Backlog · **Depends on** [PAR-A1](#par-a1), [SET-C5](#set-c5)

- **Description** Qualify the second EFI selector and guest payload.
- **How to implement** Build the aarch64 EFI selector, verified loader bundle and Arm user archive. Provision test keys and isolate firmware warnings. Run the install-recovery matrix.
- **Acceptance criteria** Cold boot from BOOTAA64.EFI unlocks the home and recovers a failed trial. Unavailable entropy or signing support blocks qualification.
- **Check** `cargo xtask test-boot --arch aarch64 --case PAR-A2`

<a id="par-a3"></a>
#### PAR-A3 · Run Arm connectivity and SDK fixtures

**Priority** P0 · **Status** Backlog · **Depends on** [PAR-A2](#par-a2), [NET-C3](#net-c3), [AGT-B5](#agt-b5)

- **Description** Expose target-specific crypto and ABI failures.
- **How to implement** Cross-build the selected TLS provider and runtime, then run the same DNS denial, streaming, chart, cancellation and review fixtures as Q35.
- **Acceptance criteria** Results match primary guest semantics and an unsupported backend is reported as a failure.
- **Check** `cargo xtask test-boot --arch aarch64 --case PAR-A3`

<a id="par-a4"></a>
#### PAR-A4 · Sign off Arm emulator support

**Priority** P0 · **Status** Backlog · **Depends on** [LINK-C6](#link-c6), [APP-B4](#app-b4), [PAR-A3](#par-a3)

- **Description** Collect parity evidence independently of physical Arm hardware.
- **How to implement** Repeat the approved paired-agent, browser and provider checks using the Arm guest, with the same live prerequisites. Record firmware, remapping and root hashes.
- **Acceptance criteria** M1–M10 equivalence is recorded per case. Warnings are resolved or scoped to disabled features and physical support remains a separate claim.
- **Check** `cargo xtask test-boot --arch aarch64 --case PAR-A4`

<a id="pc"></a>
## Epic PC · Safe X570 hardware discovery

**Target** M11 · [Plan · Reference desktop and bring up order](plan.md#reference-desktop-and-bring-up-order) · [Blueprint lines 841–851](main-blueprint.md#L841-L851) · [Index](#epic-index)

<a id="pc-a"></a>
### PC-A · Enabler · Prepare the hardware lab

Physical tests begin with a supported recovery path and no writable home disks. **Work area** `profiles/x570/`, `docs/hardware/`, `tests/hardware/`

<a id="pc-a1"></a>
#### PC-A1 · Build a sanitized device matrix

**Priority** P0 · **Status** Backlog · **Depends on** [LAB-B1](#lab-b1)

- **Description** Preserve evidence without publishing personal data.
- **How to implement** Translate the plan’s reference desktop table to fixtures for the X570, 5900X, 32 GiB, RTX 2070 SUPER, USB topology, storage and NIC IDs. Add exact states and a redaction check.
- **Acceptance criteria** A clean checkout uses the fixture without XML files. No serial, IP, host or user identifier is exported.
- **Check** Review

<a id="pc-a2"></a>
#### PC-A2 · Record hardware prerequisites

**Priority** P0 · **Status** Backlog · **Depends on** [PC-A1](#pc-a1)

- **Description** Avoid depending on nonexistent hardware or firmware permissions.
- **How to implement** Document approved owner trust path, recovery media, test machine, spare disk, an 82574L add-in NIC, wired input, known network peer and emergency stop criteria. Identify missing resources explicitly.
- **Acceptance criteria** A checklist distinguishes physical work from emulation. Both existing disks and the Windows ESP are protected. Unavailable resources have an owner and next step.
- **Check** Review

<a id="pc-a3"></a>
#### PC-A3 · Build a RAM-only signed probe

**Priority** P0 · **Status** Backlog · **Depends on** [PC-A1](#pc-a1), [CON-C4](#con-c4), [TRUST-A3](#trust-a3)

- **Description** Eliminate persistent side effects during discovery.
- **How to implement** Make a live profile with no installer, writable block endpoints, network services or usable secrets. Render stage codes via GOP. Emit a bounded sanitized inventory in memory.
- **Acceptance criteria** A virtual run on an attached test disk leaves its full hash unchanged and issues no guest write. Unsupported GOP still produces serial diagnostics.
- **Check** `cargo xtask test-boot --arch x86_64 --case PC-A3`

<a id="pc-b"></a>
### PC-B · Story · Discover the actual machine

The operator sees exactly what initialized and what remains disabled. **Work area** `tests/hardware/x570/`, `user/platform/src/inventory/`

<a id="pc-b1"></a>
#### PC-B1 · Boot the X570 without storage writes

**Priority** P0 · **Status** Backlog · **Depends on** [PC-A2](#pc-a2), [PC-A3](#pc-a3)

- **Review requirement** Require the SMP-A2 fatal-entry and SWAPGS audit before assuming per-CPU GS is available during NMI or machine check. Keep bus mastering disabled without a verified domain.

- **Description** Confirm the chain and display at the firmware boundary.
- **How to implement** Use approved signed removable media and the one-time boot path. Start one core with RAM services. Check native framebuffer masks, stride, display scale, memory holes and reserved areas.
- **Acceptance criteria** A recorded physical boot shows the board and diagnostic display. Firmware settings, default boot path and internal data remain unchanged.
- **Check** Hardware

<a id="pc-b2"></a>
#### PC-B2 · Qualify cores and IOMMU groups

**Priority** P0 · **Status** Backlog · **Depends on** [PC-B1](#pc-b1), [DMA-B5](#dma-b5)

- **Description** Replace report assumptions with runtime evidence.
- **Additional acceptance** Qualify current AMD and Intel systems separately with the same isolation suite. Check each core and microcode revision, including hybrid cores and resume. Verify x2APIC or qualify a separate xAPIC adapter. Test IBPB, MD_CLEAR, XSAVE, paging and DMA features against actual enumeration. Never infer support for a 5900X or later CPU from an emulated model.
- **How to implement** Run 1, 2, 4 and all available logical CPUs. Exercise high RAM, IPIs and clock drift. Correlate IVRS groups, reset boundaries and interrupt protection with discovered PCI functions.
- **Acceptance criteria** Report actual CPU counts, high-page checks and assignable groups. Ambiguous groups remain quarantined and no driver relies on an affinity flag.
- **Check** Hardware

<a id="pc-b3"></a>
#### PC-B3 · Prove physical isolation

**Priority** P0 · **Status** Backlog · **Depends on** [PC-B2](#pc-b2)

- **Description** Validate real protection before trusting peripheral drivers.
- **How to implement** Use an approved disposable test device and dedicated guard allocation only. Verify allowed DMA, denied out-of-range access, fault delivery and safe reset, then publish the tested group policy.
- **Acceptance criteria** Fault records and canary hashes agree. No other device is assigned on ambiguous coverage and failed reset never releases a pinned page.
- **Check** Hardware

<a id="usb"></a>
## Epic USB · Native USB keyboard and pointer

**Target** M11 · [Plan · Driver projects](plan.md#driver-projects) · [Blueprint lines 625–630](main-blueprint.md#L625-L630) · [Index](#epic-index)

<a id="usb-a"></a>
### USB-A · Enabler · Initialize xHCI safely

An isolated controller can enumerate and drop devices. **Work area** `user/drivers/xhci/`, `tests/model/usb/`

<a id="usb-a1"></a>
#### USB-A1 · Encode transfer rings

**Priority** P0 · **Status** Backlog · **Depends on** [BUS-B4](#bus-b4)

- **Description** Model controller ownership and phase changes.
- **How to implement** Represent command, transfer and event TRBs with explicit field widths, cycle bits and wrap links. Keep request state separate from device-writable pages.
- **Acceptance criteria** Golden records round-trip. Wrapped rings progress and invalid completion pointers cannot access unrelated memory.
- **Check** `cargo xtask test-host --case USB-A1`

<a id="usb-a2"></a>
#### USB-A2 · Claim a virtual controller

**Priority** P0 · **Status** Backlog · **Depends on** [USB-A1](#usb-a1), [DMA-B5](#dma-b5)

- **Description** Bring qemu-xhci to the running state.
- **How to implement** Validate register capabilities, hand off ownership, halt and reset with deadlines, allocate contexts, scratchpads and rings, then enable the assigned IRQ.
- **Acceptance criteria** A no-op command completes exactly once. A stuck reset or invalid page-size capability releases or quarantines allocations.
- **Check** `cargo xtask test-boot --arch x86_64 --case USB-A2`

<a id="usb-a3"></a>
#### USB-A3 · Enumerate root ports

**Priority** P0 · **Status** Backlog · **Depends on** [USB-A2](#usb-a2)

- **Description** Establish control transfers for one device.
- **How to implement** Debounce and reset ports, enable slots, set endpoint zero and perform bounded descriptor reads. Apply configuration and free the slot on detach.
- **Acceptance criteria** QEMU keyboard and pointer obtain distinct slots. Disconnect during control transfer returns a bounded error.
- **Check** `cargo xtask test-boot --arch x86_64 --case USB-A3`

<a id="usb-a4"></a>
#### USB-A4 · Traverse external hubs

**Priority** P0 · **Status** Backlog · **Depends on** [USB-A3](#usb-a3)

- **Description** Reach devices beyond direct root ports.
- **How to implement** Parse hub descriptors, power ports in order and process change bitmaps. Track parent route, speed and transaction translator with depth and count limits.
- **Acceptance criteria** A keyboard behind a QEMU hub enumerates. Removing the hub retires descendants and malformed port counts cannot overrun storage.
- **Check** `cargo xtask test-boot --arch x86_64 --case USB-A4`

<a id="usb-b"></a>
### USB-B · Story · Use real HID receivers

Users can type, point, hotplug and invoke the secure chord on their own hardware. **Work area** `user/drivers/hid/`, `user/seat/`, `tests/hardware/input/`

<a id="usb-b1"></a>
#### USB-B1 · Decode HID reports

**Priority** P0 · **Status** Backlog · **Depends on** [BUS-A1](#bus-a1)

- **Description** Support composite devices beyond boot protocol.
- **How to implement** Start with boot keyboard and pointer decoding. Add bounded report descriptor parsing, usages, signed axes, report IDs, rollover and per-interface state.
- **Acceptance criteria** Synthetic keyboard and mouse reports map to expected events. Truncation, unsupported collections and excessive nesting are contained.
- **Check** `cargo xtask test-host --case USB-B1`

<a id="usb-b2"></a>
#### USB-B2 · Feed interrupts into the seat

**Priority** P0 · **Status** Backlog · **Depends on** [USB-A4](#usb-a4), [USB-B1](#usb-b1), [GUI-B2](#gui-b2)

- **Description** Own the HID endpoint lifecycle.
- **How to implement** Configure interrupt IN endpoints and rearm on completion. Route reports by interface and clear held keys and grabs on detach. Separate hardware from injected input.
- **Acceptance criteria** QEMU direct and hub tests cover typing, clicks, secure attention and removal with Shift held. No stuck modifier remains.
- **Check** `cargo xtask test-boot --arch x86_64 --case USB-B2`

<a id="usb-b3"></a>
#### USB-B3 · Validate both Logitech receivers

**Priority** P0 · **Status** Backlog · **Depends on** [PC-B3](#pc-b3), [USB-B2](#usb-b2)

- **Description** Qualify the reported physical topology.
- **How to implement** Start with direct wired input on AMD 1022:149c. Then test the Genesys hub and 046d:c52b and 046d:c548 interfaces. Log the NVIDIA 10de:1ad8 separately.
- **Acceptance criteria** Physical login input, pointer, unplug and reconnect work for the tested chain. Record unsupported interfaces explicitly and never infer support from PS/2.
- **Check** Hardware

<a id="disk"></a>
## Epic DISK · Native storage controllers

**Target** M11 · [Plan · Driver projects](plan.md#driver-projects) · [Blueprint lines 805–815](main-blueprint.md#L805-L815) · [Index](#epic-index)

<a id="disk-a"></a>
### DISK-A · Enabler · Implement the NVMe data path

The same partition and OrionFS code can use a real namespace. **Work area** `user/drivers/nvme/`, `tests/qemu/nvme/`

<a id="disk-a1"></a>
#### DISK-A1 · Initialize the admin queue

**Priority** P0 · **Status** Backlog · **Depends on** [DMA-B5](#dma-b5), [CON-A1](#con-a1)

- **Description** Bring up a controller with bounded waits.
- **How to implement** Read capabilities and timeouts, disable before programming queue bases, enable, poll ready with deadline and track command IDs and completion phase.
- **Acceptance criteria** Emulated controller completes Identify. A stuck ready flag and stale command ID cause bounded recovery.
- **Check** `cargo xtask test-boot --arch x86_64 --case DISK-A1`

<a id="disk-a2"></a>
#### DISK-A2 · Expose namespace geometry

**Priority** P0 · **Status** Backlog · **Depends on** [DISK-A1](#disk-a1)

- **Description** Reject unsupported block formats before transfer.
- **How to implement** Decode Identify controller and active namespaces, capacity, selected LBA format, page-size and transfer limits. Create one I/O queue pair with MSI-X.
- **Acceptance criteria** 512-byte and 4Kn emulated namespaces expose exact capacities. Unsupported metadata formats and missing namespaces are denied.
- **Check** `cargo xtask test-boot --arch x86_64 --case DISK-A2`

<a id="disk-a3"></a>
#### DISK-A3 · Read using PRP lists

**Priority** P0 · **Status** Backlog · **Depends on** [DISK-A2](#disk-a2)

- **Description** Handle transfers crossing page boundaries.
- **How to implement** Build PRPs from pinned IOVAs, split on limits and validate all completion fields. Hold page pins until completion or fenced reset.
- **Acceptance criteria** An unaligned multi-page request matches the source hash. Timeout leaves no reusable in-flight page.
- **Check** `cargo xtask test-boot --arch x86_64 --case DISK-A3`

<a id="disk-a4"></a>
#### DISK-A4 · Write, flush and reset

**Priority** P0 · **Status** Backlog · **Depends on** [DISK-A3](#disk-a3), [FS-C4](#fs-c4)

- **Description** Support durable commits on an isolated virtual namespace.
- **How to implement** Implement write and flush, propagate uncertain status, and reconcile on reset. Replay the OrionFS cut and cold-boot cases using a disposable NVMe image.
- **Acceptance criteria** Synced data survives restart at both block sizes. Failed flush and reset cannot acknowledge a commit.
- **Check** `cargo xtask test-boot --arch x86_64 --case DISK-A4`

<a id="disk-b"></a>
### DISK-B · Enabler · Support SATA without assuming 512-byte sectors

An AHCI disk presents the same checked block contract. **Work area** `user/drivers/ahci/`, `tests/qemu/ahci/`

<a id="disk-b1"></a>
#### DISK-B1 · Discover an AHCI port

**Priority** P1 · **Status** Backlog · **Depends on** [DMA-B5](#dma-b5), [CON-A1](#con-a1)

- **Description** Claim only active ports and supported media.
- **How to implement** Implement ownership checks, stop and start engines, FIS receive buffers and IDENTIFY. Derive logical and physical sizes and LBA48 range.
- **Acceptance criteria** QEMU reports the expected geometry. Disconnected and unsupported ports do not stall working ones.
- **Check** `cargo xtask test-boot --arch x86_64 --case DISK-B1`

<a id="disk-b2"></a>
#### DISK-B2 · Transfer AHCI data

**Priority** P1 · **Status** Backlog · **Depends on** [DISK-B1](#disk-b1), [FS-C4](#fs-c4)

- **Description** Qualify a second physical storage backend.
- **How to implement** Construct bounded PRDTs, serialize DMA commands initially, check errors and issue supported flush operations. Implement port timeout and reset.
- **Acceptance criteria** A sparse image beyond 2 TiB reads correct high offsets. A cut or failed flush follows the common recovery contract.
- **Check** `cargo xtask test-boot --arch x86_64 --case DISK-B2`

<a id="disk-c"></a>
### DISK-C · Story · Qualify spare physical storage

An authorized expendable disk can hold an independently verified installation. **Work area** `tests/hardware/storage/`, `profiles/x570/`

<a id="disk-c1"></a>
#### DISK-C1 · Inventory controllers without writing

**Priority** P0 · **Status** Backlog · **Depends on** [DISK-A4](#disk-a4), [DISK-B2](#disk-b2), [PC-B3](#pc-b3)

- **Description** Separate read-only discovery from write qualification.
- **How to implement** Match SK hynix 1c5c:1959 and AMD 1022:7901 using runtime class and revision where present. Log reported sizes only, leave protected media unmounted and exercise reads on the spare.
- **Acceptance criteria** The inventory classifies present devices and lists missing devices as untested. No write or format capability reaches a protected drive.
- **Check** Hardware

<a id="disk-c2"></a>
#### DISK-C2 · Verify durable spare transfers

**Priority** P0 · **Status** Backlog · **Depends on** [SET-C5](#set-c5), [DISK-C1](#disk-c1)

- **Description** Build confidence before full installation.
- **How to implement** Disconnect production disks where practical. With explicit physical target approval run bounded patterns, flush, power down and read by an independent boot. Test cancellation before first write.
- **Acceptance criteria** The confirmed spare matches its expected digest after cold boot. Replug forces reapproval and missing spare or approval blocks the test.
- **Check** Hardware

<a id="scale"></a>
## Epic SCALE · Scale persistent storage beyond test images

**Target** M11 · [Plan · Data path and crash consistency](plan.md#data-path-and-crash-consistency) · [Blueprint lines 805–815](main-blueprint.md#L805-L815) · [Index](#epic-index)

<a id="scale-a"></a>
### SCALE-A · Enabler · Bound storage work on large volumes

Available storage grows without a full-memory walk at every normal mount. **Work area** `user/orionfs/src/space/`, `tests/model/scale/`

<a id="scale-a1"></a>
#### SCALE-A1 · Persist free extents

**Priority** P1 · **Status** Backlog · **Depends on** [FS-C3](#fs-c3)

- **Description** Replace linear scans for normal large-volume operation.
- **How to implement** Add a versioned free-extent tree to the same commit root. Reserve metadata space before allocation and split or coalesce extents with checked arithmetic.
- **Acceptance criteria** A sparse multi-terabyte model mounts with bounded index reads. Interrupted allocation never double-allocates an extent.
- **Check** `cargo xtask test-host --case SCALE-A1`

<a id="scale-a2"></a>
#### SCALE-A2 · Track delayed references

**Priority** P1 · **Status** Backlog · **Depends on** [SCALE-A1](#scale-a1)

- **Description** Protect shared extents across snapshots and recovery roots.
- **How to implement** Persist refcount deltas in the transaction, pin both recovery generations and drain retired extents in bounded batches after commit. Keep an offline full-walk comparator.
- **Acceptance criteria** After random snapshot deletion, cuts and reopen, accounting matches the comparator. A pinned extent is never reclaimed early.
- **Check** `cargo xtask test-host --case SCALE-A2`

<a id="scale-a3"></a>
#### SCALE-A3 · Enforce online quotas

**Priority** P1 · **Status** Backlog · **Depends on** [SCALE-A2](#scale-a2)

- **Description** Bound retained snapshot costs and preserve rescue capacity.
- **How to implement** Charge allocated, reserved and retained blocks per project. Define shared-extent charging and release policy. Reserve emergency metadata and report exact available space.
- **Acceptance criteria** A full branch cannot exhaust another project. Releasing the last snapshot returns space across remount.
- **Check** `cargo xtask test-host --case SCALE-A3`

<a id="scale-a4"></a>
#### SCALE-A4 · Scrub and diagnose corruption

**Priority** P1 · **Status** Backlog · **Depends on** [SCALE-A3](#scale-a3), [FS-C4](#fs-c4)

- **Description** Detect damaged files before recovery is urgent.
- **How to implement** Walk authenticated roots at low priority, verify digests and reference invariants, report impacted objects and isolate suspect volumes read-only. Repair only from a separately verified copy.
- **Acceptance criteria** Injected data and metadata damage are identified. Healthy files remain readable and no automatic rewrite hides lost data.
- **Check** `cargo xtask test-boot --arch x86_64 --case SCALE-A4`

<a id="scale-a5"></a>
#### SCALE-A5 · Migrate the format safely

**Priority** P1 · **Status** Backlog · **Depends on** [SCALE-A4](#scale-a4), [SET-C3](#set-c3)

- **Description** Enable large-volume images without invalidating fallback data.
- **How to implement** Add explicit feature flags and an offline migration through a separate target. Check the backup and compare logical hashes before selecting the migrated volume.
- **Acceptance criteria** A simulated failed conversion preserves the original bootable state. An older reader declines unsupported writes and the new reader verifies the migrated files.
- **Check** `cargo xtask test-boot --arch x86_64 --case SCALE-A5`

<a id="lan"></a>
## Epic LAN · Wired networking and hardware preview

**Target** M11 · [Plan · Reference desktop and bring up order](plan.md#reference-desktop-and-bring-up-order) · [Blueprint lines 965–977](main-blueprint.md#L965-L977) · [Index](#epic-index)

<a id="lan-a"></a>
### LAN-A · Enabler · Enable documented device firmware

Drivers receive only a verified matching firmware asset. **Work area** `user/platform/src/firmware/`, `docs/hardware/aqc107/`

<a id="lan-a1"></a>
#### LAN-A1 · Qualify the AQC107 revision

**Priority** P2 · **Status** Backlog · **Depends on** [PC-A1](#pc-a1)

- **Description** Decide early whether the on-board NIC is feasible.
- **How to implement** Identify usable register, descriptor, mailbox and reset documentation for 1d6a:07b1 rev 02. Document permitted firmware acquisition, versions, notices, hardware access and unsupported features.
- **Acceptance criteria** A reviewer can trace each planned operation to evidence. Missing documentation or rights block that implementation and a fallback cannot count as AQC107.
- **Check** Review

<a id="lan-a2"></a>
#### LAN-A2 · Build a firmware catalog

**Priority** P1 · **Status** Backlog · **Depends on** [TRUST-A1](#trust-a1), [PC-A1](#pc-a1)

- **Description** Bind a device identity to an approved signed asset.
- **How to implement** Index model, revision range, version, digest, source and redistribution state. Support firmware already resident on the device without reflashing.
- **Acceptance criteria** Correct revision resolves exactly one asset or resident mode. Ambiguous, changed and unauthorized entries fail closed.
- **Check** `cargo xtask test-host --case LAN-A2`

<a id="lan-a3"></a>
#### LAN-A3 · Serve firmware through a narrow process

**Priority** P1 · **Status** Backlog · **Depends on** [LAN-A2](#lan-a2), [BUS-A2](#bus-a2)

- **Description** Remove general filesystem access from drivers.
- **How to implement** Give the loader a verified package view and device-specific request badges. Return immutable VMOs only after matching and checking the digest.
- **Acceptance criteria** A fake driver obtains only its approved image. Another driver’s name, a bad signature and an unknown revision yield no buffer.
- **Check** `cargo xtask test-boot --arch x86_64 --case LAN-A3`

<a id="lan-b"></a>
### LAN-B · Enabler · Bring up the on-board AQC107

Stretch goal. Wired traffic crosses the reported controller under the same isolation policy. No release gate depends on it. M11 uses [LAN-D](#lan-d). **Work area** `user/drivers/aqc107/`, `tests/hardware/ethernet/`

<a id="lan-b1"></a>
#### LAN-B1 · Model descriptors and mailbox states

**Priority** P2 · **Status** Backlog · **Depends on** [LAN-A1](#lan-a1), [NET-A1](#net-a1)

- **Description** Validate the control path before touching hardware.
- **How to implement** Encode the documented descriptors, reset, firmware-ready and link states with bounded timeouts. Simulate wrap, completion ordering and loss of carrier.
- **Acceptance criteria** Recorded fixtures reach link ready. A stalled mailbox, wrong revision and excessive RX length return explicit errors.
- **Check** `cargo xtask test-host --case LAN-B1`

<a id="lan-b2"></a>
#### LAN-B2 · Read firmware and negotiate link

**Priority** P2 · **Status** Backlog · **Depends on** [LAN-B1](#lan-b1), [LAN-A3](#lan-a3), [PC-B3](#pc-b3)

- **Description** Attach the actual controller without enabling offloads.
- **How to implement** Acquire approved MMIO and interrupt leases. Confirm firmware compatibility, initialize the documented control path and observe carrier on an isolated test switch.
- **Acceptance criteria** The matched revision reports negotiated speed and link transitions. Unrecognized firmware remains unbound without persistent modification.
- **Check** Hardware

<a id="lan-b3"></a>
#### LAN-B3 · Implement one RX and TX queue

**Priority** P2 · **Status** Backlog · **Depends on** [LAN-B2](#lan-b2)

- **Description** Exchange test frames through the IOMMU.
- **How to implement** Post pinned receive buffers, publish transmit descriptors, handle completions and MSI-X and return ownership to the shared network protocol. Keep offloads disabled.
- **Acceptance criteria** A controlled peer confirms exact frame contents in both directions. Short, oversized and timed-out completions do not leak pins.
- **Check** Hardware

<a id="lan-b4"></a>
#### LAN-B4 · Recover the network stack on link changes

**Priority** P2 · **Status** Backlog · **Depends on** [LAN-B3](#lan-b3), [NET-C3](#net-c3)

- **Description** Qualify DHCP, name resolution and secure traffic.
- **How to implement** Bind sys-net to this driver, test a local TLS peer then disconnect, reconnect and restart the driver while transferring verified files.
- **Acceptance criteria** Checksums survive sustained transfers. Link loss releases grants, stale queues stay isolated and DHCP obtains a fresh lease.
- **Check** Hardware

<a id="lan-c"></a>
### LAN-C · Story · Use the reference PC end to end

A desktop user can install, work, recover and use supervised agents on a spare disk. **Work area** `tests/hardware/x570/`, `docs/hardware/compatibility/`

<a id="lan-c1"></a>
#### LAN-C1 · Install and recover on the spare

**Priority** P0 · **Status** Backlog · **Depends on** [USB-B3](#usb-b3), [DISK-C2](#disk-c2), [LAN-D2](#lan-d2), [SET-C5](#set-c5), [SCALE-A5](#scale-a5)

- **Description** Join physical boot, input, storage and network.
- **How to implement** Verify signed media and target identity again. Install with local confirmation, remove media, log in offline, save a note, reboot, fail an update and restore a separate backup.
- **Acceptance criteria** The machine cold-boots the spare. Note and restored data match, protected devices are untouched and recovery requires no network.
- **Check** Hardware

<a id="lan-c2"></a>
#### LAN-C2 · Demonstrate the X570 preview

**Priority** P0 · **Status** Backlog · **Depends on** [LINK-C6](#link-c6), [LAN-C1](#lan-c1)

- **Description** Close M11 with recorded physical evidence.
- **How to implement** Exercise the assistant through the wired gateway with a synthetic authorized job, reject one change, approve another and repeat offline login. Record board, firmware and per-device status.
- **Acceptance criteria** A physical transcript covers actual input, traffic through the named 82574L, restored files and approved diff. An unqualified NIC, simulated input or VM-only evidence leaves this preview open. Report AQC107 separately as untested, partial or qualified.
- **Check** Hardware

<a id="lan-d"></a>
### LAN-D · Enabler · Bring up the gate NIC

One documented adapter carries the M11 wired evidence and can be tested in QEMU first. **Work area** `user/drivers/e1000e/`, `docs/hardware/82574l/`, `tests/hardware/ethernet/`

<a id="lan-d1"></a>
#### LAN-D1 · Drive the emulated 82574L

**Priority** P0 · **Status** Backlog · **Depends on** [NET-A1](#net-a1), [DMA-B5](#dma-b5)

- **Description** Finish the driver in a VM before any card is installed.
- **How to implement** Record the datasheet revision used. Bind only `8086:10d3`. Implement bounded reset, link status, one RX and one TX queue, interrupts and driver restart behind the shared network protocol. Use QEMU’s `e1000e` device with translated DMA and keep offloads disabled.
- **Acceptance criteria** A controlled peer confirms exact frames in both directions across ring wrap. Short, oversized and timed-out completions do not leak pins. An out-of-range DMA faults, a restart under load recovers and any other device ID stays unbound.
- **Check** `cargo xtask test-boot --arch x86_64 --case LAN-D1`

<a id="lan-d2"></a>
#### LAN-D2 · Qualify the 82574L on the X570

**Priority** P0 · **Status** Backlog · **Depends on** [LAN-D1](#lan-d1), [PC-B3](#pc-b3), [NET-C3](#net-c3)

- **Description** Provide the wired path for the hardware preview.
- **How to implement** Use the adapter listed in [PC-A2](#pc-a2) after the owner approves and installs it. Confirm revision and isolation group, then test DHCP, name resolution and a local TLS peer on an isolated switch. Disconnect, reconnect and restart the driver during verified transfers.
- **Acceptance criteria** Checksums survive sustained transfers. Link loss releases grants and DHCP obtains a fresh lease. An ambiguous isolation group leaves the adapter unbound and this card open.
- **Check** Hardware

<a id="ops"></a>
## Epic OPS · Service tooling and observability

**Target** M12 · [Plan · Verification and release](plan.md#verification-and-release) · [Blueprint lines 971–977](main-blueprint.md#L971-L977) · [Index](#epic-index)

<a id="ops-a"></a>
### OPS-A · Enabler · Make failures diagnosable

The smallest useful evidence survives a failure without exporting secrets. **Work area** `kernel/core/src/trace/`, `xtask/src/symbols/`, `user/tools/qdbg/`

<a id="ops-a1"></a>
#### OPS-A1 · Define bounded trace records

**Priority** P0 · **Status** Done · **Depends on** [MEM-A2](#mem-a2)

- **Description** Use stable event codes before a scheduler exists. Record denied requests in bounded counters by operation and reason. Gate detailed tracing at build time and exclude addresses, payloads and secrets.
- **How to implement** Specify build ID, tick, CPU, event kind, opaque object ID and permitted numbers. Reject arbitrary strings and memory payloads. Add a bounded ring with dropped count.
- **Acceptance criteria** Wrapping preserves record boundaries. A synthetic secret and raw user buffer never appear in decoded output.
- **Timing** Required before USER-E8. Use bounded per-CPU storage with nonblocking writes. Verify a live denial as well as host wrapping and redaction. Allow scheduling and wait events in M3.
- **Check** `cargo xtask test-host --case OPS-A1`
- **Owner** Codex
- **Started** 2026-12-20
- **Evidence** dd3fc17+dirty · Windows 11, Rust 1.100.0 · `cargo xtask test-host --case OPS-A1` · Independent review passed. Three tests passed for wrapping, saturation, zero capacity, strict decoding and identical encoded records for distinct untrusted words. BSP records use the calibration interrupt count, which stays at 3 until scheduling. The 32-record lab ring checks actual TaskStop and DeviceControl denials. Bare builds omit the detailed ring and observer. `cargo xtask test-boot --arch x86_64 --case USER-F3` passed three profiles (`out/evidence/USER-F3/` 20261220T212830Z-39676-720cffb0, 20261220T212839Z-39676-e698036d, 20261220T212850Z-39676-c90d78a8). USER-C5 and USER-E1 boot regressions, bare and lab-log target Clippy, workspace Clippy and `cargo xtask ci` passed (`out/evidence/CI/20261220T213011Z/job.json`). · `out/evidence/review/OPS-A1.txt`

<a id="ops-a2"></a>
#### OPS-A2 · Capture and symbolize panics

**Priority** P0 · **Status** Backlog · **Depends on** [OPS-A1](#ops-a1), [SMP-A2](#smp-a2)

- **Description** Match guest failures to the exact kernel.
- **How to implement** Record per-CPU scheduling and transition events without blocking. Save relative PCs and selected fault fields. Resolve them on the host against matching ELF debug symbols.
- **Acceptance criteria** Two injected traps map to correct source lines. Mismatched build ID is rejected and trace overflow cannot deadlock a core.
- **Hardware errors** Add bounded redacted records for corrected and fatal hardware errors. Test synthetic nested NMI and machine-check reports without allocation, blocking or disclosing addresses. Keep fatal handling fail-stop until separately qualified.
- **M3 precursor** Extend the basic offline decoder in OPS-A5 to multicore capture and hardware errors.
- **Check** `cargo xtask test-boot --arch x86_64 --case OPS-A2`

<a id="ops-a3"></a>
#### OPS-A3 · Implement read-only qdbg

**Priority** P1 · **Status** Backlog · **Depends on** [OPS-A2](#ops-a2), [IPC-C5](#ipc-c5)

- **Description** Inspect resource and wait relationships.
- **How to implement** Add capability-filtered snapshots of task trees, budgets, lineage counts and wait edges through a development observer endpoint. Bound traversal and hide addresses.
- **Acceptance criteria** A known blocked call is visible to its supervisor. A sibling and a production app cannot inspect it.
- **M3 precursor** Extend the lab-only OPS-A5 view to the full read-only diagnostic service.
- **Check** `cargo xtask test-boot --arch x86_64 --case OPS-A3`

<a id="ops-a4"></a>
#### OPS-A4 · Report a bounded lab panic location and reason

**Priority** P0 · **Status** Done · **Depends on** [OPS-A1](#ops-a1)

- **Description** Give developers a source location before the full panic audit.
- **How to implement** In lab builds only, emit a sanitized source basename, line and closed reason with the existing build tag. Do not format arbitrary panic arguments or host paths. Preserve bounded output and fail-stop behavior.
- **Acceptance criteria** An isolated synthetic panic yields the expected marker. Bare excludes the injection and detail. All ordinary boot cases still reject panics.
- **Check** `cargo xtask test-boot --arch x86_64 --case OPS-A4`
- **Owner** Codex
- **Started** 2026-12-20
- **Evidence** dd3fc17+dirty · Windows 11, Rust 1.100.0 · `cargo xtask test-boot --arch x86_64 --case OPS-A4` · Independent review passed. Q35 lab fault 17 emitted exactly `[QZ:PANIC] file=lib.rs line=48 reason=injected` with matching build and run. Bare image ignored the same trigger and lacked injection and detail strings. Records `out/evidence/OPS-A4/20261220T213513Z-53472-29fe17a0/` and `20261220T213523Z-53472-8bae3e43/`. Bare and lab-log HAL Clippy with `--no-deps` passed. Dynamic panic text falls back to a closed invariant category. Full reachability audit remains USER-F11. · `out/evidence/review/OPS-A4.txt`

<a id="ops-a5"></a>
#### OPS-A5 · Decode lab crashes and inspect M3 wait state

**Priority** P0 · **Status** Done · **Depends on** [OPS-A4](#ops-a4), [IPC-A3](#ipc-a3)

- **Target** M3 before IPC-C5. Full per-CPU diagnostics stay in OPS-A2 and OPS-A3.
- **Description** Match a lab crash to its stamped build and expose a minimal read-only qdbg snapshot.
- **ABI** Review and test INSPECT (bit 12) on explicit kinds separately from MANAGE. Keep suspension out of read-only grants. For later ThreadSuspend (73) use revocable suspension tokens with last-close release and owner-death tests.
- **How to implement** Decode bounded records offline. Require a scoped, revocable debug grant for one subtree’s task states, wait relationships and budget counters. Omit raw addresses and user memory.
- **Acceptance criteria** Reject mismatched builds, other subtrees and revoked grants. Show a blocked and a resumed task. Verify production exclusion.
- **Check** `cargo xtask test-boot --arch x86_64 --case OPS-A5`
- **Blocker** None.
- **Owner** Codex
- **Started** 2026-12-29
- **Evidence** d0e42a1+dirty · Windows 11, Rust 1.100.0 · `cargo xtask test-boot --arch x86_64 --case OPS-A5` · 2026-12-29 PASS Q35 TCG injected bounded panic, scoped blocked-to-ready snapshot and bare exclusion. Records out/evidence/OPS-A5/20261229T072802Z-57440-b0067700, 20261229T072809Z-57440-6e42052a, 20261229T072816Z-57440-bce2f03a. Initial selector unknown. Independent ABI and evidence reviewers approved. Added sibling rejection, ancestor scope and mixed ENTRY stamp checks. PASS cargo test --locked --target-dir target/host-tests -p quartz-core --features lab --test syscalls ops_a5_, cargo test --locked --target-dir target/host-tests -p xtask --test qdbg -p quartz-abi --test registry, cargo xtask layering and cargo xtask qdbg 244952b8e290db91 out/runs/OPS-A5/20261229T072642Z-45196-35e1e32d/logs/serial.log. Offline correlation only, no remote debug or user-memory access. · `out/evidence/review/OPS-A5.txt`

<a id="ops-b"></a>
### OPS-B · Story · Administer Orion locally

Users can manage the machine without an unrestricted administrator shell. **Work area** `user/tools/orionctl/`, `user/apps/monitor/`, `user/apps/settings/`

<a id="ops-b1"></a>
#### OPS-B1 · Report health and control services

**Priority** P1 · **Status** Backlog · **Depends on** [BUS-A2](#bus-a2), [GUI-C4](#gui-c4)

- **Description** Offer a typed management client.
- **How to implement** Expose named service state, last failure, restart budget and resource use. Authorize restart independently of read. Implement orionctl status and restart with structured output.
- **Acceptance criteria** A restricted operator inspects a service, restarts only an authorized instance and sees a changed generation.
- **Check** `cargo xtask test-boot --arch x86_64 --case OPS-B1`

<a id="ops-b2"></a>
#### OPS-B2 · Manage installed software and backups

**Priority** P1 · **Status** Backlog · **Depends on** [OPS-B1](#ops-b1), [SET-C4](#set-c4), [APP-A3](#app-a3), [AGT-A2](#agt-a2)

- **Description** Use shared operations for CLI and Settings.
- **How to implement** Add package status, approved install, update trial, backup, restore preview and capability revocation clients. Require the trusted path for destructive actions.
- **Acceptance criteria** CLI and Settings report matching generations. Cancelled operations preserve the active system and an app loses a revoked grant.
- **Check** `cargo xtask test-boot --arch x86_64 --case OPS-B2`

<a id="ops-b3"></a>
#### OPS-B3 · Display resource pressure and export diagnostics

**Priority** P1 · **Status** Backlog · **Depends on** [OPS-A3](#ops-a3), [OPS-B2](#ops-b2)

- **Description** Make performance and permission failures actionable.
- **How to implement** Render per-principal CPU, resident and pinned RAM, queue depth and fault counters. Offer a redacted export preview and require explicit consent.
- **Acceptance criteria** A synthetic pressure job is identifiable. A denied user sees no other session’s data and cancelling export writes nothing.
- **Pressure** USER-E2 raises pressure at 80% on any finite nonzero metered resource and clears after all fall to 60% or less. Changes coalesce. Read current usage and pressure on wake, startup and timeout.
- **Check** `cargo xtask test-boot --arch x86_64 --case OPS-B3`

<a id="desk"></a>
## Epic DESK · An accessible everyday desktop

**Target** M12 · [Plan · Window protocol and experience](plan.md#window-protocol-and-experience) · [Blueprint lines 704–716](main-blueprint.md#L704-L716) · [Index](#epic-index)

<a id="desk-a"></a>
### DESK-A · Story · Work in multiple languages

The installer, login and applications are usable without a mouse and across writing directions. **Work area** `lib/ui/src/text/`, `user/seat/`, `user/apps/settings/`

<a id="desk-a1"></a>
#### DESK-A1 · Shape and lay out Unicode text

**Priority** P1 · **Status** Backlog · **Depends on** [GUI-C1](#gui-c1)

- **Description** Handle mixed scripts consistently.
- **How to implement** Integrate a bounded shaping and bidi implementation outside the compositor. Validate fonts, cache glyph runs by scale and preserve grapheme boundaries in caret mapping.
- **Acceptance criteria** Mixed Hebrew, English, digits and combining-mark fixtures render and select correctly. Broken fonts fall back without crashing login.
- **Check** `cargo xtask test-host --case DESK-A1`

<a id="desk-a2"></a>
#### DESK-A2 · Switch keyboard layouts and input methods

**Priority** P1 · **Status** Backlog · **Depends on** [DESK-A1](#desk-a1), [GUI-B1](#gui-b1)

- **Description** Make composing and editing text predictable.
- **How to implement** Translate physical keys by seat layout, add English and Hebrew switching and isolate composition per focused client. Cancel IME state on focus change and bypass untrusted IMEs in secure fields.
- **Acceptance criteria** Layout changes work offline. Pending text never leaks into a new field or another session.
- **Check** `cargo xtask test-boot --arch x86_64 --case DESK-A2`

<a id="desk-a3"></a>
#### DESK-A3 · Store personal display preferences

**Priority** P1 · **Status** Backlog · **Depends on** [DESK-A2](#desk-a2), [KEY-B2](#key-b2)

- **Description** Keep locale and display settings independent per user.
- **Accessibility** Add Reduce transparency beside high contrast and reduced motion. Verify opaque controls, readable labels and no live blur when enabled, including after restart.
- **How to implement** Persist language, time zone, scale, high contrast, reduced motion and font zoom. Apply safe options before login and validate mode changes with a restore timeout.
- **Acceptance criteria** A reboot restores each user’s settings. An unreadable mode reverts and one user cannot change another’s profile.
- **Shared UI** Use GUI-C1 controls and one settings application. Route changes to the owning service via scoped grants. Preserve per-service validation and rollback.
- **Check** `cargo xtask test-boot --arch x86_64 --case DESK-A3`

<a id="desk-a4"></a>
#### DESK-A4 · Expose accessibility semantics

**Priority** P1 · **Status** Backlog · **Depends on** [DESK-A3](#desk-a3), [GUI-B4](#gui-b4)

- **Description** Make controls available to an authorized assistive client.
- **How to implement** Publish bounded role, label, state, focus and action trees per session. Add keyboard traversal, a screen-reader adapter and protected-value redaction.
- **Acceptance criteria** A keyboard-only run completes setup, login and editing. The accessibility client announces focus without password contents or hidden sessions.
- **Check** `cargo xtask test-boot --arch x86_64 --case DESK-A4`

<a id="desk-b"></a>
### DESK-B · Story · Exchange data deliberately

People can move information between applications without giving them a global view. **Work area** `user/portals/`, `user/compositor/`, `user/apps/files/`

<a id="desk-b1"></a>
#### DESK-B1 · Implement clipboard and drag portals

**Priority** P1 · **Status** Backlog · **Depends on** [GUI-C3](#gui-c3)

- **Description** Transfer selected content between principals.
- **How to implement** Offer typed, size-limited payloads or attenuated handles. Bind source, destination and focused gesture. Prompt across trust domains and clear offers on lock.
- **Acceptance criteria** A selected text paste and file drop work. Background reads, unapproved cross-domain drops and stale offers fail.
- **Check** `cargo xtask test-boot --arch x86_64 --case DESK-B1`

<a id="desk-b2"></a>
#### DESK-B2 · Mediate capture and sharing

**Priority** P1 · **Status** Backlog · **Depends on** [GUI-B4](#gui-b4)

- **Description** Make recording visible and revocable.
- **How to implement** Return a scoped surface or selected region, draw a trusted recording indicator and redact secure layers. Revoke on stop, lock or owner death.
- **Acceptance criteria** A permitted stream shows only the chosen area. Trusted prompts are absent and stop ends delivery immediately.
- **Check** `cargo xtask test-boot --arch x86_64 --case DESK-B2`

<a id="desk-b3"></a>
#### DESK-B3 · Associate files with apps

**Priority** P1 · **Status** Backlog · **Depends on** [APP-A3](#app-a3), [DESK-B1](#desk-b1)

- **Description** Open a document through the directory portal.
- **How to implement** Register declared types from signed packages, require a user default and pass only the picked file with explicit mode. Remove associations on uninstall.
- **Acceptance criteria** A double-click opens a document without parent-directory rights. Removing the handler restores the chooser.
- **Check** `cargo xtask test-boot --arch x86_64 --case DESK-B3`

<a id="desk-b4"></a>
#### DESK-B4 · Index names and text locally

**Priority** P1 · **Status** Backlog · **Depends on** [DESK-B3](#desk-b3), [KEY-C2](#key-c2)

- **Description** Find files without broadening access.
- **How to implement** Index only opt-in roots under each home. Encrypt the index, tag entries with live provenance, filter again before display and purge revoked roots.
- **Acceptance criteria** Search finds a saved note. Revocation removes names and previews and no indexing traffic leaves the guest.
- **Check** `cargo xtask test-boot --arch x86_64 --case DESK-B4`

<a id="desk-c"></a>
### DESK-C · Story · Use removable media and printed documents

Users can exchange documents without exposing a writable system namespace. **Work area** `user/drivers/usb-storage/`, `user/vfs/import/`, `user/apps/print/`

<a id="desk-c1"></a>
#### DESK-C1 · Read USB mass storage

**Priority** P1 · **Status** Backlog · **Depends on** [USB-B2](#usb-b2), [CON-A1](#con-a1)

- **Description** Start with the bulk-only transport.
- **How to implement** Implement inquiry, capacity, sense and bounded reads behind a read-only removable endpoint. Handle disconnect and reject unsupported transport profiles.
- **Acceptance criteria** An emulated USB drive reads known sectors. A stale handle after replug cannot read and a UAS-only device is identified as unsupported.
- **Check** `cargo xtask test-boot --arch x86_64 --case DESK-C1`

<a id="desk-c2"></a>
#### DESK-C2 · Read legacy files safely

**Priority** P1 · **Status** Backlog · **Depends on** [CON-C1](#con-c1)

- **Description** Provide sandboxed read-only FAT32 and ext2 views.
- **How to implement** Build separate bounded readers for FAT chains and ext2 inode/block lookup. Validate lengths, cycles and block references. Export only selected directory roots.
- **Acceptance criteria** Known files match source hashes. Cyclic FAT, invalid extents and writable opens fail without modifying images.
- **Check** `cargo xtask test-host --case DESK-C2`

<a id="desk-c3"></a>
#### DESK-C3 · Provide a print workflow

**Priority** P1 · **Status** Backlog · **Depends on** [DESK-B3](#desk-b3), [NET-C3](#net-c3)

- **Description** Print a selected document without direct device access.
- **How to implement** Sandbox document rendering, show preview, and delegate a short-lived destination grant to a bounded IPP spooler. Support cancel and explicit retry.
- **Acceptance criteria** A fixture printer receives only approved pages. Cancel before submission emits nothing and an ambiguous failure cannot duplicate a job.
- **Check** `cargo xtask test-boot --arch x86_64 --case DESK-C3`

<a id="desk-c4"></a>
#### DESK-C4 · Test desktop workflows together

**Priority** P1 · **Status** Backlog · **Depends on** [OPS-B3](#ops-b3), [DESK-A4](#desk-a4), [DESK-B2](#desk-b2), [DESK-B4](#desk-b4), [DESK-C1](#desk-c1), [DESK-C2](#desk-c2), [DESK-C3](#desk-c3), [SET-C5](#set-c5)

- **Description** Validate common work with and without agents.
- **How to implement** Save, find, reopen, exchange and print a multilingual document. Repeat the protected actions under a second account and with agent services disabled.
- **Acceptance criteria** All ordinary actions work offline against local fixtures. No clipboard, index, grant or preview crosses sessions.
- **Check** `cargo xtask test-boot --arch x86_64 --case DESK-C4`

<a id="media"></a>
## Epic MEDIA · Sound, playback and calls

**Target** M12 · [Plan · Window protocol and experience](plan.md#window-protocol-and-experience) · [Blueprint lines 775–791](main-blueprint.md#L775-L791) · [Index](#epic-index)

<a id="media-a"></a>
### MEDIA-A · Enabler · Deliver low-latency audio

One misbehaving client cannot block other streams. **Work area** `user/drivers/audio/`, `user/audio/`, `tests/qemu/audio/`

<a id="media-a1"></a>
#### MEDIA-A1 · Prepare a virtual PCM device

**Priority** P1 · **Status** Backlog · **Depends on** [BUS-C3](#bus-c3), [DMA-B5](#dma-b5)

- **Description** Negotiate a known sample format.
- **How to implement** Implement VirtIO sound channel discovery, prepare, start, period callbacks, stop and reset. Bound buffer pinning and report underruns.
- **Acceptance criteria** A known waveform reaches a virtual sink. Unsupported format and stalled backend yield an error without retaining buffers.
- **Check** `cargo xtask test-boot --arch x86_64 --case MEDIA-A1`

<a id="media-a2"></a>
#### MEDIA-A2 · Mix streams under budget

**Priority** P1 · **Status** Backlog · **Depends on** [MEDIA-A1](#media-a1), [SMP-A4](#smp-a4)

- **Description** Keep audio processing off the compositor path.
- **How to implement** Use per-app rings with gain and timestamps. Convert to one output rate, mix with clipping and silence underruns. Give the mixer a capped scheduler reservation.
- **Acceptance criteria** Two tones are separately adjustable. A stalled producer cannot silence the other and underruns increment a counter.
- **Check** `cargo xtask test-boot --arch x86_64 --case MEDIA-A2`

<a id="media-a3"></a>
#### MEDIA-A3 · Play through the reference HDA codec

**Priority** P1 · **Status** Backlog · **Depends on** [MEDIA-A2](#media-a2), [PC-B3](#pc-b3)

- **Description** Qualify the analog output path.
- **How to implement** Initialize HDA reset and CORB/RIRB queues, discover ALC1220 widgets and select an approved analog path. Bind one bounded output stream and default to mute.
- **Acceptance criteria** A controlled loopback confirms the test waveform with user-selected level. Missing codec or unplug leaves output muted and safe.
- **Check** Hardware

<a id="media-b"></a>
### MEDIA-B · Story · Make a private call

A user can join and leave a session knowing which inputs are live. **Work area** `user/portals/media/`, `user/apps/media/`, `user/audio/`

<a id="media-b1"></a>
#### MEDIA-B1 · Broker mic and camera streams

**Priority** P1 · **Status** Backlog · **Depends on** [MEDIA-A2](#media-a2), [DESK-B2](#desk-b2)

- **Description** Require explicit device, app and duration consent.
- **How to implement** Route per-session capture grants through a trusted indicator. Test synthetic PCM and video sources first. Tear down on mute, logout and app death.
- **Acceptance criteria** Denied clients receive no frames. Revoke stops delivery and clears queued samples before another user signs in.
- **Check** `cargo xtask test-boot --arch x86_64 --case MEDIA-B1`

<a id="media-b2"></a>
#### MEDIA-B2 · Decode user media outside the trusted UI

**Priority** P1 · **Status** Backlog · **Depends on** [MEDIA-B1](#media-b1), [DESK-B3](#desk-b3)

- **Description** View files without exposing codecs to privileged services.
- **How to implement** Use bounded decoder workers with a selected file handle, PCM sink and client surface. Schedule presentation from timestamps and handle seek and cancellation.
- **Acceptance criteria** A reference clip plays in sync. Truncated media, decoder crash and memory exhaustion leave the desktop responsive.
- **Check** `cargo xtask test-boot --arch x86_64 --case MEDIA-B2`

<a id="media-b3"></a>
#### MEDIA-B3 · Qualify external call devices

**Priority** P1 · **Status** Backlog · **Depends on** [MEDIA-B1](#media-b1), [MEDIA-A3](#media-a3), [USB-B3](#usb-b3)

- **Description** Support one selected UVC camera and USB audio profile.
- **How to implement** Bind approved camera formats and bounded USB audio endpoints. Validate frame and sample sizes and apply the capture portal before starting transfers.
- **Acceptance criteria** A real camera and microphone produce test streams with a visible indicator. Unplug or revoke ends capture without a stale transfer.
- **Check** Hardware

<a id="media-b4"></a>
#### MEDIA-B4 · Run a supervised audio and video session

**Priority** P1 · **Status** Backlog · **Depends on** [NET-C3](#net-c3), [MEDIA-B2](#media-b2), [MEDIA-B3](#media-b3)

- **Description** Verify media isolation under interactive load.
- **How to implement** Use a local authorized peer and a maintained real-time media implementation. Bind only selected streams and gateway grants. Run concurrent build and playback workloads.
- **Acceptance criteria** The peer receives the selected streams only. Mute and end terminate capture, latency and underrun observations are saved and the UI remains usable.
- **Check** Hardware

<a id="move"></a>
## Epic MOVE · Migration and software compatibility

**Target** M12 · [Plan · Applications](plan.md#applications) · [Blueprint lines 749–792](main-blueprint.md#L749-L792) · [Index](#epic-index)

<a id="move-a"></a>
### MOVE-A · Story · Bring data from an existing machine

A person can verify imported documents without risking the source tree. **Work area** `host/export/`, `user/apps/migrate/`, `tests/model/migration/`

<a id="move-a1"></a>
#### MOVE-A1 · Define portable transfer manifests

**Priority** P1 · **Status** Backlog · **Depends on** [FS-C3](#fs-c3)

- **Description** Preserve content and explain unsupported metadata.
- **How to implement** Describe relative names, encoding, timestamps, length, type, sparse ranges and digest. Detect case collisions, link escapes and incompatible attributes before transfer.
- **Acceptance criteria** A mixed tree with links, Unicode and large sparse files has a deterministic preview. Unsafe names never enter the destination.
- **Check** `cargo xtask test-host --case MOVE-A1`

<a id="move-a2"></a>
#### MOVE-A2 · Export a Windows 11 profile

**Priority** P1 · **Status** Backlog · **Depends on** [MOVE-A1](#move-a1)

- **Description** Copy selected files without ambient account secrets.
- **How to implement** Add a read-only source adapter for selected folders and explicitly exported bookmarks. Handle long paths, junctions and offline placeholders. Exclude credentials by default.
- **Acceptance criteria** A Windows fixture verifies source hashes before and after transfer. Junction escapes are skipped and placeholders are reported.
- **Check** Companion

<a id="move-a3"></a>
#### MOVE-A3 · Export macOS and Linux home trees

**Priority** P1 · **Status** Backlog · **Depends on** [MOVE-A1](#move-a1)

- **Description** Preserve meaningful metadata across systems.
- **How to implement** Add source adapters for normalized names, executable bits, xattrs and links. Record unsupported types and missing files. Never follow links outside the selection.
- **Acceptance criteria** Both source platforms have verified fixture manifests. A disappearing file yields a partial report without changing its source.
- **Check** Companion

<a id="move-a4"></a>
#### MOVE-A4 · Import into a staged home

**Priority** P1 · **Status** Backlog · **Depends on** [MOVE-A2](#move-a2), [MOVE-A3](#move-a3), [SET-C3](#set-c3)

- **Description** Let the user resolve conflicts and undo an import.
- **How to implement** Preview destination collisions and space use, stream into a branch, verify hashes and publish selected items. Keep backup and a reversible import log.
- **Acceptance criteria** A partial transfer can resume. Corruption or cancel leaves the original home intact and an accepted import restores to a blank VM.
- **Check** `cargo xtask test-boot --arch x86_64 --case MOVE-A4`

<a id="move-b"></a>
### MOVE-B · Enabler · Recompile selected Unix tools

Developers can run familiar source builds with Orion capabilities. **Work area** `lib/posix/`, `toolchains/`, `user/apps/terminal/`

<a id="move-b1"></a>
#### MOVE-B1 · Implement handle-backed file descriptors

**Priority** P1 · **Status** Backlog · **Depends on** [GUI-C4](#gui-c4), [FS-C4](#fs-c4)

- **Description** Provide a small POSIX subset in user mode.
- **How to implement** Translate openat, read, write, dup, close and seek to delegated endpoints and stable errno values. Preserve per-process tables and close-on-exec semantics.
- **Acceptance criteria** A C fixture copies a file. Unknown descriptors, denied paths and closed entries return expected errors.
- **Check** `cargo xtask test-boot --arch x86_64 --case MOVE-B1`

<a id="move-b2"></a>
#### MOVE-B2 · Run shell pipelines

**Priority** P1 · **Status** Backlog · **Depends on** [MOVE-B1](#move-b1), [IPC-C5](#ipc-c5)

- **Description** Connect processes without inheriting unrelated grants.
- **How to implement** Add bounded pipes, polling, PTYs, explicit spawn file actions, child status and process-group cancellation. Start with spawn and exec.
- **Acceptance criteria** A three-stage pipeline handles large output and EOF. Cancelling reaps all children and closes pipe ends.
- **Check** `cargo xtask test-boot --arch x86_64 --case MOVE-B2`

<a id="move-b3"></a>
#### MOVE-B3 · Provide threads and mapped files

**Priority** P1 · **Status** Backlog · **Depends on** [MOVE-B2](#move-b2), [SMP-B3](#smp-b3)

- **Description** Support multithreaded programs within quotas.
- **How to implement** Adapt pthread primitives to Orion TLS and futex operations. Map immutable files and private writable views. Define supported signals and explicit errors for missing operations.
- **Acceptance criteria** Thread joins, timed waits and private mapping tests pass. Unsupported operations never claim success.
- **Check** `cargo xtask test-boot --arch x86_64 --case MOVE-B3`

<a id="move-b4"></a>
#### MOVE-B4 · Build a static C toolchain profile

**Priority** P1 · **Status** Backlog · **Depends on** [MOVE-B3](#move-b3)

- **Description** Port a documented musl subset.
- **How to implement** Map OS-facing libc hooks to the tested translation layer, pin a sysroot and compile static utilities. Record every stub and unsupported interface.
- **Acceptance criteria** Two recompiled utilities pass fixtures through the shell. The toolchain rejects unsupported ABI combinations.
- **Check** `cargo xtask test-boot --arch x86_64 --case MOVE-B4`

<a id="move-b5"></a>
#### MOVE-B5 · Run a local Git workflow

**Priority** P1 · **Status** Backlog · **Depends on** [MOVE-B4](#move-b4), [APP-A3](#app-a3)

- **Description** Make versioned development possible in a scoped project.
- **How to implement** Port the minimum Git dependencies, enable atomic file replacement and test explicit worktree metadata. Disable automatic hooks in imported projects.
- **Acceptance criteria** Init, commit, diff and checkout reproduce the project hash. An untrusted hook cannot run or reach unrelated files.
- **Check** `cargo xtask test-boot --arch x86_64 --case MOVE-B5`

<a id="move-c"></a>
### MOVE-C · Story · Access web and office workflows

A user has an honest path to essential software during native porting. **Work area** `user/apps/remote/`, `host/companion/`, `docs/compatibility/`

<a id="move-c1"></a>
#### MOVE-C1 · Connect a remote application window

**Priority** P1 · **Status** Backlog · **Depends on** [LINK-A1](#link-a1), [DESK-B1](#desk-b1)

- **Description** Use an existing browser or office application through a paired host.
- **How to implement** Implement a bounded remote surface with explicit host identity, focus-controlled input and separate clipboard and document consent. Provide disconnect and revoke.
- **Acceptance criteria** An approved remote browser renders and accepts focused input. Disconnect stops input and clipboard remains unavailable until approved.
- **Check** Companion

<a id="move-c2"></a>
#### MOVE-C2 · Publish a workflow compatibility matrix

**Priority** P1 · **Status** Backlog · **Depends on** [DESK-C4](#desk-c4), [MEDIA-B4](#media-b4), [MOVE-A4](#move-a4), [MOVE-B5](#move-b5), [MOVE-C1](#move-c1)

- **Description** Distinguish tested native, Wasm and paired functionality.
- **How to implement** Run browsing, document editing, import, media, coding and conferencing journeys on named versions. Record dependencies, supported actions, offline limits and failure evidence.
- **Acceptance criteria** Each required workflow has a reproducible passing path. Untested binaries and unavailable host features are clearly identified.
- **Check** Qualification

<a id="mobpc"></a>
## Epic MOBPC · Qualify a specific UEFI laptop

**Target** M12 · [Plan · System profiles](plan.md#system-profiles) · [Blueprint lines 2044–2051](main-blueprint.md#L2044-L2051) · [Index](#epic-index)

<a id="mobpc-a"></a>
### MOBPC-A · Enabler · Choose and provision a laptop

Power and input support are tied to a documented, testable model. **Work area** `profiles/laptop/`, `user/platform/src/acpi/`, `docs/hardware/laptop/`

<a id="mobpc-a1"></a>
#### MOBPC-A1 · Select a reference SKU

**Priority** P1 · **Status** Backlog · **Depends on** [PC-A1](#pc-a1)

- **Description** Prevent a generic laptop-support claim.
- **How to implement** Compare available devices by documented firmware trust, IOMMU, panel, touchpad, replaceable storage and radio. Record selected model, firmware, device IDs, access, recovery and limitations.
- **Acceptance criteria** One actual test target and expendable disk are identified or this card is blocked. The desktop XML alone cannot qualify a laptop.
- **Check** Review

<a id="mobpc-a2"></a>
#### MOBPC-A2 · Bound firmware control methods

**Priority** P1 · **Status** Backlog · **Depends on** [MOBPC-A1](#mobpc-a1), [BUS-A3](#bus-a3)

- **Description** Evaluate device descriptions outside Quartz.
- **How to implement** Isolate an AML interpreter with instruction and memory budgets. Restrict operation-region requests to the authorized resource broker. Validate battery, embedded controller and lid fixtures.
- **Acceptance criteria** Known methods return expected values. An endless method or unauthorized register request fails without affecting the supervisor.
- **Check** `cargo xtask test-host --case MOBPC-A2`

<a id="mobpc-a3"></a>
#### MOBPC-A3 · Boot the laptop in diagnostic mode

**Priority** P1 · **Status** Backlog · **Depends on** [MOBPC-A2](#mobpc-a2), [PC-B3](#pc-b3), [TRUST-B2](#trust-b2)

- **Description** Establish its own trust and device matrix.
- **How to implement** Repeat signed RAM boot on the selected unit, verify its remapping backend and topology and inventory built-in input, panel and power devices before binding.
- **Acceptance criteria** The exact SKU has its own boot, guard and unsupported-device report. A missing isolation group is quarantined.
- **Check** Hardware

<a id="mobpc-b"></a>
### MOBPC-B · Story · Use integrated controls and wireless

A user can work untethered on the named laptop. **Work area** `user/drivers/laptop/`, `user/net/wifi/`, `tests/hardware/laptop/`

<a id="mobpc-b1"></a>
#### MOBPC-B1 · Drive the integrated touchpad

**Priority** P1 · **Status** Backlog · **Depends on** [MOBPC-A3](#mobpc-a3), [USB-B1](#usb-b1)

- **Description** Handle HID over I²C independently of USB.
- **How to implement** Resolve ACPI resources, claim the controller, read the HID descriptor, handle GPIO interrupt-driven reports and normalize contacts through the seat.
- **Acceptance criteria** Pointer, tap and scroll work after login. A reset clears all contacts and malformed lengths cannot overwrite the queue.
- **Check** Hardware

<a id="mobpc-b2"></a>
#### MOBPC-B2 · Report battery and thermal conditions

**Priority** P1 · **Status** Backlog · **Depends on** [MOBPC-A3](#mobpc-a3)

- **Description** Protect operation during low charge and thermal events.
- **How to implement** Read embedded-controller state through bounded methods. Expose charge, AC, lid and thermal events. Preserve firmware thermal safeguards and inhibit risky writes on inadequate power.
- **Acceptance criteria** Switching power sources updates UI. Sensor failure is reported as unknown and critical-power fixtures defer updates.
- **Check** Hardware

<a id="mobpc-b3"></a>
#### MOBPC-B3 · Initialize the selected Wi-Fi chipset

**Priority** P1 · **Status** Backlog · **Depends on** [MOBPC-A3](#mobpc-a3), [LAN-A3](#lan-a3)

- **Description** Establish a licensed radio and packet path.
- **How to implement** Match the selected revision, firmware, calibration and regulatory profile. Implement queue bring-up, controlled scan, reset and association events with transmit disabled on unsupported regions.
- **Acceptance criteria** The isolated lab access point is visible. Missing firmware or region policy prevents transmission. AX200 gets a separate result if it differs.
- **Check** Hardware

<a id="mobpc-b4"></a>
#### MOBPC-B4 · Authenticate and rejoin Wi-Fi

**Priority** P1 · **Status** Backlog · **Depends on** [MOBPC-B3](#mobpc-b3), [NET-C3](#net-c3)

- **Description** Protect credentials while moving between networks.
- **How to implement** Integrate a maintained supplicant for supported secured modes, retrieve credentials from the vault and reacquire routes and DNS after association changes.
- **Acceptance criteria** A permitted network connects and rejoins after link loss. Wrong credentials and weaker downgrade attempts leave no usable route.
- **Check** Hardware

<a id="mobpc-b5"></a>
#### MOBPC-B5 · Control Bluetooth peripherals

**Priority** P1 · **Status** Backlog · **Depends on** [MOBPC-A3](#mobpc-a3), [USB-B2](#usb-b2), [GUI-B2](#gui-b2)

- **Description** Support one approved low-energy HID profile.
- **How to implement** Initialize the selected controller behind a user service, require device-specific pairing consent and route decoded reports to the seat with origin labels.
- **Acceptance criteria** A paired device reconnects after restart. Revocation stops input and an unknown peripheral cannot approve a prompt.
- **Check** Hardware

<a id="mobpc-c"></a>
### MOBPC-C · Story · Suspend and resume safely

Closing the lid protects work and reopening it returns to a locked desktop. **Work area** `user/platform/src/power/`, `user/seat/`, `tests/hardware/power/`

<a id="mobpc-c1"></a>
#### MOBPC-C1 · Order power dependencies

**Priority** P1 · **Status** Backlog · **Depends on** [MOBPC-A2](#mobpc-a2), [BUS-C3](#bus-c3)

- **Description** Coordinate driver shutdown and restart.
- **How to implement** Model client, bus, device and power dependencies as a graph. Quiesce consumers first, flush, fence DMA and suspend providers last. Roll back a failed transition.
- **Acceptance criteria** Order tests cover branching graphs, cycles, hung drivers and failed flush. No provider sleeps with an active dependent.
- **Check** `cargo xtask test-host --case MOBPC-C1`

<a id="mobpc-c2"></a>
#### MOBPC-C2 · Restore the panel and input

**Priority** P1 · **Status** Backlog · **Depends on** [MOBPC-C1](#mobpc-c1), [MOBPC-B1](#mobpc-b1), [MOBPC-B2](#mobpc-b2), [GUI-B4](#gui-b4), [DMA-B5](#dma-b5)

- **Description** Bring one supported sleep mode through a safe resume.
- **How to implement** Add lid and backlight controls, save device context and reestablish DMA protection before re-enabling queues. Keep the seat locked through panel and input restoration.
- **Acceptance criteria** A real lid cycle restores correct brightness and focus only after unlock. Failed restore uses a safe restart with sleep disabled.
- **Check** Hardware

<a id="mobpc-c3"></a>
#### MOBPC-C3 · Qualify mobile desktop use

**Priority** P1 · **Status** Backlog · **Depends on** [LAN-C2](#lan-c2), [DISK-C2](#disk-c2), [MOBPC-B4](#mobpc-b4), [MOBPC-B5](#mobpc-b5), [MOBPC-C2](#mobpc-c2)

- **Description** Complete the laptop-specific M12 gate.
- **How to implement** Install on confirmed spare storage. Run 50 approved sleep cycles with wireless rejoin, dock changes, audio, keyboard and trackpad. Compare idle drain and test update interruption.
- **Acceptance criteria** The named configuration completes all cycles with unchanged synced data and locked resume. Missing devices or sleep failures keep this SKU unqualified.
- **Check** Hardware

<a id="srv"></a>
## Epic SRV · An independently usable headless server

**Target** M12 · [Plan · System profiles](plan.md#system-profiles) · [Blueprint lines 816–839](main-blueprint.md#L816-L839) · [Index](#epic-index)

<a id="srv-a"></a>
### SRV-A · Story · Boot and manage without graphics

Operators can install, recover and manage Orion from a serial console. **Work area** `profiles/server/`, `user/admin/`, `user/init/`

<a id="srv-a1"></a>
#### SRV-A1 · Build a headless boot graph

**Priority** P0 · **Status** Backlog · **Depends on** [BUS-A2](#bus-a2), [SET-C5](#set-c5)

- **Description** Remove display, audio and agent dependencies.
- **How to implement** Create a signed profile with serial console, watchdog, storage, networking and no graphical services. Define readiness independently from the graphical session.
- **Acceptance criteria** A VM with no GPU or input reaches authenticated serial administration. Removing all AI packages does not change readiness.
- **Check** `cargo xtask test-boot --arch x86_64 --case SRV-A1`

<a id="srv-a2"></a>
#### SRV-A2 · Provision an operator offline

**Priority** P0 · **Status** Backlog · **Depends on** [SRV-A1](#srv-a1), [KEY-C3](#key-c3)

- **Description** Keep initial trust local without a default password.
- **How to implement** Implement serial setup on a confirmed scratch disk, generate machine identity, register an operator public key and issue an offline recovery envelope. Seal first-boot state.
- **Acceptance criteria** Reboot retains the key. Re-entering provisioning, a missing console grant or default credentials cannot grant control.
- **Check** `cargo xtask test-boot --arch x86_64 --case SRV-A2`

<a id="srv-a3"></a>
#### SRV-A3 · Restrict remote administration

**Priority** P0 · **Status** Backlog · **Depends on** [SRV-A2](#srv-a2), [NET-C3](#net-c3), [OPS-B1](#ops-b1)

- **Description** Support a narrow key-authenticated management channel.
- **How to implement** Integrate a maintained SSH implementation in a dedicated service. Pin the host identity, scope operators to typed management actions and audit changes. Disable password login and forwarding by default.
- **Acceptance criteria** An authorized operator reads health and restarts a permitted service. Unknown keys, arbitrary actions and revoked sessions fail.
- **Check** `cargo xtask test-boot --arch x86_64 --case SRV-A3`

<a id="srv-b"></a>
### SRV-B · Enabler · Confine long-running workloads

Two independent services remain isolated under load. **Work area** `user/init/src/jobs/`, `user/net/gateway/`, `user/vfs/`

<a id="srv-b1"></a>
#### SRV-B1 · Delegate listening endpoints

**Priority** P0 · **Status** Backlog · **Depends on** [SRV-A1](#srv-a1), [NET-B3](#net-b3)

- **Description** Allow inbound traffic only to named services.
- **How to implement** Have the gateway bind an explicit address and port under an operator grant. Pass bounded accepted streams to workers. Enforce connection, idle and buffer limits.
- **Acceptance criteria** A local client reaches the designated service. Another service cannot steal the port or read its requests.
- **Check** `cargo xtask test-boot --arch x86_64 --case SRV-B1`

<a id="srv-b2"></a>
#### SRV-B2 · Enforce workload budgets

**Priority** P0 · **Status** Backlog · **Depends on** [SRV-B1](#srv-b1), [SMP-A4](#smp-a4), [FS-C4](#fs-c4)

- **Description** Contain CPU, memory, queue, disk and socket pressure.
- **How to implement** Associate each job tree with hierarchical CPU, resident and pinned memory counters. Rate-limit block submissions and cap connections and outstanding bytes per principal.
- **Acceptance criteria** Independent saturation of each resource rejects excess work with the expected reason. The supervisor retains its reserve.
- **Check** `cargo xtask test-boot --arch x86_64 --case SRV-B2`

<a id="srv-b3"></a>
#### SRV-B3 · Export service metrics

**Priority** P1 · **Status** Backlog · **Depends on** [SRV-B2](#srv-b2), [OPS-B3](#ops-b3), [OPS-A2](#ops-a2)

- **Description** Make service health observable without exposing user data.
- **How to implement** Provide scoped counters for latency, request errors, memory, queue depth and restarts. Expose aggregates to authorized collectors with no payload or secret labels.
- **Acceptance criteria** One tenant sees only its counters. Under stress the operator sees the correct throttled resource and no request bodies.
- **Check** `cargo xtask test-boot --arch x86_64 --case SRV-B3`

<a id="srv-b4"></a>
#### SRV-B4 · Test two competing services

**Priority** P0 · **Status** Backlog · **Depends on** [SRV-B3](#srv-b3)

- **Description** Set a measurable availability objective.
- **How to implement** Record an unloaded reference distribution, pin the second service’s latency objective before test and saturate the first in separate and combined runs.
- **Acceptance criteria** Every run reports p95 and p99 against the fixed objective. A missed bound fails the case and no cross-tenant state appears.
- **Check** `cargo xtask test-boot --arch x86_64 --case SRV-B4`

<a id="srv-c"></a>
### SRV-C · Story · Update and rebuild a server

A failed release can be recovered without graphical access. **Work area** `user/update/`, `tests/hardware/server/`, `profiles/server/`

<a id="srv-c1"></a>
#### SRV-C1 · Apply unattended signed updates

**Priority** P0 · **Status** Backlog · **Depends on** [SRV-B4](#srv-b4), [SRV-A3](#srv-a3)

- **Description** Use a server-specific health vote.
- **How to implement** Stage only verified compatible generations during a configured window, drain listeners and require service probes before promotion. Never strand console recovery.
- **Acceptance criteria** A failed health probe causes rollback after the configured attempts. Stale metadata leaves active workloads intact.
- **Check** `cargo xtask test-boot --arch x86_64 --case SRV-C1`

<a id="srv-c2"></a>
#### SRV-C2 · Restore a named server

**Priority** P1 · **Status** Backlog · **Depends on** [LAN-C2](#lan-c2), [SET-C4](#set-c4), [SRV-C1](#srv-c1)

- **Description** Complete the independent server M12 gate.
- **How to implement** Record hardware, firmware and tested device IDs. Provision on an approved spare target without display, interrupt an update and restore encrypted data on a replacement target. Repeat operator enrollment under a fresh machine identity.
- **Acceptance criteria** The restored endpoint passes the same workload and quota tests, data hashes match and old machine credentials grant no access.
- **Check** Hardware

<a id="qa"></a>
## Epic QA · Continuous verification and ABI stability

**Target** M3–M12 · [Plan · Verification and release](plan.md#verification-and-release) · [Blueprint lines 1753–1853](main-blueprint.md#L1753-L1853) · [Index](#epic-index)

<a id="qa-a"></a>
### QA-A · Enabler · Exercise the kernel continuously

Policy regressions surface before a hardware boot. **Work area** `tests/model/`, `tests/abi/`, `tests/fuzz/`, `xtask/src/ci/`

<a id="qa-a1"></a>
#### QA-A1 · Generate capability sequences

**Priority** P0 · **Status** Done · **Depends on** [USER-A3](#user-a3), [LAB-C4](#lab-c4)

- **Description** Check the reference authority model against Quartz.
- **How to implement** Generate bounded allocate, derive, close, reuse and revoke histories. Compare accessible object sets to an independent small model. Persist minimal failing seeds.
- **Acceptance criteria** A known rights-amplification mutation fails. Exhausted generation and parent-close fixtures run on every change.
- **Check** `cargo xtask test-host --case QA-A1`
- **Owner** Codex
- **Started** 2026-12-18
- **Evidence** e02891e+dirty · Windows 11, Rust 1.100.0 · `cargo xtask test-host --case QA-A1` · Independent review passed, 3 host tests. 128 histories × 96 operations per run, default and near-wrap seed 18446744073709551600, rights mutation detected and exhausted-generation fixture passed. Both bare targets and `cargo xtask ci` passed. `out/evidence/CI/20261218T195051Z/job.json` · `out/evidence/review/QA-A1.txt`

<a id="qa-a2"></a>
#### QA-A2 · Check concurrent IPC and waits

**Priority** P0 · **Status** Backlog · **Depends on** [QA-A1](#qa-a1), [IPC-C5](#ipc-c5)

- **Description** Detect lost wakeups and partial commits.
- **How to implement** Model the core synchronization choices with Loom and inject cancellation before every transfer step. Include map/revoke and peer-exit interleavings.
- **Acceptance criteria** Every explored path has one result per call, conserved ownership and no sleeping waiter after final wake. Removing the wake check produces a reproducible failure.
- **Check** `cargo xtask test-host --case QA-A2`

<a id="qa-a3"></a>
#### QA-A3 · Review memory boundaries on host

**Priority** P0 · **Status** Backlog · **Depends on** [QA-A2](#qa-a2), [MEM-C4](#mem-c4)

- **Description** Detect unsound adapters early.
- **Additional acceptance** Evaluate Kani or Verus for monotonic capability derivation, generation retirement and revocation. Record tool availability and proof bounds separately from randomized tests.
- **How to implement** Run supported pure Rust paths under Miri with mock mappings. Add structured syscall and ELF input generators, retaining regression seeds and distinguishing unsupported assembly paths.
- **Acceptance criteria** Invalid ranges and tags yield typed failures. A deliberately invalid test fixture fails the harness and skipped HAL paths are listed.
- **Check** `cargo xtask test-host --case QA-A3`

<a id="qa-a4"></a>
#### QA-A4 · Automate interrupted-storage campaigns

**Priority** P0 · **Status** Backlog · **Depends on** [FS-B5](#fs-b5), [TRUST-B1](#trust-b1)

- **Description** Exercise persistence beyond example coverage.
- **How to implement** Enumerate all write and flush cuts on small deterministic trees and boot records, then schedule at least 10,000 seeded mixed sequences nightly. Verify snapshot references and partition canaries.
- **Acceptance criteria** Each recovery equals an allowed complete state. A removed barrier or early free fails and the seed can be replayed individually.
- **Check** `cargo xtask test-host --case QA-A4`

<a id="qa-a5"></a>
#### QA-A5 · Continuously test untrusted parsers

**Priority** P0 · **Status** Backlog · **Depends on** [USB-B1](#usb-b1), [GUI-A2](#gui-a2), [API-A4](#api-a4), [APP-B1](#app-b1)

- **Description** Cover hardware and application inputs on supported CI hosts.
- **How to implement** Register bounded cargo-fuzz entry points for ACPI, USB, storage, surface, HTTP, SSE and Wasm decoders. Keep synthetic seed corpora, resource ceilings and minimized regressions.
- **Acceptance criteria** Every target runs a short smoke campaign. A seeded parser failure reproduces without a real device, key or external service.
- **Check** `cargo xtask test-host --case QA-A5`

<a id="qa-b"></a>
### QA-B · Enabler · Converge the two architecture contracts

A supported binary has a documented stable interface. **Work area** `os-abi/`, `tests/abi/`, `profiles/ci/`

<a id="qa-b1"></a>
#### QA-B1 · Publish a syscall conformance suite

**Priority** P0 · **Status** Backlog · **Depends on** [ARM-C3](#arm-c3), [DMA-B5](#dma-b5)

- **Description** Exercise all 32 proposed v0 tags with actual userspace callers.
- **How to implement** Generate argument, clobber, layout, legal call and denial cases from the ABI registry. Compare normalized results across x86 and Arm including device-only operations via controlled fixtures.
- **Acceptance criteria** Both architectures produce matching wire behavior. Each tag is covered, with any unsupported feature explicitly negotiated and documented.
- **Check** `cargo xtask test-boot --arch all --case QA-B1`

<a id="qa-b2"></a>
#### QA-B2 · Freeze the tested v1 contract

**Priority** P0 · **Status** Backlog · **Depends on** [QA-B1](#qa-b1), [APP-B4](#app-b4)

- **Description** Resolve missing operation semantics before promising compatibility. Evaluate a kernel-supplied vDSO for syscall compatibility, typed startup grants and length-version negotiation. Test compatible trailing fields and rejection of truncated structures.
- **Linux compatibility decision** Before freeze, record a VM-first route for unmodified binaries in [EVOLVE-D6](#evolve-d6), separate from recompiled MOVE-B tools. Keep Linux syscalls and their semantics outside Quartz. Leave any future restricted execution mode behind versioned feature negotiation and a separate isolation review. No v1 dependency on a guest implementation.
- **How to implement** Review each proposed operation, cancellation point, right, feature and service version. Publish compatibility rules, extension registry and a previous-client fixture. Record deliberate changes in an ADR.
- **Acceptance criteria** Both targets run the frozen client. Unsupported major versions fail deterministically and incompatible layout changes fail CI.
- **Compatibility** Publish the supported orion-rt API and versioned binary contracts. Preserve shipped syscall encodings for static clients or provide tested compatibility veneers. Keep frozen v1 clients in recurring local CI on both architectures. Never silently reuse a number.
- **Check** Review

<a id="qa-b3"></a>
#### QA-B3 · Run the full VM matrix

**Priority** P0 · **Status** Backlog · **Depends on** [PAR-A4](#par-a4), [OPS-A2](#ops-a2), [QA-A3](#qa-a3), [QA-A4](#qa-a4), [QA-A5](#qa-a5), [QA-B2](#qa-b2)

- **Description** Qualify a release candidate in both emulators.
- **How to implement** Exercise gates with one and four CPUs, low RAM, 512-byte and 4Kn media and remapping on/off. Keep hardware-dependent and paid jobs opt-in. Repeat 100 clean boots per qualified VM profile on one build.
- **Acceptance criteria** Each supported profile records 100 consecutive passes. Missing markers, unplanned reboot, shutdown hang or skipped required case fails qualification.
- **Check** `cargo xtask test-boot --arch all --case QA-B3`

<a id="ship"></a>
## Epic SHIP · Integrate and publish a recoverable release

**Target** M12 · [Plan · Verification and release](plan.md#verification-and-release) · [Blueprint lines 1631–1646](main-blueprint.md#L1631-L1646) · [Index](#epic-index)

<a id="ship-a"></a>
### SHIP-A · Enabler · Review the candidate build

The actual shipping image has evidence for every security boundary. **Work area** `docs/release/`, `xtask/src/release/`, `profiles/production/`

<a id="ship-a1"></a>
#### SHIP-A1 · Review privileged and secret paths

**Priority** P0 · **Status** Backlog · **Depends on** [QA-B2](#qa-b2), [DMA-B5](#dma-b5), [KEY-C3](#key-c3), [AGT-B5](#agt-b5)

- **Description** Require independent review of high-impact changes.
- **How to implement** Produce a trust diagram, unsafe ledger and core, HAL, assembly, generated and dependency line counts. Review trap return, memory, remapping, TLS, storage crypto and approval path with an independent reviewer.
- **Acceptance criteria** Reviewer records findings and fixes with regression IDs. Any unresolved isolation, key disclosure or data-loss finding blocks sign-off.
- **Check** Review

<a id="ship-a2"></a>
#### SHIP-A2 · Enforce release-only configuration

**Priority** P0 · **Status** Backlog · **Depends on** [SHIP-A1](#ship-a1), [QA-B3](#qa-b3)

- **Description** Ensure test affordances cannot ship.
- **How to implement** Inspect the built images and manifests for debug logging, lab DMA, deterministic RNG, test roots, private fixtures and development signing. Boot release images using externally observable probes.
- **Acceptance criteria** Both guests boot without debug capabilities. Deliberate insertion of a test key or lab grant fails the release check.
- **Check** `cargo xtask test-boot --arch all --case SHIP-A2`

<a id="ship-a3"></a>
#### SHIP-A3 · Reproduce release artifacts

**Priority** P0 · **Status** Backlog · **Depends on** [SHIP-A2](#ship-a2)

- **Description** Give independent builders a verifiable candidate.
- **How to implement** Build twice in clean paths from locked inputs, compare unsigned payload digests, generate SBOM and notices, then obtain authorized signatures through the isolated signer. Verify final signatures and record build and key identities.
- **Acceptance criteria** Two builds match or promotion stops. Each published component has a verified digest, license record and provenance without private key material.
- **Check** Build

<a id="ship-b"></a>
### SHIP-B · Story · Accept desktop operations under load

The reference desktop remains responsive, private and recoverable in daily use. **Work area** `tests/hardware/desktop/`, `docs/release/desktop/`

<a id="ship-b1"></a>
#### SHIP-B1 · Measure desktop responsiveness

**Priority** P1 · **Status** Backlog · **Depends on** [LAN-C2](#lan-c2), [MOVE-C2](#move-c2), [QA-B3](#qa-b3)

- **Description** Check actual hardware instead of TCG timings.
- **How to implement** Record boot, memory, IPC, disk sync and network distributions. Trace input receipt to presentation at 1080p under an agent build and a stalled client. Keep clocks and workload fixed.
- **Acceptance criteria** Report p95 input-to-present below 50 ms and frame timing against 16.7 ms. A miss opens a performance blocker with its trace.
- **Check** Hardware

<a id="ship-b2"></a>
#### SHIP-B2 · Rehearse desktop recovery and accessibility

**Priority** P1 · **Status** Backlog · **Depends on** [SHIP-B1](#ship-b1)

- **Description** Validate release workflows with human operators.
- **How to implement** Use keyboard and assistive navigation for install, login, file migration, offline work, upgrade and rescue. Gather a separate user evaluation with synthetic documents and report limitations.
- **Acceptance criteria** The restored documents match and no prior session is exposed. Each inaccessible mandatory action has a resolved regression before sign-off.
- **Check** Hardware

<a id="ship-b3"></a>
#### SHIP-B3 · Soak the desktop candidate

**Priority** P0 · **Status** Backlog · **Depends on** [SHIP-B2](#ship-b2), [SHIP-A3](#ship-a3)

- **Description** Qualify the signed physical desktop image.
- **How to implement** Run ten cold boots and a 24-hour mixed editing, media, network and agent workload. Sample counters, terminate a service and cold-verify durable files and restore evidence.
- **Acceptance criteria** The exact candidate has ten successful boots, no kernel panic, leaked grants or unreconciled errors and a reproducible support report.
- **Check** Hardware

<a id="ship-c"></a>
### SHIP-C · Story · Release independently qualified profiles

People can install, verify, update and safely recover a supported edition. **Work area** `docs/release/`, `profiles/`, `xtask/src/publish/`

<a id="ship-c1"></a>
#### SHIP-C1 · Soak the signed laptop image

**Priority** P1 · **Status** Backlog · **Depends on** [MOBPC-C3](#mobpc-c3), [SHIP-A3](#ship-a3)

- **Description** Confirm the selected laptop remains qualified on the final bits.
- **How to implement** Run ten cold boots and a 24-hour mixed workload on the named configuration. Repeat sleep qualification if any relevant binary changed. Record battery, thermal and device failures.
- **Acceptance criteria** The signed build has complete sleep and soak evidence with no unresolved corruption or isolation issue. Failures block only this profile.
- **Check** Hardware

<a id="ship-c2"></a>
#### SHIP-C2 · Soak the signed server image

**Priority** P1 · **Status** Backlog · **Depends on** [SRV-C2](#srv-c2), [SHIP-A3](#ship-a3)

- **Description** Verify availability and restoration on final bits.
- **How to implement** Run ten cold boots and 24 hours of dual workloads, restart the gateway, exercise rollback and verify restored client data against a separate host.
- **Acceptance criteria** Signed server records availability, quota and latency results with intact data and no unbounded failure. Lack of restore evidence blocks release.
- **Check** Hardware

<a id="ship-c3"></a>
#### SHIP-C3 · Prepare a release and rescue kit

**Priority** P0 · **Status** Backlog · **Depends on** [SHIP-A3](#ship-a3), [SET-C5](#set-c5)

- **Description** Provide a reusable distribution procedure for each eligible edition.
- **How to implement** Generate the image and rescue kit with checksum manifest, support matrix, install, verification, rollback and vulnerability-reporting guides, support lifetime and known limits. Stage locally, rerunning against each signed-off profile.
- **Acceptance criteria** An independent operator verifies both images, follows the guide offline and recovers a damaged installation. No profile is labeled supported without its own sign-off.
- **Check** Qualification

<a id="ship-c4"></a>
#### SHIP-C4 · Close the complete OS backlog for v1

**Priority** P0 · **Status** Backlog · **Depends on** [SHIP-B3](#ship-b3), [SHIP-C1](#ship-c1), [SHIP-C2](#ship-c2), [SHIP-C3](#ship-c3)

- **Description** Verify end-to-end coverage across the three independent editions.
- **How to implement** Join evidence by build ID, target and gate. Review release notes against the support matrix, retest changed dependencies and archive failed as well as successful runs. Track publication authorization separately.
- **Acceptance criteria** M0–M12 and Arm parity are traceable to the same release sources. Desktop, laptop and server each have a qualifying kit. Every required check passed on the intended target without example substitutes.
- **Check** Qualification

<a id="evolve"></a>
## Epic EVOLVE · Extend the platform after v1

**Target** Later · [Plan · System profiles](plan.md#system-profiles) · [Blueprint lines 1416–1446](main-blueprint.md#L1416-L1446) · [Index](#epic-index)

<a id="evolve-a"></a>
### EVOLVE-A · Enabler · Measure kernel and networking refinements

Adopt improvements only when they preserve demonstrated isolation. **Work area** `kernel/core/`, `kernel/hal/`, `user/net/gateway/`

<a id="evolve-a1"></a>
#### EVOLVE-A1 · Benchmark direct handoff

**Priority** P2 · **Status** Backlog · **Depends on** [QA-B3](#qa-b3)

- **Description** Reduce measured call latency on hot endpoints.
- **Additional acceptance** Requalify IPC-B5 across architectures and later scheduler changes. The first direct handoff comparison belongs immediately after IPC-B4.
- **How to implement** Implement an optional receiver switch when runnable state, rights, affinity and budget permit. Differentially test the slow path and disable optimization on ambiguity.
- **Acceptance criteria** Results compare latency distributions under contention. Both paths preserve reply ownership and cancellation and any regression disables the fast path.
- **Check** `cargo xtask test-boot --arch all --case EVOLVE-A1`

<a id="evolve-a2"></a>
#### EVOLVE-A2 · Evaluate hardware execution hardening

**Priority** P2 · **Status** Backlog · **Depends on** [SHIP-A1](#ship-a1)

- **Description** Protect supported x86 return paths without depending on optional CPU features.
- **How to implement** Probe CET support, provision protected per-thread state and test saved context and loader compatibility on a capable lab target. Keep checked iretq as default.
- **Acceptance criteria** Switching and signal fixtures preserve protected state. Unsupported devices boot through the baseline and incompatible images are diagnosed.
- **Check** `cargo xtask test-boot --arch x86_64 --case EVOLVE-A2`

<a id="evolve-a3"></a>
#### EVOLVE-A3 · Provide a WireGuard gateway profile

**Priority** P2 · **Status** Backlog · **Depends on** [NET-C3](#net-c3)

- **Description** Route an assigned namespace through an optional tunnel.
- **How to implement** Isolate keys in the vault, give one service a restricted peer transport and bind DNS and route policy to tunnel health. Start on local fixtures.
- **Acceptance criteria** A capture sees only permitted peer traffic. Disconnect blocks the assigned namespace without a direct fallback.
- **Check** `cargo xtask test-boot --arch x86_64 --case EVOLVE-A3`

<a id="evolve-a4"></a>
#### EVOLVE-A4 · Provide a Tor gateway profile

**Priority** P2 · **Status** Backlog · **Depends on** [NET-C3](#net-c3)

- **Description** Make an explicit proxy-only application domain.
- **How to implement** Use a maintained relay client in a separate process, isolate streams by principal and route supported name lookups through it. Deny unsupported transports and document residual risks.
- **Acceptance criteria** In controlled fixtures no direct DNS or raw destination traffic escapes when the proxy fails. Unsupported apps get an explicit error.
- **Check** `cargo xtask test-boot --arch x86_64 --case EVOLVE-A4`

<a id="evolve-a5"></a>
#### EVOLVE-A5 · Benchmark multi-queue networking

**Priority** P2 · **Status** Backlog · **Depends on** [NET-C3](#net-c3)

- **Description** Scale the server data path under real contention.
- **How to implement** Add per-queue rings and IRQ affinity behind a negotiated feature. Compare per-CPU, memory and latency counters against the single-queue reference under the same quotas.
- **Acceptance criteria** Two independent clients see no cross-queue data. Regressions restore the baseline and measured results guide any RDMA work.
- **Check** `cargo xtask test-boot --arch all --case EVOLVE-A5`

<a id="evolve-b"></a>
### EVOLVE-B · Story · Increase application coverage

Each compatibility claim has a runnable example. **Work area** `toolchains/`, `user/runtime/`, `user/apps/`

<a id="evolve-b1"></a>
#### EVOLVE-B1 · Load shared libraries safely

**Priority** P2 · **Status** Backlog · **Depends on** [MOVE-B5](#move-b5)

- **Description** Support larger source ports without search-path authority.
- **How to implement** Start with approved position-independent packages, relative relocations and explicit dependency graphs. Resolve by signed digest and seal read-only relocation pages.
- **Acceptance criteria** Two signed executables share immutable pages. Missing symbols, circular requirements and unauthorized search paths fail before execution.
- **Check** `cargo xtask test-boot --arch x86_64 --case EVOLVE-B1`

<a id="evolve-b2"></a>
#### EVOLVE-B2 · Port a language runtime

**Priority** P2 · **Status** Backlog · **Depends on** [EVOLVE-B1](#evolve-b1)

- **Description** Qualify a bounded Python CLI first.
- **How to implement** Implement required OS hooks against the POSIX layer. Package a minimal read-only standard library, disable ambient import paths and publish unsupported modules.
- **Acceptance criteria** A scoped script reads a picked fixture. Imports cannot search a parent home and unsupported operations produce clear exceptions.
- **Check** `cargo xtask test-boot --arch x86_64 --case EVOLVE-B2`

<a id="evolve-b3"></a>
#### EVOLVE-B3 · Host native developer tooling

**Priority** P2 · **Status** Backlog · **Depends on** [EVOLVE-B1](#evolve-b1)

- **Description** Bring the Rust standard library and a compiler workflow to Orion.
- **How to implement** Implement platform hooks for allocation, clocks, filesystem, processes and threads. Build a compatible sysroot then compile a small signed example in a restricted workspace.
- **Acceptance criteria** The produced executable passes ABI conformance and runs in a clean session. Compiler writes outside the workspace are denied.
- **Check** `cargo xtask test-boot --arch x86_64 --case EVOLVE-B3`

<a id="evolve-b4"></a>
#### EVOLVE-B4 · Evaluate WASI components

**Priority** P2 · **Status** Backlog · **Depends on** [APP-B4](#app-b4)

- **Description** Support versioned typed component imports.
- **How to implement** Generate WIT bindings for one read-only service and prototype a compatible runner. Map resource handles through the same broker and compare cost to core Wasm.
- **Acceptance criteria** A component runs on both targets with equivalent denial tests. Unsupported versions fail explicitly and no unrestricted imports appear.
- **Check** `cargo xtask test-boot --arch all --case EVOLVE-B4`

<a id="evolve-b5"></a>
#### EVOLVE-B5 · Plan the first native browser port

**Priority** P2 · **Status** Backlog · **Depends on** [MOVE-C2](#move-c2)

- **Description** Bound a Chromium or alternative port by an executable dependency audit.
- **How to implement** Measure a reproducible engine build against threads, libraries, IPC, fonts, graphics and sandbox needs. Produce one issue per missing interface before attempting a browser release.
- **Acceptance criteria** A headless render or reproducible build failure is archived with an exact dependency list. No support is claimed from a remote window.
- **Check** Review

<a id="evolve-c"></a>
### EVOLVE-C · Story · Add accelerated and local workflows

New compute features remain optional to boot and login. **Work area** `user/drivers/gpu/`, `user/compute/`, `user/search/`

<a id="evolve-c1"></a>
#### EVOLVE-C1 · Qualify a documented display controller

**Priority** P2 · **Status** Backlog · **Depends on** [GUI-A4](#gui-a4), [DMA-B5](#dma-b5)

- **Description** Enable physical modesetting separately from firmware output.
- **How to implement** Select one documented GPU, implement connector discovery, a single mode and a fenced scanout buffer. Keep a tested GOP recovery path and publish actual IDs.
- **Acceptance criteria** A real mode change and unplug recover with no unowned DMA. Other GPUs including the RTX remain separately qualified.
- **Check** Hardware

<a id="evolve-c2"></a>
#### EVOLVE-C2 · Prototype an accelerated renderer

**Priority** P2 · **Status** Backlog · **Depends on** [EVOLVE-C1](#evolve-c1)

- **Description** Establish a measured GPU API path.
- **How to implement** Port the necessary device and buffer interfaces for a supported Mesa backend, validate a minimal Vulkan submission in isolation, then compare a wgpu test scene with CPU output.
- **Acceptance criteria** A fenced frame matches the software reference within documented tolerance. Timeout resets only the affected client or safely restores CPU rendering.
- **Check** Hardware

<a id="evolve-c3"></a>
#### EVOLVE-C3 · Offer opt-in semantic search

**Priority** P2 · **Status** Backlog · **Depends on** [DESK-B4](#desk-b4), [APP-B2](#app-b2)

- **Description** Keep derived search data under live authority.
- **How to implement** Compute embeddings for a chosen synthetic corpus in a limited worker. Encrypt derived entries with revocable provenance and invalidate them on scope change.
- **Acceptance criteria** Semantic results resolve only to currently readable files. Deletion, logout and revocation remove derived access and no content leaves the device.
- **Check** `cargo xtask test-boot --arch x86_64 --case EVOLVE-C3`

<a id="evolve-c4"></a>
#### EVOLVE-C4 · Run a CPU-only local assistant

**Priority** P2 · **Status** Backlog · **Depends on** [AGT-B5](#agt-b5), [SMP-A4](#smp-a4)

- **Description** Make one useful model work offline.
- **How to implement** Package a permitted small model with a digest and memory budget. Route inference through the existing SDK and approval policy with no network grant.
- **Acceptance criteria** A disconnected job generates a bounded answer. Cancellation recovers memory and an untrusted tool request still requires consent.
- **Check** `cargo xtask test-boot --arch x86_64 --case EVOLVE-C4`

<a id="evolve-c5"></a>
#### EVOLVE-C5 · Schedule an accelerator safely

**Priority** P3 · **Status** Backlog · **Depends on** [EVOLVE-C2](#evolve-c2), [EVOLVE-C4](#evolve-c4)

- **Description** Give GPU or NPU jobs a bounded device queue.
- **How to implement** Prototype a documented accelerator with separate memory accounting, admission, timeout, reset and CPU fallback. Keep model scheduling policy in user space.
- **Acceptance criteria** A background job cannot access another buffer or violate the recorded UI latency budget. An unavailable device falls back cleanly.
- **Check** Hardware

<a id="evolve-d"></a>
### EVOLVE-D · Enabler · Isolate Linux drivers, tools and applications in guests

**Target** Post-v1 research. Keep guest control capability-scoped. Start with synthetic devices. Hardware qualification requires separate authorization.

<a id="evolve-d1"></a>
#### EVOLVE-D1 · Design the hypervisor boundary

**Priority** P3 · **Status** Backlog · **Depends on** [QA-B3](#qa-b3), [DMA-B5](#dma-b5)

- **Description** Design the hypervisor boundary.
- **How to implement** Start with AMD SVM and nested paging. Track Intel VMX and EPT as a separate backend with the same isolation tests. Check firmware enablement and guest exposure at runtime. Specify nested translation, VMO-backed guest RAM, revocation and exit validation. Review 76–80 before making any call available.
- **Acceptance criteria** Model hostile exits, invalid ranges and memory withdrawal. No ambient host access.
- **Guest memory** Track an exclusive guest mapping class in the physical alias ledger. Host and VMM aliases are NX and writable only by grant. Confine guest execute permissions to NPT or EPT and require an explicit exception review for guest RWX. Prevent simultaneous native executable, sealed-code or unauthorized DMA aliases. Test withdrawal across vCPU exits, nested TLB invalidation and zeroing before native reuse.
- **Check** Review

<a id="evolve-d2"></a>
#### EVOLVE-D2 · Schedule vCPUs and bridge events

**Priority** P3 · **Status** Backlog · **Depends on** [EVOLVE-D1](#evolve-d1), [IPC-C2](#ipc-c2)

- **Description** Schedule vCPUs and bridge events.
- **How to implement** Schedule each vCPU as a quota-charged thread. Preserve all guest and host extended register state across exits using IPC-A1. Connect guest interrupts and Orion events in both directions. Use bounded combined waits and shared rings.
- **Acceptance criteria** Test coalescing, cancellation, teardown, interrupt floods and exhausted guest time without starving host work.
- **Entry and exit costs** Require reviewed XSAVE isolation, scheduling and IPC measurements plus the vendor-specific predictor policy from IPC-B5 and SMP-A1. Measure I/O exits with enabled mitigations on capable CPUs. Keep existing barriers pending security review.
- **Check** Review

<a id="evolve-d3"></a>
#### EVOLVE-D3 · Prototype a Linux Wi-Fi driver VM first

**Priority** P3 · **Status** Backlog · **Depends on** [EVOLVE-D2](#evolve-d2)

- **Description** Prototype a Linux Wi-Fi driver VM first.
- **How to implement** Start with a synthetic NIC. Require isolated IOMMU groups, interrupt remapping, reset and DMA fencing before any passthrough. Measure batched Wi-Fi traffic and sleeping-peer wakeups.
- **Acceptance criteria** A crash cannot retain DMA or stall the host. Record actual throughput, latency and notifications per batch.
- **Check** Review

<a id="evolve-d4"></a>
#### EVOLVE-D4 · Assess GPU ownership and screen confidentiality

**Priority** P3 · **Status** Backlog · **Depends on** [EVOLVE-D3](#evolve-d3)

- **Description** Assess GPU ownership and screen confidentiality.
- **How to implement** Assess RTX assignment separately. Keep trusted composition and sensitive scanout outside guest control. Document reset, display ownership and fallback.
- **Acceptance criteria** Reject assignment when screen confidentiality, DMA isolation or recovery cannot be demonstrated.
- **Check** Review

<a id="evolve-d5"></a>
#### EVOLVE-D5 · Evaluate a disposable microVM per agent task

**Priority** P3 · **Status** Backlog · **Depends on** [EVOLVE-D2](#evolve-d2), [AGT-B3](#agt-b3), [NET-B3](#net-b3)

- **Description** Evaluate extra containment for tools that need a guest environment.
- **How to implement** Give each task a fresh VM, bounded vCPUs, a private copy-on-write branch and explicit gateway grants. Exclude shared daemon sockets, host credentials and raw devices. Keep approval and publication on the host.
- **Acceptance criteria** Two synthetic tasks cannot read each other’s branch or reach host control sockets. After cancellation or crash revoke network and memory, discard unapproved writes and prove the next task starts clean.
- **Check** Review

<a id="evolve-d6"></a>
#### EVOLVE-D6 · Run an unmodified Linux application in a desktop window

**Priority** P3 · **Status** Backlog · **Depends on** [EVOLVE-D2](#evolve-d2), [GUI-C2](#gui-c2), [GUI-B2](#gui-b2), [QA-B2](#qa-b2)

- **Description** Run an ordinary Linux binary in a budgeted guest with an individually labelled Orion window. Keep the guest separate from driver and agent VMs.
- **How to implement** Use a guest display bridge and a confined host surface client. Route input only while focused. Copy and validate bounded frame descriptors once. Give file, clipboard and gateway access only by explicit revocable grants. Exclude raw devices, host home directories, credentials and display capture.
- **Acceptance criteria** Open, resize and close a synthetic app. Verify focus loss, trusted attention, denial of ungranted file and network access, malformed surface rejection and revocation. Crash the guest, reclaim its resources and keep native windows responsive. Measure launch time, frame latency and idle CPU use.
- **Check** Review the protocol and demonstrate the synthetic guest workflow before enabling the feature.

<a id="phone"></a>
## Epic PHONE · Move from virtual Arm to mobile devices

**Target** Later · [Plan · System profiles](plan.md#system-profiles) · [Blueprint lines 1416–1426](main-blueprint.md#L1416-L1426) · [Index](#epic-index)

<a id="phone-a"></a>
### PHONE-A · Enabler · Support one developer board

A real Arm target has an auditable boot and device path. **Work area** `profiles/arm-board/`, `kernel/hal/aarch64/`, `user/platform/`

<a id="phone-a1"></a>
#### PHONE-A1 · Choose a documented board

**Priority** P2 · **Status** Backlog · **Depends on** [PAR-A4](#par-a4)

- **Description** Expose hardware risks before driver commitments.
- **How to implement** Record boot chain, memory map, serial, FDT, clock, reset, interrupt, storage, display, IOMMU and firmware access. Require owner-controlled recovery.
- **Acceptance criteria** One board and revision have a signed-off support table or a documented dependency. VM results do not qualify the board.
- **Check** Review

<a id="phone-a2"></a>
#### PHONE-A2 · Boot from removable media

**Priority** P2 · **Status** Backlog · **Depends on** [PHONE-A1](#phone-a1)

- **Description** Validate board entry with no storage writes.
- **How to implement** Adapt the handoff to the board’s documented firmware. Reserve FDT regions and initialize serial, vectors, timers and page protections before releasing other CPUs.
- **Acceptance criteria** Physical logs prove EL0 entry and IPC. Unsupported boot state stops before device assignment.
- **Check** Hardware

<a id="phone-a3"></a>
#### PHONE-A3 · Bring up board resources

**Priority** P2 · **Status** Backlog · **Depends on** [PHONE-A2](#phone-a2)

- **Description** Bind only documented pins, power and DMA domains.
- **How to implement** Implement clock and reset providers, pin ownership, interrupt routing and SMMU mappings for the board manifest. Keep unsupported devices disabled.
- **Acceptance criteria** A selected device can be power cycled and rebound without affecting another. Unmapped DMA is denied.
- **Check** Hardware

<a id="phone-a4"></a>
#### PHONE-A4 · Persist data on the board

**Priority** P2 · **Status** Backlog · **Depends on** [PHONE-A3](#phone-a3)

- **Description** Implement a single native block transport.
- **How to implement** Use the selected documented NVMe or SD/eMMC controller with bounded I/O, flush and recovery on a spare cartridge. Run the OrionFS crash suite.
- **Acceptance criteria** A saved project survives physical restart. A failed flush never passes durable sync and the rescue medium still boots.
- **Check** Hardware

<a id="phone-a5"></a>
#### PHONE-A5 · Display an Arm desktop

**Priority** P2 · **Status** Backlog · **Depends on** [PHONE-A4](#phone-a4), [GUI-C5](#gui-c5)

- **Description** Connect one documented panel and input device.
- **How to implement** Implement panel initialization, bounded scanout and direct input through the seat. Reuse the guest desktop and test resource budgets.
- **Acceptance criteria** An offline graphical login can edit and reopen a file. Panel failure preserves serial rescue.
- **Check** Hardware

<a id="phone-b"></a>
### PHONE-B · Story · Prototype a touch-first profile

A touch user can unlock, switch apps and recover work without a physical keyboard. **Work area** `profiles/mobile/`, `user/shell/touch/`, `user/platform/power/`

<a id="phone-b1"></a>
#### PHONE-B1 · Route touch and rotation

**Priority** P2 · **Status** Backlog · **Depends on** [PHONE-A5](#phone-a5)

- **Description** Preserve focus under contact changes.
- **How to implement** Normalize contacts by device and tracking ID. Transform coordinates atomically with orientation and cancel gestures when focus changes.
- **Acceptance criteria** Two contacts and rotation hit the right surface. Lock clears active gestures without passing stale events.
- **Check** Hardware

<a id="phone-b2"></a>
#### PHONE-B2 · Provide a trusted virtual keyboard

**Priority** P2 · **Status** Backlog · **Depends on** [PHONE-B1](#phone-b1)

- **Description** Use the on-screen keyboard without giving apps global input.
- **How to implement** Bind a secure keyboard surface to the greeter. Scope ordinary composition to the focused app and prevent capture of protected fields.
- **Acceptance criteria** Touch-only login and editing work. A background app cannot observe or inject secure keys.
- **Check** Hardware

<a id="phone-b3"></a>
#### PHONE-B3 · Suspend background apps

**Priority** P2 · **Status** Backlog · **Depends on** [PHONE-B2](#phone-b2), [MOBPC-C1](#mobpc-c1)

- **Description** Reduce idle power without losing files or grants.
- **How to implement** Add foreground, background, suspended and terminated states. Bound wakeups, checkpoint approved state and revoke capture before sleep. Revalidate on resume.
- **Acceptance criteria** A suspended program has no runnable threads or live capture. Resume restores only authorized state and records battery and thermal measurements.
- **Check** Hardware

<a id="phone-c"></a>
### PHONE-C · Enabler · Qualify a particular phone

A phone claim requires evidence beyond a board demo. **Work area** `profiles/phone/`, `tests/hardware/phone/`

<a id="phone-c1"></a>
#### PHONE-C1 · Select a recoverable handset

**Priority** P3 · **Status** Backlog · **Depends on** [PHONE-B3](#phone-b3)

- **Description** Identify one owner-unlockable model with usable hardware documentation.
- **How to implement** Review signed deployment and stock recovery, panel, GPU, flash, modem isolation, touch, camera, sensors, battery and thermal documentation. Open concrete driver cards per missing interface.
- **Acceptance criteria** A named SKU, recovery proof and itemized coverage exist. Missing prerequisites prevent firmware work.
- **Check** Review

<a id="phone-c2"></a>
#### PHONE-C2 · Validate essential phone hardware

**Priority** P3 · **Status** Backlog · **Depends on** [PHONE-C1](#phone-c1)

- **Description** Bring up handset-specific drivers before communications.
- **How to implement** Complete the selected device cards, then rehearse signed boot, display, encrypted flash, camera permission, sensor revocation, charging safeguards and offline update rollback.
- **Acceptance criteria** Physical traces show each capability and successful recovery. An untested safety-critical power or storage path blocks qualification.
- **Check** Hardware

<a id="phone-c3"></a>
#### PHONE-C3 · Isolate communications and certify scope

**Priority** P3 · **Status** Backlog · **Depends on** [PHONE-C2](#phone-c2)

- **Description** Bound communication with the modem and report supported functions.
- **How to implement** Use a dedicated modem service with narrow typed operations and separated DMA. Start with a lab simulator, then authorized hardware tests. Record radio, standby, privacy and unsupported functions.
- **Acceptance criteria** A modem reset cannot access user memory. Real-device touch, updates, recovery and thermal results are recorded and unsupported telephony is never advertised.
- **Check** Hardware
