# Orion OS & Quartz Microkernel: Complete Architecture & Implementation Blueprint

## 1. Executive Vision & Core Philosophy

**Orion OS** is a future-ready, agent-native operating system powered by **Quartz**, a capability-based microkernel written in Rust. Designed from a clean slate to boot on both **UEFI bare-metal laptops** and **QEMU**, Orion OS replaces legacy ambient-authority POSIX security models with unforgeable cryptographic/kernel-enforced capabilities, isolates hardware drivers and system services in user space (Ring 3), and embeds first-class AI agent execution (Claude & Codex via raw HTTP/2 + TLS 1.3 SDKs) directly into the desktop shell and file system.

### Core Architectural Pillars
* **Quartz Microkernel (Ring 0):** Minimalist, capability-based microkernel written primarily in **100% safe Rust**, isolating hardware-specific `unsafe` Rust and `asm!` behind strictly audited HAL (Hardware Abstraction Layer) boundaries.
* **Zero Ambient Authority:** No global root (`uid=0`) or ambient filesystem paths. Every resource (memory frames, IRQ lines, MMIO regions, IPC endpoints, network sockets, storage extents, and LLM API keys) is accessed exclusively via explicit **Capability Tokens (`CapId`)** stored in per-process Capability Spaces (`CSpace`).
* **User-Space System Services (Ring 3):** Disk drivers, network stacks, filesystems, the Wayland-inspired compositor, and the AI Agent Runtime run as unprivileged, isolated user-space processes communicating via zero-copy shared-memory rings and synchronous/asynchronous IPC.
* **Agent-Native OS & Copy-on-Write Workspace:** Native integration with **Anthropic Claude** and **OpenAI Codex** over a clean, zero-dependency Rust TLS/HTTP client SDK, backed by a Copy-on-Write (CoW) snapshot filesystem enabling instant sandboxed branching ("agent worktrees") before agents modify system state.
* **Dual-Target Boot (QEMU & Real UEFI Laptops):** Unified boot pipeline using the **Limine** or **UEFI Stub (`uefi-rs`)** protocol supporting GOP (Graphics Output Protocol) linear framebuffers, ACPI table discovery, NVMe/AHCI storage, PS/2 & USB HID input, and VirtIO + Intel/Realtek NICs.

---

## 2. System Architecture Overview

```text
+-----------------------------------------------------------------------------------+
|                        RING 3: USER SPACE (ISOLATED SERVERS)                      |
|                                                                                   |
|  +-----------------------+  +-----------------------+  +-----------------------+  |
|  |   Orion Compositor    |  |   Agent Daemon (AID)  |  |  Installer & Login UI |  |
|  | (Slint/Softbuffer/UI) |  |  Claude / Codex SDKs  |  |  Partition & Provision|  |
|  +-----------+-----------+  +-----------+-----------+  +-----------+-----------+  |
|              |                          |                          |              |
|  +-----------v--------------------------v--------------------------v-----------+  |
|  |                     Orion System Bus & Capability Broker                    |  |
|  +-----------+--------------------------+--------------------------+-----------+  |
|              |                          |                          |              |
|  +-----------v-----------+  +-----------v-----------+  +-----------v-----------+  |
|  |    VFS & OrionFS      |  |    NetStack Server    |  |   Device Drivers      |  |
|  | (CoW Snapshots/GPT)   |  |  (smoltcp + rustls)   |  | (NVMe, VirtIO, HID)   |  |
|  +-----------+-----------+  +-----------+-----------+  +-----------+-----------+  |
+--------------|--------------------------|--------------------------|--------------+
               | Shared Memory Rings      | IPC Syscalls             | IRQ / MMIO Caps
+--------------v--------------------------v--------------------------v--------------+
|                        RING 0: QUARTZ MICROKERNEL (RUST)                          |
|                                                                                   |
|  +-----------------------------------------------------------------------------+  |
|  | Safe Rust Core: CSpace Manager | IPC Router | Scheduler | VMM | Frame Alloc |  |
|  +-----------------------------------------------------------------------------+  |
|  | Unsafe HAL & Glue: x86_64/aarch64 GDT/IDT | Page Tables | Syscall | asm!    |  |
|  +-----------------------------------------------------------------------------+  |
+-----------------------------------------------------------------------------------+
               |
+--------------v--------------------------------------------------------------------+
|                     HARDWARE / FIRMWARE (UEFI LAPTOP / QEMU)                      |
|         UEFI GOP Framebuffer | ACPI / PCIe | NVMe / AHCI | xHCI / PS2 | NIC       |
+-----------------------------------------------------------------------------------+
```

