# NovaOS — Capability-Based Rust Microkernel

**Codename:** NovaOS  
**Status:** Prototype / Blueprint (skeleton)  
**Date:** 2026-12-18  
**Language:** Rust (safe-by-default, minimal `unsafe` + ASM)  
**Model:** Capability-based microkernel (seL4-inspired)  
**Boot:** UEFI (real hardware + QEMU/OVMF)

---

## 1. Vision

NovaOS is a future-ready, capability-based microkernel operating system written primarily in safe Rust. The Trusted Computing Base (TCB) is deliberately minimal. All drivers, filesystems, windowing, networking, and AI agent services run in isolated userspace processes that communicate exclusively via capability-mediated IPC.

Key differentiators:

- **Capability security** as the sole access-control mechanism (no ambient authority, no global root).
- **Mostly safe Rust** — unsafe is confined to architecture-specific paging, interrupt entry, and a handful of performance-critical primitives.
- **UEFI-native** from day one (no legacy BIOS path required).
- **Built-in agent runtime** that can talk to Claude / OpenAI-compatible endpoints over raw HTTP (userspace network stack + TLS).
- Graphical shell with login + first-boot installer.
- Persistent storage via a simple capability-aware filesystem.

This document is the living architecture blueprint. The accompanying repository is a compilable skeleton that demonstrates structure, boot path, and the major subsystem boundaries.

---

## 2. High-Level Architecture

```
┌─────────────────────────────────────────────────────────────────┐
│                        Userspace                                │
│  ┌──────────┐  ┌──────────┐  ┌──────────┐  ┌──────────────────┐ │
│  │  Shell / │  │  Window  │  │  Agent   │  │  Installer /     │ │
│  │  Login   │  │  Server  │  │  Runtime │  │  First-boot      │ │
│  └────┬─────┘  └────┬─────┘  └────┬─────┘  └────────┬─────────┘ │
│       │             │             │                  │          │
│  ┌────▼─────────────▼─────────────▼──────────────────▼────────┐ │
│  │              Capability IPC / System Calls                 │ │
│  └────────────────────────────┬───────────────────────────────┘ │
│                               │                                 │
│  ┌────────────┐  ┌────────────▼───┐  ┌────────────┐  ┌───────┐ │
│  │ Disk Driver│  │ Keyboard/Mouse │  │ Net Driver │  │  FS   │ │
│  │ (userspace)│  │ (userspace)    │  │ (userspace)│  │Server │ │
│  └────────────┘  └────────────────┘  └────────────┘  └───────┘ │
└───────────────────────────────┬─────────────────────────────────┘
                                │ syscalls / IPC
┌───────────────────────────────▼─────────────────────────────────┐
│                     Microkernel (Nova Core)                     │
│  • Capability table / CNode management                          │
│  • Address-space (VSpace) & Untyped memory                      │
│  • Threads / scheduling                                         │
│  • IPC endpoints & notifications                                │
│  • Interrupt routing (IRQ capabilities)                         │
│  • Minimal arch support (x86_64 first)                          │
└───────────────────────────────┬─────────────────────────────────┘
                                │
┌───────────────────────────────▼─────────────────────────────────┐
│                    Hardware / Firmware                          │
│  UEFI → ExitBootServices → Kernel entry                         │
│  Framebuffer (GOP), ACPI, APIC, PCI, virtio / real devices      │
└─────────────────────────────────────────────────────────────────┘
```

### Design Principles

1. **Least privilege by construction** — every resource is reached only through a capability.
2. **Small TCB** — kernel does mechanism, not policy. Drivers and services are restartable userspace components.
3. **Safe Rust first** — `unsafe` blocks are documented, reviewed, and kept as small as possible.
4. **Capability transfer & attenuation** — rights can only be reduced, never increased.
5. **Explicit IPC contracts** — messages are typed at the language level where practical.
6. **Boot-to-desktop path** — the skeleton aims for a visible login screen under QEMU as early as possible.

---

## 3. Capability Model (Core)

Inspired by seL4 / L4 / Rux / Magnetite.

### Kernel Objects

| Object          | Description                                      | Typical Rights                  |
|-----------------|--------------------------------------------------|---------------------------------|
| Untyped         | Raw memory that can be retyped                   | Retype, Revoke                  |
| CNode           | Capability node (table of capabilities)          | Mint, Move, Delete, Recycle     |
| TCB             | Thread Control Block                             | Read, Write, Grant, Control     |
| Endpoint        | Synchronous IPC endpoint                         | Send, Receive, Grant            |
| Notification    | Asynchronous signal / event                      | Signal, Wait                    |
| VSpace / Page   | Address space & page-table objects               | Map, Unmap                      |
| IRQ             | Interrupt source                                 | Ack, Get                        |
| Frame           | Physical page frame                              | Map, Read, Write                |

