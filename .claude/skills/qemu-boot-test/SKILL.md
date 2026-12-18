---
name: qemu-boot-test
description: Run or write a QEMU boot case with the xtask lab (serial markers, QMP, fixtures). Use for any test-boot work or firmware/boot failures.
---

# QEMU boot cases

- Preflight: `cargo xtask doctor` must show verified QEMU and firmware hashes. Never download or substitute firmware.
- Run: `cargo xtask test-boot --arch x86_64|aarch64|all --case <ID>`. Each run gets `out/runs/<case>/<stamp>-<pid>-<rand>/`
  with `logs/serial.log`, a private `vars/vars.fd`, and `evidence/`.
- Build argv through `qemu::argv::LaunchSpec` (argv arrays, pflash code `readonly=on`, `-nic none`, `-qmp stdio -no-reboot`).
  Disks come from `qemu::fixtures::disk` (marked images created under the run root only). Networks from `fixtures::net`.
- Assert with `qemu::serial::SerialMatcher`: ordered markers, fresh run ID, deadlines; reset loops, duplicate boots, panics after
  readiness and early exits fail. Drive and observe with `fixtures::screen` and `qemu::qmp`.
- Develop against scripted `qemu::fake` peers first, then confirm with real firmware.
- Expected firmware noise: x86 `BdsDxe: No bootable option…`; Arm prints TPM/TRNG/image warnings — record them separately, never as failures.
- Secure Boot or TPM cases report **Blocked** (exit 5) when `virt-fw-vars`, a signer or `swtpm` is missing. Do not fall back to permissive mode.
- Save evidence via `xtask::evidence::Store` (mode `qemu`); mock or reference results never satisfy a QEMU gate.
