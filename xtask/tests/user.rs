use quartz_boot::archive::Archive;
use xtask::image::{live::archive, user::inspect};
#[test]
fn user_b2_archive_contains_static_init() {
    let blob = archive().unwrap();
    let bytes = Archive::parse(&blob).unwrap().get("init").unwrap();
    inspect(bytes).unwrap();
    assert_eq!(bytes, xtask::image::user::init().unwrap());
    let mut bad = bytes.to_vec();
    bad[16] = 3;
    assert!(inspect(&bad).is_err());
    let mut bad = bytes.to_vec();
    bad[24..32].copy_from_slice(&0xffffffff80000000u64.to_le_bytes());
    assert!(inspect(&bad).is_err());
    let mut bad = bytes.to_vec();
    let p = 64 + 2 * 56;
    let file = bad[p + 32..p + 40].to_vec();
    bad[p + 40..p + 48].copy_from_slice(&file);
    assert!(inspect(&bad).is_err());
}

#[test]
fn user_g8_boot_package_rejects_changed_layout_and_payload() {
    use xtask::image::{kernel, live::verify_module};
    let elf = kernel(&xtask::repo::root()).unwrap();
    let module = archive().unwrap();
    verify_module(&elf, &module).unwrap();
    let files = Archive::parse(&module).unwrap();
    let child = files.get("child").unwrap();
    assert!(!child.starts_with(b"\x7fELF"));
    let parsed = orion_elf::package::decode(child).unwrap();
    assert_eq!(parsed.entry, 0x400000);
    for i in [8, 16, 24, 32, child.len() - 1] {
        let mut changed = child.to_vec();
        changed[i] ^= 1;
        let mut alternate = vec![0; module.len()];
        let n = quartz_boot::archive::encode(
            &[("init", files.get("init").unwrap()), ("child", &changed)],
            &mut alternate,
        )
        .unwrap();
        assert!(Archive::parse(&alternate[..n]).is_ok());
        assert!(verify_module(&elf, &alternate[..n]).is_err());
    }
}
