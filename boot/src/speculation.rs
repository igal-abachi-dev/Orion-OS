//! x86 speculation controls. A missing feature never authorizes an MSR.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Vendor {
    Amd,
    Intel,
    Other,
}
pub struct Controls {
    pub vendor: Vendor,
    pub mask: u8,
}
/// Shared supervisor mappings require a trusted CPUID source and a known
/// RDCL policy. Unknown families stay closed pending qualification or KPTI.
pub fn shared_root_allowed(
    vendor: Vendor,
    signature: u32,
    leaf7_edx: u32,
    arch_capabilities: impl FnOnce() -> u64,
) -> bool {
    match vendor {
        Vendor::Intel => leaf7_edx & (1 << 29) != 0 && arch_capabilities() & 1 != 0,
        Vendor::Amd => {
            let base = (signature >> 8) & 15;
            let extended = (signature >> 20) & 255;
            base == 15 && matches!(base + extended, 0x17 | 0x19 | 0x1a)
        }
        Vendor::Other => false,
    }
}
/// Every read uses subleaf zero. Vendor strings are EBX, EDX, ECX.
pub fn detect(mut read: impl FnMut(u32) -> [u32; 4]) -> Controls {
    let [max, b, c, d] = read(0);
    let vendor = match [b.to_le_bytes(), d.to_le_bytes(), c.to_le_bytes()] {
        [a, b, c] if a == *b"Auth" && b == *b"enti" && c == *b"cAMD" => Vendor::Amd,
        [a, b, c] if a == *b"Genu" && b == *b"ineI" && c == *b"ntel" => Vendor::Intel,
        _ => Vendor::Other,
    };
    let mut mask = policy((max >= 7).then(|| read(7)[3]));
    // AMD64 APM vol. 2, speculation control MSRs. Do not interpret this
    // vendor-specific bit on Intel or infer support from a family number.
    if vendor == Vendor::Amd
        && read(0x8000_0000)[0] >= 0x8000_0008
        && read(0x8000_0008)[1] & (1 << 12) != 0
    {
        mask |= IBPB;
    }
    Controls { vendor, mask }
}
pub const IBPB: u8 = 1;
pub const CLEAR: u8 = 2;
pub fn policy(leaf7: Option<u32>) -> u8 {
    let bits = leaf7.unwrap_or(0);
    (u8::from(bits & (1 << 26) != 0) * IBPB) | (u8::from(bits & (1 << 10) != 0) * CLEAR)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn user_e7_feature_gates_are_independent() {
        assert_eq!(policy(None), 0);
        assert_eq!(policy(Some(!(1 << 26 | 1 << 10))), 0);
        assert_eq!(policy(Some(1 << 26)), IBPB);
        assert_eq!(policy(Some(1 << 10)), CLEAR);
        assert_eq!(policy(Some(u32::MAX)), IBPB | CLEAR);
    }
}

#[cfg(test)]
mod vendor_tests {
    use super::*;
    fn sample(name: &[u8; 12], limit: u32, extended: u32, basic: Option<u32>) -> u8 {
        detect(|leaf| match leaf {
            0 => {
                let [b, d, c] = name
                    .as_chunks::<4>()
                    .0
                    .try_into()
                    .map(|a: [[u8; 4]; 3]| a.map(u32::from_le_bytes))
                    .unwrap();
                [if basic.is_some() { 7 } else { 1 }, b, c, d]
            }
            7 => [0, 0, 0, basic.expect("out of range basic leaf")],
            0x80000000 => [limit, 0, 0, 0],
            0x80000008 if limit >= 0x80000008 => [0, extended, 0, 0],
            _ => panic!("unexpected CPUID leaf {leaf:x}"),
        })
        .mask
    }
    #[test]
    fn user_f10_amd_extended_ibpb_is_bounded_and_vendor_specific() {
        let amd = b"AuthenticAMD";
        let top = 0x80000008;
        assert_eq!(sample(amd, top, 1 << 12, None), IBPB);
        assert_eq!(sample(amd, top, 1 << 12, Some(1 << 10)), IBPB | CLEAR);
        assert_eq!(sample(amd, top, !(1 << 12), Some(0)), 0);
        for limit in [0, 0x80000000, 0x80000007] {
            assert_eq!(sample(amd, limit, u32::MAX, None), 0);
        }
        for vendor in [b"GenuineIntel", b"Unrecognized"] {
            assert_eq!(sample(vendor, top, 1 << 12, None), 0);
        }
    }
    #[test]
    fn user_f10_preserve_architectural_signals() {
        for vendor in [b"GenuineIntel", b"AuthenticAMD", b"Unrecognized"] {
            for bits in [0, 1 << 26, 1 << 10, (1 << 26) | (1 << 10)] {
                assert_eq!(
                    sample(vendor, 0x80000008, 0, Some(bits)),
                    policy(Some(bits))
                );
            }
        }
    }
}
