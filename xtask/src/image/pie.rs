//! Only a static PIE with relative fixups into its file-backed data is allowed.
//! Match the exact dynamic tags produced by the pinned freestanding linker.
use std::collections::BTreeSet;
fn word(b: &[u8], i: usize) -> u64 {
    u64::from_le_bytes(b[i..i + 8].try_into().unwrap())
}
pub(super) fn verify(elf: &[u8], end: u64, requests: usize) -> Result<(), String> {
    let bad = "unexpected PIE relocation";
    let d = &elf[64 + 4 * 56..];
    let ro = &elf[120..];
    let rw = &elf[176..];
    let data = word(rw, 16);
    let addr = word(d, 16);
    let off = word(d, 8);
    let size = word(d, 32);
    if word(d, 0) != 0x600000002
        || size == 0
        || !size.is_multiple_of(16)
        || word(d, 40) != size
        || addr.checked_sub(data) != off.checked_sub(word(rw, 8))
        || addr < data + requests as u64
        || addr.checked_add(size) != Some(data + word(rw, 32))
    {
        return Err(bad.into());
    }
    let table = elf
        .get(off as usize..off.checked_add(size).ok_or(bad)? as usize)
        .ok_or(bad)?;
    let mut tags = std::collections::BTreeMap::new();
    for row in table.as_chunks::<16>().0.iter() {
        let (key, val) = (word(row, 0), word(row, 8));
        if !matches!(
            key,
            0 | 4 | 5 | 6 | 7 | 8 | 9 | 10 | 11 | 21 | 30 | 0x6fff_fef5 | 0x6fff_fff9 | 0x6fff_fffb
        ) || tags.insert(key, val).is_some()
        {
            return Err(bad.into());
        }
    }
    if word(table, table.len() - 16) != 0
        || tags.get(&0) != Some(&0)
        || tags.get(&9) != Some(&24)
        || tags.get(&30) != Some(&10)
        || tags.get(&0x6fff_fffb) != Some(&0x0800_0001)
    {
        return Err(bad.into());
    }
    let rela = *tags.get(&7).ok_or(bad)?;
    let bytes = *tags.get(&8).ok_or(bad)?;
    if bytes == 0
        || !bytes.is_multiple_of(24)
        || tags.get(&0x6fff_fff9) != Some(&(bytes / 24))
        || rela < word(ro, 16) + 72
        || rela.checked_add(bytes) != Some(word(ro, 16) + word(ro, 32))
    {
        return Err(bad.into());
    }
    let base = word(ro, 8) + (rela - word(ro, 16));
    let mut targets = BTreeSet::new();
    for row in elf[base as usize..(base + bytes) as usize]
        .as_chunks::<24>()
        .0
        .iter()
    {
        let (dst, kind, addend) = (word(row, 0), word(row, 8), word(row, 16));
        if kind != 8
            || !dst.is_multiple_of(8)
            || dst < data + requests as u64
            || dst > addr - 8
            || !targets.insert(dst)
            || !(word(elf, 24)..=end).contains(&addend)
        {
            return Err(format!("{bad} kind={kind}"));
        }
    }
    Ok(())
}
#[test]
fn user_e6_reject_text_symbol_and_foreign_addend() {
    let elf = super::kernel(&crate::repo::root()).unwrap();
    let off = word(&elf, 296) as usize;
    let rel = elf[off..]
        .as_chunks::<16>()
        .0
        .iter()
        .find(|&r| word(r, 0) == 7)
        .unwrap();
    let start = (word(rel, 8) - word(&elf, 136) + word(&elf, 128)) as usize;
    for (i, value) in [
        (start, word(&elf, 24)),
        (start + 8, 1),
        (start + 16, 0),
        (start + 24, word(&elf, start)),
        (296, u64::MAX),
    ] {
        let mut bad = elf.clone();
        bad[i..i + 8].copy_from_slice(&value.to_le_bytes());
        assert!(super::inspect(&bad).is_err());
    }
}
