//! Fixed 64 MiB Q35 lab disk. Only the new, exclusive run file is writable.
use crate::runroot::RunRoot;
use std::{
    io::{self, Seek, SeekFrom, Write},
    path::{Path, PathBuf},
};
mod verify;
pub use verify::read_tree;
const SECTORS: u32 = 131072;
const ESP: u32 = 2048;
const LAST: u32 = 129023;
const FAT: u32 = 1024;
const DATA: u32 = ESP + 32 + 2 * FAT;
const ESP_GUID: [u8; 16] = [
    0x28, 0x73, 0x2a, 0xc1, 0x1f, 0xf8, 0xd2, 0x11, 0xba, 0x4b, 0, 0xa0, 0xc9, 0x3e, 0xc9, 0x3b,
];
fn invalid() -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, "invalid Quartz live image")
}
fn put(b: &mut [u8], p: usize, v: &[u8]) {
    b[p..p + v.len()].copy_from_slice(v)
}
fn set(b: &mut [u8], p: usize, v: u32) {
    put(b, p, &v.to_le_bytes())
}
fn crc(bytes: &[u8]) -> u32 {
    let mut c = !0u32;
    for &b in bytes {
        c ^= b as u32;
        for _ in 0..8 {
            c = (c >> 1) ^ if c & 1 != 0 { 0xedb88320 } else { 0 };
        }
    }
    !c
}
fn entry(name: &[u8; 11], cluster: u32, len: usize, dir: bool) -> [u8; 32] {
    let mut b = [0; 32];
    put(&mut b, 0, name);
    b[11] = if dir { 16 } else { 32 };
    for off in [16, 18, 24] {
        b[off] = 33;
    } // 1980-01-01
    put(&mut b, 20, &((cluster >> 16) as u16).to_le_bytes());
    put(&mut b, 26, &(cluster as u16).to_le_bytes());
    set(&mut b, 28, len as u32);
    b
}
fn config_lfn(short: &[u8; 11]) -> [u8; 32] {
    let mut b = [0; 32];
    b[0] = 0x41;
    b[11] = 15;
    b[13] = short
        .iter()
        .fold(0u8, |sum, &v| sum.rotate_right(1).wrapping_add(v));
    for (at, c) in [1, 3, 5, 7, 9, 14, 16, 18, 20, 22, 24, 28, 30]
        .into_iter()
        .zip("limine.conf\0".encode_utf16().chain([0xffff]))
    {
        put(&mut b, at, &c.to_le_bytes());
    }
    b
}

pub fn build(run: &RunRoot, files: &[(&str, &[u8])]) -> io::Result<PathBuf> {
    let (path, mut f) = run
        .create_new_file(Path::new("disks/live.img"))
        .map_err(io::Error::other)?;
    f.set_len(u64::from(SECTORS) * 512)?;
    let mut write = |sector: u32, data: &[u8]| -> io::Result<()> {
        f.seek(SeekFrom::Start(u64::from(sector) * 512))?;
        f.write_all(data)
    };
    let mut m = [0; 512];
    put(&mut m, 446, &[0, 0, 2, 0, 0xee, 255, 255, 255]);
    set(&mut m, 454, 1);
    set(&mut m, 458, SECTORS - 1);
    put(&mut m, 510, &[85, 170]);
    write(0, &m)?;
    let mut table = [0; 16384];
    put(&mut table, 0, &ESP_GUID);
    put(&mut table, 16, b"ORIONLAB\x80ESP0001");
    set(&mut table, 32, ESP);
    set(&mut table, 40, LAST);
    for (here, other, entries) in [(1, SECTORS - 1, 2), (SECTORS - 1, 1, SECTORS - 33)] {
        let mut h = [0; 512];
        put(&mut h, 0, b"EFI PART");
        for (i, v) in [
            (8, 65536),
            (12, 92),
            (24, here),
            (32, other),
            (40, 34),
            (48, SECTORS - 34),
            (72, entries),
            (80, 128),
            (84, 128),
            (88, crc(&table)),
        ] {
            set(&mut h, i, v);
        }
        put(&mut h, 56, b"ORIONLAB\x80DSK0001");
        let sum = crc(&h[..92]);
        set(&mut h, 16, sum);
        write(entries, &table)?;
        write(here, &h)?;
    }
    let mut v = [0; 512];
    put(&mut v, 0, b"\xeb\x58\x90ORION   ");
    put(&mut v, 11, &[0, 2, 1, 32, 0, 2]);
    v[21] = 248;
    v[24] = 63;
    v[26] = 255;
    for (p, n) in [
        (28, ESP),
        (32, LAST - ESP + 1),
        (36, FAT),
        (44, 2),
        (67, 0x514c4142),
    ] {
        set(&mut v, p, n);
    }
    v[48] = 1;
    v[50] = 6;
    v[64] = 128;
    v[66] = 0x29;
    put(&mut v, 71, b"NO NAME    FAT32   ");
    put(&mut v, 510, &[85, 170]);
    let mut info = [0; 512];
    set(&mut info, 0, 0x41615252);
    set(&mut info, 484, 0x61417272);
    set(&mut info, 488, u32::MAX);
    set(&mut info, 492, u32::MAX);
    set(&mut info, 508, 0xaa550000);
    for s in [ESP, ESP + 6] {
        write(s, &v)?;
        write(s + 1, &info)?;
    }
    let mut fat = vec![0; FAT as usize * 512];
    for i in 0..5 {
        set(
            &mut fat,
            i * 4,
            if i == 0 { 0x0ffffff8 } else { 0x0fffffff },
        );
    }
    write(DATA, &entry(b"EFI        ", 3, 0, true))?;
    for (cluster, parent) in [(3, 0), (4, 3)] {
        let mut dir = [0; 512];
        put(&mut dir, 0, &entry(b".          ", cluster, 0, true));
        put(&mut dir, 32, &entry(b"..         ", parent, 0, true));
        if cluster == 3 {
            put(&mut dir, 64, &entry(b"BOOT       ", 4, 0, true));
        }
        write(DATA + cluster - 2, &dir)?;
    }
    let mut next = 5;
    let mut listing = Vec::new();
    for (i, &(name, data)) in files.iter().enumerate() {
        if data.is_empty() || data.len() > 32 << 20 || files[..i].iter().any(|f| f.0 == name) {
            return Err(invalid());
        }
        let short = match name {
            "BOOTX64.EFI" => b"BOOTX64 EFI",
            "limine.conf" => b"LIMINE~1CON",
            "QUARTZ.ELF" => b"QUARTZ  ELF",
            "BOOT.QZA" => b"BOOT    QZA",
            "LICENSE" => b"LICENSE    ",
            "NOTICES.TXT" => b"NOTICES TXT",
            _ => return Err(invalid()),
        };
        if name == "limine.conf" {
            listing.extend(config_lfn(short));
        }
        listing.extend(entry(short, next, data.len(), false));
        let end = next + data.len().div_ceil(512) as u32;
        if DATA + end - 3 > LAST {
            return Err(invalid());
        }
        for c in next..end {
            set(
                &mut fat,
                c as usize * 4,
                if c + 1 == end { 0x0fffffff } else { c + 1 },
            );
        }
        write(DATA + next - 2, data)?;
        next = end;
    }
    write(ESP + 32, &fat)?;
    write(ESP + 32 + FAT, &fat)?;
    f.seek(SeekFrom::Start(u64::from(DATA + 2) * 512 + 64))?;
    f.write_all(&listing)?;
    f.sync_all()?;
    Ok(path)
}
