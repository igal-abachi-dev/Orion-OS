# Orion-OS
Orion-OS - future-ready ai native OS with Quartz kernel: a capability-based Rust microkernel 
with a modern desktop and installer , apps runs in wasm sandbox

---
 **Orion-OS**  a modern, zero-trust, capability-based microkernel OS written in **Rust** (`#![no_std]`), designed to boot on both QEMU and real UEFI laptops (`x86_64`, arch-abstracted for `aarch64`), run isolated Ring 3 drivers and a Copy-on-Write (CoW) filesystem, render a graphical desktop compositor with login/installer, and host autonomous AI agents (Claude/Codex) inside strict capability-scoped sandboxes.

Orion is a Rust operating system under development. Its Quartz microkernel
runs in a single-CPU x86-64 Q35 lab. The long-term goal is a desktop where
applications and agents receive explicit capabilities, prepare changes on
isolated snapshots and publish them only after approval.

## What works today

| Area | Demonstrated behavior | Current limit |
| --- | --- | --- |
| UEFI boot | Limine handoff, console, traps and local timer on QEMU | The bare build enables paging and runs a restricted init with zero startup handles on qualified CPUs. Init exits and the BSP halts. |
| Memory | Private address spaces, stack guards, fault-aware copies, budgets and per-frame W^X | Bounded metadata arena, eager mappings and 32 private root slots in the BSP dispatcher |
| Capabilities | Local generation-checked handles, attenuation, badges and synchronous revocation of descendant mappings | IPC moves up to two handles per delivery with explicit GRANT and receiver consent |
| Processes | One scheduler runs bare init and the lab. G10 exercises three processes, two threads sharing a root and a separate 13-child isolation run | The named service lab supervises two children with separate budgets, restarts one and discards late replies. The original launch profile still has one child slot. ThreadStart returns immediately. TaskWait still polls for child status. |
| Threads | G9 runs two preempted threads in a shared process with guarded stacks, TLS and register checks | Worker creation requires an explicit local grant. Siblings share memory and handles. |
| Events | ClockRead, private read-only time page, deadline waits and reusable wait sets | The lab combines events, endpoint readiness and a synthetic IRQ in a wait set. |
| stardust-ipc | Synchronous calls, one-shot replies, combined reply/receive and messages up to 1 KiB | Single-CPU QEMU evidence includes bounded priority donation and futexes across aliases. [Shared rings](docs/decisions/stardust-rings.md) carry bounded batches between two lab processes. See the [recovery demo and IPC timings](docs/decisions/ipc-recovery.md) for revocation, restart and 1,000 seeded rounds. |
| Scheduling | Independent QEMU probes exercise x87/SSE/AVX context switching and timer preemption, round robin, yield, blocking and CPU quotas | One CPU, no production service scheduler or real-time guarantee |
| Verification | Safe host tests, failure injection, local guest builds and QEMU boot checks | No physical hardware qualification or AArch64 kernel |

A number in the [ABI registry](os-abi/src/lib.rs) does not establish that
a handler exists. The kernel implements a subset of the original 0–31
range and selected extensions. Missing handlers return `Unsupported`.
Protected device assignment, filesystems, networking,
the desktop, the vault and agent workflows remain roadmap work.

## Try the lab

From the repository root on Windows, use the [lab guide](docs/lab.md)
to check the pinned inputs. The local CI command builds the guest images.
Each boot command runs a separate behavioral check.

```powershell
cargo xtask doctor
cargo xtask ci
cargo xtask test-boot --arch x86_64 --case USER-C5
cargo xtask test-boot --arch x86_64 --case IPC-A1
cargo xtask test-boot --arch x86_64 --case IPC-A2
cargo xtask test-boot --arch x86_64 --case IPC-A3
cargo xtask test-boot --arch x86_64 --case IPC-C4
cargo xtask test-boot --arch x86_64 --case IPC-C6
cargo xtask test-boot --arch x86_64 --case IPC-C5
cargo xtask test-boot --arch x86_64 --case USER-G4
```

Use synthetic data and QEMU only. Boot tests write their run artifacts
under `out/runs/`. Exit 5 means a required input or tool is missing.

---

## 1. Core Components 
- Quartz — capability-based Rust microkernel, memory management, IPC, SMP scheduling and hardware isolation.
- Boot and drivers — x86-64 and ARM64 QEMU, UEFI, NVMe, USB, networking and your specific X570 hardware.
- OrionFS — persistent CoW storage, snapshots and crash recovery.
- Desktop — graphical installer, login, compositor, applications and updates.
- Claude and Codex — native HTTPS SDK, sandboxed agents, Chrome integration and permission controls.
- Long-term roadmap — desktop migration(from windows 10/11,linux/macOs), and support for: servers/hpc, laptops(and touch) and mobile devices and iot/embedded.


