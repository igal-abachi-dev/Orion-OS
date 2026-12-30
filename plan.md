# Orion OS and the Quartz microkernel

**Architecture and delivery plan · 18 December 2026 · Proposed**

Build an independent operating system that can boot without a network, install onto a spare disk, and keep a person’s work safe through a power cut, a driver failure or a bad update. A user should be able to select a project in Files, ask Claude or Codex to change it, inspect the diff and keep or discard the result. The same permission rules must apply from the desktop, a terminal, Chrome and other apps.

**Build the first working system on x86-64 UEFI in QEMU.** Bring up AArch64 in QEMU once M3 passes, and keep the portable core compiling for it meanwhile. Target the reported X570 desktop next, then one named laptop. Use one Quartz core, one service protocol suite and different signed hardware and service manifests for desktop, server and eventually mobile.

**First demonstration of Quartz** — Boot two isolated user processes. One can log a message and send a read-only buffer to the other. The receiver cannot write it, open a disk or retain the mapping after revocation. Kill the server, observe a bounded error, restart it and reconnect. This exercises the central design before any desktop code can hide a kernel failure.

**Scope and timing** — Plan for a multi-year system effort. The useful intermediate releases are an isolated kernel demonstration, the v0.1 virtual workstation, an installable virtual system at M8, a signed hardware preview and independently qualified desktop and server editions. Re-estimate after M3, M6 and the first hardware boot using observed progress and outstanding driver work.

