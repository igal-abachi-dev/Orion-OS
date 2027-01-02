//! Build guest programs apart from both the host and the kernel.
use orion_elf::{Access, Machine, plan};
use std::{fs, process::Command};

pub fn init() -> Result<Vec<u8>, String> {
    program("init", false)
}
pub fn child() -> Result<Vec<u8>, String> {
    program("child", false)
}
pub(super) fn program(name: &str, lab: bool) -> Result<Vec<u8>, String> {
    let target = if lab {
        "target/user-lab"
    } else {
        "target/user"
    };
    let root = crate::repo::root();
    let output = Command::new("cargo")
        .current_dir(&root)
        .args([
            "rustc",
            "--locked",
            "--target-dir",
            target,
            "--target",
            "x86_64-unknown-none",
            "-p",
            "orion-init",
            "--features",
            if lab { "bare,lab" } else { "bare" },
            "--bin",
            name,
            "--release",
            "--",
            "-Crelocation-model=static",
            "-Cno-redzone=yes",
            "-Cstrip=symbols",
            // The isolation lab maps init and its containing archive from
            // one 96-page budget alongside the child and rollback scratch.
            if lab && name == "init" {
                "-Copt-level=s"
            } else {
                "-Copt-level=3"
            },
        ])
        .output()
        .map_err(|e| e.to_string())?;
    if !output.status.success() {
        return Err(String::from_utf8_lossy(&output.stderr).into_owned());
    }
    let elf = fs::read(
        root.join(target)
            .join("x86_64-unknown-none/release")
            .join(name),
    )
    .map_err(|e| e.to_string())?;
    inspect(&elf)?;
    Ok(elf)
}
pub fn inspect(bytes: &[u8]) -> Result<(), String> {
    let p = plan(bytes, Machine::X86_64).map_err(|e| format!("init ELF {e:?}"))?;
    let [text, ro, data] = p.segments() else {
        return Err("init segment count".into());
    };
    if text.address != 0x400000
        || text.address != p.entry
        || text.access != Access::ReadExecute
        || ro.access != Access::Read
        || data.access != Access::ReadWrite
        || data.zero_fill() < 4096
        || p.segments().iter().any(|s| s.address + s.bytes > 0x800000)
    {
        return Err("unexpected init layout".into());
    }
    Ok(())
}
