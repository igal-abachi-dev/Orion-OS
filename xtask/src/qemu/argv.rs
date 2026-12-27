//! LAB-C1: typed QEMU launch settings and their argument vectors.
//!
//! Arguments are always passed as an array, never through a shell, so paths with
//! spaces are safe. Commas inside option values are doubled as QEMU requires.

use std::ffi::OsString;
use std::path::{Path, PathBuf};

/// Guest architecture.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Arch {
    /// Q35 PC with OVMF.
    X86_64,
    /// Arm `virt` board with AAVMF.
    Aarch64,
}

impl Arch {
    /// Parse `x86_64` or `aarch64`.
    pub fn parse(s: &str) -> Option<Arch> {
        match s {
            "x86_64" => Some(Arch::X86_64),
            "aarch64" => Some(Arch::Aarch64),
            _ => None,
        }
    }

    /// Name used on the command line and in manifests.
    pub fn name(self) -> &'static str {
        match self {
            Arch::X86_64 => "x86_64",
            Arch::Aarch64 => "aarch64",
        }
    }

    /// Removable-media UEFI entry the firmware searches for.
    pub fn removable_entry(self) -> &'static str {
        match self {
            Arch::X86_64 => "\\EFI\\BOOT\\BOOTX64.EFI",
            Arch::Aarch64 => "\\EFI\\BOOT\\BOOTAA64.EFI",
        }
    }
}

/// A block device attached through VirtIO PCI.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DriveSpec {
    /// QEMU identifier, also used as the device name.
    pub id: String,
    /// Image path. Must already be confined to a run directory.
    pub path: PathBuf,
    /// Attach read-only.
    pub readonly: bool,
}

/// An explicitly approved private network link (see `fixtures::net`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NetSpec {
    /// Loopback port the synthetic peer listens on.
    pub port: u16,
    /// Guest MAC address.
    pub mac: String,
}

/// Everything needed to launch one VM.
#[derive(Clone, Debug)]
pub struct LaunchSpec {
    /// Versioned x86 CPU fixture. The baseline always uses max.
    pub x86_model: X86Model,
    /// Architecture.
    pub arch: Arch,
    /// Read-only firmware code image.
    pub code: PathBuf,
    /// Private writable variable store.
    pub vars: PathBuf,
    /// Serial log destination, created fresh per boot.
    pub serial_log: PathBuf,
    /// Memory in MiB.
    pub memory_mib: u32,
    /// Virtual CPUs.
    pub cpus: u32,
    /// Extra disks.
    pub drives: Vec<DriveSpec>,
    /// Private network link, if a network fixture is in use.
    pub net: Option<NetSpec>,
    /// Optional TPM emulator socket (RIG-B3).
    pub tpm_socket: Option<PathBuf>,
}

#[derive(Clone, Copy, Debug, Default)]
pub enum X86Model {
    #[default]
    Max,
    Milan,
    Turin,
    GraniteRapids,
    NoXsave,
    Unqualified,
    NoArchCaps,
}
impl X86Model {
    pub fn name(self) -> &'static str {
        match self {
            Self::Max => "max",
            // The stock AMD fixtures omit the Q35 timer prerequisite.
            Self::Milan => "EPYC-Milan-v4,x2apic=on",
            Self::Turin => "EPYC-Turin-v2,x2apic=on",
            Self::GraniteRapids => "GraniteRapids-v7",
            Self::NoArchCaps => "max,vendor=GenuineIntel,arch-capabilities=off",
            Self::Unqualified => "max,vendor=OrionLabTest",
            Self::NoXsave => "max,xsave=off,avx=off",
        }
    }
}
impl LaunchSpec {
    /// The plan's baseline: TCG, one CPU, 1 GiB, no display or network.
    pub fn baseline(arch: Arch, code: PathBuf, vars: PathBuf, serial_log: PathBuf) -> LaunchSpec {
        LaunchSpec {
            arch,
            code,
            vars,
            serial_log,
            memory_mib: 1024,
            cpus: 1,
            x86_model: X86Model::Max,
            drives: vec![],
            net: None,
            tpm_socket: None,
        }
    }
}

/// Double commas so QEMU's option parser sees one literal comma.
pub fn escape_opt(path: &Path) -> String {
    path.to_string_lossy().replace(',', ",,")
}

fn s(x: impl Into<OsString>) -> OsString {
    x.into()
}

fn push(a: &mut Vec<OsString>, items: &[&str]) {
    a.extend(items.iter().map(|i| s(*i)));
}

