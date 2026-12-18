# Orion OS: blueprint

Orion is a capability-based operating system for x86-64 UEFI machines, written in Rust. A small microkernel provides
isolation, messaging and memory. Everything else (drivers, file system, network, desktop, AI gateway) is an ordinary
process that can do only what its capabilities allow.

This document describes the design, what exists in version 0.1, what has and has not been tested, and what comes next.

## 1. Status at a glance

| Area | State in 0.1 |
|---|---|
| UEFI boot, kernel, processes, IPC, capabilities | Working |
| Drivers: NVMe, SATA (AHCI), Intel Ethernet, PS/2, USB keyboard/mouse/tablet (xHCI) | Working in the test VM |
| Persistent, crash-safe file system | Working, crash-tested |
| Desktop: compositor, lock screen, login, launcher, panel, 6 apps | Working |
| Graphical installer, boot from the installed disk | Working |
| TCP/IP, DHCP, DNS, TLS | Working; HTTPS to the real Anthropic and OpenAI servers verified |
| Assistant with Claude and Codex, tools and approvals | Agent loop tested against a mock service, **not yet with a real key** |
| Boot in QEMU | **Not tested yet** (`cargo xtask qemu` is ready for it) |
| Boot on a real laptop | **Not tested yet** |
| Multi-core, Wi-Fi, I2C touchpads, sound, suspend | Not implemented |

All boot testing so far used `orion-vm`, a small VM in this repository. It runs guest code on the real CPU, but its
firmware and devices are simulated and were written alongside the drivers. A misreading of a hardware specification
could therefore be present on both sides. QEMU with OVMF firmware is the next independent check.

## 2. Principles

1. **No ambient authority.** A process starts with a list of capabilities and nothing else. There is no root user, no
   global file tree and no "open any socket".
2. **Authority only shrinks.** A capability can be copied with fewer rights, never with more, and can be revoked.
3. **Small trusted core.** The kernel has no drivers, file system, or network code.
4. **Safe Rust by default.** `unsafe` is confined to a few named modules and denied everywhere else by the compiler.
5. **Crashes are contained.** A failing service is a dead process, not a dead machine.
6. **The agent is just another process.** It gets no special trust, and its limits are enforced by the kernel.

## 3. The big picture

```
 apps       assistant  terminal  files  monitor  settings  installer
                │          │       │       │        │          │
 session        └──────────┴── shell (lock screen, launcher, permissions) ──┘
                                     │
 services   windowd    fsd     authd     netd     llmd      init (registry, supervisor)
                │        │                 │        │
 drivers    ps2 xhci   nvme ahci        e1000e      └─ holds the API keys
                └────────┴──── devmgr (PCI) ┘
 ═══════════════════════════ system calls ═══════════════════════════════
 kernel     capabilities · IPC · scheduling · memory objects · interrupts
 hardware   x86-64, UEFI
```

Each name above the double line is a separate process with its own address space.

## 4. Boot

1. Firmware starts `\EFI\BOOT\BOOTX64.EFI` (`boot/`).
2. The loader reads the kernel, the boot archive and `ORION.CFG`, chooses a video mode, calibrates the clock, parses
   the ACPI tables and builds page tables. Doing this while firmware is available keeps it all out of the kernel.
3. It exits boot services and enters the kernel with a `BootInfo` structure (`crates/abi`).
4. The kernel sets up descriptor tables, the interrupt controller, timer and heap, then starts one process: `init`.
5. `init` starts the services. `devmgr` finds PCI devices and starts one driver process per device.
6. `fsd` mounts the volume named by `root=` in `ORION.CFG`. Without it, the system runs live from memory.

## 5. Kernel

### 5.1 Structure

| Part | Contents | `unsafe` |
|---|---|---|
| `crates/kcore` | All policy: capabilities, IPC, scheduler, memory objects, system calls | Forbidden |
| `kernel/src/arch.rs` | Entry code, page tables, APIC, ports | Allowed |
| `kernel/src/heap.rs`, one function in `console.rs` | Kernel heap, early text output | Allowed |

