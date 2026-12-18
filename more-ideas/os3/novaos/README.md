# NovaOS

**Capability-Based Rust Microkernel**

See [ARCHITECTURE.md](../ARCHITECTURE.md) for the full design blueprint.

## Quick Status

This is a **prototype skeleton**. It defines the crate layout, capability model stubs, boot hand-off ABI, and userspace service boundaries. A full bootable image that reaches a graphical login screen is the goal of Phases 1–3.

## Prerequisites

- Nightly Rust with `x86_64-unknown-none` and `x86_64-unknown-uefi` targets
- QEMU + OVMF (for development)
- `llvm-tools-preview` component

```bash
rustup toolchain install nightly
rustup component add rust-src llvm-tools-preview --toolchain nightly
rustup target add x86_64-unknown-none x86_64-unknown-uefi --toolchain nightly
```

## Building

```bash
cd novaos
cargo +nightly build -p kernel --target x86_64-unknown-none
# Boot image builder (when complete):
# cargo +nightly run -p boot
```

## Running under QEMU

```bash
./scripts/run-qemu.sh
```

(Script is a placeholder until the UEFI image pipeline is wired.)

## Layout

| Path | Role |
|------|------|
| `kernel/` | Microkernel (capabilities, IPC, scheduling, arch) |
| `boot/` | UEFI loader / image creator |
| `libs/bootinfo` | Kernel ↔ bootloader ABI |
| `libs/nova-abi` | Syscall & IPC message definitions |
| `drivers/*` | Userspace drivers (disk, keyboard, net) |
| `services/*` | FS, window server, login, installer, agent runtime |
| `apps/shell` | User shell |

## License

MIT OR Apache-2.0