/// Build the argument vector (without the executable name).
pub fn build_argv(spec: &LaunchSpec) -> Vec<OsString> {
    let mut a: Vec<OsString> = vec![];
    match spec.arch {
        Arch::X86_64 => push(&mut a, &["-machine", "q35", "-cpu", spec.x86_model.name()]),
        Arch::Aarch64 => push(
            &mut a,
            &["-machine", "virt,gic-version=3", "-cpu", "cortex-a72"],
        ),
    }
    push(
        &mut a,
        &[
            "-accel",
            "tcg",
            "-m",
            &spec.memory_mib.to_string(),
            "-smp",
            &spec.cpus.to_string(),
        ],
    );
    push(&mut a, &["-display", "none"]);
    if spec.net.is_none() {
        push(&mut a, &["-nic", "none"]);
    }
    push(&mut a, &["-monitor", "none"]);
    a.push(s("-serial"));
    a.push(s(format!("file:{}", spec.serial_log.display())));
    push(&mut a, &["-qmp", "stdio", "-no-reboot"]);
    a.push(s("-drive"));
    a.push(s(format!(
        "if=pflash,format=raw,unit=0,file={},readonly=on",
        escape_opt(&spec.code)
    )));
    a.push(s("-drive"));
    a.push(s(format!(
        "if=pflash,format=raw,unit=1,file={}",
        escape_opt(&spec.vars)
    )));
    for d in &spec.drives {
        a.push(s("-drive"));
        a.push(s(format!(
            "if=none,id={},file={},format=raw{}",
            d.id,
            escape_opt(&d.path),
            if d.readonly { ",readonly=on" } else { "" }
        )));
        a.push(s("-device"));
        a.push(s(format!("virtio-blk-pci,drive={}", d.id)));
    }
    if let Some(n) = &spec.net {
        a.push(s("-netdev"));
        a.push(s(format!("socket,id=net0,connect=127.0.0.1:{}", n.port)));
        a.push(s("-device"));
        a.push(s(format!("virtio-net-pci,netdev=net0,mac={}", n.mac)));
    }
    if let Some(sock) = &spec.tpm_socket {
        a.push(s("-chardev"));
        a.push(s(format!("socket,id=chrtpm,path={}", escape_opt(sock))));
        push(&mut a, &["-tpmdev", "emulator,id=tpm0,chardev=chrtpm"]);
        let dev = match spec.arch {
            Arch::X86_64 => "tpm-tis,tpmdev=tpm0",
            Arch::Aarch64 => "tpm-tis-device,tpmdev=tpm0",
        };
        push(&mut a, &["-device", dev]);
    }
    a
}