---

## 3. Repository Directory Structure

Starting from an empty workspace, organize the monorepo as a Cargo workspace with strict separation between `no_std` kernel targets, shared ABI definitions, and user-space servers:

```text
orion-os/
├── Cargo.toml                     # Workspace root (kernel, shared, userland)
├── rust-toolchain.toml            # Nightly toolchain + rust-src + llvm-tools
├── Makefile / justfile            # Build, ISO/IMG creation, QEMU & USB flash targets
├── targets/
│   ├── x86_64-quartz.json         # Custom bare-metal target spec (soft-float, red-zone disabled)
│   └── x86_64-orion-user.json     # User-space Ring 3 target spec
├── shared/
│   └── orion-abi/                 # #![no_std] Syscall numbers, IPC message layouts, CapRights
├── kernel/                        # QUARTZ MICROKERNEL (Ring 0)
│   ├── src/
│   │   ├── main.rs                # Kernel entry point (kmain), subsystem initialization
│   │   ├── arch/                  # [UNSAFE + ASM] Architecture-specific code
│   │   │   └── x86_64/
│   │   │       ├── boot.S         # Entry stub, stack setup, higher-half jump
│   │   │       ├── gdt.rs         # Global Descriptor Table & TSS
│   │   │       ├── idt.rs         # Interrupt Descriptor Table & trap frames
│   │   │       ├── paging.rs      # 4-level page table manipulation (CR3)
│   │   │       ├── syscall.S      # Fast SYSCALL/SYSRET register save/restore
│   │   │       └── apic.rs        # Local APIC timer & I/O APIC routing
│   │   ├── cap/                   # [SAFE RUST] Capability engine
│   │   │   ├── cspace.rs          # Two-level radix capability table per process
│   │   │   ├── object.rs          # KernelObject enum (Endpoint, Frame, Irq, Thread, VSpace)
│   │   │   └── rights.rs          # Bitflags (READ, WRITE, GRANT, REVOKE, MAP)
│   │   ├── mem/                   # [SAFE RUST] Physical & Virtual Memory Managers
│   │   │   ├── frame.rs           # Buddy / bitmap physical frame allocator
│   │   │   └── vspace.rs          # Safe address space region & capability mapper
│   │   ├── sched/                 # [SAFE RUST] Preemptive priority + time-slice scheduler
│   │   │   ├── thread.rs          # TCB (Thread Control Block) & state machine
│   │   │   └── runqueue.rs        # Per-CPU runqueues & IPC direct-switch optimization
│   │   └── ipc/                   # [SAFE RUST] Synchronous & Async Notification IPC
│   │       ├── endpoint.rs        # Blocking send/recv with capability transfer
│   │       └── notification.rs    # Lock-free bitmask signaling for IRQs & ring buffers
├── boot/
│   └── uefi-loader/               # UEFI bootloader (uefi-rs) -> loads Quartz + InitRD
├── servers/                       # RING 3 SYSTEM SERVERS
│   ├── init/                      # Root task (receives initial boot capabilities, spawns servers)
│   ├── pci-bus/                   # PCIe configuration space enumerator & BAR cap delegator
│   ├── dev-block/                 # NVMe (bare-metal laptop) & VirtIO-Blk (QEMU) driver
│   ├── dev-input/                 # PS/2 + USB xHCI HID keyboard/mouse driver
│   ├── dev-net/                   # VirtIO-Net (QEMU) & Intel e1000e/iwlwifi driver
│   ├── fs-orion/                  # GPT parser, FAT32 (ESP), & OrionFS (CoW filesystem)
│   ├── net-stack/                 # User-space TCP/IP stack (smoltcp) + DNS + TLS 1.3 (rustls)
│   ├── compositor/                # Window manager, linear framebuffer renderer, Login & Installer
│   └── agent-daemon/              # Claude & Codex raw HTTP/2 SDK runtime & OS tool executor
└── apps/
    ├── terminal/                  # Built-in terminal emulator
    ├── agent-chat/                # Native "Talk to Claude / Codex" desktop overlay & workspace app
    └── installer/                 # Live-USB to NVMe disk partitioner & OS installer
```

