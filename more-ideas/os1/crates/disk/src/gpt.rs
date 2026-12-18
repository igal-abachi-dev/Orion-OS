use crate::{Dev, SECTOR};
use alloc::{string::String, vec, vec::Vec};

/// EFI system partition, C12A7328-F81F-11D2-BA4B-00A0C93EC93B.
pub const ESP: [u8; 16] = [0x28, 0x73, 0x2A, 0xC1, 0x1F, 0xF8, 0xD2, 0x11, 0xBA, 0x4B, 0, 0xA0, 0xC9, 0x3E, 0xC9, 0x3B];
/// Orion system partition, 4F52494F-4E4F-5346-8001-000000000001.
pub const ORION: [u8; 16] = [0x4F, 0x49, 0x52, 0x4F, 0x4F, 0x4E, 0x46, 0x53, 0x80, 0x01, 0, 0, 0, 0, 0, 1];

const ENTRIES: usize = 128;
const ENTRY: usize = 128;
const TABLE_SECTORS: u64 = (ENTRIES * ENTRY / SECTOR) as u64;

#[derive(Clone, Debug, PartialEq)]
pub struct Partition {
    pub kind: [u8; 16],
    pub id: [u8; 16],
    pub first: u64,
    /// Inclusive, as on disk.
    pub last: u64,
    pub name: String,
}

pub fn crc32(data: &[u8]) -> u32 {
    !data.iter().fold(!0u32, |mut c, b| {
        c ^= *b as u32;
        (0..8).for_each(|_| c = c >> 1 ^ (0xEDB8_8320 & (c & 1).wrapping_neg()));
        c
    })
}

/// First and last sector a partition may use on a disk of `sectors`.
pub fn usable(sectors: u64) -> (u64, u64) {
    (2 + TABLE_SECTORS, sectors - 2 - TABLE_SECTORS)
}

/// Write a protective MBR plus primary and backup partition tables.
pub fn write<D: Dev>(d: &mut D, disk_id: [u8; 16], parts: &[Partition]) -> Result<(), D::Err> {
    let n = d.sectors();
    let mut mbr = [0u8; SECTOR];
    mbr[446..462].copy_from_slice(&[0, 0, 2, 0, 0xEE, 0xFF, 0xFF, 0xFF, 1, 0, 0, 0, 0, 0, 0, 0]);
    mbr[458..462].copy_from_slice(&((n - 1).min(u32::MAX as u64) as u32).to_le_bytes());
    mbr[510..].copy_from_slice(&[0x55, 0xAA]);
    d.write(0, &mbr)?;

    let mut table = vec![0u8; ENTRIES * ENTRY];
    for (p, e) in parts.iter().zip(table.chunks_exact_mut(ENTRY)) {
        e[..16].copy_from_slice(&p.kind);
        e[16..32].copy_from_slice(&p.id);
        e[32..40].copy_from_slice(&p.first.to_le_bytes());
        e[40..48].copy_from_slice(&p.last.to_le_bytes());
        for (c, s) in p.name.encode_utf16().take(35).zip(e[56..].chunks_exact_mut(2)) {
            s.copy_from_slice(&c.to_le_bytes());
        }
    }
    let (first, last) = usable(n);
    let header = |me: u64, other: u64, tab: u64| {
        let mut h = [0u8; SECTOR];
        h[..8].copy_from_slice(b"EFI PART");
        h[8..12].copy_from_slice(&0x1_0000u32.to_le_bytes());
        h[12..16].copy_from_slice(&92u32.to_le_bytes());
        for (o, v) in [(24, me), (32, other), (40, first), (48, last), (72, tab)] {
            h[o..o + 8].copy_from_slice(&v.to_le_bytes());
        }
        h[56..72].copy_from_slice(&disk_id);
        for (o, v) in [(80, ENTRIES as u32), (84, ENTRY as u32), (88, crc32(&table))] {
            h[o..o + 4].copy_from_slice(&v.to_le_bytes());
        }
        let c = crc32(&h[..92]);
        h[16..20].copy_from_slice(&c.to_le_bytes());
        h
    };
    d.write(n - 1 - TABLE_SECTORS, &table)?;
    d.write(n - 1, &header(n - 1, 1, n - 1 - TABLE_SECTORS))?;
    d.write(2, &table)?;
    d.write(1, &header(1, n - 1, 2))
}

/// Read the partition table, falling back to the backup copy. `None` means
/// the disk has no intact GPT.
pub fn read<D: Dev>(d: &mut D) -> Result<Option<Vec<Partition>>, D::Err> {
    let n = d.sectors();
    for at in [1, n.saturating_sub(1)] {
        if let Some(p) = read_at(d, at)? {
            return Ok(Some(p));
        }
    }
    Ok(None)
}

fn read_at<D: Dev>(d: &mut D, at: u64) -> Result<Option<Vec<Partition>>, D::Err> {
    let mut h = [0u8; SECTOR];
    if at >= d.sectors() {
        return Ok(None);
    }
    d.read(at, &mut h)?;
    let q = |b: &[u8], o: usize| u64::from_le_bytes(b[o..o + 8].try_into().unwrap());
    let w = |b: &[u8], o: usize| u32::from_le_bytes(b[o..o + 4].try_into().unwrap());
    let (size, sum) = (w(&h, 12) as usize, w(&h, 16));
    h[16..20].fill(0);
    if &h[..8] != b"EFI PART" || !(92..=SECTOR).contains(&size) || crc32(&h[..size]) != sum {
        return Ok(None);
    }
    let (tab, cnt, len) = (q(&h, 72), w(&h, 80) as usize, w(&h, 84) as usize);
    if cnt > 1024 || !(128..=4096).contains(&len) || !len.is_power_of_two() || tab >= d.sectors() {
        return Ok(None);
    }
    let mut t = vec![0u8; (cnt * len).next_multiple_of(SECTOR)];
    if tab + (t.len() / SECTOR) as u64 > d.sectors() {
        return Ok(None);
    }
    d.read(tab, &mut t)?;
    if crc32(&t[..cnt * len]) != w(&h, 88) {
        return Ok(None);
    }
    let parts = t[..cnt * len].chunks_exact(len).filter(|e| e[..16] != [0; 16]).map(|e| {
        let name: Vec<u16> = e[56..128].chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
        let end = name.iter().position(|&c| c == 0).unwrap_or(name.len());
        Partition {
            kind: e[..16].try_into().unwrap(),
            id: e[16..32].try_into().unwrap(),
            first: q(e, 32),
            last: q(e, 40),
            name: String::from_utf16_lossy(&name[..end]),
        }
    });
    let n = d.sectors();
    Ok(Some(parts.filter(|p| p.first <= p.last && p.last < n).collect()))
}
