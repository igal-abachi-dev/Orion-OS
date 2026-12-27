//! Live image assembly. Verify the bytes in memory before packaging them.
use crate::{
    hashing::{sha256_file, sha256_hex},
    qemu::argv::DriveSpec,
    runroot::RunRoot,
};
use quartz_boot::archive::{self, Archive};
use std::{collections::BTreeMap, fs, path::Path};

pub(crate) const CONFIG:&[u8]=b"timeout: 0\n\n/Quartz\n    protocol: limine\n    kaslr: yes\n    path: boot():/EFI/BOOT/QUARTZ.ELF\n    module_path: boot():/EFI/BOOT/BOOT.QZA\n";

pub fn archive() -> Result<Vec<u8>, String> {
    programs(false)
}
pub(crate) fn programs(lab: bool) -> Result<Vec<u8>, String> {
    let init = super::user::program("init", lab)?;
    let child = super::user::program("child", lab)?;
    let plan =
        orion_elf::plan(&child, orion_elf::Machine::X86_64).map_err(|e| format!("child {e:?}"))?;
    let mut packed = vec![0; child.len() + 88];
    let n =
        orion_elf::package::encode(&plan, &mut packed).map_err(|e| format!("segments {e:?}"))?;
    let child = &packed[..n];
    let mut data = vec![0; child.len() + init.len() + 512];
    let n = archive::encode(&[("init", &init), ("child", child)], &mut data)
        .map_err(|e| format!("{e:?}"))?;
    data.truncate(n);
    Ok(data)
}
// The R segment starts with the 8-byte build identity, 64-byte run
// field and a dedicated digest. Trust in the kernel itself is a TRUST gate.
fn anchor(elf: &[u8]) -> Result<usize, String> {
    super::inspect(elf)?;
    let off = u64::from_le_bytes(elf[128..136].try_into().unwrap()) as usize;
    let size = u64::from_le_bytes(elf[152..160].try_into().unwrap());
    if size < 104 || elf.get(off..off + 8) != Some(b"Quartz\0\0") {
        return Err("module anchor".into());
    }
    Ok(off + 72)
}
pub(super) fn bind_module(elf: &mut [u8], module: &[u8]) -> Result<(), String> {
    let i = anchor(elf)?;
    if elf[i..i + 32] != [0; 32] {
        return Err("occupied module anchor".into());
    }
    elf[i..i + 32].copy_from_slice(&archive::digest(module));
    Ok(())
}
pub fn verify_module(elf: &[u8], module: &[u8]) -> Result<(), String> {
    let i = anchor(elf)?;
    if elf[i..i + 32] != archive::digest(module) {
        return Err("module digest".into());
    }
    Ok(())
}
pub fn verified(root: &Path) -> Result<BTreeMap<String, Vec<u8>>, String> {
    let manifest: serde_json::Value =
        serde_json::from_str(include_str!("../../../profiles/lab/inputs.json"))
            .map_err(|e| e.to_string())?;
    let mut files = BTreeMap::new();
    for name in [
        "limine.h",
        "limine-binary/BOOTX64.EFI",
        "limine-binary/LICENSE",
        "limine-binary/3RDPARTY.md",
    ] {
        let path = root.join("out/inputs").join(name);
        let data = fs::read(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        if manifest["limine"]["files"][name] != sha256_hex(&data) {
            return Err(format!("hash mismatch: {name}"));
        }
        files.insert(name.to_owned(), data);
    }
    Ok(files)
}
pub fn assemble(
    run: &RunRoot,
    elf: &[u8],
    module: &[u8],
    loader: &[u8],
    license: &[u8],
    notices: &[u8],
) -> Result<DriveSpec, String> {
    verify_module(elf, module)?;
    if loader.is_empty() || license.is_empty() || notices.is_empty() {
        return Err("missing loader or notices".into());
    }
    Archive::parse(module)
        .map_err(|e| format!("archive: {e:?}"))?
        .get("init")
        .ok_or("missing init")?;
    let files = [
        ("BOOTX64.EFI", loader),
        ("limine.conf", CONFIG),
        ("QUARTZ.ELF", elf),
        ("BOOT.QZA", module),
        ("LICENSE", license),
        ("NOTICES.TXT", notices),
    ];
    let path = super::media::build(run, &files).map_err(|e| e.to_string())?;
    let tree = super::media::read_tree(&path).map_err(|e| e.to_string())?;
    if tree.len() != files.len()
        || files
            .iter()
            .any(|(n, b)| tree.get(&format!("EFI/BOOT/{n}")).map(Vec::as_slice) != Some(*b))
    {
        return Err("ESP readback mismatch".into());
    }
    Ok(DriveSpec {
        id: "live".into(),
        path,
        readonly: true,
    })
}

pub fn live(root: &Path, run: &RunRoot, elf: &[u8]) -> Result<DriveSpec, String> {
    package(root, run, elf, false)
}
pub(crate) fn package(
    root: &Path,
    run: &RunRoot,
    elf: &[u8],
    lab: bool,
) -> Result<DriveSpec, String> {
    let inputs = verified(root)?;
    assemble(
        run,
        elf,
        &programs(lab)?,
        &inputs["limine-binary/BOOTX64.EFI"],
        &inputs["limine-binary/LICENSE"],
        &inputs["limine-binary/3RDPARTY.md"],
    )
}

pub fn image(root: &Path) -> Result<String, String> {
    let run = RunRoot::create(&root.join("out/runs"), "BOOT-B3")?;
    let drive = live(root, &run, &super::kernel(root)?)?;
    let hash = sha256_file(&drive.path).map_err(|e| e.to_string())?;
    fs::write(run.sub("evidence").join("live.sha256"), &hash).map_err(|e| e.to_string())?;
    Ok(format!("{} sha256 {hash}", drive.path.display()))
}
