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
