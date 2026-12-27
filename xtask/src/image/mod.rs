//! Build and verify the Q35 live image.
use std::{path::Path, process::Command};

pub fn kernel(root: &Path) -> Result<Vec<u8>, String> {
    build_kernel(root, false, false)
}
pub fn build_kernel(root: &Path, lab: bool, log: bool) -> Result<Vec<u8>, String> {
    let target = if log {
        "target/guest-lab-log"
    } else if lab {
        "target/guest-lab"
    } else {
        "target/guest"
    };
    let out = Command::new("cargo")
        .current_dir(root)
        .args([
            "rustc",
            "--locked",
            "--target-dir",
            target,
            "--target",
            "x86_64-unknown-none",
            "-p",
            "quartz-image",
            "--features",
            if log {
                "bare,lab-log"
            } else if lab {
                "bare,lab"
            } else {
                "bare"
            },
            "--bin",
            "quartz",
            "--release",
            "--",
            "-Cno-redzone=yes",
            "-Crelocation-model=pic",
            "-Ccode-model=kernel",
            "-Clink-arg=-pie",
            "-Clink-arg=--no-dynamic-linker",
            "-Clink-arg=-Bsymbolic",
        ])
        .output()
        .map_err(|e| e.to_string())?;
    if !out.status.success() {
        return Err(String::from_utf8_lossy(&out.stderr).into_owned());
    }
    let mut data = std::fs::read(root.join(target).join("x86_64-unknown-none/release/quartz"))
        .map_err(|e| e.to_string())?;
    inspect(&data)?;
    live::bind_module(&mut data, &live::programs(lab)?)?;
    Ok(data)
}

fn request_bytes() -> Vec<u8> {
    use quartz_boot::*;
    let r = REQUESTS;
    let mut words = START.to_vec();
    words.extend(BASE);
    for req in [
        r.map, r.direct, r.kernel, r.modules, r.display, r.rsdp, r.mp,
    ] {
        words.extend(req.id);
        words.extend([0, 0]);
    }
    words.push(0);
    words.extend(END);
    words.into_iter().flat_map(u64::to_le_bytes).collect()
}

/// Enforce our linker script's exact program header contract on build outputs.
pub fn inspect(elf: &[u8]) -> Result<(), String> {
    let err = "unexpected Quartz ELF layout";
    if elf.len() < 64 + 5 * 56
        || elf[..7] != *b"\x7fELF\x02\x01\x01"
        || elf[16..20] != [3, 0, 62, 0]
        || elf[54..58] != [56, 0, 5, 0]
    {
        return Err(err.into());
    }
    let word = |i: usize| u64::from_le_bytes(elf[i..i + 8].try_into().unwrap());
    if word(32) != 64 || word(24) != 0xffff_ffff_8000_0000 {
        return Err(err.into());
    }
    let mut end = word(24);
    let mut file_end = 0;
    for (i, flags) in [5u64, 4, 6].into_iter().enumerate() {
        let p = 64 + i * 56;
        let (off, addr, size, mem) = (word(p + 8), word(p + 16), word(p + 32), word(p + 40));
        if word(p) != 1 | (flags << 32)
            || addr < end
            || addr % 4096 != 0
            || off % 4096 != 0
            || off < file_end
            || size == 0
            || size > mem
            || word(p + 48) < 4096
            || (i == 0 && addr != word(24))
        {
            return Err(err.into());
        }
        end = addr.checked_add(mem).ok_or(err)?;
        file_end = off.checked_add(size).ok_or(err)?;
        let data = elf.get(off as usize..file_end as usize).ok_or(err)?;
        if i == 2
            && (!data.starts_with(&request_bytes()) || mem - size < 256 * 1024 || end % 4096 != 0)
        {
            return Err("invalid requests or stack".into());
        }
    }
    if word(64 + 3 * 56) != 0x000000066474e551 {
        return Err("invalid GNU stack".into());
    }
    pie::verify(elf, end, request_bytes().len())
}
mod pie;
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn boot_a2_inspect_real_kernel_and_reject_bad_segments() {
        let elf = kernel(&crate::repo::root()).unwrap();
        inspect(&elf).unwrap();
        for at in [24, 64 + 4, 64 + 56 + 16, 64 + 3 * 56 + 4] {
            let mut bad = elf.clone();
            bad[at] ^= 1;
            assert!(inspect(&bad).is_err(), "offset {at}");
        }
        assert!(inspect(&elf[..100]).is_err());
        let mut bad = elf;
        let offset = bad
            .windows(8)
            .position(|w| w == 0xf6b8f4b39de7d1ae_u64.to_le_bytes())
            .unwrap();
        bad[offset] = 0;
        assert!(inspect(&bad).is_err());
    }
}
pub mod live;
pub mod media;
pub mod user;
