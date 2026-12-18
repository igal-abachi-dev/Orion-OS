# Orion OS

Orion is a bootable x86-64 operating system prototype written in Rust. The [architecture and implementation plan](BLUEPRINT.md) describes the capability model, disk layout, driver interfaces and path to an isolated microkernel.

![Orion desktop with notes and a Codex mock reply captured in QEMU](docs/desktop.png)

## Try it

From this workspace, start the optional offline agent in one terminal and the VM in a second terminal.

```powershell
python tools/relay.py
```

```powershell
python tools/orion.py run
```

The original workspace includes the prebuilt [EFI executable](out/EFI/BOOT/BOOTX64.EFI), [installer image](out/installer.img), portable QEMU and an offline build cache. The portable ZIP includes source, EFI and installer, and requires your own QEMU and firmware. On a new checkout, follow the build instructions below.

1. In the [installer](docs/install.png), enter an **8 to 32 character disposable password**. Press Enter, repeat it and press Enter to install. The only target is the marked 64 MiB virtual disk at `out/orion.img`.
2. At [sign-in](docs/login.png), enter that password for the local account `pilot`. Type a note and press Enter to save it.
3. Press Tab, type a question and press Enter. The default relay returns a labeled local echo. Press F3 to switch providers.
4. Close QEMU after a save completes. Run `python tools/orion.py run` again. The launcher boots the installed disk by itself. Sign in to check your note.

The login is a demonstration. Files are plaintext, all native components run at ring 0, and local relay traffic is unauthenticated. Keep sensitive data and real passwords out of the guest. The VM polls devices continuously and can occupy one CPU core.

| Key | Action |
| --- | --- |
| Tab, arrow keys | Switch focus, move the focused window |
| F2 | Switch between `notes.txt` and `ideas.txt` |
| Enter | Save the current note or send the current prompt |
| F3, F4 | Change provider, clear the focused prompt |
| F5, F6 | Stop waiting for a reply, cycle through reply pages |
| Esc | Lock the session. Press again to discard unsaved edits if warned. |

Input is US ASCII. Each file and prompt has a 192-byte limit. Responses show up to 1,024 printable bytes. If no relay is running, F5 stops waiting. An already submitted provider call may still complete.

## Build and verify

Use stable Rust with Cargo, Python 3.11 or newer and [QEMU](https://www.qemu.org/download/) with x86-64 OVMF firmware. This workspace was tested with Rust 1.100.0, Python 3.14, QEMU TCG 11.1.94 and EDK II. The [Rust UEFI target](https://doc.rust-lang.org/rustc/platform-support/unknown-uefi.html) provides the EFI entry ABI. A fresh machine needs the target and Cargo dependencies.

```powershell
rustup target add x86_64-unknown-uefi
python tools/orion.py build
python tools/orion.py test
```

The build writes `out/EFI/BOOT/BOOTX64.EFI` and `out/installer.img`. The test command rebuilds, runs the Rust and Python tests and drives three real QEMU boots through QMP on a temporary disk. It checks password rejection, both mock provider routes, a saved edit after cold boot and recovery after corruption. Screenshots and the most recent boot trace appear under `out`. On a normal toolchain, `cargo test --lib --locked` and `python -m unittest discover -s tests` also work independently.

The launcher accepts `QEMU`, `OVMF_CODE` and `OVMF_VARS` environment variables for nonstandard paths. Supply a matching x64 OVMF code and variables pair. The QEMU package here uses `edk2-x86_64-code.fd` and `edk2-i386-vars.fd`. The variables drive is opened as a snapshot. The launcher looks for QEMU in the workspace cache before PATH. The local cache also contains a matching Rust UEFI sysroot and Cargo packages for this machine. All cache and output directories are excluded from source control.

Rebuilding leaves existing installations intact. To try a fresh build after installation, close QEMU and rename `out/orion.img` to an unused backup name before running again. A missing disk is provisioned automatically. An unrecognized disk is rejected. There is no in-place OS updater.

## Laptop live mode

`python tools/orion.py live` exercises the portable path under QEMU. For an x86-64 laptop, use an existing spare FAT32 USB volume with an unused `EFI/BOOT/BOOTX64.EFI` path. Copy the generated `out/EFI` directory to its root. Select that USB device in the one-time UEFI boot menu. The unsigned image requires firmware that permits unsigned boot. Use a test machine with an appropriate boot policy. Leave the internal EFI partition untouched.

The live menu offers Enter for a desktop using firmware keyboard input, Esc to return to firmware or F10 to leave firmware boot services and enter the native kernel. Native input requires a translated PS/2 controller. USB-only devices may lose keyboard control after F10. The prototype requires a linear RGB or BGR GOP framebuffer of at least 800 by 600. Both live paths keep notes in RAM and disable disk installation and network access. Only the emulated paths have been tested. There is no native power-management driver.

## Claude and Codex

The guest has a [Rust request SDK](src/agent.rs) and an agent window. A [host relay](tools/relay.py) owns credentials and provider access. Run one relay at a time. The default `mock` mode needs no packages, keys or external connections.

| Command | Claude | Codex |
| --- | --- | --- |
| `python tools/relay.py --mode raw` | HTTPS to [Messages](https://platform.claude.com/docs/en/api/messages/create) | HTTPS to [Responses](https://developers.openai.com/api/docs/guides/text/) using a compatible coding model |
| `python tools/relay.py --mode sdk` | Anthropic Python SDK | [OpenAI Codex Python SDK](https://learn.chatgpt.com/docs/codex-sdk) with a read-only thread in a temporary directory |

For raw mode, provide `ANTHROPIC_API_KEY` and `ANTHROPIC_MODEL` for Claude, or `OPENAI_API_KEY` and `CODEX_MODEL` for OpenAI, in the relay process environment. Choose model IDs available to your account. Raw mode sends one stateless prompt and offers no tools. For SDK mode, install `anthropic` and `openai-codex` in a host virtual environment, configure Claude as above and configure the local Codex SDK's authentication. Each Codex SDK request starts a fresh thread.

**Use SDK mode only on a dedicated, trusted agent host.** A local Codex agent can read host files under its sandbox policy. Its temporary working directory provides no isolation guarantee. The host displays every live prompt and requires `yes` before sending it or starting an agent. Provider usage may incur charges. The guest sends only text you submit in the agent window. No notes are attached automatically. Neither live provider nor live SDK calls were made during testing.

The private QEMU link uses UDP ports 48221 and 48222 on loopback for Ethernet frames. Keep these ports local. Only one VM and relay pair can use the default ports at a time. See the [agent architecture](BLUEPRINT.md#agent-path) for the protocol and trust boundaries.

## Credits

The desktop uses Noto Sans Mono through the Rust bitmap font crate. See [third-party notices](docs/THIRD-PARTY.txt) for font and dependency licenses.
