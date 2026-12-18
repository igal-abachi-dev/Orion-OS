# Orion OS

A capability-based operating system in Rust: microkernel, isolated drivers, crash-safe file system, graphical desktop
with login and installer, and a built-in assistant for Claude and Codex.

The design, current status and roadmap are in [BLUEPRINT.md](BLUEPRINT.md).

## Try it

You need Rust (the toolchain in `rust-toolchain.toml` is installed automatically).

```
cargo xtask vm       # Windows: opens Orion in a window, no emulator needed
cargo xtask qemu     # QEMU with UEFI firmware (not tested yet)
cargo xtask image    # build/orion.img, a bootable USB image
cargo xtask test     # host-side tests
cargo xtask e2e      # install, reboot and use the system in the test VM
```

`cargo xtask vm` uses the "Windows Hypervisor Platform" Windows feature. Its virtual disk is `build/vm-disk.img`.

## On a real computer

This has not been tried yet, so use a machine whose data you can afford to lose.

1. Write `build/orion.img` to a USB stick as a raw image (for example with Rufus in DD mode). This erases the stick.
2. In the firmware settings, turn off Secure Boot and set storage to AHCI or NVMe, not RAID or RST.
3. Boot from the stick and choose **Try Orion**. It runs from memory and leaves the disk alone.
4. **Install Orion** erases the disk you select, after asking for confirmation.

Connect a USB mouse: most laptop touchpads are not supported yet. Networking needs Intel wired Ethernet.

## AI keys

Enter a key in Settings, or put it in `ORION.CFG` in this folder before building an image:

```
anthropic_api_key = ...
openai_api_key = ...
```

The file ends up unencrypted on the image, so do not share an image built that way.
