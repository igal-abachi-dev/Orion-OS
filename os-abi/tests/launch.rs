use quartz_abi::{CapId, Error, Syscall as Op, launch::*, wire::Bootstrap};
#[test]
fn user_e4_layout_and_negotiation() {
    assert_eq!((Op::ProcCreateEmpty as u64, Op::ProcLoad as u64), (82, 83));
    assert_eq!(Op::try_from(82), Ok(Op::ProcCreateEmpty));
    assert_eq!(Op::try_from(83), Ok(Op::ProcLoad));
    assert_eq!(
        (
            size_of::<Image>(),
            align_of::<Image>(),
            core::mem::offset_of!(Image, rows)
        ),
        (368, 8, 48)
    );
    assert_eq!(
        (size_of::<Segment>(), core::mem::offset_of!(Segment, mode)),
        (40, 32)
    );
    let bytes: Vec<u8> = [1u64, 88, 1, 4096, 0x60000000, 1, 1 << 32, 4096, 0, 4096, 5]
        .into_iter()
        .flat_map(u64::to_le_bytes)
        .collect();
    let image = Image::decode(&bytes).unwrap();
    assert_eq!(image.segments().len(), 1);
    assert_eq!(image.segments()[0].mode, 5);
    for n in 0..bytes.len() {
        assert!(Image::decode(&bytes[..n]).is_err())
    }
    for (i, v, e) in [
        (0, 2, Error::Unsupported),
        (8, 87, Error::Invalid),
        (16, 3, Error::Unsupported),
        (40, 2, Error::Denied),
    ] {
        let mut bad = bytes.clone();
        bad[i] = v;
        assert_eq!(Image::decode(&bad).err(), Some(e));
    }
    assert!(Image::decode(&[0; 369]).is_err());
}
#[test]
fn user_e4_startup_versions_disjoint() {
    let id = CapId::new(5, 13).unwrap();
    for grant in [None, Some(id)] {
        let mut page = [0; 4096];
        page[..40].copy_from_slice(&startup(grant));
        assert_eq!(decode_startup(&page), Ok(grant));
        assert!(Bootstrap::decode(&page).is_err());
        page[4095] = 1;
        assert!(decode_startup(&page).is_err());
        page[4095] = 0;
        page[24] ^= 1;
        assert!(decode_startup(&page).is_err());
    }
    assert!(decode_startup(&Bootstrap::new().encode().unwrap()).is_err());
}
