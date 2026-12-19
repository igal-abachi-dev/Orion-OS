use core::mem::{align_of, offset_of, size_of};
use quartz_abi::{Error, wire::*};
#[test]
fn mem_a2_fixed_layouts() {
    assert_eq!(
        (
            size_of::<Bootstrap>(),
            align_of::<Bootstrap>(),
            offset_of!(Bootstrap, handles)
        ),
        (4096, 4096, 48)
    );
    assert_eq!(
        (
            size_of::<IpcPage>(),
            align_of::<IpcPage>(),
            offset_of!(IpcPage, transfers)
        ),
        (4096, 4096, 40)
    );
    assert_eq!(
        (
            size_of::<SysResult>(),
            align_of::<SysResult>(),
            offset_of!(SysResult, words)
        ),
        (56, 8, 24)
    );
}
#[test]
fn mem_a2_validate_prefix_before_decoding() {
    let mut page = [0; 4096];
    page[4..8].copy_from_slice(&4096u32.to_le_bytes());
    assert!(Bootstrap::decode(&page).is_ok());
    assert!(IpcPage::decode(&page).is_ok());
    for n in 0..4096 {
        assert!(IpcPage::decode(&page[..n]).is_err());
        assert!(Bootstrap::decode(&page[..n]).is_err());
    }
    for off in [0, 2, 4, 8, 15, 4095] {
        let mut bad = page;
        bad[off] ^= 1;
        assert!(IpcPage::decode(&bad).is_err());
        assert!(Bootstrap::decode(&bad).is_err());
    }
    page[32] = 3;
    assert!(IpcPage::decode(&page).is_err());
    page[32] = 17;
    assert!(Bootstrap::decode(&page).is_err());
    let mut r = [0; 56];
    r[4] = 56;
    assert_eq!(SysResult::decode(&r).unwrap().status, 0);
    r[16] = 9;
    assert_eq!(
        SysResult::decode(&r).unwrap().status,
        Error::Unsupported as u64
    );
    r[16] = 10;
    assert!(SysResult::decode(&r).is_err());
    assert!(SysResult::decode(&r[..55]).is_err());
}
#[test]
fn mem_a2_nonempty_roundtrip() {
    let mut b = Bootstrap::new();
    b.handles[0] = 42;
    b.count = 1;
    assert!(b.encode().is_err(), "zero generation");
    let id = quartz_abi::CapId::new(42, 1).unwrap().raw();
    b.handles[0] = id;
    let bytes = b.encode().unwrap();
    assert_eq!(bytes[48], 42);
    assert_eq!(Bootstrap::decode(&bytes).unwrap().handles[0], id);
    let mut p = IpcPage::new();
    p.count = 1;
    p.transfers[0] = Transfer {
        source: 42,
        destination: 7,
        rights: 1,
    };
    assert!(p.encode().is_err(), "zero generation");
    p.transfers[0].source = id;
    let mut bytes = p.encode().unwrap();
    assert_eq!(
        IpcPage::decode(&bytes).unwrap().transfers[0],
        p.transfers[0]
    );
    bytes[63] = 1;
    assert!(IpcPage::decode(&bytes).is_err());
}
#[test]
fn mem_a2_cap_id_layout() {
    use quartz_abi::CapId;
    assert_eq!(size_of::<CapId>(), 8);
    assert_eq!(align_of::<CapId>(), 8);
    let c = CapId::new(7, 2).unwrap();
    assert_eq!(c.raw(), 0x200000007);
    assert_eq!(CapId::try_from(c.raw()), Ok(c));
    assert_eq!((c.slot(), c.generation()), (7, 2));
    assert!(CapId::new(1, 0).is_err());
    assert!(CapId::try_from(0).is_err());
    assert!(CapId::try_from(0xffffffff).is_err());
}
