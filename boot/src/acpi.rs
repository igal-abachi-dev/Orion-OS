//! Checked ACPI 2+ BSP discovery using bounded firmware reads.
type Result<T> = core::result::Result<T, &'static str>;
fn sum(b: &[u8]) -> bool {
    b.iter().fold(0u8, |s, b| s.wrapping_add(*b)) == 0
}
fn word(b: &[u8]) -> u32 {
    u32::from_le_bytes(b[..4].try_into().unwrap())
}

pub fn require_bsp<'a>(
    rsdp: &[u8],
    bsp: u32,
    read: impl Fn(u64, usize) -> Result<&'a [u8]>,
) -> Result<()> {
    let exact = |p, n| {
        let bytes = read(p, n)?;
        if bytes.len() != n {
            return Err("short table");
        }
        Ok(bytes)
    };
    if rsdp.len() != 36
        || &rsdp[..8] != b"RSD PTR "
        || !sum(&rsdp[..20])
        || rsdp[15] < 2
        || word(&rsdp[20..]) != 36
        || !sum(rsdp)
    {
        return Err("rsdp");
    }
    let sdt = |phys: u64| -> Result<&[u8]> {
        let header = exact(phys, 36)?;
        let len = word(&header[4..]) as usize;
        if !(36..=1048576).contains(&len) {
            return Err("sdt length");
        }
        let t = exact(phys, len)?;
        if !sum(t) {
            return Err("sdt checksum");
        }
        Ok(t)
    };
    let xsdt = sdt(u64::from_le_bytes(rsdp[24..32].try_into().unwrap()))?;
    let (records, tail) = xsdt[36..].as_chunks::<8>();
    if &xsdt[..4] != b"XSDT" || !tail.is_empty() || records.len() > 256 {
        return Err("xsdt");
    }
    for p in records {
        let table = sdt(u64::from_le_bytes(*p))?;
        if &table[..4] != b"APIC" {
            continue;
        }
        let mut b = table.get(44..).ok_or("madt")?;
        let mut found = false;
        while !b.is_empty() {
            let n = *b.get(1).ok_or("madt short")? as usize;
            if n < 2 || n > b.len() {
                return Err("madt length");
            }
            match b[0] {
                0 if n >= 8 => found |= b[3] as u32 == bsp && word(&b[4..]) & 1 == 1,
                9 if n >= 16 => found |= word(&b[4..]) == bsp && word(&b[8..]) & 1 == 1,
                0 | 9 => return Err("madt cpu"),
                _ => {}
            }
            b = &b[n..];
        }
        if found {
            return Ok(());
        }
    }
    Err("bsp absent")
}
