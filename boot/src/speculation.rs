//! x86 leaf 7, subleaf 0 EDX. Absence is an ordinary supported fallback.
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