`kcore` reaches the machine only through the `Hal` trait, so the same code runs in ordinary `cargo test` processes.

The kernel is **event driven**. There is one kernel stack. A trap saves the user registers into the current thread, the
core updates its state, and the exit path loads whichever thread runs next. A blocked thread is plain data, never a
suspended kernel stack. The kernel runs with interrupts off and system calls are short.

### 5.2 Objects

| Object | Purpose |
|---|---|
| Process | Address space, handle table, memory limit, priority |
| Endpoint | Where a server receives requests |
| Reply | One-shot right to answer one request; can be kept and used later |
| Notification | 64 signal bits; how interrupts and "data is ready" arrive |
| Memory | Pages that can be mapped, shared, or used for DMA |
| Interrupt, Ports | One interrupt source; one range of I/O ports |
| Resource | Root of hardware authority, split by rights (interrupts, MMIO, ports, DMA, info, power, log) |

### 5.3 Capabilities

A capability is an object, a set of rights and a *badge*. Processes refer to it by a handle that includes a generation
number, so a stale handle never reaches a newer object.

- **Minting** derives a weaker copy. Rights can only be removed. A badge, once set, is permanent.
- **Badges** identify a client to a server. The kernel supplies them, so they cannot be forged.
- **Revocation** uses epochs: each capability remembers its parent's epoch, and revoking increments it. Checking is a
  short walk; a sweep then removes revoked handles, mappings and capabilities still in transit.
- **Transfer** moves a capability with a message. In Rust this is moving an owned `Handle`.

### 5.4 Messaging

`CALL` sends up to 64 KiB and four capabilities and waits for the answer. The kernel copies directly from sender to
receiver, with no buffering, so a client cannot exhaust kernel memory by sending. `RECV` waits for requests and a
notification together, which lets one thread serve clients and react to interrupts.

Two events make servers robust: a caller gets an error if the server dies, and a server is told when the last capability
with a given badge disappears, so it can clean up after a client. Large transfers use shared memory.

### 5.5 Memory and scheduling

- Pages are never writable and executable at once. NX, SMEP, SMAP and UMIP are enabled where the CPU has them.
- The kernel never dereferences a user pointer. It translates it and copies through its own mapping.
- Device-memory capabilities that overlap RAM are refused.
- Eight priorities, round robin within each, 4 ms slices, and no periodic tick. A child cannot be given a higher
  priority or memory limit than its parent.

### 5.6 System calls

`LOG CLOCK RANDOM` · `CLOSE MINT REVOKE INFO` · `EP_CREATE CALL RECV REPLY` · `NOTIF_CREATE SIGNAL WAIT` ·
`MEM_CREATE MEM_PHYS MEM_MAP MEM_UNMAP MEM_PADDR MEM_SIZE` · `PROC_CREATE PROC_GRANT THREAD_START PROC_KILL PROC_WATCH
PROC_STATUS EXIT YIELD` · `IRQ_CREATE MSI_CREATE IRQ_BIND IRQ_ACK` · `PORTS_CREATE PORT_IN PORT_OUT` · `SYS_STAT POWER`

Numbers and arguments are in `crates/abi/src/lib.rs`, the one file shared by loader, kernel and user space.

## 6. Services and what each may do

`init` holds the table below in code. It also runs the **registry**, where services publish names and clients open
them. Every process has its own registry capability, and `init` checks each name against that process's policy.

| Process | Main capabilities | Role |
|---|---|---|
| `init` | Full hardware resource | Starts and restarts services, registry, system info, power |
| `devmgr` | Interrupts, MMIO, ports, DMA; boot archive | PCI enumeration, starts drivers |
| Driver | Its own registers, one interrupt, DMA for its buffers, one publishable name | One device |
| `windowd` | Framebuffer, fonts | Compositor, keyboard and pointer |
| `fsd` | Block devices | File system |
| `authd` | File system | Accounts and passwords (Argon2id) |
| `netd` | Network card rings | TCP/IP, DHCP, DNS |
| `llmd` | Network limited to the AI providers, its own folder, `ORION.CFG` | AI gateway |
| `shell` | Desktop control, boot archive, what it hands to apps | Login, launcher, app permissions |