---

## 4. Quartz Microkernel Design (Safe Rust + Minimal Unsafe)

### 4.1 Safe vs. Unsafe Boundary Strategy
To guarantee memory safety and auditability, Quartz enforces a strict crate/module boundary:
* **Unsafe Boundary (`kernel/src/arch/`):** Isolated to ~1,200 lines of `unsafe` Rust and `core::arch::global_asm!`. Responsible strictly for CPU control registers (`CR0`, `CR3`, `CR4`, `EFER`), MSRs (`STAR`, `LSTAR`, `FMASK`), GDT/IDT loading, context-switch assembly, and port/MMIO volatile reads/writes.
* **Safe Core (`cap/`, `mem/`, `sched/`, `ipc/`):** Compiled with `#![forbid(unsafe_code)]` at the module level where feasible, interacting with hardware state through safe wrapper types (`PhysFrame`, `VirtPage`, `UserSlicePtr` that validates user pointers lie below `0x0000_7FFF_FFFF_FFFF` before copying).

### 4.2 Capability-Based Security Model (`CSpace`)
Inspired by seL4 and Zircon, every kernel resource is represented as an internal `KernelObject` wrapped in `Arc<SpinLock<KernelObject>>` (or hazard-pointer protected structures) and referenced from user space via a 64-bit `CapId`.

```rust
bitflags::bitflags! {
    #[repr(transparent)]
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub struct CapRights: u32 {
        const READ    = 1 << 0;
        const WRITE   = 1 << 1;
        const EXECUTE = 1 << 2;
        const GRANT   = 1 << 3; // Allows transferring this capability over IPC
        const DERIVE  = 1 << 4; // Allows minting a sub-capability with attenuated rights
        const REVOKE  = 1 << 5; // Allows revoking all derived child capabilities
    }
}

pub enum KernelObject {
    UntypedMemory { phys_base: usize, size_bytes: usize, watermark: usize },
    PageFrame { phys_addr: usize, order: u8 },
    VSpace { pml4_frame: PhysFrame },
    Thread { tcb_id: ThreadId },
    Endpoint { queue: EndpointQueue },
    Notification { word: AtomicU64 },
    IrqHandler { gsi: u32, bound_notification: Option<CapId> },
    MmioRegion { phys_base: usize, len: usize },
    IoPortRange { start: u16, end: u16 },
}
```

* **Attenuation & Derivation Tree:** When `init` boots, it receives capabilities to all physical RAM (`UntypedMemory`), PCIe MMIO space, ACPI tables, and the UEFI GOP framebuffer. `init` splits these into smaller `MmioRegion` and `IrqHandler` capabilities with attenuated `CapRights` and grants them to individual drivers (e.g., `dev-block` gets *only* the NVMe BAR0 MMIO capability and NVMe MSI-X IRQ capability—it cannot read keyboard buffers or network packets).

### 4.3 Core Syscall ABI (`shared/orion-abi`)
Quartz exposes a minimal, orthogonal set of **12 system calls** invoked via `syscall` on x86_64:

