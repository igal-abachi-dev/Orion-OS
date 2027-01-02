use quartz_abi::{CapId, Error, launch::*};

#[test]
fn ipc_c4_named_startup_is_versioned_and_bounded() {
    let h = CapId::new(9, 7).unwrap();
    let row = [2, h.raw(), 1];
    let mut args = [0; 96];
    for n in [0, 5, usize::MAX] {
        assert_eq!(Offers::decode(&args, n).err(), Some(Error::Invalid));
    }
    for (chunk, x) in args.chunks_mut(8).zip(row.into_iter().cycle()) {
        chunk.copy_from_slice(&x.to_le_bytes());
    }
    assert!(Offers::decode(&args[..24], 1).is_ok());
    assert_eq!(Offers::decode(&args[..48], 2).err(), Some(Error::Invalid));
    for tag in [0, 1, 6, u64::MAX] {
        args[..8].copy_from_slice(&tag.to_le_bytes());
        assert!(Offers::decode(&args[..24], 1).is_err());
    }
    let mut named = Names::default();
    named.insert(3, h).unwrap();
    assert_eq!(named.insert(3, h), Err(Error::Invalid));
    let mut page = [0; 4096];
    page[..72].copy_from_slice(&named.encode(Some(CapId::new(0, 1).unwrap())));
    assert!(decode_startup(&page).is_err());
    let (me, names) = Names::decode(&page).unwrap();
    assert_eq!(me, CapId::new(0, 1).ok());
    assert_eq!(names.get(3), Some(h));
    assert_eq!(names.get(2), None);
    page[4095] = 1;
    assert!(Names::decode(&page).is_err());
}
