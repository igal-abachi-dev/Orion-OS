use quartz_boot::archive::*;
#[test]
fn boot_b1_roundtrip_and_reject_bad_inputs() {
    let files = [("init", INIT), ("etc/config", b"data".as_slice())];
    let mut a = [0u8; 512];
    let mut b = [0xff; 512];
    let n = encode(&files, &mut a).unwrap();
    let ar = Archive::parse(&a[..n]).unwrap();
    assert_eq!(ar.get("init"), Some(INIT));
    assert_eq!(ar.get("etc/config"), Some(b"data".as_slice()));
    assert_eq!(ar.get("missing"), None);
    assert_eq!(encode(&[files[1], files[0]], &mut b), Ok(n));
    assert_eq!(a[..n], b[..n]);
    assert!(encode(&[files[0], files[0]], &mut b).is_err());
    assert!(encode(&[("../init", INIT)], &mut b).is_err());
    assert!(encode(&files, &mut b[..n - 1]).is_err());
    for cut in 0..n {
        assert!(Archive::parse(&a[..cut]).is_err());
    }
    for off in [0, 8, 12, 16 + 40, n - 1] {
        let mut bad = a;
        bad[off] ^= 1;
        assert!(Archive::parse(&bad[..n]).is_err());
    }
    let mut bad = a;
    bad[16 + 80 + 32..16 + 80 + 36].copy_from_slice(&a[16 + 32..16 + 36]);
    assert!(Archive::parse(&bad[..n]).is_err());
    bad = a;
    bad[16 + 80..16 + 112].copy_from_slice(&a[16..48]);
    assert!(Archive::parse(&bad[..n]).is_err());
}