| Syscall ID | Name | Arguments | Purpose |
| :--- | :--- | :--- | :--- |
| `0` | `sys_ipc_call` | `(ep_cap, msg_ptr, caps_ptr)` | Synchronous RPC send + block for reply (with direct thread switch) |
| `1` | `sys_ipc_recv` | `(ep_cap, buf_ptr, caps_out)` | Wait on an IPC endpoint and receive message + transferred caps |
| `2` | `sys_ipc_reply` | `(reply_cap, msg_ptr)` | Reply to a single-use reply capability |
| `3` | `sys_notify_signal` | `(notif_cap, bits)` | Atomic OR bits into a Notification object (non-blocking) |
| `4` | `sys_notify_wait` | `(notif_cap, mask)` | Block until `(word & mask) != 0` and clear matched bits |
| `5` | `sys_cap_derive` | `(src_cap, new_rights, badge)` | Mint a restricted or badged child capability |
| `6` | `sys_cap_revoke` | `(cap)` | Recursively invalidate all capabilities derived from `cap` |
| `7` | `sys_cap_drop` | `(cap)` | Remove a capability slot from caller's `CSpace` |
| `8` | `sys_vspace_map` | `(vspace_cap, frame_cap, vaddr, flags)` | Map a physical frame capability into a virtual address space |
| `9` | `sys_vspace_unmap` | `(vspace_cap, vaddr)` | Unmap page and shoot down TLB |
| `10` | `sys_thread_create` | `(vspace_cap, entry, stack, arg)` | Spawn a new Ring 3 execution thread |
| `11` | `sys_yield` | `()` | Voluntarily yield remaining scheduler time slice |

### 4.4 Preemptive Scheduler & Direct IPC Switch
* **Timer Tick:** Local APIC configured in TSC-Deadline or periodic mode firing every **2 ms** (`500 Hz`) for interactive UI responsiveness.
* **IPC Fastpath:** When a client calls `sys_ipc_call` on a server waiting in `sys_ipc_recv`, Quartz bypasses the global runqueue and performs a **direct context switch** into the server thread, donating the client's remaining time slice. This keeps microkernel RPC latency under ~1–2 microseconds.

---

## 5. Boot Sequence: QEMU & Real UEFI Laptops

To run identically on QEMU (`OVMF.fd`) and modern x86_64 laptops (Intel/AMD UEFI firmware):

1. **UEFI Bootloader (`boot/uefi-loader`):**
   * Built targeting `x86_64-unknown-uefi` using the `uefi` crate.
   * Queries UEFI **GOP (Graphics Output Protocol)** to select the highest native resolution (e.g., `1920x1080` or `2560x1600` BGRA8888) and records the physical framebuffer base, stride, and pixel format.
   * Locates the **ACPI RSDP** table pointer (crucial for finding APIC/MADT, HPET, and PCIe MCFG ECAM base addresses on real laptops).
   * Loads `quartz.elf` (microkernel) and `initrd.tar` (containing `init`, drivers, `fs-orion`, `net-stack`, `compositor`, and `agent-daemon`) into physical memory.
   * Calls `ExitBootServices()`, retrieves the final UEFI Memory Map, maps Quartz into the higher half (`0xFFFF_8000_0000_0000`), and jumps to `kmain(boot_info: &'static BootInfo)`.
2. **Hardware Discovery (`servers/pci-bus`):**
   * Parses ACPI `MCFG` tables to memory-map PCIe Enhanced Configuration Access Mechanism (ECAM) space.
   * Enumerates PCIe Bus/Device/Function (`BDF`), matching `VendorID:DeviceID` and `Class/Subclass` codes:
     * `01:08:02` -> **NVMe Controller** (real laptops & QEMU `-device nvme`)
     * `01:06:01` -> **AHCI SATA Controller** (older laptops & QEMU)
     * `0C:03:30` -> **xHCI USB 3.0 Controller** (laptop built-in keyboards/trackpads & USB drives)
     * `02:00:00` -> **Ethernet / Wi-Fi NIC** (`VirtIO-Net` `1AF4:1000`, Intel `e1000e`, or Intel `iwlwifi`)

---

## 6. Device Drivers & Persistent Storage Stack

