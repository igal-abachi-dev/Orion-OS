//! Wall-clock time for people. Times are UTC until time zones are supported.
use alloc::{format, string::String};
use ostd::time;

pub struct Clock {
    pub year: i64,
    pub month: u32,
    pub day: u32,
    pub hour: u32,
    pub min: u32,
    pub sec: u32,
    weekday: usize,
}

const DAYS: [&str; 7] = ["Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday", "Sunday"];
const MONTHS: [&str; 12] = [
    "January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November",
    "December",
];

pub fn at(unix: u64) -> Clock {
    let (year, month, day, hour, min, sec) = time::civil(unix);
    Clock { year, month, day, hour, min, sec, weekday: ((unix / 86_400 + 3) % 7) as usize }
}
pub fn now() -> Clock {
    at(time::unix_ns() / time::SEC)
}
/// Deadline for the next change of the minute.
pub fn next_minute() -> u64 {
    time::after(60 * time::SEC - time::unix_ns() % (60 * time::SEC) + time::MS)
}

impl Clock {
    pub fn hm(&self) -> String {
        format!("{:02}:{:02}", self.hour, self.min)
    }
    pub fn date(&self) -> String {
        format!("{}, {} {}", DAYS[self.weekday], self.day, MONTHS[self.month as usize - 1])
    }
    pub fn short_date(&self) -> String {
        format!("{} {} {}", &DAYS[self.weekday][..3], self.day, &MONTHS[self.month as usize - 1][..3])
    }
    pub fn stamp(&self) -> String {
        format!("{:04}-{:02}-{:02} {:02}:{:02}", self.year, self.month, self.day, self.hour, self.min)
    }
}