### Capability Invocation

- Capabilities live in CNodes owned by a thread’s CSpace.
- Invocation is performed by a single system call that takes a capability pointer (CPtr) + message registers.
- Rights are checked on every invocation; attenuation happens at mint/transfer time.
- Revocation is recursive through the capability derivation tree (or generation-based for performance).

### Memory Management

- All kernel objects are carved from Untyped memory held by a task.
- The kernel never performs unbounded heap allocation for objects after early boot.
- Physical memory is handed off from UEFI memory map → root Untyped → user tasks.

---

## 4. Boot Path

1. **UEFI Application** (`bootloader` crate / custom UEFI entry)
   - Obtains Graphics Output Protocol (GOP) framebuffer.
   - Builds memory map.
   - Loads kernel ELF (or uses embedded kernel via artifact dependency).
   - Sets up initial page tables / higher-half mapping.
   - Calls `ExitBootServices`.
   - Jumps to kernel entry with a `BootInfo` structure (framebuffer, memory map, ACPI RSDP, etc.).

2. **Kernel Early Init**
   - Serial / framebuffer console.
   - Identity / higher-half paging finalization.
   - GDT / IDT / TSS / APIC.
   - Physical memory allocator from UEFI map → root Untyped.
   - Create initial CNode / root task.
   - Start userspace init process (or embedded “init” that becomes the first server).

3. **Userspace Bootstrap**
   - `init` receives a capability to the root CNode and a set of initial capabilities (framebuffer, IRQ controllers, PCI config, etc.).
   - Spawns driver processes and the window server.
   - Mounts filesystem, starts network stack, launches login / installer.

Target platforms:
- QEMU + OVMF (primary development).
- Real x86_64 UEFI laptops (Secure Boot off for prototype; later signed).

---

## 5. Subsystems

### 5.1 Microkernel (`kernel/`)

- Architecture layer (`arch/x86_64/`): paging, interrupts, context switch, SMP bring-up (future).
- Capability & object management.
- Scheduler (initially cooperative or simple priority; later MCS-style).
- IPC paths (synchronous endpoints + notifications).
- Syscall surface (minimal, capability-oriented).

### 5.2 Drivers (Userspace)

| Driver       | Responsibility                          | Notes                              |
|--------------|-----------------------------------------|------------------------------------|
| `disk`       | Block device (virtio-blk / AHCI / NVMe) | Provides Frame / Block capabilities |
| `keyboard`   | PS/2 or USB HID                         | Event stream via Notification/Endpoint |
| `network`    | virtio-net / e1000 / real NIC           | Provides packet endpoints          |
| `framebuffer`| GOP / native modesetting                | Shared Frame capability to window server |

Drivers run with only the capabilities they need (IRQ, MMIO pages, PCI config space).

### 5.3 Persistent Storage

- Simple extent-based or log-structured filesystem (prototype: “NovaFS”).
- FS server holds the disk capability and exports directory / file capabilities.
- Userspace applications never see raw block devices unless granted the capability.

### 5.4 Graphical Windowing System

- Framebuffer-backed compositor (software first; later GPU acceleration).
- Window server owns the primary framebuffer capability.
- Clients receive shared memory or damage-region capabilities.
- Basic UI toolkit for login screen, installer, and shell.
- Input events multiplexed from keyboard/mouse drivers.

### 5.5 Login & Installer

- First-boot installer detects disks, partitions, formats NovaFS, installs core image.
- Login manager authenticates (local password store initially; later capability-based auth tokens).
- Session manager starts user shell + agent runtime under the user’s capability set.

### 5.6 Built-in Agent Runtime (Claude / Codex)

- Userspace service that owns a network capability.
- Raw HTTP/HTTPS client (userspace TLS stack or minimal mbedTLS/Rustls port).
- SDK-style interface for applications and the shell:
  - Send prompt / conversation history.
  - Stream responses.
  - Tool-use / function-calling hooks (future).
- Configuration stored in the filesystem under user/home capabilities.
- No kernel involvement beyond ordinary IPC and network rights.

This makes the OS “agent-native”: every user session can talk to external models without leaving the capability model.

---

## 6. Repository Layout (Skeleton)