### 6.1 Storage Drivers (`servers/dev-block`)
* **NVMe Driver (Primary for Laptops & QEMU):**
  * Maps NVMe BAR0 MMIO registers via `MmioRegion` capability.
  * Allocates DMA-safe physical frames (`PageFrame` capabilities with physical addresses exposed to the driver) for the **Admin Submission/Completion Queues (ASQ/ACQ)** and **I/O Submission/Completion Queues (IOSQ/IOCQ)**.
  * Uses MSI-X interrupts bound to a Quartz `Notification` capability for asynchronous block read/write completion.
* **VirtIO-Blk Driver (QEMU Fastpath):**
  * Implements VirtIO 1.2 split virtqueues over PCIe MMIO for rapid QEMU development iteration.

### 6.2 Input Drivers (`servers/dev-input`)
* **PS/2 (i8042) Driver:** Handles IRQ 1 (keyboard scancode set 1/2) and IRQ 12 (mouse packets) for QEMU and legacy laptop keyboards.
* **USB xHCI + HID Driver:** Initializes xHCI command/event rings, enumerates USB HID boot-protocol keyboards and mice/touchpads, and publishes unified `InputEvent` structs (`KeyDown`, `KeyUp`, `PointerMove`, `PointerButton`) to the Compositor over an IPC ring buffer.

### 6.3 Persistent File System (`servers/fs-orion`)
* **Partitioning:** Full **GPT (GUID Partition Table)** reader and writer (required for the OS Installer).
* **Dual Filesystem Support:**
  1. **FAT32 Driver:** Reads and writes the UEFI System Partition (`/boot/efi/EFI/BOOT/BOOTX64.EFI`) so the installer can register Orion OS as a bootable OS on real laptops.
  2. **OrionFS (Copy-on-Write B-Tree / Extent Filesystem):**
     * Inspired by ZFS/Btrfs Merkle-tree CoW design.
     * Every write allocates new blocks and updates parent pointers up to a transactional **Superblock Ring** (alternating atomic commits for crash safety).
     * **Native Agent Snapshots:** Before an AI agent executes file modifications or shell commands, `agent-daemon` sends a 1-millisecond `create_snapshot("pre-agent-task")` IPC to `fs-orion`. If the user rejects the agent's changes, the filesystem rolls back instantaneously.

---

## 7. Networking & Raw HTTP/2 + TLS 1.3 Agent SDK

### 7.1 User-Space Network Stack (`servers/net-stack`)
* **Link Layer (`dev-net`):** Zero-copy RX/TX descriptor rings shared between `dev-net` (VirtIO-Net for QEMU; Intel `e1000e` / `iwlwifi` firmware loader for laptops) and `net-stack`.
* **TCP/IP & DHCP/DNS (`smoltcp`):** Pure-Rust `#![no_std]` TCP/IP stack handling DHCPv4/v6 lease acquisition, ARP, IPv4/IPv6 routing, TCP congestion control, and UDP DNS resolution (`1.1.1.1` / `8.8.8.8` / DHCP DNS).
* **TLS 1.3 (`rustls` + `ring`/`aws-lc-rs`):** Pure-Rust TLS 1.3 client bundled with Mozilla's root CA certificate store (`webpki-roots`), exposing a clean capability-scoped `TlsStream` IPC service so applications never handle raw sockets unless granted a `NetConnectCap("api.anthropic.com:443")` capability.

### 7.2 Built-In Claude & Codex Raw HTTP SDK (`servers/agent-daemon`)
Rather than relying on heavy Node.js or Python runtimes, Orion OS includes a native, zero-overhead Rust **Agent SDK** (`orion-agent-sdk`) speaking raw HTTP/1.1 & HTTP/2 + Server-Sent Events (SSE) over `TlsStream`:

```rust
pub enum AgentProvider {
    AnthropicClaude {
        api_key_cap: CapId, // Sealed credential capability
        model: String,      // e.g., "claude-sonnet-4-6" / "claude-opus-4-6"
    },
    OpenAiCodex {
        api_key_cap: CapId,
        model: String,      // e.g., "gpt-5.3-codex" / "codex-mini"
    },
}

pub struct AgentToolCall {
    pub call_id: String,
    pub tool_name: String,       // "fs_read", "fs_write", "exec_sandbox", "ui_spawn"
    pub arguments_json: String,
}
```