[Starting point](#starting-point) · [Delivery sequence](#delivery-sequence) · [Build and boot](#build-and-boot) · [Quartz](#quartz) · [Drivers and hardware](#drivers-and-hardware) · [Storage and installation](#storage-and-installation) · [Desktop and identity](#desktop-and-identity) · [Network and secrets](#network-and-secrets) · [Applications](#applications) · [Claude and Codex](#claude-and-codex) · [System profiles](#system-profiles) · [Verification and release](#verification-and-release)

## Starting point

The [main blueprint](main-blueprint.md) fixes the names, lays out the capability system and proposes a syscall table. The [README](README.md) sets the product direction. This checkout has research examples and no root Cargo workspace yet. Keep the examples independent and read-only as references. Build the production workspace at the root. Check provenance, licenses and notices before reusing code under the root [BSD-3-Clause license](LICENSE).

| Evidence in this tree | Carry forward | Change before relying on it |
|---|---|---|
| [os1 design](more-ideas/os1/BLUEPRINT.md), [capabilities](more-ideas/os1/crates/kcore/src/cap.rs), [kernel tests](more-ideas/os1/crates/kcore/src/tests.rs) | A safe core behind a mockable HAL, attenuated rights, badges, lineage and process teardown tests | The sample wraps a 16-bit slot generation. Retire exhausted slots, synchronize revocation across CPUs and remove x86 register layouts from the portable core. |
| [os1 storage tests](more-ideas/os1/crates/ofs/src/tests.rs), [commit logic](more-ideas/os1/crates/ofs/src/lib.rs), [drivers](more-ideas/os1/user/drivers/src) | Model-based power loss tests, two flushes, NVMe, AHCI and xHCI starting points | Add durable snapshot ownership, hub support, IOMMU confinement, hardware testing and reliable reconnection. Keep keys out of images and config files. |
| [os2 design](more-ideas/os2/BLUEPRINT.md), [QMP test](more-ideas/os2/tools/smoke.py), [storage guard](more-ideas/os2/src/storage.rs), [request code](more-ideas/os2/src/agent.rs) | A reproducible user journey and refusal to overwrite an unknown disk | Replace its single privileged address space, two tiny note slots and private Ethernet relay. Preserve the tests at real process and TLS boundaries. |
| [os3 architecture](more-ideas/os3/ARCHITECTURE.md) and [capability stub](more-ideas/os3/novaos/kernel/src/cap/mod.rs) | Explicit boot contract, bounded object creation and service boundaries | Bootstrap is a placeholder. Use quota-backed allocation instead of exposing raw physical memory to applications. |
| [os4 blueprint](more-ideas/os4/os-blueprint.md) | Native Rust provider adapters, trusted UI, snapshots and shared driver interfaces | Choose Limine for initial loading, enforce DMA isolation and separate model API calls from official agent runtimes. Schedule by evidence instead of a fixed twelve-week estimate. |

### Measurements from this checkout

- On Windows, Rust 1.100.0 had `x86_64-pc-windows-msvc`, `x86_64-unknown-none` and `x86_64-unknown-uefi` installed. Both installed QEMU executables reported 11.1.94, a development build. Record executable, machine, firmware and toolchain versions with each result.
- Compiled the standalone `os1` tests with host `rustc --test` and the local ABI library. All 22 passed across bootcore, disk, kcore and ofs. The storage test includes 1,500 randomized rounds with simulated interrupted writes. This gives a useful regression suite, with physical durability still to prove.
- Rebuilt `os2` offline in a temporary copy. Eight Rust and four Python tests passed. Its x86 QEMU smoke test installed on a disposable image, rejected a wrong password, saved a note, got both mock replies, locked, cold-booted and recovered from deliberate damage to the latest copy. It used the example’s PC/IDE/NE2000 configuration.
- Separately, Q35 and Arm `virt` reached the UEFI boot manager with no disks or NICs attached. QMP reported both guests running. Arm logged firmware RNG, TPM and image-start warnings. Track these independently from OS boot. **Quartz, real hardware boot, actual provider calls and the production security properties remain untested.**

## Delivery sequence

Each row is a demonstrable result. A dependency permits work to start. A milestone closes only with its positive and negative tests archived. The proposed `cargo xtask test-boot` runs all applicable earlier checks too.

| Gate | Needs | Deliver and demonstrate |
|---|---|---|
| M0 · Reproducible lab | Checkout | Create workspace, pin inputs, run host tests, boot both firmware pairs without media, fail clearly on a missing template and save logs. |
| M1 · First instruction | M0 | Limine loads Quartz and a boot archive on Q35. Validate memory reservations, serial, exception stacks, timer and framebuffer. Emit `[QZ:BOOT]`. A corrupt handoff halts with a reason. |
| M2 · Isolation | M1 | Own page tables, guarded stacks, fixed-size objects, user transition and restricted debug call. Run `init` and a faulting child. Only the child dies. Emit `[QZ:USER]`. |
| M3 · Communication | M2 | Complete the opening two-process demonstration, preemption, cancellation, quota checks, events, shared rings and futex waits. Pass seeded rounds of revocation and server kills under load, record reconnect time and run the generated capability model on every change. Emit `[QZ:IPC]`. |
| M4 · Usable console | M3 | Start Ring 3 PCI, VirtIO block and input, PS/2 fallback, RAM VFS, supervisor and shell. List devices and edit a RAM file. Recover from a stalled driver. Use a trusted lab driver profile until DMA protection passes. |
| M5 · Persistent system | M4 | Format only a marked scratch image, sync data in OrionFS, restart QEMU with the same disk, verify hashes, clone a project, reject a stale merge and recover a torn commit. |
| M6 · Confinement | M3–M5 | Exercise SMP, TLB shootdown, DMA and interrupt remapping, reset and resource budgets. Deny a device access beyond its buffers. Quarantine unsupported groups. |
| M7 · Desktop | M5 + saved user FP/SIMD state | Composite three clients, edit and save, launch and close, lock, reject a wrong login and recover focus. A client cannot read another surface or intercept trusted input. |
| M8 · Install and recover | M6–M7 + verified boot, entropy and keys | Install graphically from read-only media to a blank virtual target, remove media, unlock offline, update A/B, fail a trial boot, roll back and restore a backup. |
| M9 · Connected system | M4 for lab, M6 for isolation | Bring up VirtIO networking, scoped DNS and TCP, a TLS test service and an offline vault. Reject bad time, untrusted certificates, forbidden destinations and credential leakage. |
| M10 · Apps and agents | M5–M7 for mocks, M8–M9 for live use | Run a signed Wasm app and an offline assistant. Then test authorized Claude and OpenAI HTTPS, the Codex SDK bridge, a Chrome selection and a reviewed patch. Denial, cancellation and lost connectivity leave originals intact. |
| M11 · Hardware preview | M8–M10 + PC track below | Repeat boot, USB input, disk, wired network, login, restore and supervised agent workflows on the X570 using a spare target and a qualified 82574L add-in NIC. The on-board AQC107 is a stretch goal. Publish exact support and unresolved devices. |
| M12 · Release candidates | M11 + profile tests | Qualify a named laptop and a headless server independently. Test migration, accessibility, service upgrades, recovery, performance and sustained use. Ship only profiles that pass. |

**v0.1 usable workstation** — M7 plus an offline mock patch that the user reviews, then accepts or rejects. It includes persistent OrionFS, login, editor and terminal. It runs in a VM with synthetic data only, because DMA confinement, encrypted storage and verified boot come later. Networking, live providers, Wasm apps and physical hardware are outside it. Install, A/B updates and recovery follow at M8.

**Focus before M3** — Until M3 passes, work only on its prerequisites, its model tests and paper checks of hardware blockers. Every later layer depends on revocation and recovery being reliable.

**Arm track** — After M3 bring up the second HAL, get serial and timer output on `virt` and run the same user, IPC and revocation tests at EL0. By M6 exercise SMP, VirtIO PCI, storage, networking and SMMUv3. Repeat M7–M10 with `BOOTAA64.EFI` before calling the Arm emulator supported. Track physical Arm boards separately.

**Work that can proceed in parallel** — From M0 run host models for capability lifetimes and ABI layout. After M3 add host models for OrionFS, installer safety and streaming parsers, and start signed-image tests. Test desktop widgets and provider mocks on the host before their native services exist. Start PC discovery after M4 in a RAM-only image. Keep write access and secrets behind the later gates.

## Build and boot

### Workspace and toolchain

Use a single Cargo workspace, Rust 2024, a pinned stable compiler and lockfile. Start with the locally tested toolchain. Pin a separate nightly only for tooling that requires it. Build kernel, guests and host tools in separate invocations so host features, allocator and panic settings cannot leak into guest builds. Exclude `more-ideas/**`, old images, keys, local hardware reports and stale build outputs from source discovery. Allow only declared, hash-checked external inputs to image assembly.

```text
Cargo.toml  Cargo.lock  rust-toolchain.toml  .cargo/config.toml
os-abi/                   quartz-abi, syscall numbers, wire types, layout tests
boot/                     Limine manifests, BootInfo adapter, later signed slot selector
kernel/core/              quartz-core, portable memory, objects, IPC, scheduling
kernel/hal/{x86_64,aarch64}/    entry, traps, MMU, IRQ, timers, IOMMU
kernel/image/             final link, architecture scripts, boot integration
lib/{elf,rt,ipc,protocol,driver,ui,agent-sdk}/    orion-* guest libraries
user/{init,platform,drivers,vfs,orionfs,net,vault,auth}/
user/{compositor,shell,login,installer,update,recovery}/
user/{wasm,agent,provider,tools,apps}/
host/{mock-providers,companion,chrome-extension}/
profiles/  tests/{model,abi,qemu,hardware}/  docs/decisions/  xtask/
```

Use [x86_64-unknown-none](https://doc.rust-lang.org/rustc/platform-support/x86_64-unknown-none.html) and initially [aarch64-unknown-none-softfloat](https://doc.rust-lang.org/stable/rustc/platform-support/aarch64-unknown-none.html) for the kernel. Use [Rust UEFI targets](https://doc.rust-lang.org/rustc/platform-support/unknown-uefi.html) only for EFI components. Install the missing Arm targets in M0. Use a separate guest linker script, entry, allocator, TLS for thread-local data and syscall veneers for user binaries. Introduce the regular Arm floating-point ABI for userspace once state switching works. Inspect generated instructions and ELF headers on each architecture.

### Windows QEMU lab

Use `C:\Program Files\qemu\qemu-system-x86_64.exe` and `C:\Program Files\qemu\qemu-system-aarch64.exe`. Resolve paths with argument arrays and explicit environment overrides. The `share` directory is beside the executables. Run TCG first for reproducibility. Test WHPX separately on x86 after checking actual availability. The [QEMU invocation manual](https://www.qemu.org/docs/master/system/invocation.html) and [Arm virt board documentation](https://www.qemu.org/docs/master/system/arm/virt.html) define the board and device options.

| Setting | x86-64 baseline | AArch64 baseline |
|---|---|---|
| Machine and CPU | `-machine q35 -cpu max` | `-machine virt,gic-version=3 -cpu cortex-a72` |
| Read-only flash 0 | `share/edk2-x86_64-code.fd` | `share/edk2-aarch64-code.fd` |
| Private writable flash 1 | Copy matching `edk2-i386-vars.fd` | Copy `share/edk2-aarch64-vars.fd` |
| Removable UEFI entry | `\EFI\BOOT\BOOTX64.EFI` | `\EFI\BOOT\BOOTAA64.EFI` |
| Early output / interrupt controller | COM1 / local APIC and IOAPIC | PL011 / GICv3 |
| Device tests | VirtIO PCI, then NVMe, AHCI, xHCI, AMD-Vi and VT-d in separate jobs | VirtIO PCI, xHCI and a separate `iommu=smmuv3` job |

**Local firmware detail.** The installed `share/firmware/60-edk2-x86_64.json` names `edk2-i386-vars.fd`, missing in that installation. For this checkout set `OVMF_VARS` to `more-ideas/os2/.cache/qemu/share/edk2-i386-vars.fd` resolved from the root. The adjacent x86 code image matches the installed code by SHA-256. The 540,672-byte template worked in the tests above. It is an untracked cache, unsuitable as a distribution dependency. Pin a verified EDK II pair for clean builds and fail with the expected paths if either half is missing. Give Secure Boot tests a separate firmware and provisioned test key set.

For M6 use separate Q35 jobs with `-device amd-iommu,intremap=on` and `-device intel-iommu,intremap=on`, and Arm with `-machine virt,gic-version=3,iommu=smmuv3`. All three reached QMP prelaunch locally with `-device virtio-rng-pci,disable-legacy=on,iommu_platform=on`. The tested VirtIO block model defaults `iommu_platform` to off. Set it explicitly on the tested devices and verify negotiated access, translation and actual DMA faults inside the guest.

```text
# Proposed xtask interface after M0–M1, invoked from the repository root
cargo xtask doctor
cargo xtask test-host
cargo xtask image --arch x86_64 --profile live
cargo xtask test-boot --arch x86_64 --case entry
cargo xtask test-boot --arch aarch64 --case entry
cargo xtask test-boot --arch x86_64 --case install-reboot
cargo xtask test-boot --arch all --case regression
```

Start each firmware smoke test with `-accel tcg -m 1024 -smp 1 -display none -nic none -monitor none -serial file:serial.log -qmp stdio -no-reboot`. Attach raw pflash drives in order with code read-only. Add a read-only live GPT image on `virtio-blk-pci` for M1, then a uniquely marked writable scratch image for M5. Switch NIC flags only in explicit network jobs. Boot from the installed disk alone on a fresh QEMU process. Keep its private variables for normal restarts and retest with fresh variables for firmware recovery. Use a [QMP](https://www.qemu.org/docs/master/interop/qmp-spec.html) greeting, capability negotiation and one acknowledged command at a time. Capture serial, screenshots, key events, exit status and timeout diagnostics.

### Four layers and the boot contract

```text
4  Desktop / headless shell / Wasm apps / agent UI / Chrome companion
        typed service requests and explicit handles
3  init, driver processes, VFS, network gateway, vault, policy, compositor
        quartz-abi, calls and events, shared VmObjects
2  Quartz safe core, object lifetimes, IPC, VM, scheduling and IRQ routing
        narrow architecture traits, validated ownership transitions
1  Limine handoff and Quartz HAL, MMU, traps, clocks, CPU and DMA controls
```

1. **Use Limine on UEFI first.** Pin a tested loader release, [protocol revision](https://github.com/limine-bootloader/limine-protocol/blob/trunk/PROTOCOL.md) and [Rust bindings](https://docs.rs/limine/latest/limine/) together. This keeps one ELF handoff across both machines and defers a custom firmware loader. Make a raw GPT/FAT32 removable image the reference artifact. Add hybrid ISO/BIOS packaging only if it earns a separate boot test. BIOS is outside the verified UEFI profile.
2. **Take ownership once.** Validate the negotiated revision, address conventions, alignment, ranges and overflow. Convert responses to a versioned, owned `BootInfo` with memory types, direct-map offset, kernel extents, boot archive, ACPI RSDP or FDT, CPU records, framebuffer address, pitch, masks and optional trusted entropy source. Reserve firmware, MMIO, kernel, stacks, tables, modules and loader data until copied or released. Never use UEFI console, input or disk services after [ExitBootServices](https://uefi.org/specs/UEFI/2.11/07_Services_Boot_Services.html).
3. **Replace the loader mappings.** Install private exception stacks, a minimal fault logger and validated translation tables. Enforce page-aligned RX text, read-only NX constants and RW/NX data. Limit the direct map to appropriate RAM and remove writable aliases of executable frames. Keep serial usable when graphics or ACPI fails.
4. **Enter userspace.** Accept one bounded static ELF64 `init` from the authenticated boot archive. Check architecture, offsets, alignment, overlap, entry, permissions and zero-fill. Pass a read-only bootstrap page, archive and explicitly listed handles. Move subsequent ELF loading to a Ring 3 process manager. Launch from RAM through the first disk mount, avoiding any dependency on a driver stored only on its own disk.
5. **Start secondary CPUs once.** Initially use Limine’s MP records and parked CPU entry points. Retain their memory until all CPUs acknowledge private stacks and mappings. A future independent loader can use INIT/SIPI or PSCI behind the same HAL interface. Never start an already released processor twice.

## Quartz

### Trust boundary

Assume an app, web page, Wasm module, provider reply or ordinary driver can be faulty or hostile. Quartz enforces CPU, memory, DMA, IRQ and handle boundaries. A driver can still corrupt the data or device it legitimately controls. Firmware, CPU, boot chain, Quartz and privileged bootstrap are trusted for system isolation. Input, compositor, authentication, cryptography, update and storage services are trusted for specific properties. Document the impact of each service’s compromise. The [residual risks](#residual-risks) list what this design does not prevent.

Target **10–15k lines for the first useful privileged core** as a review budget. Count core, HAL, assembly, linked dependencies and generated code separately and publish the total. Ring 0 on x86 or EL1 on Arm owns memory isolation, capability tables, IPC, threads, interrupts and platform protection. Drivers, filesystems, network policy, model runtimes and UI run in Ring 3 or EL0.

- Apply `#![no_std]` and `#![forbid(unsafe_code)]` to core, ABI and safe service crates. A nested module cannot override [Rust’s forbid lint](https://doc.rust-lang.org/reference/attributes/diagnostics.html). Put platform entry, page-table mutation, user copies, interrupt masking, context switching and privileged assembly in separate audited crates. Isolate user-side syscall, allocator, MMIO and DMA access similarly.
- Require `unsafe_op_in_unsafe_fn` denial, explicit safety comments on every block, ownership and aliasing contracts, bounds, lifetime and concurrency tests and a reviewer for boundary changes. Never form ordinary Rust references to concurrently mutable device memory or untrusted shared descriptors. Snapshot and validate control fields before use.
- Prefer typed objects and bounded slab storage. Charge pages, table pages, pinned DMA, slots, queued work, threads and CPU time to a parent budget. Reserve memory for fault handling and recovery. Fill the system under test and verify that denial or reclaim leaves the supervisor runnable.

### Residual risks

State these in release notes and wherever the interface could suggest stronger protection.

- **Shared kernel.** One exploitable Quartz or boundary-crate bug can defeat all isolation. Side channels, physical attacks, malicious firmware and some denial of service remain.
- **No formal proof.** Quartz borrows seL4 ideas and inherits none of its verification. Evidence comes from model-based, property, concurrency and fault-injection tests.
- **Devices.** Isolation depends on the IOMMU, its groups and working reset. A device that cannot be isolated stays unbound on physical systems. Lab profiles without DMA protection are not secure.
- **Network privacy.** A VPN or Tor profile does not make a signed-in account anonymous. Data already sent to a provider cannot be recalled.
- **Agents.** Review limits what an agent can publish. It does not prove that an approved change is correct or harmless.
- **Audit and rollback.** The decision log exposes later edits only while the kernel and vault are intact. Without TPM-backed or equivalent state, an attacker with the disk can restore an older system.

### Architecture contracts

| Facility | x86-64 | AArch64 |
|---|---|---|
| Entry and privilege | GDT, per-CPU TSS, double-fault IST, IDT and assembly stubs. Enter user mode via `iretq`. Configure STAR/LSTAR/SFMASK, controlled `swapgs` and kernel stack on `syscall`. Start with validated `iretq` return. Add `sysretq` only for safe canonical state. | Check handoff EL, support EL1 first and diagnose unsupported EL2/VHE entry. Set VBAR, per-CPU stacks, EL0 `svc` and checked `eret`. |
| Memory | Four-level 4 KiB pages, NX, supervisor write protect, SMEP/SMAP when supported. Probe features before use. Add CET only with loader, thread state and toolchain tests. | 4 KiB translation regime, MAIR memory types, PXN/UXN, PAN where supported, ASIDs and explicit barriers for TLB and cache maintenance. |
| Time and IRQ | Calibrate a monotonic clock, local APIC one-shot or TSC deadline when available, IOAPIC then MSI/MSI-X, IPIs and affinity. | Generic timer, GICv3 distributor and redistributors, SGIs and ITS for MSI when present. |
| State | Preserve FS/GS bases, flags and enabled FP/vector state using a validated feature mask. | Save TLS, FP/NEON and control state. Disable unsupported extensions. |

Support both AMD and Intel x86-64 through feature checks on each CPU. Recheck capabilities on migration and resume. Use the common instruction path where semantics match and independently qualify vendor-specific controls. AMD SVM is the first driver VM target, with a separate backend for Intel VMX. Test register preservation between mutually distrustful tasks. Expose monotonic time through a versioned read-only sequence-counter page with syscall fallback. Keep adjustable civil time separate. Use the [AMD system programming manual](https://www.amd.com/content/dam/amd/en/documents/processor-tech-docs/programmer-references/24593.pdf), [Intel architecture manuals](https://www.intel.com/content/www/us/en/developer/articles/technical/intel-sdm.html) and [Arm GIC guide](https://developer.arm.com/-/media/Arm%20Developer%20Community/PDF/Learn%20the%20Architecture/GICv3_v4_overview.pdf).

### Objects, authority and ABI

Use [seL4 CSpace and derivation concepts](https://docs.sel4.systems/Tutorials/capabilities.html) with [Zircon-style process handles](https://fuchsia.dev/fuchsia-src/concepts/kernel/handles) and [VMOs](https://fuchsia.dev/fuchsia-src/reference/kernel_objects/vm_object). Quartz manages typed objects and charges a budget on creation. This simplifies boot and account limits compared with asking every service to retype physical memory.

A `CapId` is a local 64-bit slot plus generation, with zero invalid. A number sent as ordinary bytes grants nothing. On each use, validate caller table, generation, live lineage, type and rights. Retire slots or lineage nodes before wrap. A kernel-supplied immutable badge identifies a service client. File, directory, socket, session and tool capabilities are **server-managed objects reached through badged endpoints**. Quartz never resolves a filename, user identity or URL.

Propose ABI v0 below. Preserve the blueprint’s numbers 0–25 and reserve explicit extensions for missing lifecycle operations. Freeze tested layouts per version and publish a stable v1 after both architectures pass. An unimplemented operation returns `Unsupported`. Only a debug profile grants logging.

| Numbers | Operations in order | Required constraint |
|---|---|---|
| 0–3 | `CapDerive`, `CapGrant`, `CapClose`, `CapRevoke` | Subset rights only. Grant requires a consenting destination transfer slot. Close releases one reference. Revoke invalidates descendants. |
| 4–10 | `EndpointCreate`, `IpcCall`, `IpcRecv`, `IpcReply`, `EventCreate`, `EventSignal`, `EventWait` | Quota-backed creation, distinct send and receive rights, one-shot replies and bounded deadlines. |
| 11–15 | `VmoCreate`, `VmoClone`, `VmMap`, `VmUnmap`, `VmProtect` | Charge allocation and require both address-space and VMO authority. Respect the original protection ceiling. |
| 16 | Retired `ProcCreate` | Always return `Unsupported`. Use 82–83. |
| 17–21 | `ThreadCreate`, `ThreadStart`, `ThreadExit`, `FutexWait`, `FutexWake` | Parent limits, suspended creation, validated initial state and no authority inherited by default. |
| 22–25 | `IrqBind`, `IrqAck`, `IommuMap`, `DebugLog` | Constrained IRQ, device group and DMA region. Logging is rate-limited and removable. |
| 26–31 proposed | `IommuUnmap`, `TaskStop`, `TaskWait`, `ClockRead`, `DeviceControl`, `FaultReply` | Complete teardown, supervision, platform control and faults. Device operations are a closed typed list including safe port access and interrupt configuration. |
| 64 extension | `VmoSeal` | [Explicit code authority](docs/decisions/abi-v0.md#code-authority-extension-user-d9) and permanent object sealing. Ordinary VMOs lack EXECUTE. Slots 32–63 stay reserved. |
| 82–83 | ProcCreateEmpty, ProcLoad | Versioned, budget-bound process construction and sealed code. |
| 87 | ThreadYield | [Caller only, charged elapsed time](docs/decisions/abi-v0.md#scheduling-extensions-ipc-a2). |
| 70, 81, 84–86 | WaitMany, IpcReplyRecv, ObjectQuery, WaitSetCreate, WaitSetControl | [ABI v0](docs/decisions/abi-v0.md) defines the active operations. |
| 65–69, 71–80, 88–91 reserved | Resource, VMO, debug, IPC, virtual CPU and pager operations | Return `Unsupported` until individually specified and enabled. |

Start rights bits 0–11 in order with `READ WRITE EXECUTE MAP DERIVE GRANT REVOKE CALL RECEIVE SIGNAL WAIT MANAGE`. Restrict valid masks by object type. Use little-endian fixed-width fields, `repr(C)`, explicit padding, integer tags decoded with checked conversion, maximum sizes, a version/feature handshake and generated layout tests. Never deserialize arbitrary Rust enums, references or `usize`. Specify errors including denied, stale, invalid, busy, quota, timeout, cancelled, peer gone and unsupported.

Define syscall number in RAX or X8, six argument words in RDI/RSI/RDX/R10/R8/R9 or X0–X5, status in RAX or X0 and documented output registers. Use four inline payload words plus endpoint and control. Use a bounded registered IPC page for extra descriptors, deadlines and at most two transferred caps initially. Review the proposed short IPC profile with a register deadline, two additional receive results and combined reply/receive before IPC-B1. Publish clobbers, cancellation points and restart rules. Version each service protocol independently.

### Memory, IPC and scheduling invariants

Orion's IPC is named `stardust-ipc`. Quartz implements endpoint authority,
delivery and scheduling. User-mode libraries handle service protocols and
shared rings.

1. **Memory ownership.** Begin with a checked frame bitmap, eager zeroed pages, guarded stacks and fallible allocation. Follow the [core storage policy](docs/decisions/core-storage.md) for precharged dynamic metadata and allocation-free steady-state scheduling and IPC. Track per-frame mapping rights across all aliases. Reject simultaneous writable and executable access, including through DMA. Validate every user range for overflow, permissions and every page, then copy with fault recovery or pin for a bounded operation. Complete cross-CPU TLB invalidation before reuse. Add lazy zero fill, private CoW faults, read-only file-backed mappings and clean-cache eviction after eager mapping passes stress. Reserve pinned memory for pagers. Start without swap.
2. **Call and transfer.** Use [synchronous endpoints](https://docs.sel4.systems/Tutorials/ipc.html) for control. Reserve receiver space, recheck authority at delivery and commit handle moves atomically with message delivery. Before commit a failure preserves sender ownership. After commit a timeout cannot silently undo work. Use request IDs and queryable completion for mutations. Cancel waits on death and discard late replies. Add a direct thread switch only after measuring the simple path.
3. **Revocation.** Bound derivation by charged tree storage and non-recycling lineage IDs. Keep a closed issuer charged while an ancestor could still revoke resources issued through it, even if all its handles have closed. Track descendants, live mappings, transfers, waits and DMA leases. Mark the subtree unavailable under synchronization, cancel pending delivery, remove CPU access, fence devices and wait for acknowledgements before returning success. Quarantine pages if a device cannot stop. Services must revoke their own derived sessions too. Bytes already copied or sent remain outside this guarantee.
4. **Bulk data.** Start with single-producer/single-consumer rings over `VmObject`, monotonic indices, release/acquire publication, checked lengths, credits, sequence IDs and backpressure. Trust no peer-owned index. Use events for completion and implement atomic compare-and-park futex waits keyed by object identity, generation and offset. Handle unmap, timeout, spurious wake and lost-wake races.
5. **Scheduling.** Begin with preemptive fixed-priority queues, round robin within a band and a simple kernel lock. Bound critical sections, order locks and never sleep holding a spinlock. Account actual elapsed nanoseconds on every stop using boot-aligned periodic limits shared with all ancestors. Stop slices at refill boundaries and recheck eligibility. Idle time does not accumulate credit. Charge late delivery across boundaries and record overruns. CPU debits survive handle closure. Donate priority and charge time across synchronous calls with cycle and depth checks. Progress to per-CPU queues, idle balancing, affinity and cache/NUMA-aware placement. Reserve admitted, capped low-latency budgets for input and audio. Enforce fair background budgets for agents. Hard real-time claims require independent worst-case analysis.

### Service boundaries and recovery

Quartz keeps portable capability, memory, scheduling, IPC and device access policy in safe `kernel/core`. Hardware adapters implement its traits in `kernel/hal`. Use the same decisions with host fakes. Keep linking and bootstrap in `kernel/image`, shared parsing in safe libraries such as `lib/elf`, and test observers and fault injection behind lab features. Guest libraries and services cannot depend transitively on kernel crates.

Choose process boundaries by authority, crash impact and restart policy. Init supervises a tree and supplies private endpoints. Peers communicate directly. Give each app, agent and driver group its own grants. Separate trusted UI, policy, offline secrets, file service and networking. Keep code together when it needs the same authority and always restarts together. Within each service group validation, implementation and tests by operation.

Generate bounded Rust codecs, validators and failure fixtures from one versioned definition per protocol in `lib/protocol`. Each mutation declares its retry policy and a way to check completion by request ID. A lost reply may mean the outcome is unknown. Reconcile before repeating a mutation. Keep service generation, execution state, death reason and notification delivery separate. On every wake, timeout or restart, read authoritative state again. A notification can be coalesced or delayed. Reject stale generations even when names or wait keys match.

## Drivers and hardware

### Reference desktop and bring-up order

Local evidence comes from `hw-hwinfo.XML` and `hw-aida64.xml` dated 18 December 2026. Keep these ignored reports local. Preserve model and device IDs in fixtures while stripping personal identifiers, serial numbers, addresses and keys. Treat the reports as a snapshot. Enumerate hardware at boot and match revision, PCI class, vendor/device and topology.

| Observed on the reference PC | Implementation and hardware acceptance |
|---|---|
| Gigabyte X570 AORUS MASTER, AMI F39, Ryzen 9 5900X, 12 cores / 24 threads, 32 GiB | Start one core, then test 2, 4 and all available logical CPUs. Exercise RAM above 4 GiB, SMT, IPIs, time drift and core parking. Use serial when available and persistent on-screen failure codes otherwise. |
| UEFI boot, Secure Boot enabled, AMD TPM 2.0, ACPI IVRS present | Prepare firmware-trusted signed removable media. Check AMD-Vi translation, interrupt remapping and actual isolation groups at runtime. The AIDA64 IOMMU field under APU affinity is insufficient to establish device isolation. |
| RTX 2070 SUPER `10de:1e84`, LG display | Use firmware linear framebuffer, verify actual masks, dimensions, stride and safe scaling. Keep a low-resolution recovery UI. NVIDIA modesetting, acceleration, monitor hotplug and resume need a separate driver project. |
| Three AMD xHCI controllers `1022:149c`, NVIDIA xHCI `10de:1ad8`, Genesys hubs, Logitech `046d:c52b` and `046d:c548` | Test a direct wired keyboard first. Then test hub enumeration, composite interfaces, report IDs, receiver behind the hub, pointer, unplug and reconnect. PS/2 alone misses this desktop. |
| SK hynix SHPP41-2000GM 2 TB NVMe `1c5c:1959`, two AMD AHCI controllers `1022:7901`, Seagate ST6000NM021A 6 TB and removable readers | Treat every reported disk and reader as protected. Inventory only in a diagnostic build. Use 64-bit LBAs and checked 512-byte, 512e and 4Kn geometry. Qualify writes on separate expendable media. |
| Marvell/Aquantia AQtion AQC107 10 GbE `1d6a:07b1`, rev 02, Intel AX200 `8086:2723` | Use an 82574L add-in NIC for the wired milestone, installed by the owner. Treat AQC107 as a stretch goal. A disabled SMBIOS Realtek entry provides no usable fallback. AX200 requires a separate firmware, radio, authentication and roaming project. |
| Realtek ALC1220 on AMD HDA `1022:1487`, NVIDIA HDMI/DP audio `10de:10f8` | Test analog playback and record consent first, then HDMI routing, latency and sleep recovery. |

### How a device becomes usable

The following grants define the initial service graph. Every process starts empty and receives these specific capabilities at launch. Derivation, transfer and revocation require explicit rights. The supervisor retains only the authority needed for its subtree.

| Principal | Receives | Must lack |
|---|---|---|
| Platform and driver supervisor | Read-only hardware inventory, limited device assignment and child budgets | User homes, vault and general internet access |
| One driver | Group-specific registers, pinned buffers, events and a single service endpoint | Other device groups, arbitrary physical addresses and user directories |
| VFS and OrionFS | A partition endpoint, cache budget and client-specific directory roots | PCI control, network and unrelated raw disks |
| Network stack and gateway | NIC queues for the stack, scoped connection factory for the gateway | Homes, vault keys and user input |
| Compositor and seat | Scanout, input stream, surface mappings and focus graph | Disk installation, provider keys and unrestricted egress |
| Change reviewer | Read-only handles to the base and proposed heads and one surface | Write or publish rights, network, vault and authority to issue approvals |
| Agent coordinator | Session policy endpoint, approved attachments and provider request endpoints | Raw NIC, secret values, user-wide shell and authority to approve its own edits |
| Installer writer | Read-only verified payload and a single confirmed disk lease | Other drives, network, agent tools and persistent rights after completion |

- **Bootstrap.** `init` receives a limited root inventory, splits budgets and delegates named handles according to a signed manifest. Start platform discovery, resource broker, driver supervisor, storage and network independently. Keep emergency console and recovery in RAM. Drop unused grants. A per-client namespace contains only injected services and directories.
- **Discovery.** Quartz validates just the early interrupt, timer and remapping data it must trust. Give the platform server read-only copies of [ACPI tables](https://uefi.org/sites/default/files/resources/ACPI_Spec_6.6.pdf) or FDT. Parse MADT, MCFG, FADT, IVRS/DMAR or IORT as applicable. Keep AML interpretation and power policy isolated behind bounded operation-region access. Enumerate PCI bridges and BAR ranges with bus mastering held off for unassigned devices.
- **Assignment.** The broker grants only a device group, validated MMIO windows, IRQ endpoint and bounded DMA pool. Mediate PCI config writes, BAR relocation, bus mastering and MSI/MSI-X routing. Keep interrupt tables out of ordinary driver mappings. Account for requester aliases, peer-to-peer paths, reserved regions and devices lacking reset isolation. Group devices that cannot be separated. Follow [AMD’s IOMMU specification](https://www.amd.com/content/dam/amd/en/documents/processor-tech-docs/specifications/48882_IOMMU.pdf) and the [VFIO group rationale](https://docs.kernel.org/6.9/driver-api/vfio.html).
- **DMA.** Map pinned pages by direction into a default-deny domain. Hand drivers I/O virtual addresses, fence ownership changes and perform required cache maintenance. Validate that transactions outside the range fault and other domains still work. Without effective protection, allow only explicitly trusted drivers in a labelled development VM. Use RAM-only diagnostics or refuse binding on physical systems. Bounce buffers alone cannot constrain a bus master.
- **Lifecycle.** Use one driver instance per assignable group with startup handshake, watchdog, health state and restart limit. On crash stop requests, mask IRQs, disable mastering, reset or quarantine, drain DMA and invalidate translations before freeing memory. Publish a new endpoint generation. Clients reconnect and reconcile outstanding writes. Never replay uncertain writes or provider calls blindly. A crash loop falls back to a recovery shell.

### Driver projects

| Project | First implementation | Exit test |
|---|---|---|
| Virtual devices | Modern [VirtIO 1.3](https://docs.oasis-open.org/virtio/virtio/v1.3/virtio-v1.3.html) PCI split queues. Evaluate [virtio-drivers](https://docs.rs/virtio-drivers/latest/virtio_drivers/) behind the Orion DMA/IRQ adapter. Implement reset, feature negotiation, queue ownership and barriers once for block, net, input, RNG and GPU. Require translated access negotiation on IOMMU paths. | Test queue wrap, malformed completions, reset under load, no interrupts, and negotiated flush. Support polling only as a bounded recovery path. |
| Keyboard and pointer | QEMU PS/2 plus VirtIO input, then [xHCI](https://cdrdv2-public.intel.com/625472/625472_xHCI_Rev1_2b.pdf) ownership handoff, scratchpads, command/event rings, slots and endpoints. Enumerate hubs recursively with limits. Parse [USB HID](https://www.usb.org/hid) boot and report descriptors. | Use [QEMU USB](https://www.qemu.org/docs/master/system/devices/usb.html) keyboard, mouse and hub, then the actual receivers. Verify modifier release on disconnect and secure focus after hotplug. |
| Storage | [NVMe](https://nvmexpress.org/specifications/) controller reset, Identify, namespace/LBA format, admin and I/O queues, PRPs, read, write, flush, timeouts and recovery. Then AHCI port detection, IDENTIFY, DMA and flush. Later USB mass storage BOT, then UAS. | Test [emulated NVMe](https://www.qemu.org/docs/master/system/devices/nvme.html), small and large sparse disks, read-only media, short I/O and sudden reset. Compare written data from a second boot. |
| Network | VirtIO net single queue, then an 82574L driver tested first on QEMU’s `e1000e`. Attempt a native AQC107 driver later, once documentation and firmware redistribution rights are settled. For AQC107 implement firmware handshake, link negotiation, descriptor rings, RX/TX, MSI-X, reset and link recovery before offloads. Use [Atlantic documentation](https://docs.kernel.org/next/networking/device_drivers/ethernet/aquantia/atlantic.html) for coverage. | Pass packet integrity, DHCP, sustained transfers, link flap and timeout tests. The 82574L result closes the wired gate. Report AQC107 as untested until it passes the same tests. |
| Display and sound | GOP framebuffer, [VirtIO GPU 2D](https://www.qemu.org/docs/master/system/devices/virtio/virtio-gpu.html) scanout, then a selected documented physical GPU. Start audio with VirtIO sound, then HDA and USB audio. | Verify updates at multiple pitches, display loss recovery, mixer isolation, underrun counters and microphone permission revocation. |

## Storage and installation

### Data path and crash consistency

`app → directory/file endpoint → VFS → OrionFS → partition service → block driver`

1. Define a block contract for geometry, read, write, flush, optional FUA/discard, bounded scatter/gather, timeouts, cancellation and completion status. Validate the entire LBA range against the partition before dispatch. Distinguish device completion from durability using [write-back cache semantics](https://docs.kernel.org/next/block/writeback_cache_control.html). If persistence cannot be guaranteed, refuse a durable mount.
2. Start with RAM and immutable boot archives. Use FAT32 for EFI media and a separate read-only ext2 importer for interoperability. Keep general FAT writes confined to media tooling. Invest early in a small native CoW volume because snapshots and reviewed agent edits are product requirements. Avoid a second general writable filesystem on the critical path.
3. Use directory-relative resolution with explicit rights for lookup, listing, create, replace, unlink and snapshot. Start without hard links or symlinks. Reject absolute escapes, parent traversal, invalid encodings and oversized components. Later resolve links beneath a pinned root with depth limits and revalidate on rename. Per-process mounts are delegated views. A global search index never confers authority.
4. Start OrionFS with 4 KiB logical blocks, a versioned superblock pair, checksummed metadata and data, inode and directory trees, extents, generation numbers and a single writer. Write fresh data and tree nodes, **flush**, publish a checksummed next generation in the alternate slot, **flush again**, then acknowledge `sync`. Define atomic rename and directory sync. Disallow mounting unknown incompatible features read-write.
5. On mount validate bounds, checksums and reachable roots in generation order. Recover the newest complete transaction or open the recovery UI. Never reformat on error. Keep blocks reachable from either recovery root, open files or snapshots. Begin with reachability reconstruction on small volumes. Move to transactional free-space and reference trees, delayed reclamation, scrub and online quotas before multi-terabyte use. See the [Btrfs CoW design](https://btrfs.readthedocs.io/en/latest/dev/dev-btrfs-design.html).
6. Make project roots snapshot boundaries. A snapshot pins an immutable tree. A branch gets a new writable root and space budget. Require separate authority to publish into the original directory. Compare the base generation, show conflicts, merge accepted paths atomically or discard. Keep Git metadata and hooks isolated. A filesystem branch does not automatically provide an independent Git worktree. Keep encrypted off-device backups and regularly restore onto a blank disk.

### Installer, updates and rescue

Use a **dedicated spare disk** for the initial installer. The reported NVMe and SATA drives are excluded from destructive tests. A live boot runs entirely from RAM with persistent writes and automount off. A separate diagnostic mode can request read-only discovery.

For early offline installs, have Limine preload a signed, size-bounded compressed system payload as modules on the live medium alongside the RAM environment. Size the live ESP independently of the installed one and split large payloads below FAT32 file limits. Check RAM headroom before loading and bound decompression while streaming into the target. When the payload outgrows that approach, require native read-only access to the source medium, including USB mass storage for a USB install.

| [GPT](https://uefi.org/specs/UEFI/2.11/05_GUID_Partition_Table_Format.html) region | Proposed initial layout and access |
|---|---|
| Protective MBR, primary and backup GPT | Validate both headers, entry CRCs, non-overlap, alignment, capacity and physical block size. |
| ESP, 512 MiB FAT32 | Signed selector, separate slot-specific loader, config, kernel and minimal init archives, plus rescue entry. Check actual artifacts fit before writes. |
| Boot control, 8 MiB | Two sequence-numbered checksummed records for active, candidate, attempts and last good. Treat mutable state as an untrusted hint. |
| System A and B, 4 GiB each initially | Immutable image with signed manifest and authenticated block tree per slot. Size from release contents with upgrade headroom. |
| Data, remaining space | Encrypted OrionFS, per-user homes, app state, snapshots and recovery metadata. Keep system rollback separate from user documents. |

**Install transaction.** Present Try, Install and Recover. Run preflight for verified media, entropy, storage geometry, power and backups. Show disk model, capacity, partitions and exact erasure scope. Refuse boot media, mounted or ambiguous targets, existing user partitions and unmarked test disks. Printable disk names alone cannot identify a target. Require a trusted local confirmation bound to disk identity, attachment generation and the exact write plan. Recheck immediately before issuing one short-lived target capability. Abort on hotplug. No agent may approve installation.

Write and verify GPT, filesystems, inactive boot assets and system image. Provision a local account, password-wrapped key and offline recovery secret. Verify readback, publish the bootable entry last, eject media, boot and log in offline. Keep unrelated ESPs and Windows boot order untouched. Test interruption after each stage. Resume only a matching partial install after confirmation. Defer in-place resizing, dual-boot editing and automated migration until separately qualified.

**Boot integrity and rollback**

- For the laboratory, unsigned development media belongs in isolated QEMU jobs with synthetic data. For hardware, establish an owner-approved firmware trust path first. Preserve the existing Secure Boot configuration and recovery access. Review [UEFI Secure Boot](https://uefi.org/specs/UEFI/2.11/32_Secure_Boot_and_Driver_Signing.html) and [Windows recovery implications](https://learn.microsoft.com/windows/security/operating-system-security/data-protection/bitlocker/recovery-process) before any trust changes. No BitLocker state is assumed.
- In release builds use a minimal signed UEFI selector that validates the signed slot manifest and attempts a permitted image via firmware image services. Give each slot its own EFI directory. Enroll that slot’s config hash into Limine **before signing** and pin every kernel, module and applicable DTB hash. Freeze the loader version and test config substitution and fallback search. Signing the loader alone leaves a gap. See [Limine Secure Boot](https://github.com/limine-bootloader/limine/blob/v12.x/USAGE.md) and [configuration lookup](https://github.com/limine-bootloader/limine/blob/v12.x/CONFIG.md).
- Bind the root hash, boot bundle, system generation and required data schema in one signed manifest. The early userspace verifier checks system blocks before use. Measure the chain into TPM where available and test event-log replay separately. Protect a minimum accepted security generation with TPM-backed or equivalent trusted state where supported. Document offline rollback exposure without it.
- Use [TUF update metadata](https://theupdateframework.github.io/specification/latest/) with separated signing roles, offline root, expiry, version checks and rotation. Write only the inactive slot, flush and verify it, then atomically request a trial. Decrement tries before transfer. Mark healthy after storage, login or server health checks and watchdog stability. Fall back after two failed attempts to an allowed known-good version. If none qualifies, enter signed rescue. Delay irreversible schema changes until fallback compatibility is proven.
- Recovery must work with no network and a damaged ESP via separate signed rescue media. Offer read-only checks, verified export, restore, boot repair and rollback with distinct prompts. Test lost credentials, corrupt roots, expired update metadata and recovery on a replacement disk.

## Desktop and identity

Build the user-mode compositor and its Wayland-inspired ownership protocol
first. The desktop name remains open between Nebula and Aurora.
[Desktop UI notes](desktop-ui.md) describe the Spatial Glass & Matte-Surface
direction, with frosted layers, crisp vector geometry and spring motion.
Retain solid high-contrast surfaces and reduced motion as accessible options.

### From boot to an unlocked session

1. A dedicated seat service consumes input devices. The compositor owns scanout, assigns surfaces to authenticated clients and draws non-client borders, text badges and a reserved trust strip. Separate app chrome from trusted controls. A reserved physical key chord switches to a secure surface, cancels grabs and excludes synthetic input, overlays and screenshots. Keep input drivers and this path in the trusted computing base for login.
2. Start a minimal offline greeter before any user programs. Use [Argon2id](https://www.rfc-editor.org/rfc/rfc9106.html) with unique salts, versioned parameters calibrated to available RAM and login delay, bounded retries and recovery. A password or recovery secret unlocks a random high-entropy key through authenticated wrapping. Use a reviewed encrypted-volume design with integrity, crash-safe nonce management and authenticated metadata. Review [AEAD nonce requirements](https://www.rfc-editor.org/rfc/rfc5116.html) across rollback and restore before storing private data.
3. Authentication mints a fresh session root. Mount only the correct home and inject handles for that user’s shell, portals and apps. Keep private keys in the vault. Lock gates input, display, clipboard and new privileged requests, pauses sensitive jobs and invalidates pending approvals. Logout additionally terminates the session tree, revokes mappings, clears caches, flushes and locks the home. Explicitly distinguish screen lock from full logout.
4. On compositor failure blank output, stop input delivery and return to a trusted greeter before reconnecting clients. If the trusted path cannot recover, stop the session. Verify two users cannot see one another’s windows, clipboard, history, home, thumbnails or mounted keys.

### Window protocol and experience

Use a small native protocol inspired by [Wayland buffer ownership](https://wayland.freedesktop.org/docs/html/ch04.html). Start with `CreateSurface → Configure → Attach → Commit(damage, fence) → Present → Release`. Use double-buffered VMOs, bounded buffer counts, checked stride/size and an explicit ownership transition or immutable copy on commit. Validate damage and clip before rendering. A malicious client cannot alter trusted decorations. Shared buffers avoid IPC payload copies. A software compositor still blends and writes pixels to scanout.

- **Rendering.** Begin with CPU rasterization and dirty rectangles. Test [tiny-skia features](https://docs.rs/crate/tiny-skia/latest/features) on the actual guest target. Use basic integer rendering and a bundled font for recovery. Evaluate [Slint’s embedded backend](https://docs.slint.dev/latest/docs/slint/guide/platforms/embedded/) for app widgets after verifying target size, licensing and accessibility. Keep complex font shaping, image decoders and scripts out of the trusted compositor. Gate Vulkan, Mesa and wgpu on a driver, buffer sharing, synchronization and reset tests.
- **Interaction.** Implement pointer capture, focus rules, keymaps, shortcuts, resize, move, snap, workspaces, display scaling and frame pacing. Expose file selection, drag and drop, clipboard, screen sharing, mic and camera through consent portals. Require source and destination labels on cross-domain transfers. Use color plus text and shape, following the [Qubes GUI separation rationale](https://www.qubes-os.org/news/2020/03/18/gui-domain/).
- **Daily use.** Ship a launcher, settings, Files, editor, structured Rust shell, terminal with PTYs, process and capability monitor, package manager, Assistant, help and recovery. Support keyboard-only installation and recovery, high contrast, zoom, reduced motion, screen-reader semantics, Unicode shaping, bidirectional text, Hebrew/English layout switching, IME, locale and time zones. Use [WCAG 2.2](https://www.w3.org/TR/WCAG22/) as a design reference and test with people.
- **Media.** Build a user audio mixer with bounded shared rings, timestamps, resampling, per-app gain and separate capture consent. Isolate codecs. Test a call while building a project and running an agent. Defer professional audio, GPU video codecs, gaming and color-critical workflows to measured compatibility projects.

## Network and secrets

The [cryptography and key custody design](docs/decisions/crypto-services.md) separates local user-space primitives from private auth and vault operations. M7 qualifies providers, M8 introduces app key capabilities, M9 evaluates hybrid TLS and M10 exposes the SDK and tests post-quantum interoperability.

```text
app or provider → scoped socket request → net-gateway policy → sys-net → NIC driver
tool worker     → selected file handles only
credential UI   → offline vault → provider-bound credential service → authenticated TLS
```

- Start [smoltcp](https://github.com/smoltcp-rs/smoltcp) in a Ring 3 network process with bounded packet pools, ARP, IPv4, DHCP, DNS, UDP and TCP. Add IPv6, neighbor discovery, address configuration, path MTU, retransmission, sleep/wake and multiple interfaces. Use controlled local fixtures before external access. Production server throughput is a separate benchmark.
- Give only the gateway access to transport endpoints. Authorize by principal, destination name, resolved address, port, protocol, direction, expiry and byte budget. Resolve inside the policy boundary. Recheck every address, redirect and reconnect. Deny internal, link-local and metadata addresses by default to external tools. Raw NICs, listeners and unrestricted DNS stay out of app and agent grants.
- Add optional VPN and Tor gateway profiles with isolated DNS, route separation, no direct fallback and tests that disconnect the tunnel. [Whonix’s design](https://www.whonix.org/wiki/Design) informs the separation. A shared kernel and a signed-in cloud account limit anonymity.
- Provide a cryptographic random service seeded from validated sources, including VirtIO RNG for the VM and suitable firmware or CPU sources on hardware. Reseed across resume and VM clones. Separate monotonic deadlines from authenticated wall-clock state. With inadequate time or entropy keep protected operations unavailable and offer local recovery. Do not silently weaken certificate verification.
- Port [rustls](https://docs.rs/rustls/latest/rustls/) through its [unbuffered interface](https://docs.rs/rustls/latest/rustls/unbuffered/) with a reviewed crypto provider, time provider, randomness and signed root updates. Verify chain, name, validity, SNI and protocol policy under [TLS best practices](https://www.rfc-editor.org/rfc/rfc9325.html). Test the crypto backend on both targets before using real keys.
- The **vault has no network handle**. For SSH and signing, return signatures over authorized inputs. Bearer-token APIs require a component that can present the secret. Use a small per-provider credential service which owns the authenticated TLS session, accepts only fixed request schemas and injects the header after peer validation. It is trusted for that provider’s key. Prefer short-lived credentials when available. Clear secret buffers, restrict dumps, support revoke and rotation, and keep keys out of prompts, images, telemetry, shell history and browser storage.

## Applications

| Workload | Execution model | Proof before expansion |
|---|---|---|
| System services and native desktop apps | User-mode Rust ELF64 programs, initially static, with `orion-rt`, versioned IPC stubs and no ambient file descriptors or environment secrets. Add PIE, randomization and signed relocations in stages. | Launch two versions side by side, reject malformed segments, terminate one and reclaim all objects. |
| Portable applications | Run Wasm in isolated user-mode processes. Evaluate modules compiled from Rust, C# and Go against the supported import and runtime profile. | Test the same file and surface grants as a native app. Publish compatibility per toolchain and runtime. |
| Unmodified Linux applications | Optional post-v1 compatibility via a lightweight Linux guest with individually labelled desktop windows. Resolve the boundary before ABI freeze. | Verify focus isolation, scoped file access, resource limits and recovery after guest failure. |
| Third-party apps and agent tools | One unprivileged runner per trust domain using [wasmi](https://github.com/wasmi-labs/wasmi). Begin with core Wasm and explicit imports for selected files, monotonic time and surfaces. Add a documented WASI Preview 1 subset, then evaluate [WASI components](https://wasi.dev/) for portable interfaces. | Meter [fuel](https://docs.rs/wasmi/latest/wasmi/struct.Config.html), [memory and tables](https://docs.rs/wasmi/latest/wasmi/struct.StoreLimitsBuilder.html), host calls, output and wall time. Test an infinite loop, blocked import, malicious module, quota breach and denied paths. |
| Recompiled Unix tools | Implement a user-mode POSIX layer with handle-backed FDs, paths under delegated directories, pipes, PTYs, polling, clocks, threads, signals and `mmap`. Adapt musl’s OS-facing code, begin with spawn/exec, then add dynamic ELF and a native Rust standard library port. | Run a shell pipeline, Git checkout, compiler and test runner. Track per-program requirements for Python, Node, Go and .NET or WASI builds. |
| Existing Linux, Windows and macOS workflows | Start with web apps, existing-host companions and remote applications. Evaluate isolated guest VMs for Linux binaries. Treat native Chromium, Wine/DXVK, accelerated graphics and proprietary software as distinct ports with dependency, sandbox and licensing reviews. | Publish a matrix of tested versions, features and unsupported areas. A source port or libc alone cannot establish Linux binary compatibility. |

Use a signed content-addressed package store. Each manifest declares publisher, digest, executable kind and architecture, minimum ABI, requested rights with reasons, dependencies, state schema and migration/rollback policy. Launch with the intersection of requested, installed, user-approved and parent-held rights. Native and Wasm programs share this one rights model. Every Wasm descriptor maps to a handle its runner holds. Reject new privileges on unattended update. Verify files before mapping, pin running generations and collect unreachable content after a grace period. Sandbox builds and package migrations. Provide a developer SDK, emulator fixtures, debugger symbols, local signing and explicit developer mode.

## Claude and Codex

### Three interfaces with one authorization policy

| Interface | What runs where | Contract |
|---|---|---|
| Native Orion SDK | Desktop Assistant, Files actions, shell and approved apps call `orion-agent-sdk` over IPC. An unprivileged broker coordinates conversation state. | `start(provider, model, purpose, attachments, tools, limits)`, `next_event`, `cancel`, `review`, `apply`, `discard`. Attachments are handles transferred out of band. Only trusted UI can issue approval receipts. |
| Direct HTTPS | A native Rust adapter builds typed requests. The provider credential service sends them through the gateway. | Implement Claude Messages and OpenAI Responses. Label this mode by provider and model. Orion owns the tool loop. A Responses request by itself does not run Codex. |
| Official agents | An explicitly paired host or isolated supported guest runs [Codex SDK](https://learn.chatgpt.com/docs/codex-sdk) for tasks, [Codex app server](https://learn.chatgpt.com/docs/app-server) for interactive threads and approvals, or [Claude Agent SDK](https://code.claude.com/docs/en/agent-sdk/overview). | First target the TypeScript Codex SDK on a supported Node host. Use local stdio to the app server. Implement a native port only after the runtime, process controls and sandbox are qualified. Expose a clear disconnected state when no companion exists. |

The companion is an additional trust domain. Authenticate both ends, pin the paired identity, require explicit export of a selected snapshot and show where execution and billing occur. Give the worker a disposable OS sandbox, no ambient host home, credentials, device access or source checkout, and tightly scoped egress. Provision separate supported provider authentication on that host. Disable undeclared tools, hooks and plugins. Return bounded events and proposed changes, never an authority token. If the host cannot enforce the policy, block that task. A temporary working directory alone provides no isolation.

### Native protocol implementation

Build a small tested [HTTP/1.1](https://www.rfc-editor.org/rfc/rfc9112) transport over authenticated TLS. Specify JSON encoding, bounded headers, response lengths, chunked framing, UTF-8 across reads, [server-sent events](https://html.spec.whatwg.org/multipage/server-sent-events.html), cancellation and flow control. Reject conflicting framing, redirects carrying credentials and oversized bodies. Negotiate only implemented protocols. Add HTTP/2 after interoperability tests. Pin API versions in signed, updatable provider profiles and select model IDs available to the user. Never assume examples in this tree are still offered.

| Provider | Request | Stream and tool loop |
|---|---|---|
| Claude | `POST https://api.anthropic.com/v1/messages` with model, messages, max tokens, optional tools and streaming. Send JSON, `anthropic-version`, documented authorization and workspace header where required. Support `x-api-key` for applicable developer keys. [Authentication](https://platform.claude.com/docs/en/api/overview) · [Messages](https://platform.claude.com/docs/en/api/messages/create) | Assemble indexed content blocks and `input_json_delta` fragments. Once the message completes, validate `tool_use`, preserve required history and return a matching `tool_result`. Handle pings, refusal, truncation and midstream errors. [Streaming](https://platform.claude.com/docs/en/build-with-claude/streaming) |
| OpenAI | `POST https://api.openai.com/v1/responses` with Bearer authorization, model, input, tools, streaming and `store: false` where supported. [API](https://developers.openai.com/api/docs) · [Data controls](https://developers.openai.com/api/docs/guides/your-data/) | Render `response.output_text.delta`, assemble arguments by item and call ID, and execute only completed, validated calls from a successful response. Return `function_call_output` with the matching call ID and required prior items. [Streaming](https://developers.openai.com/api/docs/guides/streaming-responses/) · [Function calling](https://developers.openai.com/api/docs/guides/function-calling/) |

Normalize events to text, usage, proposed tool, approval needed, result, completion, failure and cancellation. Never execute partial JSON. Enforce maximum turns, token and spend limits, per-tool timeouts, child count, memory and total output. Bound retries with backoff and server guidance. Reconcile ambiguous requests before resubmitting billable work. A cancel revokes local execution and attempts upstream cancellation. Already transmitted data and charges may persist. Display provider retention and account implications before export.

### One complete workflow

1. In Files choose **Ask Claude** on a CSV or **Run Codex** on a project. The picker returns an attenuated read handle. Keep file access, provider upload, tool execution, network egress and publishing changes as separate decisions. Show the exact proposed context, recipient, estimated limits and sensitive exclusions. Default to no background indexing or uploads.
2. The broker creates a session and a policy record. Treat files, model output, web content and tool results as untrusted input. A deterministic service checks typed schemas, caller identity, action, target handle, rights, base generation, expiry, costs and user policy. Never convert natural language into ambient shell access.
3. For a chart, grant a Wasm worker read access to the chosen CSV and a new window surface only. It can render locally without uploading the dataset. For code, branch a bounded workspace, strip secrets, disable hooks, isolate build tools and expose only selected test commands as argument arrays. Subagents receive strict subsets of the parent’s remaining budget and capabilities.
4. Run tests on the branch, which no unrelated process can list or open before acceptance. In a separate read-only reviewer process show a diff including deletions, binary changes and permission changes. Bind approval to session, operation, target, exact reviewed digest, generation and expiry. A changed base or changed proposal requires renewed review. Apply selected paths atomically or discard the branch. Uploads, messages, pushes and other external side effects need their own confirmation and cannot be rolled back by a snapshot.
5. On cancellation, lock, timeout or logout revoke grants, stop children, invalidate pending approvals and release branch resources according to retention policy. Keep an encrypted, hash-chained, user-visible audit of grants, branch paths touched, decisions, destinations, costs and hashes, with its head anchored in the vault and with prompt and file contents excluded by default.

### Chrome and other applications

Start on an existing Windows, macOS or Linux Chrome installation. A Manifest V3 extension uses an explicit context-menu or toolbar gesture to collect selected content. Pass that content to the extension service worker, then use [Chrome Native Messaging](https://developer.chrome.com/docs/extensions/develop/concepts/native-messaging) with a registered local companion and exact extension ID allowlist. Validate sender, tab, frame, origin, navigation and size. Treat [content scripts](https://developer.chrome.com/docs/extensions/develop/concepts/content-scripts) and page text as untrusted. No ambient page crawling, embedded keys or open localhost command endpoint.

Pair the companion to Orion over a mutually authenticated channel with expiring session permissions. Let other apps use the same broker through versioned IPC or a paired SDK. Test an unpaired client, a changed tab, injected instructions in a page and a forged approval. A native Chromium port later needs process sandboxing, shared memory, graphics, audio, font, networking, accessibility and update support.

## System profiles

Keep the same kernel and ABI. A signed profile selects drivers, required services, trusted principals and budgets. Maintain a public compatibility table with **untested, discovered, read-only, functional, qualified** states per device and feature.

| Profile | What follows the common system | Release evidence |
|---|---|---|
| Desktop and migration | Multi-user sessions, browser path, office and media workflows, backup UI, local search, file associations, printing and removable storage. Add read-only import or a source-side exporter for Windows 11, macOS and Linux. | Import a mixed home tree with Unicode names, case collisions, links, large files, documents and exported bookmarks. Report unsupported metadata, compare hashes, restore a backup and retain the original unmodified. |
| Laptop | Select one documented UEFI SKU based on replaceable storage, graphics, Wi-Fi and input documentation. Add ACPI embedded controller, battery, thermal limits, lid, I²C HID, backlight, firmware delivery, Wi-Fi and Bluetooth. | Qualify keyboard, trackpad, dock, wireless rejoin, idle drain, thermal behavior, suspend/resume and power loss. Keep unsupported sleep states disabled. Publish the exact SKU and firmware. |
| Server | Boot without display or login UI. Provide serial rescue, local provisioning, audited key-based remote administration, service supervision, isolated network listeners, encrypted storage, resource limits, metrics, snapshots and unattended signed updates with rollback. | Run two independent workloads. Exhaust one CPU, RAM, socket and I/O allowance. Keep the other within its latency budget. Reboot after an interrupted update and restore to a new host. |
| Arm and mobile | Move from QEMU to one documented developer board with an accessible boot path, serial and device tree. Add board-specific clock/reset, pin, interrupt, storage and display drivers. Prototype touch, rotation, virtual keyboard and application lifecycle before phones. | Boot the board and pass the same app and storage tests. Require an unlockable phone target, GPU/display, modem isolation, camera, sensors, secure updates, battery and thermal support before claiming phone compatibility. |
| Later compute and creative work | User-space accelerator brokers for GPU/NPU, scheduled local inference, NUMA queues, professional audio, optional VM hosting, RDMA or distributed storage only after profiling. | Bound memory, bandwidth and execution time. Test reset isolation and foreground responsiveness. Keep CPU rendering and offline core functions usable without an accelerator. |

Maintain a device dependency graph covering power rails, buses, controllers and clients. Quiesce consumers first, flush data, drain DMA, save device state and suspend providers last. Resume in reverse, reestablish translations before enabling DMA and return to a locked session. If a device cannot resume safely, fall back to a cold restart with journaled recovery state.

For local semantic search, index only opted-in directory trees. Isolate per-user indexes, encrypt them, filter results by live capabilities and delete derived data after revocation. Run local language models as ordinary resource-limited services. The desktop, installer, login, recovery, shell and file management must work with every AI service disabled.

## Verification and release

### Test pyramid

| Cadence | Work | Required evidence |
|---|---|---|
| Each change | `fmt`, Clippy, locked builds, unsafe and dependency diff, ABI golden layouts, service schemas and host property tests | Seeded counterexamples for capability monotonicity, transfer atomicity, stale generations, object reclamation, bounds and malformed boot or disk input. |
| Each merge | QEMU on x86 and Arm for every achieved gate. One and four CPUs, headless serial, QMP keyboard events, screenshots, disk checks and fixture providers. | Ordered markers, expected user-visible outcomes and hashes. Fail on panic, timeout, missing progress or an unplanned reboot. A single `[READY]` is insufficient. |
| Nightly | [Miri](https://github.com/rust-lang/miri) on supported host code, [Loom](https://docs.rs/loom/latest/loom/) for bounded concurrency models and [cargo-fuzz](https://rust-fuzz.github.io/book/cargo-fuzz.html) on supported workers. Exercise low RAM, 512/4096 sectors, IOMMU on/off and interrupted update campaigns. | Replayable cases and minimized regressions covering capabilities, wait/wake, page reuse, ring lengths, ELF, ACPI, USB, file trees, TLS framing, SSE, Wasm imports and trusted UI. |
| Hardware candidate | Signed live image first, then a separate target with protected disks disconnected where practical. Repeat on the X570, named laptop and server. | Per-device results, boot logs, recovery proof, data hashes, physical input, network behavior and documented failures. Only explicit opt-in jobs use paid providers and synthetic prompts. |

**Initial release thresholds** are engineering targets to calibrate on recorded hardware. Keep TCG timing separate from physical performance.

- Require 100 consecutive clean boots per qualified VM profile and ten cold boots per physical configuration. Run a 24-hour mixed workload and 50 suspend/resume cycles per supported laptop sleep mode. No kernel panic, leaked grants or unreconciled data errors.
- Exercise every write and flush boundary for small deterministic filesystem and boot-control transactions, then at least 10,000 seeded interruption sequences nightly. Recover the last acknowledged commit or a complete later transaction. Check free-space accounting, snapshot retention and unrelated partition hashes.
- On the reference desktop target a 60 Hz interaction budget of 16.7 ms per frame at 1080p, p95 input-to-present below 50 ms during an agent build and responsive recovery from a hung client. Record CPU usage, memory, IPC latency distributions, boot time, disk sync latency, network throughput, dropped frames and audio underruns. Establish a baseline before setting throughput promises.
- In every agent release test an unauthorized read, secret in a selected tree, indirect prompt injection, fake approval, changed target, interrupted stream, duplicate tool call, malicious Wasm, TLS failure, blocked DNS, rate limit, credit exhaustion and rejected patch. Verify zero unintended network transmissions and zero unauthorized modifications using gateway traces and disk comparisons.
- Ship a symbolized panic decoder, bounded per-CPU trace buffers and capability-scoped `qdbg` views for task trees, wait chains, budgets and device faults. Use `orionctl` for service health, package state, backups and updates. Redact secrets at collection, keep crash export voluntary and disable debug grants in production.

### Decisions to revisit with evidence

| Risk | Early experiment | Decision if it fails |
|---|---|---|
| Secure Boot trust on the actual desktop | Boot a signed test chain under provisioned virtual keys, then assess the PC’s accepted signing path. | Keep physical preview pending and continue in QEMU or on an owner-controlled lab machine. |
| DMA or reset isolation on X570 | Inventory IVRS coverage and groups, then validate a deliberately out-of-range DMA request on a disposable test device. | Quarantine that group. Keep the unsupported feature disabled. |
| Storage and data protection | Validate power-loss recovery, restore, nonce handling and key rotation with independent review. | Restrict the build to disposable data until it passes. |
| Runtime and driver feasibility | Cross-build crypto, graphics and Wasm dependencies early. Check 82574L documentation and adapter availability, then AQC107 documentation and firmware. | Preserve protocol boundaries and substitute a tested backend or explicit fallback device. Publish the gap. |
| Browser and software adoption | Track a fixed set of real tasks spanning browsing, documents, coding, conferencing and file exchange. | Offer supported companion or remote workflows per task. Defer a general migration recommendation until the gaps are clear. |

Before a public release publish the supported configurations, known limitations, signed artifacts and hashes, SBOM, licensing notices, recovery guide, update support window, vulnerability reporting process and rollback test results. Require an independent review of the privileged boundary and credential path. Keep security fixes backportable to the supported ABI.

### First implementation queue

1. Create the minimal workspace skeleton, toolchain lock, `cargo xtask doctor` and clean-checkout firmware fixture. Port the 22 host tests as behavior specifications where relevant. Preserve the `os2` journey as a separate regression reference.
2. Write the boot handoff and ABI v0 documents, page ownership model and decision records for Limine, capability lifetimes, verified boot and DMA. Implement host layout checks and a negative test for every initial right.
3. Build the smallest x86 ELF, link map, boot archive and raw image. Require an ordered serial trace and intentional fault test in Q35.
4. Implement eager user memory, `init`, syscall validation and the two-process revocation demonstration. Capture the first memory, IPC and reconnect measurements. Start driver binding and the matching Arm entry and timer only after M3 passes.

**The first release decision is whether Quartz can reliably revoke access and recover a service while another process keeps running.** Every later promise about drivers, applications and agent autonomy depends on that result.
