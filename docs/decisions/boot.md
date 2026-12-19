# Quartz Q35 lab boot contract

The x86-64 lab uses the [Limine v12.12.0 binary release](https://github.com/limine-bootloader/limine/releases/tag/v12.12.0)
and the [pinned protocol](https://github.com/limine-bootloader/limine-protocol/blob/877c2d4c50e170575f8b8e7fbf7b8fa89b1dc157/PROTOCOL.md).
The local Rust binding in `boot/src/lib.rs` requests base 5 and revision-zero responses.
Base 5 specifies the x86 entry state and HHDM ACPI addresses used here. Base 6
changes other architectures. Reject any unexpected negotiated base before reading responses.

## Provisioning

Obtain `limine-binary.zip` from the linked release explicitly. Verify its SHA-256 against
`profiles/lab/inputs.json` (`limine_zip.sha256`) before extraction. Keep
`BOOTX64.EFI`, `LICENSE` and `3RDPARTY.md` under `out/inputs/limine-binary/`.
Save the [header](https://raw.githubusercontent.com/limine-bootloader/limine-protocol/877c2d4c50e170575f8b8e7fbf7b8fa89b1dc157/include/limine.h)
unchanged at `out/inputs/limine.h`. Image assembly verifies all four files again.
Inputs remain local and ignored. Never install these images on physical media.

Run `cargo xtask image --arch x86_64 --profile live` from the repository root.
The resulting GPT image contains a FAT32 ESP with an EFI/BOOT directory, the loader
and notices, the configuration, QUARTZ.ELF and BOOT.QZA. The unsigned archive holds
a placeholder init payload until the userspace runtime lands. Its SHA-256 digests
check for corruption only.

## Owned handoff v0

All integers are little-endian. The 128-byte header in `quartz_boot::BootInfo` uses
64-bit physical regions with byte lengths. The direct-map offset and pointers to
kernel-owned span and CPU arrays are virtual. Producers must reserve the storage
before publishing the header. A zero-length optional region denotes absence.
The framebuffer stores RGB mask sizes and shifts as three consecutive byte pairs.
Reserved bytes are zero. Loader memory stays reserved while parked CPUs retain
their launch records. The boot archive and kernel remain reserved independently.
The ABI and machine entry checks are exercised by the BOOT-A host cases.

## Kernel placement

The host builds a static PIE. The image check permits only relative
relocations into file-backed data outside requests and dynamic metadata.
The [pinned loader configuration](https://github.com/limine-bootloader/limine/blob/v12.x/CONFIG.md)
requests KASLR. The loader chooses the slide using its boot-time randomness.
Quartz checks the reported base against the relocated image and preserves
the mapping in each private root. An invalid handoff halts boot. The ordinary
image cannot attest entropy quality and accepts a zero slide if selected.

USER-E6 rejects a zero slide and compares two fresh Q35 boots of byte-identical
disks. They share the first image stamp and have separate host runs and
firmware variable copies. Only the dedicated lab emits the placement digest
prefix. Treat it as sensitive lab evidence, since the address space is small.
This detects fixed placement without proving entropy quality. The lab isolation
probe uses a fixed supervisor RO/NX alias of one text frame, absent in normal
builds. User executables still use fixed addresses.

## M2 isolation gate

Run `cargo xtask test-boot --arch x86_64 --case USER-C5` from the workspace
root. The single-CPU Q35 lab boots twice, once with the restricted init log
grant and once with logging disabled. The process manager runs in Ring 3.
It creates one suspended child at a time and checks the four-word
[termination report](abi-v0.md#task-completion-and-fault-supervision).

| Children | Expected outcome |
| --- | --- |
| 1 and 13 | Normal exit with code 42 |
| 2 | Manager stops the suspended child |
| 3–6 | Guard-page faults, including reply reuse, default termination and a dropped reply |
| 7 | User read of supervisor text raises a protection page fault |
| 8 | User port read raises a general protection fault |
| 9–10 | x87 and SSE each raise device-not-available while FP state is disabled |
| 11 | SGDT raises a general protection fault with UMIP enabled |
| 12 | RDTSC raises a general protection fault with TSD enabled |

Each `[QZ:DEATH]` must have a matching `[QZ:HEARTBEAT]`. In this test only,
the kernel clears the first 32 bytes of init's IPC page before returning
the first terminal wait result. Init writes four little-endian u64 words
with the sequence number, reason, address and error. After both handles
close, the kernel checks this response, the resource budget, physical
frame and table counts, and the empty child half of the page-table root.
The final `[QZ:USER]` requires the ordered sequence and clean init teardown.
Each serial record includes the build and run IDs. See
`out/runs/USER-C5/<run>/logs/serial.log` and
`out/evidence/USER-C5/<run>/record.json`.
