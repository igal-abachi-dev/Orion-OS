# Orion OS architecture and delivery plan

**Revision 0.1 | x86-64 UEFI | December 2026**

Orion's goal is a small capability-based Rust microkernel that can run a local graphical desktop, survive driver failures, keep working offline and let users give AI agents narrowly scoped access to their work. The [current prototype](README.md) implements a boot-to-desktop path and tests the core interfaces on QEMU. The most important unfinished step is moving services into CPU-enforced address spaces.

## What exists today

| Area | Implemented and exercised | Remaining work |
| --- | --- | --- |
| Boot | One EFI image, GOP discovery, memory map, exit from boot services, native event loop | Own page tables and stacks, signed chain of trust, physical laptop qualification |
| Core | Safe Rust capability table, derivation, revocation, bounded IPC, cooperative dispatch | Ring 3 tasks, syscall validation, scheduling, fault handling and memory protection |
| Devices | ATA PIO, PS/2 set 1, NE2000 Ethernet, framebuffer | PCI/ACPI enumeration, interrupts, DMA isolation, USB, NVMe, wireless and power management |
| Storage | GPT/FAT32 boot image, two checksummed snapshots for two named files | General filesystem, authenticated encryption, quotas and recovery tools |
| Desktop | Software compositor with two focusable, movable windows, installer, login and lock | Isolated clients, trusted input path, mouse, touchpad, Unicode and accessibility |
| Agent access | Guest HTTP codec and two provider routes over real emulated Ethernet. Host adapter code for raw HTTPS and SDKs | Live credentialed validation, in-guest IP/TLS, secret service, streaming and approved tool execution |
| Hardware | Both portable boot paths exercised with OVMF | Physical UEFI laptop tests, native storage and networking outside the QEMU profile |

The native prototype runs one CPU in a shared privileged address space. Its service boundaries are Rust interfaces. Any sufficiently privileged bug can bypass them. The graphical login and capability checks demonstrate policy, with no guarantee against hostile code or physical access.

## Current boot path

```mermaid
flowchart TD
    U[UEFI loads BOOTX64.EFI] --> G[Validate GOP and reserve buffers]
    G --> P{QEMU TCG profile}
    P -- Yes --> E[GetMemoryMap and ExitBootServices]
    P -- No --> L[Live menu with firmware keyboard]
    L -- Enter --> V[Volatile desktop using UEFI input]
    V -- Lock --> L
    L -- F10 --> E
    L -- Esc --> R[Return to firmware]
    E --> N[Native Rust kernel]
    N --> M{TCG sandbox}
    M -- No --> Z[RAM desktop with PS/2 input]
    M -- Yes --> D[ATA probe and NE2000 init]
    D --> S{Disk marker}
    S -- Target --> I[Install and verify initial snapshot]
    S -- System --> A[Local login]
    S -- Unknown --> F[Stop without formatting]
    I --> A
    A --> K[Create session capabilities]
    K --> W[Notes and agent windows]
    W -- Lock and revoke --> A
```