/// Refuse argument vectors that could reach beyond the lab sandbox.
///
/// This is the single choke point every launch passes through.
pub fn validate_argv(args: &[OsString]) -> Result<(), String> {
    let text: Vec<String> = args
        .iter()
        .map(|a| a.to_string_lossy().into_owned())
        .collect();
    let mut code_flash_readonly = false;
    let mut nic_none = false;
    let mut netdevs = 0;
    let mut i = 0;
    while i < text.len() {
        let a = text[i].as_str();
        let next = text.get(i + 1).map(String::as_str).unwrap_or("");
        let lower = next.to_ascii_lowercase();
        match a {
            "-drive" => {
                if lower.contains("physicaldrive")
                    || lower.contains("\\\\.\\")
                    || lower.contains("/dev/")
                {
                    return Err(format!("physical device in drive option: {next}"));
                }
                if lower.contains("unit=0") && lower.contains("pflash") {
                    code_flash_readonly = lower.contains("readonly=on");
                }
            }
            "-nic" => {
                if next == "none" {
                    nic_none = true;
                } else {
                    return Err(format!("unexpected NIC argument `-nic {next}`"));
                }
            }
            "-netdev" | "-net" => {
                let ok = a == "-netdev"
                    && lower.starts_with("socket,")
                    && lower.contains("connect=127.0.0.1:");
                if !ok {
                    return Err(format!(
                        "unexpected network argument `{a} {next}`; only a loopback socket link is allowed"
                    ));
                }
                netdevs += 1;
            }
            "-usb" | "-nographic" | "-enable-kvm" | "-incoming" | "-snapshot" => {
                return Err(format!("argument `{a}` is not part of the lab baseline"));
            }
            "-device" => {
                if lower.starts_with("usb-host") || lower.contains("vfio") {
                    return Err(format!("host device passthrough refused: {next}"));
                }
                if (lower.starts_with("virtio-net")
                    || lower.starts_with("e1000")
                    || lower.starts_with("rtl8139"))
                    && netdevs == 0
                {
                    return Err(format!("NIC device `{next}` without a private link"));
                }
            }
            "-accel" if next != "tcg" => {
                return Err(format!("only -accel tcg is reproducible; got {next}"));
            }
            "-monitor" if next != "none" => return Err("the HMP monitor must be disabled".into()),
            _ => {}
        }
        i += 1;
    }
    if !code_flash_readonly {
        return Err("firmware code flash (unit 0) must be attached readonly=on".into());
    }
    if !nic_none && netdevs == 0 {
        return Err("no NIC policy: expected `-nic none` or one private link".into());
    }
    if !text.windows(2).any(|w| w[0] == "-qmp" && w[1] == "stdio") {
        return Err("expected `-qmp stdio`".into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn strings(spec: &LaunchSpec) -> Vec<String> {
        build_argv(spec)
            .iter()
            .map(|a| a.to_string_lossy().into_owned())
            .collect()
    }

    fn x86(dir: &str) -> LaunchSpec {
        LaunchSpec::baseline(
            Arch::X86_64,
            PathBuf::from(format!("{dir}/edk2-x86_64-code.fd")),
            PathBuf::from(format!("{dir}/vars/OVMF_VARS.fd")),
            PathBuf::from(format!("{dir}/logs/serial.log")),
        )
    }

    #[test]
    fn lab_c1_golden_x86_64_q35() {
        assert_eq!(
            strings(&x86("/r")).join(" "),
            "-machine q35 -cpu max -accel tcg -m 1024 -smp 1 -display none -nic none -monitor none \
             -serial file:/r/logs/serial.log -qmp stdio -no-reboot \
             -drive if=pflash,format=raw,unit=0,file=/r/edk2-x86_64-code.fd,readonly=on \
             -drive if=pflash,format=raw,unit=1,file=/r/vars/OVMF_VARS.fd"
        );
    }

    #[test]
    fn lab_c1_golden_aarch64_virt() {
        let spec = LaunchSpec::baseline(
            Arch::Aarch64,
            "/r/code.fd".into(),
            "/r/vars.fd".into(),
            "/r/serial.log".into(),
        );
        assert_eq!(
            strings(&spec).join(" "),
            "-machine virt,gic-version=3 -cpu cortex-a72 -accel tcg -m 1024 -smp 1 -display none -nic none -monitor none \
             -serial file:/r/serial.log -qmp stdio -no-reboot \
             -drive if=pflash,format=raw,unit=0,file=/r/code.fd,readonly=on \
             -drive if=pflash,format=raw,unit=1,file=/r/vars.fd"
        );
    }

    #[test]
    fn lab_c1_paths_with_spaces_stay_single_arguments() {
        let spec = x86(r"C:\Program Files\run dir");
        let args = build_argv(&spec);
        let code = args
            .iter()
            .find(|a| a.to_string_lossy().contains("unit=0"))
            .unwrap();
        assert!(
            code.to_string_lossy()
                .contains(r"C:\Program Files\run dir/edk2-x86_64-code.fd")
        );
        assert_eq!(
            args.iter()
                .filter(|a| a.to_string_lossy().contains("run dir"))
                .count(),
            3
        );
    }

    #[test]
    fn lab_c1_commas_in_drive_paths_are_doubled() {
        let mut spec = x86("/r");
        spec.vars = "/r/a,b/vars.fd".into();
        assert!(
            strings(&spec)
                .iter()
                .any(|a| a.contains("file=/r/a,,b/vars.fd"))
        );
    }

    #[test]
    fn lab_c1_no_writable_code_flash_and_no_physical_device() {
        for arch in [Arch::X86_64, Arch::Aarch64] {
            let spec =
                LaunchSpec::baseline(arch, "/r/c.fd".into(), "/r/v.fd".into(), "/r/s.log".into());
            validate_argv(&build_argv(&spec)).unwrap();
            let t = strings(&spec).join(" ").to_lowercase();
            assert!(t.contains("unit=0,file=/r/c.fd,readonly=on"));
            assert!(
                !t.contains("physicaldrive")
                    && !t.contains("usb")
                    && !t.contains("kvm")
                    && !t.contains("whpx")
            );
        }
    }

    #[test]
    fn lab_c1_validator_refuses_unsafe_vectors() {
        let ok = build_argv(&x86("/r"));
        let with = |extra: &[&str]| {
            let mut v = ok.clone();
            v.extend(extra.iter().map(OsString::from));
            validate_argv(&v)
        };
        assert!(with(&["-nic", "user"]).is_err());
        assert!(with(&["-netdev", "user,id=n"]).is_err());
        assert!(with(&["-netdev", "tap,id=n"]).is_err());
        assert!(with(&["-drive", r"if=none,file=\\.\PhysicalDrive0"]).is_err());
        assert!(with(&["-usb"]).is_err());
        assert!(with(&["-device", "usb-host,vendorid=1"]).is_err());
        assert!(with(&["-device", "virtio-net-pci,netdev=x"]).is_err());
        let mut rw: Vec<OsString> = ok.clone();
        for a in rw.iter_mut() {
            if a.to_string_lossy().contains("unit=0") {
                *a = OsString::from("if=pflash,format=raw,unit=0,file=/r/c.fd");
            }
        }
        assert!(validate_argv(&rw).unwrap_err().contains("readonly=on"));
    }

    #[test]
    fn lab_c1_disks_and_private_link_render_and_validate() {
        let mut spec = x86("/r");
        spec.drives.push(DriveSpec {
            id: "live".into(),
            path: "/r/disks/live.img".into(),
            readonly: true,
        });
        spec.net = Some(NetSpec {
            port: 4455,
            mac: "52:54:00:12:34:56".into(),
        });
        let a = strings(&spec);
        assert!(a.contains(
            &"if=none,id=live,file=/r/disks/live.img,format=raw,readonly=on".to_string()
        ));
        assert!(a.contains(&"socket,id=net0,connect=127.0.0.1:4455".to_string()));
        assert!(!a.contains(&"none".to_string()) || !a.windows(2).any(|w| w[0] == "-nic"));
        validate_argv(&build_argv(&spec)).unwrap();
    }
}
