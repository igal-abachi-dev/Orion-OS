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
    let mut data = vec![0; child.len() + init.len() + 512];
    let n = archive::encode(&[("init", &init), ("child", &child)], &mut data)
        .map_err(|e| format!("{e:?}"))?;
    data.truncate(n);
    Ok(data)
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
    super::inspect(elf)?;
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
