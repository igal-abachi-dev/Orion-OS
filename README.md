# Orion-OS
Orion-OS - future-ready ai native OS with Quartz kernel: a capability-based Rust microkernel 
with a modern desktop and installer , apps runs in wasm sandbox

---
 **Orion-OS**  a modern, zero-trust, capability-based microkernel OS written in **Rust** (`#![no_std]`), designed to boot on both QEMU and real UEFI laptops (`x86_64`, arch-abstracted for `aarch64`), run isolated Ring 3 drivers and a Copy-on-Write (CoW) filesystem, render a graphical desktop compositor with login/installer, and host autonomous AI agents (Claude/Codex) inside strict capability-scoped sandboxes.


---

## 1. Core Components 
- Quartz — capability-based Rust microkernel, memory management, IPC, SMP scheduling and hardware isolation.
- Boot and drivers — x86-64 and ARM64 QEMU, UEFI, NVMe, USB, networking and your specific X570 hardware.
- OrionFS — persistent CoW storage, snapshots and crash recovery.
- Desktop — graphical installer, login, compositor, applications and updates.
- Claude and Codex — native HTTPS SDK, sandboxed agents, Chrome integration and permission controls.
- Long-term roadmap — desktop migration(from windows 10/11,linux/macOs), and support for: servers/hpc, laptops(and touch) and mobile devices.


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