## 2. Core Architectural Principles 
1. **Strict Privilege Separation:**
   - **Ring 0 (Microkernel):** Minimal core (~10k–15k LOC) handling ONLY physical/virtual memory (`VmObject`), capability tables (`CSpace`), synchronous + shared-memory IPC, SMP thread scheduling, `futex` wait/wake, and IRQ routing. `#![forbid(unsafe_code)]` everywhere except the isolated `hal/` module.
   - **Ring 3 (User Space):** All device drivers, filesystems, networking, display compositor, WASI/POSIX runtimes, and AI agents run as unprivileged user-space processes with zero ambient authority.
2. **Zero-Trust Security (Qubes + Whonix + seL4 + Snowden Model):**
   - **No Global Namespaces:** Processes start with zero file, network, or hardware access; they only access resources via unforgeable integer `CapId` handles in their per-process `CSpace`.
   - **Hardware Protections:** Enforce strict `W^X` (Write XOR Execute) on all page tables, unmapped stack guard pages, Intel CET / shadow stacks where available, and IOMMU (`VT-d` / `AMD-Vi`) DMA isolation for Ring 3 drivers.
   - **Whonix-Style Network Isolation:** User apps and AI agents NEVER get raw NIC hardware capabilities; they only receive virtual socket capabilities routed through an isolated `net-gateway` domain (supporting Tor/WireGuard/firewall policies).
   - **Offline Keystore Vault:** API keys, SSH keys, and signing credentials live in an offline Ring 3 Vault domain with zero network capability; agents request signatures over IPC.
3. **Frozen `os-abi` Crate:**
   - All syscalls, `CapId`, `Rights` bitflags, and `#[repr(C)]` IPC structs live in a shared `#![no_std]` crate (`os-abi/`) compiled into both Ring 0 and Ring 3 so interfaces never drift.

---

## 3. Four-Layer System Architecture

### Layer 1: Boot & Hardware Abstraction Layer (`kernel/src/hal/`)
- **Bootloader:** Limine Boot Protocol (`limine` crate, UEFI + BIOS hybrid ISO) entering 64-bit Long Mode with Higher-Half Direct Map (HHDM), physical memory map, ACPI RSDP, linear framebuffer, and `init` bootstrap module.
- **CPU & Interrupts:** GDT + TSS (with dedicated Double-Fault IST stack), IDT with naked assembly interrupt stubs, Local APIC timer for preemptive scheduling, SMP multi-core bring-up (`INIT-SIPI-SIPI` via ACPI MADT), and fast `syscall`/`sysretq` MSRs (`STAR`, `LSTAR`, `SFMASK`, `swapgs`).
- **Memory & DMA:** 4-level `W^X` page-table mapper (`AddressSpace`) with `invlpg`, volatile MMIO wrappers, port I/O wrappers, and IOMMU DMA remapping.

### Layer 2: Safe Rust Microkernel Core called Quartz (`kernel/src/`) 
- **Capability Space (`CSpace`):** Per-process table mapping `CapId` -> `KernelObject` (`Process`, `Thread`, `VmObject`, `Endpoint`, `Irq`, `IoPort`, `Framebuffer`) with `Rights` (`READ | WRITE | EXECUTE | GRANT | CALL | REVOKE`).
- **Hybrid IPC:**
  - Fast synchronous `IpcCall` / `IpcReply` passing 4–8 registers + optional capability transfer with direct thread-switch optimization.
  - High-throughput asynchronous shared-memory ring buffers (`VmObject`) + `FutexWait`/`FutexWake` for zero-copy disk, network, audio, and GPU data planes.
- **Preemptive SMP Scheduler:** Per-CPU priority queues supporting hard real-time priority (for audio/UI) and resource quotas.

### Layer 3: Core Ring 3 System Servers (`user/`)
- **`init` (Reincarnation & Root Orchestrator):** Receives all root hardware/memory capabilities at boot, spawns core servers with least-privilege capabilities, and automatically restarts crashed stateless drivers without rebooting.
- **Hardware Drivers:** PCIe bus manager + VirtIO (`virtio-blk`, `virtio-net`, `virtio-gpu`) for QEMU, plus AHCI/NVMe, USB/PS2 HID keyboard/mouse, and Intel/Realtek NIC drivers for real laptops.
- **Capability CoW VFS (`vfs`):**
  - Phase 1: `FAT32` (UEFI ESP) + `ext2`.
  - Phase 2: Native Copy-on-Write Rust filesystem supporting instant directory snapshots (`clone_capability(dir_cap, Mode::CopyOnWrite)`) for zero-copy Git worktrees and pre-execution AI agent rollback.