Application permissions are the `APPS` table in `user/apps/src/shell.rs`. Examples:

| App | May reach | Notably not |
|---|---|---|
| Assistant | Windows, the AI gateway, system info, the user's home | Network, API keys, other users |
| Files | Windows, the user's home | Network, system info |
| Installer (live only) | Windows, block devices, boot archive, power | Network, home |

`init` restarts a service that dies and gives up after repeated quick failures. Programs that were already connected
must reopen the service; see the limitations in section 12.

## 7. Storage

**OrionFS** (`crates/ofs`) is copy-on-write. Live blocks are never overwritten: a commit writes new blocks, flushes,
then switches to them by writing one of two superblocks. After a crash the previous commit is intact. Every pointer
carries a checksum of what it points to. Free space is recomputed at mount by walking the tree, which also verifies all
metadata. Changes are committed about one second after they are made, or at once on `Sync`.

A file-system capability is rooted at a directory. Paths are relative to it and `..` does not exist, so a process given
`/home/ada` cannot name anything outside it.

An installed disk has a GPT with two partitions: a FAT32 boot partition (loader, kernel, boot archive, `ORION.CFG`) and
an OrionFS system volume (`/system`, `/home/<user>`). Installer and image builder share the code in `crates/disk`.

## 8. Desktop

Applications draw into private memory and copy finished frames to a surface shared with `windowd`, which adds
decorations and shadows and redraws only what changed. Apps cannot see other windows, read keys while unfocused, or
create a lock screen; only the shell's capability allows that.

The widget kit (`user/ui`) is immediate mode: an app redraws from its state and asks "was this clicked?". Fonts are
rasterised at build time. Screens of 1440 lines or more are drawn at double scale.

## 9. Network

`netd` (using `smoltcp`) has no hardware access. It exchanges packets with the driver through two rings in shared
memory. A network capability carries an allow-list of `host:port` patterns, checked before any name lookup.

## 10. Claude and Codex

```
 user ── Assistant ──(prompt, tool results)──► llmd ──TLS──► api.anthropic.com
             │  ▲                                      └──► api.openai.com
   approval  │  └── text, tool requests
             ▼
     home folder, system info
```

- **`llmd`** is the only process that sees API keys. After start-up it exchanges its network capability for one that
  reaches only the configured providers. It supports Anthropic's Messages API and OpenAI's Responses API behind one
  provider-neutral protocol (`user/proto/src/llm.rs`), with streaming and retries.
- **The Assistant** runs the agent loop. Tools: `list_files`, `read_file`, `write_file`, `run_command`, `system_info`.
  Anything that changes files shows a preview and needs approval, unless the user allows it for that chat.
- **Prompt injection** is limited by authority rather than by asking the model nicely. A hostile file may mislead the
  model, but the Assistant has no network capability and cannot read the keys. What it reads does go to the AI provider.
- **Terminal** offers `ask`, `claude` and `codex` for quick questions.

Defaults are `claude-opus-5-5` and `gpt-6.2-sol`, both editable in Settings. Claude requests enable Anthropic's
server-side fallback, so a request one model declines may be answered by another.

## 11. Hardware

| Device | Support | Tested on |
|---|---|---|
| NVMe, SATA/AHCI (512-byte sectors) | Yes | Test VM |
| USB keyboards, mice, tablets plugged in directly | Yes | Test VM |
| PS/2 keyboard and mouse (most built-in laptop keyboards) | Yes | Test VM |
| Intel 82574L, I217, I218, I219 Ethernet | Yes | Test VM (82574L only) |
| Any UEFI framebuffer | Yes | Test VM |
| USB hubs, USB storage, Wi-Fi, I2C touchpads, sound, GPU, battery | No | |

For a first laptop test: disable Secure Boot, set storage to AHCI/NVMe rather than RAID/RST, and connect a USB mouse.
The live system runs from memory and changes nothing until the installer is confirmed.