#### Raw HTTP Protocol Implementation Details
1. **Anthropic Claude Messages API (`/v1/messages`):**
   * Constructs raw HTTP `POST` requests with headers `x-api-key`, `anthropic-version: 2023-06-01`, `content-type: application/json`, and `"stream": true`.
   * Parses incoming `text/event-stream` (`event: content_block_delta`, `event: tool_use`, `event: message_stop`) in a non-blocking state machine, streaming tokens directly to the desktop UI at 60+ FPS.
2. **OpenAI Codex / Responses API (`/v1/responses` & `/v1/chat/completions`):**
   * Constructs raw HTTP `POST` requests with `Authorization: Bearer <token>`, supporting streaming deltas (`response.output_text.delta`, `response.function_call_arguments.delta`) and structured tool execution loops.
3. **Capability-Scoped Agent Sandboxing:**
   * When an agent invokes a tool (e.g., `fs_write` or `run_command`), `agent-daemon` spawns a temporary child process whose `CSpace` contains **only** a CoW snapshot capability to the target workspace directory—preventing prompt-injected agents from accessing user API keys, `/boot`, or unrelated personal files.

---

## 8. Graphical Windowing System, Login Screen & OS Installer

### 8.1 Compositor & UI Toolkit (`servers/compositor`)
* **Rendering Pipeline:**
  * Receives the UEFI GOP physical framebuffer capability from `init`.
  * Maintains an off-screen double-buffered ARGB surface in RAM, compositing dirty rectangles using SIMD-accelerated blitting (`softbuffer` / `tiny-skia` or `Slint` software renderer) before flushing to VRAM.
  * Supports damage tracking so idle desktops consume near-zero CPU.
* **Window Management:**
  * Hybrid **tiling + floating window manager** with client-side shared-memory framebuffers (`ShmSurfaceCap`). Clients draw into their own memory-mapped `PageFrame` capability and send a `CommitFrame` IPC to the compositor.
  * Global system hotkey (`Super + Space` or `Super + A`) summons the **Orion Agent Overlay** from anywhere in the OS.

### 8.2 Login Screen & Credential Vault (`orion-login`)
* Displays on boot once `compositor` and `fs-orion` initialize.
* Authenticates local user accounts via **Argon2id** password hashing stored in `/system/accounts.db`.
* Upon successful login, derives a user encryption key to unlock the **Sealed Capability Vault** containing stored `ANTHROPIC_API_KEY` and `OPENAI_API_KEY` secrets, minting restricted `ApiKeyCap` tokens for `agent-daemon`.

### 8.3 Live-USB to Disk OS Installer (`apps/installer`)
Allows booting Orion OS from a USB flash drive on a real laptop and installing permanently onto an internal NVMe/SATA SSD:
1. **Disk Enumeration:** Queries `dev-block` for available block devices (displaying model name, capacity, and current partition table).
2. **Partitioning:**
   * Writes a fresh **GPT** header.
   * **Partition 1 (512 MiB):** EFI System Partition (`FAT32`, GUID `C12A7328-F81F-11D2-BA4B-00A0C93EC93B`).
   * **Partition 2 (Remaining Space):** OrionFS Root Partition (formatted with initial CoW Superblock).
3. **System Installation:**
   * Copies `BOOTX64.EFI`, `quartz.elf`, and `initrd.tar` onto the newly formatted EFI System Partition.
   * Initializes `/system`, `/users`, and `/workspaces` directories on OrionFS.
   * Prompts the user to create their primary username/password and optionally enter their Claude/Codex API keys.

---

## 9. Phased Implementation Roadmap (From Empty Folder to Bootable OS)

