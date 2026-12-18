Orion now boots to a graphical desktop, installs itself to a disk and keeps your files across reboots. So far it has only run in a small test VM I wrote for this project. QEMU isn't installed here and my attempt to download it was blocked, so booting in QEMU is still untested.

To try it, run this in the project folder. It opens Orion in a window:

cargo xtask vm

What works

- Kernel: a capability-based Rust microkernel. Its core logic has no unsafe code; across the whole OS, about 100 of roughly 16,500 lines use it.
- Drivers: NVMe and SATA disks, Intel wired network, and PS/2 and USB keyboard and mouse. Each runs as its own isolated process.
- Storage: a file system that came through 1,500 simulated power cuts in testing.
- Desktop: login screen, launcher, installer, Assistant, Terminal, Files, System Monitor and Settings.
- Claude and Codex: the Assistant can read your files and run commands, and it asks before changing anything. Only one separate process can read the API keys.