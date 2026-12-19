# Input provenance (LAB-B1)

Every artifact that can enter a build, a test image or a release has a row here before it is used. Reference
projects are *behaviour baselines*, never source to copy. Unknown rights block inclusion.

## Record format

| Field | Meaning |
| --- | --- |
| Source | Where it came from (URL, package, or "local install"). |
| Version | Exact version or build. |
| Hash | SHA-256 of the exact bytes (sizes too for firmware). Machine-checked ones live in `profiles/lab/inputs.json`. |
| Notices | Licence text or notice file that must travel with it. |
| Rights | `owned`, `permissive`, `tool-only`, `unknown`. |
| Approval | Review state, below. |

### Review states

- **approved**: rights are known and compatible with BSD-3-Clause; may be included.
- **approved-tool**: used only as a build or test tool. It is never redistributed in a Quartz image.
- **local-exception**: accepted for this machine only, with a documented reason and a hash. Not for CI or release.
- **pending**: not yet reviewed. Nothing may depend on it.
- **blocked**: unknown or incompatible rights. Must not be included, copied, or adapted.

## Initial inventory

| Artifact | Source | Version | Hash | Notices | Rights | Approval |
| --- | --- | --- | --- | --- | --- | --- |
| Orion OS repository code | this repository | working tree | n/a | `LICENSE` (BSD-3-Clause, 2026) | owned | **approved** |
| Rust toolchain | rustup | 1.100.0 (`rust-toolchain.toml`) | pinned by version | rustup/Rust licences | permissive | **approved-tool** |
| Cargo dependencies of `xtask` | crates.io, `Cargo.lock` | locked | per-crate checksums in `Cargo.lock` | crate licences (MIT/Apache-2.0/BSD) | permissive | **approved-tool** (host only; never linked into Quartz) |
| QEMU | local install, `C:\Program Files\qemu` | 11.1.94 | binary version checked at run time | QEMU GPL notices | tool-only | **approved-tool** |
| `edk2-x86_64-code.fd` | QEMU install share | 3653632 bytes | `3c50ff1f…` (full value in `inputs.json`) | `edk2-licenses.txt` beside it | tool-only | **approved-tool** |
| `edk2-x86_64-secure-code.fd` | QEMU install share | with the above | `1e252056…` | `edk2-licenses.txt` | tool-only | **approved-tool** |
| `edk2-aarch64-code.fd` / `edk2-aarch64-vars.fd` | QEMU install share | 64 MiB images | `67b319d1…` / `b3b855c5…` | `edk2-licenses.txt` | tool-only | **approved-tool** |
| `edk2-i386-vars.fd` (x86 vars template) | `more-ideas/os2/.cache/qemu/share` | 540672 bytes | `5d2ac383…` | EDK II notice (BSD-2-Clause-Patent) | tool-only | **local-exception**: the installed QEMU share lacks this file. Remove when a reviewed template is supplied via `OVMF_VARS`. |
| Limine binary archive and BOOTX64.EFI | [upstream release](https://github.com/limine-bootloader/limine/releases/tag/v12.12.0) limine-binary.zip | v12.12.0 | `inputs.json` limine_zip and limine | BSD-2-Clause, keep LICENSE and 3RDPARTY.md with binary | tool-only | **local-exception** QEMU only, no redistribution |
| Limine protocol header | [limine.h](https://github.com/limine-bootloader/limine-protocol/blob/877c2d4c50e170575f8b8e7fbf7b8fa89b1dc157/include/limine.h) | 877c2d4, base 5 | `inputs.json` limine | 0BSD | permissive | **approved-tool** layout reference for local Rust binding quartz-boot v0 |
| Boot archive SHA-256 | RustCrypto sha2, crates.io | 0.11.3 without default features, transitive crates locked | `820083d430c52864bf834423fc988cbcf61685d6f9d22a765a64e3f6cfe3521c` | MIT OR Apache-2.0, retain package notices | permissive | **local-exception** local lab images only |
| Fonts | none yet | n/a | n/a | n/a | n/a | **pending**: no font may be added without a row |
| `more-ideas/os1` | in-repo reference | n/a | n/a | `Cargo.toml` declares `MIT OR Apache-2.0`; **no licence file** | unknown | **blocked** for inclusion; usable only to observe behaviour (LAB-C3) |
| `more-ideas/os2`, `os3`, `os4` | in-repo reference | n/a | n/a | none | unknown | **blocked** for inclusion; behaviour baselines only |
| Hardware reports `hw-aida64.xml`, `hw-hwinfo.XML` | vendor tools on this machine | n/a | never recorded | private | private | **blocked**: git-ignored, never entered into a manifest, evidence or artifact |

## Rules

1. `more-ideas/**` is read-only and outside the workspace (`exclude` in `Cargo.toml`). Do not copy code from it. Behaviour may be
   described and re-implemented from the plan.
2. A new input needs its row, hash and notice *before* any code references it. `cargo xtask doctor` fails on a hash that does not
   match `profiles/lab/inputs.json`; it never downloads.
3. Firmware code and variable stores must come from one reviewed pair. Mixed builds are rejected.
4. Private hardware identifiers, serial numbers and reports must not appear in manifests, evidence or CI output (`cargo xtask
   secret-scan` and the evidence redactor enforce the credential and user-path part of this).
5. Changing a row's approval state is a reviewed change in this file, not a side effect of a build.
