use xtask::{hashing::sha256_file, image::kernel, image::live::*, repo, runroot::RunRoot};
#[test]
fn boot_b3_reproducible_and_requires_loader_and_module() {
    let root = repo::root();
    let elf = kernel(&root).unwrap();
    let module = archive().unwrap();
    let make = || RunRoot::create(&root.join("out/runs"), "BOOT-B3").unwrap();
    let build = |loader: &[u8], module: &[u8]| {
        assemble(&make(), &elf, module, loader, b"license", b"notices")
    };
    let a = build(b"lab-loader", &module).unwrap();
    let b = build(b"lab-loader", &module).unwrap();
    assert!(a.readonly && b.readonly);
    assert_eq!(sha256_file(&a.path).unwrap(), sha256_file(&b.path).unwrap());
    assert!(build(&[], &module).is_err());
    assert!(build(b"lab-loader", &[]).is_err());
    assert!(verified(&root.join("out/no-loader")).is_err());
}