## 12. Known limitations

**Security**
- No IOMMU support. A driver with the DMA right can reach all memory, so drivers are trusted for now.
- No kernel address randomisation and no mitigations for Meltdown/Spectre-class CPU flaws.
- API keys are stored unencrypted on the system volume. Only `fsd` and `llmd` can reach them in a running system, but
  someone with the disk can read them. There is no disk encryption.
- The loader is not signed, so Secure Boot must be off.
- TLS uses `rustls` with the pre-release `rustls-rustcrypto` provider, which has not been audited.

**Robustness**
- After a service restart, programs already connected to it keep a dead capability. In particular, `llmd` does not yet
  reconnect to a restarted `netd`, and drivers are not restarted by `devmgr`.
- Mount time grows with the amount of metadata.

**Features**
- One CPU core. User programs cannot use floating-point or SSE instructions.
- US keyboard layout, UTC time, IPv4 only, no clipboard, no third-party programs yet.

## 13. Testing

| Command | What it checks |
|---|---|
| `cargo xtask test` | Kernel core (including random system calls and leak checks), boot code, partitioning, file system (against a model, with bit flips, and with 1,500 simulated power cuts), widgets |
| `cargo xtask e2e` | Nine scripted VM sessions: assistant with approval and refusal, installation on NVMe and SATA, wrong password, persistence across reboot and power loss, USB input, recovery from a killed network service |

The mock AI service (`tests/mock_llm.py`) checks each request for valid roles, answered tool calls and an append-only
history. The end-to-end tests need Windows with the Windows Hypervisor Platform feature, and Python.

## 14. Repository map

```
boot/              UEFI loader
kernel/            kernel binary: machine-specific code
crates/abi         shared contract: system calls, rights, boot structures
crates/kcore       kernel logic, no unsafe
crates/bootcore    ELF, ACPI, page tables, boot archive
crates/disk        GPT and FAT32
crates/ofs         OrionFS
user/ostd          user-space runtime: owned handles, IPC, spawn, heap
user/proto         all protocols
user/ui            canvas, fonts, widgets
user/drivers       devmgr and drivers
user/servers       init, windowd, fsd, authd, netd, llmd
user/apps          shell and applications
tools/orion-vm     test VM for Windows
tests/             end-to-end scripts and mock AI service
xtask/             build tool
```

## 15. Roadmap

1. **First contact with reality.** Boot in QEMU with OVMF, then on a laptop. Run the Assistant with a real key.
2. **Recovery.** Clients that reconnect by themselves, driver restarts.
3. **Multi-core.** Start the other CPUs, per-CPU run queues, TLB shoot-down. The event-driven core allows one kernel
   lock at first.
4. **Security.** IOMMU isolation for drivers, disk encryption unlocked at login, signed boot, KASLR.
5. **Laptop hardware.** I2C touchpads, USB hubs, battery and suspend (this needs an ACPI AML interpreter), then Wi-Fi.
6. **Third-party programs.** SSE support, a stable SDK, WebAssembly components as a sandboxed app format, and
   capability prompts for apps the shell does not know.
7. **Deeper agents.** Several agents with separate capability sets, a tool protocol such as MCP, file snapshots before
   each agent action so that any change can be undone, and a permanent action log.

## 16. Decisions worth remembering

| Decision | Reason | Cost |
|---|---|---|
| Event-driven kernel, one stack | Blocked threads are data; the core needs no `unsafe` | Long operations must be split up |
| Copying IPC plus shared memory | Simple, no kernel buffers | Two mechanisms |
| Stable Rust only | Reproducible builds | No custom target, hence no SSE in user space |
| Loader parses ACPI | Smaller kernel | Loader and kernel must match versions |
| Free space rebuilt at mount | Nothing on disk can go stale | Slower mounts on large volumes |
| API keys in a separate process | A misled agent cannot leak them | One more hop per request |
| Own test VM | Works without installing an emulator | Not independent evidence; QEMU still needed |
