use crate::{Lock, Notif, sys};
use abi::nr;

pub const MS: u64 = 1_000_000;
pub const SEC: u64 = 1_000_000_000;
pub const FOREVER: u64 = u64::MAX;

/// Nanoseconds since boot.
pub fn now() -> u64 {
    sys::call(nr::CLOCK, [0; 6]).unwrap_or(0)
}
/// Nanoseconds since the Unix epoch, according to the battery clock at boot.
pub fn unix_ns() -> u64 {
    sys::call(nr::CLOCK, [1, 0, 0, 0, 0, 0]).unwrap_or(0)
}
pub fn after(ns: u64) -> u64 {
    now().saturating_add(ns)
}
pub fn sleep(ns: u64) {
    static N: Lock<Option<Notif>> = Lock::new(None);
    let until = after(ns);
    let h = N.with(|n| match n {
        Some(n) => n.0.raw(),
        None => Notif::new().map(|x| n.insert(x).0.raw()).unwrap_or(0),
    });
    let _ = sys::call(nr::WAIT, [h as u64, until, 0, 0, 0, 0]);
}

/// Calendar date and time (UTC) from Unix seconds: y, m, d, H, M, S.
pub fn civil(secs: u64) -> (i64, u32, u32, u32, u32, u32) {
    let (days, rem) = ((secs / 86_400) as i64, (secs % 86_400) as u32);
    let z = days + 719_468;
    let era = z / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (yoe + era * 400 + (m <= 2) as i64, m, d, rem / 3600, rem / 60 % 60, rem % 60)
}