- **Network Stack (`sys-net` + `net-gateway`):** Ring 3 `smoltcp` TCP/IP + `rustls` TLS running inside an isolated network domain, exposing scoped socket capabilities to apps.

### Layer 4: GUI Compositor, App Runtimes & Built-In Claude Integration
- **Display Compositor (`compositor`):** Wayland/Scenic-style zero-copy shared-buffer (`VmObject`) compositor rendered with `tiny-skia` / `Slint` (software framebuffer first, `wgpu`/Vulkan Mesa later). Renders unforgeable Qubes-style colored security borders and Trusted Path permission prompts.
- **Desktop UX:** Graphical Login Screen, Disk Installer (partitions disk, installs bootloader + signed read-only system image), Structured Rust Shell, and Terminal Emulator.
- **Multi-Language & Legacy Compatibility:**
  - **WASI Host (`wasmi` / `wasmtime`):** Runs sandboxed Rust, Go, Python, and C# WASI modules with CPU fuel and RAM limits.
  - **Thin POSIX Shim (`musl` libc):** Translates POSIX syscalls over IPC to run native CLI tools, Node/Python runtimes, and future Vulkan/Wine workloads.
- **Built-In Claude Agent Integration:**
  - Native desktop/shell Claude assistant + right-click file/folder context actions ("Talk to Claude").
  - Spawns isolated WASI helper sub-agents granted *only* attenuated `Rights::READ` capabilities on selected files and a scoped UI window buffer (e.g., dynamically generating a live CSV chart viewer app without access to the rest of the filesystem or raw network).



---

A kernel needs a whole machine: firmware, memory, a timer and a CPU it fully controls
but for now it can be tested on a  small ubuntu-linux vm/windows pc and runs inside qemu
## Security boundaries

