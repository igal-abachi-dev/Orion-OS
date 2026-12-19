use quartz_boot::acpi::require_bsp;
fn fix(b: &mut [u8], i: usize) {
    b[i] = 0;
    b[i] = 0u8.wrapping_sub(b.iter().fold(0u8, |x, y| x.wrapping_add(*y)));
}
#[test]
fn user_d1_acpi_bounds_and_cpus() {
    let mut r = [0; 36];
    r[..8].copy_from_slice(b"RSD PTR ");
    r[15] = 2;
    r[20] = 36;
    r[24] = 1;
    fix(&mut r[..20], 8);
    fix(&mut r, 32);
    let mut x = [0; 44];
    x[..4].copy_from_slice(b"XSDT");
    x[4] = 44;
    x[36] = 2;
    fix(&mut x, 9);
    let mut m = [0; 68];
    m[..4].copy_from_slice(b"APIC");
    m[4] = 68;
    m[44..52].copy_from_slice(&[0, 8, 0, 3, 1, 0, 0, 0]);
    m[52] = 9;
    m[53] = 16;
    m[57] = 1;
    m[60] = 1;
    fix(&mut m, 9);
    let check = |r: &[u8], x: &[u8], m: &[u8], id| {
        require_bsp(r, id, |p, n| {
            Ok(match p {
                1 => x,
                2 => m,
                _ => return Err("address"),
            }
            .get(..n)
            .unwrap_or(&[]))
        })
    };
    for id in [3, 256] {
        check(&r, &x, &m, id).unwrap();
    }
    for i in 0..36 {
        assert!(check(&r[..i], &x, &m, 3).is_err());
    }
    for i in 0..68 {
        assert!(check(&r, &x, &m[..i], 3).is_err());
    }
    for i in 0..3 {
        let (mut a, mut b, mut c) = (r, x, m);
        [&mut a[..], &mut b[..], &mut c[..]][i][10] ^= 1;
        assert!(check(&a, &b, &c, 3).is_err());
    }
    for n in [0, 1, 12, 17, 255] {
        let mut bad = m;
        bad[53] = n;
        fix(&mut bad, 9);
        assert!(check(&r, &x, &bad, 3).is_err());
    }
    m[48] = 0;
    fix(&mut m, 9);
    assert!(check(&r, &x, &m, 3).is_err());
}
