//! Read the on-disk BPB and directories without consulting allocation state.
use super::{crc, invalid};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs::File,
    io::{self, Read, Seek, SeekFrom},
    path::Path,
};

fn u16at(b: &[u8], i: usize) -> usize {
    u16::from_le_bytes(b[i..i + 2].try_into().unwrap()) as usize
}
fn val(b: &[u8], i: usize) -> u32 {
    u32::from_le_bytes(b[i..i + 4].try_into().unwrap())
}
fn wide(b: &[u8], i: usize) -> u64 {
    u64::from_le_bytes(b[i..i + 8].try_into().unwrap())
}
fn require(ok: bool) -> io::Result<()> {
    if ok { Ok(()) } else { Err(invalid()) }
}
fn read(f: &mut File, lba: u64, count: usize) -> io::Result<Vec<u8>> {
    let mut buf = vec![0; count * 512];
    f.seek(SeekFrom::Start(lba * 512))?;
    f.read_exact(&mut buf)?;
    Ok(buf)
}
pub fn read_tree(path: &Path) -> io::Result<BTreeMap<String, Vec<u8>>> {
    let mut f = File::open(path)?;
    require(f.metadata()?.len() == 64 << 20)?;
    let last = 131071;
    let m = read(&mut f, 0, 1)?;
    require(
        m[450] == 238
            && val(&m, 454) == 1
            && u64::from(val(&m, 458)) == last
            && m[510..] == [85, 170],
    )?;
    let mut first = None;
    for (here, other, index) in [(1, last, 2), (last, 1, last - 32)] {
        let mut h = read(&mut f, here, 1)?;
        let sum = val(&h, 16);
        h[16..20].fill(0);
        require(
            &h[..8] == b"EFI PART"
                && val(&h, 8) == 65536
                && val(&h, 12) == 92
                && sum == crc(&h[..92])
                && wide(&h, 24) == here
                && wide(&h, 32) == other
                && wide(&h, 40) == 34
                && wide(&h, 48) == last - 33
                && wide(&h, 72) == index
                && val(&h, 80) == 128
                && val(&h, 84) == 128,
        )?;
        let table = read(&mut f, index, 32)?;
        require(
            val(&h, 88) == crc(&table)
                && table[..16] == super::ESP_GUID
                && table[128..].iter().all(|&x| x == 0),
        )?;
        let pair = (h[56..72].to_vec(), table);
        if let Some(ref primary) = first {
            require(primary == &pair)?;
        } else {
            first = Some(pair);
        }
    }
    let table = first.ok_or_else(invalid)?.1;
    let start = wide(&table, 32);
    let end = wide(&table, 40);
    require(start >= 34 && start < end && end <= last - 33)?;
    let b = read(&mut f, start, 1)?;
    let reserved = u16at(&b, 14) as u64;
    let fs = u64::from(val(&b, 36));
    require(
        u16at(&b, 11) == 512
            && b[13] == 1
            && reserved == 32
            && b[16] == 2
            && u64::from(val(&b, 32)) == end - start + 1
            && fs > 0
            && fs <= 1024
            && b[510..] == [85, 170]
            && b == read(&mut f, start + 6, 1)?,
    )?;
    let data = start + reserved + 2 * fs;
    require(end >= data + 65524 && end - data + 3 <= fs * 128)?;
    let fat = read(&mut f, start + reserved, fs as usize)?;
    require(fat == read(&mut f, start + reserved + fs, fs as usize)?)?;
    let mut visited = BTreeSet::new();
    let mut chain = |mut c: u32, len: usize| -> io::Result<Vec<u8>> {
        require(len > 0 && len <= 32 << 20)?;
        let mut bytes = Vec::new();
        while bytes.len() < len {
            require(c >= 2 && data + u64::from(c) - 2 <= end && visited.insert(c))?;
            bytes.extend(read(&mut f, data + u64::from(c) - 2, 1)?);
            c = val(&fat, c as usize * 4) & 0xfffffff;
        }
        require(c >= 0xffffff8)?;
        bytes.truncate(len);
        Ok(bytes)
    };
    let mut pending = vec![(String::new(), val(&b, 44))];
    let mut files = BTreeMap::new();
    while let Some((prefix, cluster)) = pending.pop() {
        let dir = chain(cluster, 512)?;
        let mut long = None;
        for row in dir.as_chunks::<32>().0 {
            if row[0] == 0 {
                break;
            }
            if row[0] == b'.' {
                continue;
            }
            if row[11] == 15 {
                require(row[0] == 0x41 && long.is_none())?;
                let units =
                    [1, 3, 5, 7, 9, 14, 16, 18, 20, 22, 24, 28, 30].map(|i| u16at(row, i) as u16);
                let n = units.iter().position(|&u| u == 0).ok_or_else(invalid)?;
                long = Some((
                    String::from_utf16(&units[..n]).map_err(|_| invalid())?,
                    row[13],
                ));
                continue;
            }
            let name = if let Some((s, checksum)) = long.take() {
                require(
                    row[..11]
                        .iter()
                        .fold(0u8, |c, &b| c.rotate_right(1).wrapping_add(b))
                        == checksum,
                )?;
                s
            } else {
                let stem = std::str::from_utf8(&row[..8])
                    .map_err(|_| invalid())?
                    .trim_end();
                let ext = std::str::from_utf8(&row[8..11])
                    .map_err(|_| invalid())?
                    .trim_end();
                if ext.is_empty() {
                    stem.to_string()
                } else {
                    format!("{stem}.{ext}")
                }
            };
            let c = ((u16at(row, 20) << 16) | u16at(row, 26)) as u32;
            let path = format!("{prefix}{name}");
            if row[11] == 16 {
                require(matches!(path.as_str(), "EFI" | "EFI/BOOT"))?;
                pending.push((path + "/", c));
            } else {
                require(prefix == "EFI/BOOT/" && row[11] == 32)?;
                let content = chain(c, val(row, 28) as usize)?;
                require(files.insert(path, content).is_none())?;
            }
        }
        require(long.is_none())?;
    }
    require(!files.is_empty())?;
    Ok(files)
}