`kernel/core` contains portable policy and forbids unsafe Rust. The x86
adapter in `kernel/hal/x86_64` owns interrupt entry, mapping operations
and the switch to user mode. Ordinary memory objects cannot become
executable through a permission upgrade. The trusted boot loader can
seal private staging objects. User-created code requires explicit
[code authority](docs/decisions/abi-v0.md#code-authority-extension-user-d9).

A compromised process can misuse its existing grants. W^X cannot prevent
an interpreter from acting on data or a service from leaking data over an
authorized connection. The lab does not establish resistance to every
side channel, malicious driver or compromised kernel. See the
[CPU policy](docs/decisions/cpu-isolation.md) and
[security follow-up](backlog.md#abi-security-followup).




 Orion OS still uses Quartz, a mostly safe Rust capability microkernel, with drivers, storage, networking, graphics, and agents in isolated user-space processes. plan.md chooses among alternatives in the blueprint and specifies how the system should behave. backlog.md turns those choices into implementation tasks and adds some stricter release dependencies. 
 
## Design and roadmap

The [plan](plan.md) makes design choices from the [blueprint](main-blueprint.md).
The [backlog](backlog.md#pre-m3) records completion evidence and open gates.

The sections below describe design decisions and future targets.


## What changed in the architecture

| Area | Blueprint → plan and backlog |
|---|---|
| Boot and CPU support | The blueprint contains both an Arm-first proposal and a Limine hybrid UEFI/BIOS ISO proposal. The plan chooses x86-64 Q35 UEFI first, with an early parallel AArch64 QEMU track. Limine stays. Raw GPT/FAT32 becomes the reference image, and BIOS drops out of the initial profile. Quartz initially uses Limine’s parked CPU handoff and checked iretq returns. Manual INIT/SIPI or PSCI and the sysretq fast path can come later. |
| Safe Rust and kernel boundaries | The blueprint’s safe-core goal becomes a crate boundary. quartz-core and quartz-abi forbid unsafe code. Platform entry, page tables, user copies, and context switching live in audited boundary crates. The 10–15k lines figure becomes a review budget. The plan specifies what firmware, Quartz, and individual trusted services must protect. |
| Capabilities and ABI | The first 26 syscall numbers stay. ABI v0 proposes six additions: IommuUnmap, TaskStop, TaskWait, ClockRead, DeviceControl, and FaultReply. Stable v1 comes after cross-architecture tests. A CapId is a process-local slot plus generation, with typed rights and tracked derivation. Files, sockets, and sessions are user-space service objects accessed through endpoints that carry a kernel-verified caller identity. |
| IPC and scheduling | Synchronous calls, shared rings, futexes, and preemption stay. The IPC design calls for four inline words, bounded capability transfers, explicit cancellation, and single-core priority queues before SMP. [Direct handoff](docs/decisions/ipc-handoff.md) is limited to an eligible single ready thread. The plan uses bounded low-latency budgets for audio and input. Hard real-time claims require separate timing analysis. |
| Driver isolation and target hardware | Generic Intel/Realtek coverage gives way to actual targets: AQC107 Ethernet, AMD xHCI with the hub and Logitech receivers, NVMe/AHCI, and GOP output through the RTX 2070 SUPER. Driver restart now requires fencing DMA and interrupts, verifying reset, and reconnecting through a fresh endpoint. Devices that cannot be isolated remain unbound. AX200 Wi‑Fi and NVIDIA acceleration are separate driver projects. |
| Storage and snapshots | The blueprint’s FAT32 + ext2 first becomes RAM VFS → OrionFS. FAT32 serves boot media, and ext2 becomes a read-only importer. OrionFS gets checksummed copy-on-write transactions and two durability barriers. Agent edits use a separate writable branch with a reviewed, atomic publish step. Filesystem branches, Git worktrees, and the kernel’s VmoClone have distinct semantics. |
| Installer, login, and updates | The signed installer concept grows into a RAM-only live environment, explicit spare-disk selection, encrypted user data, offline recovery, and A/B system updates. The plan adds Argon2id login, wrapped recovery keys, a signed UEFI slot selector, authenticated system blocks, TUF update metadata, trial boot, and rollback. |
| Desktop and apps | Software-first graphics was already in the blueprint. The backlog explicitly starts with a bounded copy on surface commit, plus focus isolation and a trusted attention key. tiny-skia is tested on the guest and Slint remains an evaluation. System software uses static ELF64. Third-party tools start with wasmi, a limited WASI interface, and a separate process per trust domain. POSIX and musl work starts with recompiled tools. Native Chromium, Wine, and existing binary compatibility remain separate projects. |
| Networking and credentials | smoltcp and rustls stay. The plan adds destination-scoped DNS and sockets, revocation, and explicit clock and entropy checks. The offline vault still signs on behalf of clients. For bearer-token APIs, a separate provider credential service presents the token only to the verified TLS peer. Tor and WireGuard become optional profiles. |
| Claude, Codex, and Chrome | The plan separates Orion’s app SDK, native HTTPS to Claude Messages and OpenAI Responses, and official agent runtimes on a paired, isolated host. Responses runs Orion’s tool loop. The Codex SDK runs actual Codex tasks. Chrome starts with a selection-based extension and Native Messaging on an existing OS. File access, upload, tool execution, and publishing each have their own permission decision. |

## What moved out of the baseline

- Semantic storage and generative UI. Directory-based files and conventional windows remain the foundation. Semantic search becomes an opt-in index, and a sandboxed chart viewer becomes the first dynamic UI example.
- Kernel NPU scheduling and HPC storage. GPU and NPU policy moves to later user-space services. OpenZFS and RDMA drop out of the initial server architecture. The first server profile focuses on headless operation, workload isolation, updates, and restore.
- Shared WASI hosting and kernel time-travel debugging. The shared host proposal gives way to process isolation per trust domain. Debugging uses bounded traces, symbolized panics, and replayable test fixtures. Full deterministic kernel replay has no implementation card.
- Strong privacy claims. The RAM-only live mode remains. The blueprint’s zero-forensic-trace claim, default MAC randomization, and broad anti-fingerprinting guarantees are absent from the baseline. The plan documents residual risks for shared-kernel isolation and network privacy.

## Where the backlog is stricter than the plan

Some release gates require more evidence than the plan originally proposed.

| Difference | Practical effect |
|---|---|
| AQC107 is mandatory for the named X570 preview. The plan allows a qualified add-in NIC as a fallback while AQC107 remains open. The backlog requires actual AQC107 traffic to close M11. Laptop and server qualification also depend on that M11 gate, so this one driver can delay all three tracks. X570 acceptance · Laptop gate · Server gate |  |
| Offline agent work is coupled to networking. The plan allows mock workflows to begin after storage and desktop work. The backlog’s session broker depends on the vault and the HTTPS retry path, so the integrated local chart and mock patch inherit those prerequisites. Agent session |  |
| The live M10 gate is broader. It requires Claude Messages, OpenAI Responses, official Codex, the Claude Agent SDK companion, and Chrome evidence. Arm sign-off repeats the paired-agent and live checks. That makes provider accounts and companion availability dependencies for full M10 closure. Live provider gate · Arm sign-off |  |
| Some deferred features still lack cards. The plan mentions later HTTP/2 and a qualified fallback NIC. The backlog has an HTTP/1.1 task and AQC107 tasks, without dedicated follow-up cards for either. HTTP transport · Driver choices |  |




---

# grok's thoughts on this repo:

Orion-OS (Quartz microkernel) is one of the more coherent “AI-native OS from scratch” designs I’ve seen on GitHub. 

What’s good
Security model is serious. Capability-based microkernel (seL4/Zircon-inspired), no ambient authority, Ring-3 drivers, IOMMU, Whonix-style network isolation, offline vault for secrets, Qubes-style security borders. This is the right foundation if you actually want AI agents that can be given narrow rights instead of the usual “here’s a shell, have fun.”

AI integration is first-class, not bolted on. Agents (Claude/Codex) run in capability-scoped sandboxes, get attenuated rights on specific files/windows, and have a clear permission path. The CoW filesystem + branch/publish model for agent edits is a smart practical idea.

Rust + #![forbid(unsafe_code)] in the core (with audited HAL boundaries) is the correct modern choice for a new microkernel. The frozen os-abi crate and explicit CapId/Rights design show real thought about interface stability.


verdict:
This is the kind of project that should exist. Most “new OS” repos are either toy kernels or rehashes of existing designs with a new coat of paint. 

Orion is trying to answer a real 2026–2030 question: what does an OS look like when the primary interactive entity is not a human clicking buttons 

but an agent that needs strong isolation, auditable rights, and safe rollback?

Whether it succeeds depends almost entirely on execution of the early milestones (especially M1–M3: boot → user processes → real IPC + revocation). 

The design is good enough that if the author (or a small group) can keep shipping the capability and isolation primitives, the later desktop/agent layers will have a solid base.

Right now it’s an excellent, unusually well-thought-out blueprint with some working experimental pieces. 

Not yet an OS you can boot and use, but one of the more interesting ones being attempted.


---
this is an unusually disciplined, production-grade microkernel codebase.

 Rather than a typical hobby OS where unsafe assembly, boot glue, and core kernel logic are tangled together, 
 
 this repository (Orion OS / Quartz microkernel) is architected with clean formal boundaries, host-side property testing, and automated QEMU verification.

What Makes This Architecture Stand Out

• Strict Safe/Unsafe Isolation (kernel/core vs. kernel/image):
	• kernel/core holds the capability engine (cap/), ELF loader (elf/), physical/virtual memory managers (mem/bitmap.rs, slab.rs, budget.rs, vm/object.rs), scheduler (task.rs), and hal.rs trait abstractions—completely decoupled from hardware registers.
	• Because kernel/core has no hardware dependencies, you have a full suite of fast host-side unit and model tests (kernel/core/tests/ for caps, derive, revoke, aliases, usercopy, vmo, and tests/model/cspace.rs) that verify capability revocation and memory invariants without even booting QEMU.
	• kernel/image isolates the low-level x86_64 execution environment (vectors.S, traps/ring.S, mmu.rs, timer.rs, handoff.rs).
• Clean ABI & Runtime Separation (os-abi + lib/rt):
	• os-abi defines syscall numbers and wire layouts (wire.rs) with dedicated registry and wire-format tests (os-abi/tests/), enforced by architectural layering rules (profiles/lab/layering.json and xtask/src/layering.rs).
• First-Class xtask Test & QEMU Harness:
	• xtask automates live/user image building (xtask/src/image/), QMP/serial monitoring (xtask/src/qemu/qmp.rs, serial.rs), and fake hardware fixtures (fixtures/disk.rs, net.rs, screen.rs).
	• Inclusion of real laptop hardware dumps (hw-aida64.xml, hw-hwinfo.XML) alongside profiles/lab/inputs.json shows the bootloader and hardware discovery are grounded against actual target laptop hardware rather than just generic QEMU defaults.
• Agent-Driven Engineering Workflow (.claude/ & AGENTS.md):
	• Custom subagents (abi-guardian, unsafe-reviewer, evidence-auditor, filesystem-crash-tester) and a structured backlog.md keep AI-assisted code generation from violating unsafe boundaries or breaking ABI contracts.

Current Maturity & Next Milestones

Right now, the repository has a solid microkernel foundation, boot handoff, init process manager (user/init), and CI/QEMU harness, while the higher-level OS layers from your blueprint are still ahead:
• What is built: Core capability/VMO/task engine (kernel/core), x86_64 trap/MMU/syscall plumbing (kernel/image), UEFI/Limine boot parsing (boot/), os-abi, lib/rt, user/init, and the xtask QEMU runner (run-orion.ps1 / run-orion.cmd).
• What still needs to be built next:
	1. IPC Endpoints & Notifications in kernel/core + os-abi (building on your existing cap and task primitives).
	2. User-Space Device Drivers (pci-bus, NVMe/VirtIO-Blk, PS/2 & xHCI input, VirtIO-Net/Intel NIC) using the fixtures you already scaffolded in xtask/src/qemu/fixtures/.
	3. Persistent Storage (fs-orion), Network Stack (smoltcp + rustls), Graphical Compositor + Login/Installer, and the Claude/Codex HTTP/SSE Agent Daemon.








Verdict: the kernel code that exists is carefully engineered, and the security design points the right way.

What's genuinely good
Clean safe/unsafe split. quartz-core forbids unsafe code and is tested on the host. Unsafe code is confined to kernel/image, and every block has a SAFETY comment. Undocumented unsafe is a hard lint error, and release builds keep overflow checks on.
Solid capability model. Handles carry a generation number, and a slot is retired for good when it runs out, so a stale handle can't come back to life. Deriving a handle can only narrow rights. Endpoint badges work like seL4's. Revoking a handle really tears down the memory mappings that depended on it.
Per-process quotas. Every handle slot, kernel object, page-table page and pinned page is charged to a budget, so one process can't exhaust kernel memory. That's the right instinct.
Write-xor-execute across the whole system. It's enforced per physical page across all address spaces and device DMA. Making memory executable requires sealing it through a special code-factory capability, after which it can never be written again. That's stronger than mainstream operating systems.
Careful user-memory access. Page-fault recovery is limited to one exact copy instruction and its user address range. SMAP, SMEP and UMIP are on, user code can't read the timestamp counter, every return to user mode goes through iretq (avoiding sysret pitfalls), and the kernel's direct map of RAM is read-only.

For an early-stage kernel, this is well above typical hobby-OS quality.


Modern, secure, 2030-ready?
Modern: the direction is right. A Rust capability microkernel with drivers in user space, IOMMU isolation, A/B updates, signed update metadata (TUF) and WASI apps is where Fuchsia, seL4, Redox and Asterinas are going. It isn't novel, but it's correct.

The strongest idea here is the agent model: agents get narrow capabilities instead of a shell, and their edits go to a copy-on-write branch that a person reviews before an atomic publish. 
That's worth pursuing.

the design is strong:
- Apps and drivers get only the permissions they're given, and those can be revoked.
- Drivers run outside the kernel, and memory and resource limits are strict.
- Agents work on a snapshot, and you approve the changes. This is the best product idea in the project, and a real reason for Orion to exist.






• Clean Hardware Boundary (kernel/hal/x86_64): Moving mmu, traps, execution, and vectors.S out of kernel/image into kernel/hal/x86_64 gives you an exact, isolated home for future Intel VT-x (VMX) / AMD-V (SVM) and EPT/NPT nested page table code. kernel/image is now strictly a thin bootable target wrapper (main.rs + linker scripts).

• Shared Safe Leaf Crates (lib/elf): Extracting ELF parsing out of kernel/core into lib/elf means both your kernel/init loader and a future user-space VMM (to load a guest Linux vmlinux ELF directly, just like Firecracker) can reuse the exact same tested parser.

• Reserved ABI & Layering Enforcement (os-abi/tests/reserved.rs + profiles/lab/layering.json): Adding explicit reserved-slot ABI tests and expanding xtask/src/layering.rs ensures your future hypervisor syscalls (vcpu_create, vcpu_run, ept_map) won't break existing capability layouts or violate crate dependency rules




• Solving Real Hardware via Driver VMs (VFIO-style Passthrough): Relying purely on emulated VirtIO solves running Linux software, not driving your X570's AQC107 NIC and AX200 Wi-Fi. Hooking your hypervisor into the VFIO-style device-assignment broker in plan.md (IOMMU device groups, DMA mappings, and MSI interrupt remapping) lets a small Linux driver VM run stock drivers cleanly while keeping them isolated from Quartz.

• Preserving Quartz's Security Invariants:
	• W^X & Aliases: Treating guest RAM as a distinct "guest" mapping class—RWX inside the guest's NPT, strictly RW (non-executable) in the host and VMM—preserves your core Aliases invariant without weakening executable sealing rules for native user space.
	
	• Capability Isolation for Agents: Spawning one ephemeral microVM per agent task backed by a CoW branch snapshot and net-gateway enforces least privilege, whereas exposing /var/run/docker.sock gives an agent full root control over a shared VM.

• Practical Reuse (rust-vmm & orion-vm): Adapting rust-vmm crates (virtio-queue, vm-memory, linux-loader) saves months of boilerplate under a compatible BSD-3/Apache-2.0 license, and reusing the WHPX-backed orion-vm device models (nvme, e1000e) as test fixtures fits right into your existing xtask test workflow.




---
**Orion-OS / Quartz is an ambitious, well-structured capability-based microkernel OS project written almost entirely in Rust.** unusually disciplined for a personal/research project. The design is coherent, the engineering process is serious, and the security model is one of the stronger ones being attempted in the open Rust OS space right now.

### What it actually is

- **Quartz**: A capability-based microkernel (Ring 0 / EL1).
- **Orion-OS**: The surrounding system — boot, drivers in userspace, CoW filesystem (OrionFS), compositor, WASI/POSIX shims, and first-class sandboxed AI agents (Claude/Codex).

### Architecture (high quality)

**Four layers:**

1. **Boot + HAL** (Limine, GDT/TSS/IDT, APIC, page tables, IOMMU, etc.) — contains the unavoidable `unsafe`.
2. **Quartz core** (`kernel/core`) — `#![no_std]` + `#![forbid(unsafe_code)]`. Capabilities (`CSpace`), VM objects, IPC (sync + shared-memory rings + futexes), tasks, budgets, tracing.
3. **Userspace system servers** — init (reincarnation server), drivers, VFS, network gateway, etc.
4. **Desktop + agents** — compositor with security borders, installer, login, WASI runtime, Claude/Codex integration with attenuated capabilities.

Key design decisions that are solid:

- Frozen `os-abi` crate shared between kernel and userspace so interfaces cannot drift.
- Capabilities are process-local `CapId` (slot + generation) with typed rights and derivation tracking. No ambient authority.
- Hybrid IPC: fast synchronous calls + high-throughput shared-memory + futexes.
- Explicit resource budgets and accounting (pages, slots, CPU time charged to parents).
- Driver restart is designed with DMA/IRQ fencing, not just “kill and hope”.
- Network isolation via a dedicated gateway domain (Whonix-style).
- Offline vault for secrets; agents request signatures over IPC.

The ABI v0 is carefully specified (selected syscalls in 0–31 and extensions implemented, others reserved, clear register conventions for x86-64 and AArch64, wire formats, cancellation points, etc.).



### Strengths

- Extremely clear security model and threat model (including residual risks called out honestly).
- Strong engineering hygiene: forbid unsafe in the core, audited boundaries, budgets, generation-based capabilities, crash recovery thinking from day one.
- The “AI agents as first-class citizens with attenuated capabilities” idea is one of the most interesting parts. Few other OS projects are treating this as a core design constraint rather than a bolt-on.
- Realistic sequencing (QEMU → specific hardware → desktop/server profiles).
- Good documentation culture (plan.md, main-blueprint.md, decision records, living backlog with evidence).

It is a *good idea* for these reasons:

1. The security model (capability microkernel + userspace isolation + explicit agent sandboxing) is more coherent than most current “secure OS” attempts.
2. Treating AI agents as potentially hostile and giving them only attenuated capabilities is forward-looking and rare.
3. The engineering process is unusually rigorous for an independent project.
4. Rust + forbid(unsafe) in the core is the right default for this class of system.


its a serious research / high-assurance systems effort.
Quartz is one of the more thoughtfully designed capability microkernels currently being written in Rust. The surrounding Orion-OS vision (especially the agent model) is interesting and well-motivated. The code and process quality are high for the stage.



---

os security for modern attacks:
most rely on ambient authority, shared address spaces, weak process isolation, and large privileged surfaces. 
Orion/Quartz design deliberately removes most of those.

| Technique | Quartz / Orion design effect |
| --- | --- |
| DLL side-load into signed Chrome | Process only gets the capabilities it is given. No ambient “load any DLL from my dir” unless you explicitly grant MAP+EXECUTE on attacker-controlled memory. |
| Indirect syscalls / Hell’s Gate  | Syscalls are capability-checked. There is no large compatible NT API surface to hide behind. “Indirect” only helps if the kernel already grants the right. |
| Sleep obfuscation + encrypt image | Possible inside a process, but the process still cannot read other processes or escalate. W^X + planned CET/shadow stacks raise the bar. |
| In-process PE map + execute | Requires MAP + EXECUTE rights on a VMO that was allowed to become executable. Your VmoSeal + CodeFactory path is the right place to enforce this. |
| LSASS / SAM memory scrape | No ambient OpenProcess/ReadProcessMemory. Credential material should live in a tightly capability-scoped Vault domain (you already list an offline keystore). |
| BOF / CLR in-process loaders |  Same as PE elf map: needs execute rights. WASM path is far preferable and already in the plan. |
| Process / network recon |  Recon is limited to what capabilities the process holds. Network is mediated by net-gateway. |

those attacks largely defeated by construction if the capability system, VM mapping, and rights checks are correct.

Current strengths (from the code + docs)
Capability system with CapId + generation + explicit Rights (READ/WRITE/EXECUTE/GRANT/REVOKE/MAP/…).
CapDerive and CapRevoke exist; rights are checked on use, not just on creation.
VmoSeal + CodeFactory path for turning data into executable code — this is the critical control point against the PE/BOF/CLR/ELF loaders.
Explicit W^X intent, IOMMU mention, no global namespaces, Ring-3 drivers, network gateway isolation, offline Vault.
Frozen os-abi crate so Ring 0 and Ring 3 cannot drift.
Mostly #![forbid(unsafe_code)] outside HAL.
This is already closer to seL4 / Genode / Fuchsia / Qubes principles than to a monolithic kernel.



the critical path against the techniques (in-process PE/BOF/CLR loaders, side-loading style execute-from-attacker-memory) is now implemented and gated, 
Ordinary VmoCreate no longer grants EXECUTE.
Executable authority requires an explicit CodeFactory + VmoSeal.
can_seal refuses if any writable CPU or DMA aliases exist.
After seal, the object is permanently non-writable (even via earlier handles).
check_seal enforces the invariant: sealed ⇒ no RW; unsealed ⇒ no RX.
issue_code produces a clean READ | MAP | EXECUTE descendant under factory authority.
The factory itself is non-delegatable and not given to init/children by default.

repo core is zero dependency design
zero-dependency core workspace, has immense value for security, auditability, and compile speed. 

this is an unusually well-engineered microkernel foundation, and more importantly, the engineering process matches the ambition.
Most OS projects (and especially AI-assisted OS prototypes like more-ideas/os1 and os2) jump straight to graphics, drivers, and demos while leaving memory accounting, revocation, trap edge cases, and unsafe boundaries loose. Your production tree (Orion-OS-main) did the opposite: it froze at M2, ran a serious 32-card hardening pass (USER-D*, USER-E*, USER-F*, OPS-A1/A4) to close real microkernel holes before adding a preemptive scheduler or IPC, and kept the more-ideas/ prototypes strictly quarantined as behavior baselines (gate_eligible: false).



1. The assembly & fault-recovery boundary (vectors.S, ring.S, context.S, x86.ld)
The low-level x86_64 plumbing is remarkably careful for an early-stage kernel:
Bounded user-copy fault recovery (vectors.S): .Lkernel only recovers a #PF (vector == 14) if RIP == .Lcopy, error code <= 3, CR2 falls in [r8, r9), and CR2 equals the live cursor (rsi on read, rdi on write). It clears AC (-262145) in the saved RFLAGS before redirecting to .Lfailed. Meanwhile, qz_copy brackets rep movsb with lfence, cld, stac/clac. That prevents turning arbitrary kernel page faults into silent errors.
Fatal IST isolation (vectors.S): Vectors 2 (NMI), 8 (#DF), and 18 (#MC) coming from CPL3 jump to .Lfatal_user rather than qz_user_trap, keeping emergency stacks disjoint (__df_guard, __nmi_guard, __mc_guard in x86.ld) and preventing a user fault from returning through the ordinary fault-reply path.
Unified syscall/trap state (ring.S): qz_syscall constructs the exact 176-byte Frame layout on the kernel stack and returns via qz_enter (iretq), avoiding sysretq canonical-address/selector pitfalls at this stage.
Zero-dependency core & compiler guardrails (Cargo.toml, layering.json):
quartz-core, quartz-abi, quartz-boot, and orion-elf are safe-leaf (#![forbid(unsafe_code)]) with only sha2 allowed externally (in quartz-boot).
[profile.release] keeps overflow-checks = true and panic = "abort".
unsafe_op_in_unsafe_fn = "deny" and clippy::undocumented_unsafe_blocks = "deny" are enforced workspace-wide.

Pre-M3 hardening solved the hardest early microkernel bugs
The USER-E* and USER-F* cards addressed problems most hobby kernels never touch until too late:
Non-recycled lineage IDs separate from handle slots (USER-E3) and synchronous revocation before slot reference release (USER-F7) (even if ordinary user unmap fails).
Precharged allocation discipline (USER-E9, docs/decisions/core-storage.md): Separating steady-state trap/lookup/copy/revoke from allocation, and requiring a payer for dynamic kernel storage so user exhaustion cannot panic or DoS the kernel.
Code authority separation (USER-D9): Splitting VmoCreate from EXECUTE via CodeFactory + one-way VmoSeal (refusing if writable CPU or DMA aliases exist).
Mutation/omission tests (USER-F5): Deliberately disabling individual guards (W^X, quota, generation, copy checks, CS/SS/flags) to prove the test suite actually catches regressions.
Panic-site tracking (docs/decisions/panic-sites.txt + USER-F11): Auditing fail-stop sites against an expected inventory.



a good kernel design with well-above-average code
The core has no unsafe, and the unsafe HAL code is small and justified.
Handles can't be reused after going stale, and revoking one really removes its mappings.
W^X is enforced per physical frame, including DMA.
Failure paths roll back cleanly and are tested. All kernel, ABI, boot, ELF and runtime host tests pass.
The agent idea of narrow rights plus reviewed copy-on-write edits is your real differentiator