1. [The image builder](tools/orion.py) packages the Rust executable in an EFI System Partition. The bootloader and kernel are linked into one PE/COFF image. Firmware loads it directly. There is no Linux guest or host GUI standing in for the desktop.
2. [The EFI boundary](src/boot.rs) locates GOP, validates pixel format, stride, alignment and buffer limits, and constructs a centered canvas up to 1200 by 800. A front buffer lets the compositor write changed pixels only. See the [UEFI console protocols](https://uefi.org/specs/UEFI/2.11/12_Protocols_Console_Support.html).
3. The TCG CPUID signature selects the PC sandbox. On other systems the live menu keeps firmware input available for machines with USB keyboards. The native path gets the final memory map and passes its key to `ExitBootServices` immediately. A stale key triggers a bounded retry. See the [UEFI boot services specification](https://uefi.org/specs/UEFI/2.10/07_Services_Boot_Services.html).
4. After handoff, the kernel disables maskable interrupts and polls devices. It retains the firmware's initial mappings and stack, never recycles frames, and calls no boot services. The fixed memory map buffer is 256 KiB. A handoff failure halts. The firmware preview and native live sessions have separate RAM state.
5. [The native loop](src/main.rs) decodes keyboard events, polls the NIC, dispatches work and presents dirty frames. Installer writes and password derivation currently block input. A panic halts the core. The debug port emits lifecycle events on TCG without recording passwords or prompt contents.

### Source boundaries

| Module | Responsibility | Trust assumption |
| --- | --- | --- |
| [kernel](src/kernel.rs) | Handle validation, grant tree, mailbox | Supervisor holds the kernel and supplies task identity |
| [desktop](src/desktop.rs) | Session policy, window state, service dispatch | Trusted in this prototype |
| [storage](src/storage.rs) | Bounded file records, installation and recovery | Typed disk interface with 512-byte sectors |
| [graphics](src/graphics.rs), [keyboard](src/keyboard.rs) | Drawing and scan-code state | Safe slices and decoded events |
| [agent](src/agent.rs) | Request construction and bounded reply parsing | All external text is untrusted |
| [ATA](src/ata.rs), [NE2000](src/ne2000.rs) | Device register sequences and timeouts | Fixed emulated PC hardware |
| [boot](src/boot.rs), [I/O](src/io.rs), [entry](src/main.rs) | Firmware ABI, framebuffer MMIO, CPU and port instructions | Privileged unsafe boundary |

The library has `#![forbid(unsafe_code)]` and uses `no_std`. There is no heap in the guest. The binary concentrates unsafe operations at firmware calls, static buffer ownership, volatile MMIO, port access and interrupt control. Safe wrappers still have hardware effects. Audit port ownership, lifetime, alignment and mapping invariants whenever a new driver is introduced. External dependencies and firmware remain part of the trust assessment.

## Capabilities and IPC

A handle indexes one of 16 grant slots and carries a 64-bit generation. A live grant names an owner, one operation and an optional parent. Slot reuse advances the generation. Exhausted generations retire their slots. Delegation duplicates only the existing operation. Revoking a parent invalidates every descendant.

A successful unlock creates three supervisor roots and delegates each to the desktop. Read and Write target the file service. Ask targets the agent service. The queue holds eight messages. A send requires a matching owner, generation and operation. Dispatch checks again, removing messages whose authority has since been revoked. Lock revokes the three roots, clears the displayed notes and transient conversation, and stops accepting outstanding replies. The service retains committed state.

**Example.** After sign-in a user edits `ideas.txt` and presses Enter. The desktop sends a Write request with a file index and bounded contents. The dispatcher routes it to Files. Only after a successful disk commit does the compositor clear the modified flag. A Read grant cannot authorize that write. An Ask request carries the typed prompt, with no file handle.

### Target kernel boundary

The next architecture separates user services and puts the identity check at the privilege transition.

```mermaid
flowchart BT
    K[Privileged microkernel] --> B[Initial supervisor]
    B --> D[Device manager and driver processes]
    B --> A[Login and session service]
    B --> S[Storage service]
    B --> N[Network service]
    A --> C[Compositor and trusted input]
    C --> W[Notes client]
    C --> U[Agent client]
    W --> S
    U --> P[Agent policy broker]
    P --> T[Credential and TLS service]
    T --> N
    D --> S
    D --> N
    D --> C
```

The arrows indicate startup or dependency relationships. Every request crosses a typed endpoint with explicit rights. The target privileged kernel owns page maps, threads, scheduling, exception delivery, IPC, grant accounting, IRQ routing and DMA protection. The initial supervisor distributes device and memory capabilities from a measured manifest. Drivers, filesystem, network, authentication, compositor and agents are separate user processes.

| Proposed object | Rights or constraints | Initial recipient |
| --- | --- | --- |
| Frame, address space | Map read/write/execute under W^X, unmap, derive smaller range | Loader and memory service |
| Thread, scheduling budget | Start, suspend, assign bounded CPU time | Supervisor |
| Endpoint, reply token | Send, receive, transfer attenuated grant, reply once | Service manager |
| Port range, MMIO, IRQ, DMA domain | Device-specific subset, interrupt acknowledge, pinned pages | One driver instance |
| Directory, opened file | Traverse a subtree, read, append or replace with a size quota | File picker and approved application |
| Surface, input seat | Submit a bounded buffer, receive focused input | Compositor and selected client |
| Provider connection | Named origin, method, model, expiry and spend limit | Agent broker through transport service |

Suggested first ABI operations are `send`, `recv`, `reply`, `derive`, `revoke`, `map`, `unmap`, `wait` and `yield`. A task supplies a local slot and generation. The kernel obtains the sender from the current thread. Versioned fixed-width headers describe message length, operation and transferred handles. Reject invalid lengths, duplicate transfers and overflowing ranges before mutation. Start with copied messages and single-use reply tokens. Add read-only shared frames for large buffers after revocation and shootdown tests exist.

A revoked grant must prevent new work, cancel queued transfers, unmap associated user pages and fence DMA before memory can be reused. Already delivered data cannot be recalled. Faults terminate only the affected service, revoke its subtree and notify the supervisor. Bound restart rates so a failed driver cannot create an endless restart loop.

## Storage and installation

The prototype uses fixed geometry to make the installer testable. The host generates the installer image and creates an empty, marked file for the target. Only the guest handles installation and later writes. The source is the secondary IDE master with a snapshot overlay. The destination is the primary IDE master. The ATA driver checks both identity strings and capacity. A writable device must be the primary target. Never map a physical disk into this profile.

| Sector range | Role |
| --- | --- |
| 0 | Protective MBR, role marker, source copy limit or initial random salt |
| 1 through 33 | Primary GPT header and partition table |
| 2048 through 100351 | FAT32 ESP with two FATs and the removable EFI boot path |
| 100352 and 100353 | Alternating 512-byte snapshots in the data partition |
| 100354 through 131038 | Reserved capacity for a future filesystem |
| 131039 through 131071 | Backup GPT entries and header |

Installation requires two matching password entries, `ORION-TARGET` at the destination and `ORION-SOURCE` at the source. The guest copies the bounded populated prefix and backup GPT, initializes the data slots, flushes and verifies the first snapshot, then publishes `ORION-SYSTEM` in sector zero. On subsequent runs the launcher detaches the installer. Unknown markers and invalid installed volumes cause an error. A damaged sector zero may require manual recovery.

Each snapshot includes a magic value, generation, 16-byte salt, PBKDF2-HMAC-SHA256 verifier, lengths, two 192-byte file bodies and a SHA-256 checksum. The 20,000-round cost is tuned for emulation. The checksum detects accidental damage. The format provides neither confidentiality nor resistance to malicious rewriting or rollback. Save writes the next generation into the alternate slot, flushes and compares a readback before committing the in-memory state. Boot selects the highest valid generation. The format currently assumes both sectors are readable.

For native laptop installation, first implement read-only enumeration, disk identity and partition inspection through NVMe or AHCI. Test writing only on disposable media. Require explicit selection by model, serial and capacity and present a partition preview before destructive changes. Preserve existing ESP entries, use a dedicated Orion boot path, support recovery media and test power loss at every publication point. Introduce a versioned filesystem with directories, copy-on-write metadata, checksummed trees, quotas, encrypted user volumes and offline recovery before replacing the prototype store.

## Agent path

```text
Guest window -> Ask capability -> Rust HTTP message -> NE2000
     -> QEMU Ethernet transport over host loopback UDP
     -> host relay -> offline echo, provider HTTPS, or approved SDK call
     <- bounded text response with the matching request ID
```

The guest uses EtherType `0x88b5` and fixed MACs. A frame carries a big-endian 32-bit sequence followed by one HTTP/1.1 message. The guest SDK builds `POST /Claude` or `POST /Codex` for `relay.orion` with a text body and exact Content-Length. The relay validates the peer and frame, restricts routes and rejects control characters or oversized input. Replies contain at most 1,024 printable ASCII bytes. The guest accepts only the pending sequence while the session is open. F5 abandons the wait locally. There is no retransmission, authentication or confidentiality on this experimental link. Anyone able to inject local frames may forge traffic.

[The relay](tools/relay.py) defaults to offline echo. Raw mode builds JSON and sends HTTPS to [Anthropic Messages](https://platform.claude.com/docs/en/api/messages/create) or [OpenAI Responses](https://developers.openai.com/api/docs/guides/text/). The latter is a stateless model request. SDK mode invokes the Anthropic client or a local [Codex SDK](https://learn.chatgpt.com/docs/codex-sdk) thread. A local Codex process has its own host-side access and must run on a trusted, isolated agent host. The relay asks for per-request confirmation in both live modes. Keys stay on the host. No provider call was part of the acceptance test.

The target architecture adds native Ethernet, ARP, IP, DHCP, DNS, TCP, verified TLS, a clock and entropy service. Keep credential injection inside a trusted transport service with origin checks. Give the assistant a provider-specific connection capability. Default to no filesystem, shell, camera, clipboard or direct network authority. Render proposed tool actions in a trusted dialog with the exact path, diff, destination, budget and expiration. Grant a one-shot handle after approval. Treat returned content as data, keep provenance visible and allow revocation, cancellation and redacted auditing. Local operation must remain possible without an account or network.

## Delivery milestones

| Stage | Work | Acceptance test |
| --- | --- | --- |
| 0. Bootable reference, current | Keep the QEMU PC profile reproducible | `python tools/orion.py test` installs, logs in, exercises Ethernet, reboots and recovers from corruption |
| 1. Own the CPU and memory | Parse the memory map and ACPI, reserve firmware regions, add frame allocator, guarded stacks, page tables, GDT/TSS, IDT, APIC timer and idle sleep | Fault injection yields a serial diagnostic. Allocated frames never overlap the image, map, framebuffer or reserved ranges |
| 2. Enforce isolation | ELF loader, ring 3, per-task capability tables, scheduler and syscall entry, revocable IPC and service supervision | Two user tasks exchange messages. A forged handle and a cross-process write both fail. A crashing client leaves the other task running |
| 3. Isolate drivers | PCI enumeration, IRQ endpoints, IOMMU domains, VirtIO block/net/input and a restartable storage service | Restart each driver under I/O load. Verify DMA isolation and repeat the corruption and power-cut suite |
| 4. Support one documented laptop | Pin a reference model and firmware revision. Add xHCI/HID, NVMe, wired NIC, ACPI shutdown and display mode selection | Boot from USB, type, read an external test volume and exchange packets on the actual machine |
| 5. Ship a recoverable desktop | Isolated surfaces, trusted login, encrypted storage, installer preview, signed A/B updates, rollback and recovery | Survive an interrupted update and restore the previous boot slot. A background window cannot read login input |
| 6. Bring agents on-device | Native TCP/TLS, secret service, provider adapters, streaming and brokered tools | Mock TLS endpoint tests cover bad certificates, rate limits, stale grants, cancellation and disconnected operation. Separately validate opt-in live calls |
| 7. Broaden hardware | Wi-Fi, audio, GPU acceleration, battery, suspend/resume, SMP and later AArch64 | Publish a per-device matrix. Require repeated suspend and recovery cycles on each supported configuration |

Stage 2 is the gate for treating the system as an isolated microkernel. Stage 4 is the gate for claiming laptop support. Keep the current QEMU profile as a regression target while introducing modern devices alongside it.

## Evidence and open risks

The automated [QMP harness](tools/smoke.py) drives the real keyboard, reads debug milestones, captures the [installer](docs/install.png), [login](docs/login.png) and [desktop](docs/desktop.png), and verifies on-disk bytes independently of guest messages. On the tested build it saved `hello`, booted without the installer and appended `x`, corrupted that newest snapshot, booted again and appended `y` to the recovered `hello`. The resulting file was `helloy`. The simulated portable profile was also observed in firmware preview and native live mode.

The current release has no third-party application loader, memory isolation, preemption, general IP stack, encrypted storage, Secure Boot signature or physical installation support. The test environment did not include a physical laptop or authenticated live agent sessions. Both are explicit validation tasks for future releases.
