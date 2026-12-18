//! FAT32, reduced to what a boot partition needs: create a fresh volume with
//! a fixed set of files (8.3 names, contiguous clusters) and read files back.
use crate::{Dev, SECTOR};
use alloc::{collections::BTreeMap, string::String, vec, vec::Vec};

const RESERVED: u64 = 32;
const EOC: u32 = 0x0FFF_FFFF;

fn short_name(n: &str) -> [u8; 11] {
    let (a, b) = n.rsplit_once('.').unwrap_or((n, ""));
    let mut s = [b' '; 11];
    for (d, c) in s[..8].iter_mut().zip(a.bytes()) {
        *d = c.to_ascii_uppercase();
    }
    for (d, c) in s[8..].iter_mut().zip(b.bytes()) {
        *d = c.to_ascii_uppercase();
    }
    s
}

fn entry(name: [u8; 11], attr: u8, cluster: u32, size: u32) -> [u8; 32] {
    let mut e = [0u8; 32];
    e[..11].copy_from_slice(&name);
    e[11] = attr;
    for o in [16, 18, 24] {
        e[o..o + 2].copy_from_slice(&0x5A21u16.to_le_bytes()); // 2025-01-01
    }
    e[20..22].copy_from_slice(&((cluster >> 16) as u16).to_le_bytes());
    e[26..28].copy_from_slice(&(cluster as u16).to_le_bytes());
    e[28..].copy_from_slice(&size.to_le_bytes());
    e
}

/// Format the whole device and store `files` (paths use `/`).
pub fn format<D: Dev>(d: &mut D, serial: u32, files: &[(&str, &[u8])]) -> Result<(), D::Err> {
    let total = d.sectors();
    let spc = match total >> 11 {
        0..=260 => 1u64,
        261..=8192 => 8,
        _ => 16,
    };
    // Each FAT sector describes 128 clusters; two copies.
    let fat_len = (total - RESERVED).div_ceil(128 * spc + 2);
    let data = RESERVED + 2 * fat_len;
    let clusters = (total - data) / spc;
    assert!(clusters >= 65_525, "volume too small for FAT32");
    let cbytes = spc as usize * SECTOR;

    let mut fat: Vec<u32> = vec![0x0FFF_FFF8, EOC, 0];
    let mut chain = |len: usize, at: Option<u32>| -> u32 {
        let n = len.div_ceil(cbytes).max(1) as u32;
        let first = at.unwrap_or(fat.len() as u32);
        if at.is_some() {
            fat[first as usize] = EOC;
            return first;
        }
        (0..n).for_each(|i| fat.push(if i + 1 == n { EOC } else { first + i + 1 }));
        first
    };
    // Directories: path -> (cluster, entries). Each fits one cluster group.
    let mut dirs: BTreeMap<String, (u32, Vec<[u8; 32]>)> = BTreeMap::new();
    let mut label = *b"ORION      ";
    label[5] = b' ';
    dirs.insert(String::new(), (chain(cbytes, Some(2)), vec![entry(label, 8, 0, 0)]));
    let cluster_lba = |c: u32| data + (c as u64 - 2) * spc;
    let mut last = vec![0u8; cbytes];
    for (path, content) in files {
        let (dir, name) = path.rsplit_once('/').unwrap_or(("", path));
        let mut at = String::new();
        for part in dir.split('/').filter(|p| !p.is_empty()) {
            let parent = at.clone();
            if !at.is_empty() {
                at.push('/');
            }
            at.push_str(part);
            if !dirs.contains_key(&at) {
                let c = chain(cbytes, None);
                let up = if parent.is_empty() { 0 } else { dirs[&parent].0 };
                let (mut dot, mut dotdot) = ([b' '; 11], [b' '; 11]);
                dot[0] = b'.';
                dotdot[..2].copy_from_slice(b"..");
                dirs.insert(at.clone(), (c, vec![entry(dot, 0x10, c, 0), entry(dotdot, 0x10, up, 0)]));
                if let Some(p) = dirs.get_mut(&parent) {
                    p.1.push(entry(short_name(part), 0x10, c, 0));
                }
            }
        }
        let c = if content.is_empty() { 0 } else { chain(content.len(), None) };
        if let Some(p) = dirs.get_mut(dir) {
            p.1.push(entry(short_name(name), 0x20, c, content.len() as u32));
        }
        if c != 0 {
            let whole = content.len() / cbytes * cbytes;
            for (i, chunk) in content[..whole].chunks(64 * 1024 / cbytes * cbytes).enumerate() {
                d.write(cluster_lba(c) + (i * (64 * 1024 / cbytes) ) as u64 * spc, chunk)?;
            }
            if whole < content.len() {
                last.fill(0);
                last[..content.len() - whole].copy_from_slice(&content[whole..]);
                d.write(cluster_lba(c) + (whole / SECTOR) as u64, &last)?;
            }
        }
    }
    for (c, entries) in dirs.values() {
        assert!(entries.len() * 32 < cbytes, "directory too large");
        last.fill(0);
        entries.iter().zip(last.chunks_exact_mut(32)).for_each(|(e, s)| s.copy_from_slice(e));
        d.write(cluster_lba(*c), &last)?;
    }

    let used = fat.len() as u64;
    let mut raw: Vec<u8> = fat.iter().flat_map(|e| e.to_le_bytes()).collect();
    raw.resize((fat_len as usize) * SECTOR, 0);
    for copy in 0..2 {
        for (i, chunk) in raw.chunks(64 * 1024).enumerate() {
            d.write(RESERVED + copy * fat_len + i as u64 * 128, chunk)?;
        }
    }

    let mut b = [0u8; SECTOR];
    b[..11].copy_from_slice(b"\xEB\x58\x90ORIONOS ");
    b[11..13].copy_from_slice(&(SECTOR as u16).to_le_bytes());
    b[13] = spc as u8;
    b[14..16].copy_from_slice(&(RESERVED as u16).to_le_bytes());
    b[16] = 2;
    b[21] = 0xF8;
    b[24..28].copy_from_slice(&[63, 0, 255, 0]);
    b[32..36].copy_from_slice(&(total as u32).to_le_bytes());
    b[36..40].copy_from_slice(&(fat_len as u32).to_le_bytes());
    b[44] = 2; // root directory cluster
    b[48] = 1; // FSInfo sector
    b[50] = 6; // backup boot sector
    b[64] = 0x80;
    b[66] = 0x29;
    b[67..71].copy_from_slice(&serial.to_le_bytes());
    b[71..82].copy_from_slice(&label);
    b[82..90].copy_from_slice(b"FAT32   ");
    b[510..].copy_from_slice(&[0x55, 0xAA]);
    let mut info = [0u8; SECTOR];
    info[..4].copy_from_slice(b"RRaA");
    info[484..488].copy_from_slice(b"rrAa");
    info[488..492].copy_from_slice(&((clusters + 2 - used) as u32).to_le_bytes());
    info[492..496].copy_from_slice(&(used as u32).to_le_bytes());
    info[510..].copy_from_slice(&[0x55, 0xAA]);
    for at in [0, 6] {
        d.write(at, &b)?;
        d.write(at + 1, &info)?;
    }
    Ok(())
}

