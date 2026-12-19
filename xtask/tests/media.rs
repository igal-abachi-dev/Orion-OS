use std::io::{Seek, SeekFrom, Write};
use xtask::{image::media::*, repo, runroot::RunRoot};
#[test]
fn boot_b2_mirrors_and_chain() {
    let run = RunRoot::create(&repo::root().join("out/runs"), "BOOT-B2").unwrap();
    let path = build(
        &run,
        &[("BOOTX64.EFI", &[0x77; 1025]), ("limine.conf", b"config")],
    )
    .unwrap();
    let files = read_tree(&path).unwrap();
    assert_eq!(files["EFI/BOOT/limine.conf"], b"config");
    assert_eq!(files["EFI/BOOT/BOOTX64.EFI"], [0x77; 1025]);
    let mut file = std::fs::OpenOptions::new().write(true).open(&path).unwrap();
    for offset in [
        512 + 16,
        1024 + 42,
        64 * 1024 * 1024 - 512 + 16,
        64 * 1024 * 1024 - 33 * 512 + 42,
    ] {
        let mut f = std::fs::File::open(&path).unwrap();
        let mut byte = [0];
        f.seek(SeekFrom::Start(offset)).unwrap();
        std::io::Read::read_exact(&mut f, &mut byte).unwrap();
        file.seek(SeekFrom::Start(offset)).unwrap();
        file.write_all(&[byte[0] ^ 1]).unwrap();
        assert!(read_tree(&path).is_err());
        file.seek(SeekFrom::Start(offset)).unwrap();
        file.write_all(&byte).unwrap();
    }
    assert_eq!(read_tree(&path).unwrap(), files);
    for fat in [2080, 3104] {
        file.seek(SeekFrom::Start(fat * 512 + 5 * 4)).unwrap();
        file.write_all(&0x0fff_ffffu32.to_le_bytes()).unwrap();
    }
    assert!(read_tree(&path).is_err());
}