### Phase 1: Bootable Quartz Microkernel & Serial/Framebuffer Output (Weeks 1–2)
* Configure `rust-toolchain.toml` (`nightly`, `rust-src`, `llvm-tools-preview`).
* Implement `boot/uefi-loader` to boot under QEMU OVMF and a UEFI laptop, acquire GOP framebuffer + ACPI RSDP, and jump to `quartz.elf`.
* Implement `kernel/src/arch/x86_64` (`GDT`, `IDT`, physical frame allocator, 4-level paging, APIC timer) and verify kernel panic/log output on both QEMU serial (`COM1`) and on-screen framebuffer console.

### Phase 2: Capabilities, Syscalls & User-Space `init` (Weeks 3–4)
* Implement `CSpace`, `CapRights`, `sys_ipc_call/recv/reply`, `sys_notify_signal/wait`, and `sys_vspace_map`.
* Build `servers/init` and pack into `initrd.tar`.
* Verify Ring 0 -> Ring 3 `sysretq` transition and round-trip IPC echo test between two isolated user-space processes.

### Phase 3: Hardware Drivers & Persistent Storage (Weeks 5–7)
* Implement `servers/pci-bus` ACPI MCFG scanner.
* Build `servers/dev-input` (PS/2 + USB xHCI HID) so keyboard typing and mouse cursor movement work on both QEMU and real laptop hardware.
* Build `servers/dev-block` (VirtIO-Blk + NVMe) and `servers/fs-orion` (GPT + FAT32 + OrionFS CoW snapshots).

### Phase 4: Graphical Compositor, Login Screen & Installer (Weeks 8–10)
* Build `servers/compositor` with double-buffered GOP blitting, window decorations, mouse cursor, and shared-memory client surfaces.
* Build `orion-login` (Argon2id login screen + key vault unlock) and `apps/terminal`.
* Build `apps/installer` and test full end-to-end USB boot -> NVMe partitioning -> bare-metal laptop reboot.

### Phase 5: Network Stack & Native Claude / Codex Agent Integration (Weeks 11–12)
* Integrate `smoltcp` + `rustls` into `servers/net-stack` over `VirtIO-Net` / Intel NIC drivers.
* Implement `servers/agent-daemon` with raw HTTP/2 + SSE streaming clients for Anthropic Claude and OpenAI Codex.
* Wire up `apps/agent-chat` (`Super + A` overlay + file context menu *"Ask Claude/Codex"*) with automatic OrionFS CoW snapshot creation and diff review/rollback UI.

---

## 10. Quick-Start Build & QEMU Verification Commands

Once the initial skeleton files are generated in this directory, the entire OS builds and boots in QEMU with a single workflow:

```bash
# 1. Build UEFI bootloader, Quartz microkernel, and Ring 3 user servers
cargo build --release --package uefi-loader --target x86_64-unknown-uefi
cargo build --release --package quartz --target targets/x86_64-quartz.json
cargo build --release --workspace --exclude uefi-loader --exclude quartz --target targets/x86_64-orion-user.json

# 2. Package initrd.tar and create bootable GPT disk image (orion.img)
python3 scripts/mkimage.py --efi target/x86_64-unknown-uefi/release/uefi-loader.efi \
                           --kernel target/x86_64-quartz/release/quartz \
                           --out build/orion.img

# 3. Boot in QEMU with UEFI (OVMF), NVMe storage, VirtIO-Net, and KVM acceleration
qemu-system-x86_64 \
  -machine q35,accel=kvm -cpu host -m 2048M -smp 4 \
  -drive if=pflash,format=raw,readonly=on,file=/usr/share/OVMF/OVMF_CODE.fd \
  -drive id=disk0,file=build/orion.img,if=none,format=raw \
  -device nvme,serial=ORION001,drive=disk0 \
  -netdev user,id=net0 -device virtio-net-pci,netdev=net0 \
  -serial stdio
```

### Deploying to a Real Laptop (USB Live / Install Media)
```bash
# Flash the raw GPT image directly to a USB drive (replace /dev/sdX carefully)
sudo dd if=build/orion.img of=/dev/sdX bs=4M status=progress oflag=sync
```