```
novaos/
├── ARCHITECTURE.md          # This document
├── README.md
├── Cargo.toml               # Workspace root
├── rust-toolchain.toml      # Nightly + targets
├── .cargo/config.toml
├── boot/                    # UEFI boot application / image builder
├── kernel/                  # Microkernel crate
│   ├── src/
│   │   ├── main.rs
│   │   ├── arch/x86_64/
│   │   ├── cap/
│   │   ├── ipc/
│   │   ├── mem/
│   │   ├── sched/
│   │   └── syscall/
│   └── Cargo.toml
├── libs/                    # Shared crates
│   ├── bootinfo/            # BootInfo ABI
│   ├── nova-abi/            # Syscall / IPC message definitions
│   └── ...
├── drivers/                 # Userspace drivers (stubs)
│   ├── disk/
│   ├── keyboard/
│   └── net/
├── services/                # Userspace servers
│   ├── fs/
│   ├── window/
│   ├── login/
│   ├── installer/
│   └── agent/               # Claude/Codex HTTP client
├── apps/                    # End-user programs
│   └── shell/
└── scripts/                 # Build, run-qemu, create-image helpers
```

---

## 7. Implementation Roadmap (Phased)

### Phase 0 — Skeleton (current)
- Workspace + crate structure.
- UEFI boot path that reaches a kernel entry and prints to serial / framebuffer.
- Minimal capability types and object stubs.
- Empty driver / service crates with clear interfaces.
- Architecture document (this file).

### Phase 1 — Boot & Core
- Full ExitBootServices + higher-half kernel.
- Physical memory → Untyped.
- Basic CNode / TCB / Endpoint objects.
- Simple cooperative scheduler + IPC.
- Serial console + framebuffer text output.

### Phase 2 — Drivers & Storage
- virtio-blk (QEMU) + basic AHCI.
- Keyboard (PS/2 or virtio-input).
- NovaFS prototype + FS server.
- Persistence across reboots in QEMU.

### Phase 3 — Graphics & Session
- Window server + simple compositor.
- Login screen (password).
- Installer flow (partition + format + copy system image).

### Phase 4 — Network & Agents
- virtio-net + userspace TCP/IP stack (or smoltcp).
- Agent runtime with raw HTTP client + streaming.
- Shell integration (“ask Claude …”).

### Phase 5 — Hardening & Real Hardware
- Capability derivation tree + revocation.
- IRQ capabilities, proper interrupt routing.
- SMP, preemption, priority inheritance.
- Real laptop bring-up, Secure Boot path exploration.
- Formal interface contracts / property tests.

---

## 8. Safety & Security Notes

- **Unsafe policy**: Every `unsafe` block must have a SAFETY comment explaining the invariants. Prefer safe abstractions (e.g., `x86_64` crate, custom typed MMIO wrappers).
- **No ambient authority**: Even the “root” task starts with a finite set of capabilities derived from the UEFI hand-off; it must explicitly grant subsets to children.
- **Isolation**: Drivers and services are separate address spaces. A compromised network driver cannot directly read the disk or the agent’s TLS keys unless it was given the corresponding capabilities.
- **Future**: Explore formal verification of critical capability operations (inspired by seL4 / recent Lean/Rust hybrid efforts).

---

## 9. Build & Run Targets (Planned)

```bash
# Build kernel + UEFI image
cargo build -p boot --release

# Run under QEMU + OVMF
./scripts/run-qemu.sh

# Create a bootable USB image (real hardware)
./scripts/create-usb.sh /dev/sdX
```

Exact commands will be filled in as the build system matures. Nightly Rust + `x86_64-unknown-none` / `x86_64-unknown-uefi` targets are required.

---

## 10. References & Inspiration

- seL4 capability model and verification approach.
- rust-osdev/bootloader and uefi-rs.
- Hobby Rust microkernels: Rux, Magnetite, Seraph, Silver.
- Phil Opp’s “Writing an OS in Rust” (foundational education).
- Modern UEFI practices (GOP, ExitBootServices, memory map).

---

## 11. Next Concrete Steps for Contributors

1. Flesh out `BootInfo` and the UEFI → kernel hand-off.
2. Implement a minimal capability table and `invoke` syscall.
3. Get a userspace “hello” process that receives a capability and prints via IPC.
4. Add virtio-blk and a tiny FS so the system can persist a login configuration.
5. Stand up a software framebuffer compositor and a login UI.

The skeleton in this repository is intentionally incomplete but structured so each of the above steps has a clear place to land.

---

*NovaOS — mechanisms, not policy. Capabilities, not permissions. Safe Rust, not hope.*
