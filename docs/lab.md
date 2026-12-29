# Orion lab quickstart

Everything runs through `cargo xtask <command>` (alias in `.cargo/config.toml`). Windows 11 is the primary host; the lab
also builds on Linux.

## Toolchain (LAB-A2)

`rust-toolchain.toml` pins Rust **1.100.0** with rustfmt and Clippy and these targets:
`x86_64-unknown-none`, `x86_64-unknown-uefi`, `aarch64-unknown-none-softfloat`, `aarch64-unknown-uefi`.
The host is `x86_64-pc-windows-msvc`. rustup installs missing targets on first use. If one is missing:

    rustup target add aarch64-unknown-none-softfloat aarch64-unknown-uefi

`cargo xtask doctor` reports the pin, the active compiler, each target, QEMU versions and every firmware hash.

## Commands

| Command | Purpose |
| --- | --- |
| `cargo xtask doctor` | Verify toolchain, QEMU and firmware against `profiles/lab/inputs.json`. |
| `cargo xtask layering` | Safe-leaf and unsafe-inventory checks (`profiles/lab/layering.json`). |
| `cargo xtask build` | Locked workspace build. |
| `cargo xtask test-host --case ID` | Run a host case from `tests/cases.json`. |
| `cargo xtask test-boot --arch x86_64\|aarch64\|all --case ID` | Run a QEMU case. |
| `cargo xtask cases` | List cases. |
| `cargo xtask ci [--skip-repro]` | The full locked job CI runs: host checks, guest lints and guest image builds. |
| `cargo xtask repro-check` | Build twice and compare hashes. |
| `cargo xtask secret-scan PATH` | Fail on credential-shaped content. |
| `cargo xtask reference [--run]` | Baseline of the `more-ideas` examples (never a gate). |

Exit codes: 0 ok, 1 failed, 2 usage, 3 unknown case, 4 empty selection, 5 blocked, 6 manifest error.
A **blocked** case is not a pass: it records the exact missing tool and stays open.

## Inputs and environment overrides

`ORION_QEMU_X86_64`, `ORION_QEMU_AARCH64`, `ORION_QEMU_SHARE`, `OVMF_CODE`, `OVMF_VARS`, `OVMF_CODE_SECURE`,
`AAVMF_CODE`, `AAVMF_VARS`, `ORION_ACCEPT_QEMU_VERSION`. Firmware is verified by SHA-256; see `docs/decisions/inputs.md`.

## Runs and evidence

Every run gets a fresh directory `out/runs/<case>/<stamp>-<pid>-<rand>/` (never reused, never outside `out/`) holding a private
copy of the variable store, the serial log and `evidence/`. Code flash is mounted read-only. `out/` is git-ignored.
Records written through `xtask::evidence` go to `out/evidence/<ID>/<run>/record.json` and are indexed by subtask.

## Writing a test for a card

Name test functions with the lowercase card ID prefix (`lab_c2_…`, `rig_a3_…`) and register the case in `tests/cases.json`.
Prefer fake peers (`qemu::fake`) and in-memory fixtures first; boot only when the card requires real firmware.

### Inspecting a lab capture

Run `cargo xtask test-boot --arch x86_64 --case OPS-A5` for a panic,
a blocked and resumed task, and a bare production check. Use
`cargo xtask qdbg BUILD LOG` with the first 16 hex digits of the expected
kernel hash from the matching evidence record and the corresponding
`out/runs/OPS-A5/<run>/logs/serial.log`. The build tag is a correlation
check. It does not authenticate the log. Only bounded panic and scoped
snapshot records are decoded. The debug observer acquires an explicit
lab grant and loses access when the supervisor revokes its lease.