/// Read a file by path, or `None` if it does not exist.
pub fn read_file<D: Dev>(d: &mut D, path: &str) -> Result<Option<Vec<u8>>, D::Err> {
    let mut b = [0u8; SECTOR];
    d.read(0, &mut b)?;
    let w = |o: usize| u32::from_le_bytes(b[o..o + 4].try_into().unwrap());
    let (spc, reserved) = (b[13] as u64, u16::from_le_bytes([b[14], b[15]]) as u64);
    if b[510..] != [0x55, 0xAA] || spc == 0 {
        return Ok(None);
    }
    let data = reserved + b[16] as u64 * w(36) as u64;
    let load = |d: &mut D, first: u32| -> Result<Vec<u8>, D::Err> {
        let (mut out, mut c) = (Vec::new(), first & 0x0FFF_FFFF);
        while (2..0x0FFF_FFF8).contains(&c) && out.len() < 1 << 30 {
            let at = out.len();
            out.resize(at + spc as usize * SECTOR, 0);
            d.read(data + (c as u64 - 2) * spc, &mut out[at..])?;
            let mut s = [0u8; SECTOR];
            d.read(reserved + c as u64 / 128, &mut s)?;
            let o = c as usize % 128 * 4;
            c = u32::from_le_bytes(s[o..o + 4].try_into().unwrap()) & 0x0FFF_FFFF;
        }
        Ok(out)
    };
    let mut cluster = w(44);
    let parts: Vec<&str> = path.split(['/', '\\']).filter(|p| !p.is_empty()).collect();
    for (i, part) in parts.iter().enumerate() {
        let dir = load(d, cluster)?;
        let want = short_name(part);
        let Some(e) = dir.chunks_exact(32).take_while(|e| e[0] != 0).find(|e| e[..11] == want && e[11] & 8 == 0) else {
            return Ok(None);
        };
        cluster = (u16::from_le_bytes([e[20], e[21]]) as u32) << 16 | u16::from_le_bytes([e[26], e[27]]) as u32;
        if i + 1 == parts.len() {
            if e[11] & 0x10 != 0 {
                return Ok(None);
            }
            let size = u32::from_le_bytes(e[28..32].try_into().unwrap()) as usize;
            let mut f = if size == 0 { Vec::new() } else { load(d, cluster)? };
            f.truncate(size);
            return Ok(Some(f));
        }
    }
    Ok(None)
}
