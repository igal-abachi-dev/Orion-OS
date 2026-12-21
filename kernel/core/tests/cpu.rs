use core::cell::Cell;
use quartz_abi::{Error, Kind, Rights};
use quartz_core::{cap::CSpaces, hal::Clock, mem::*, sched::CpuQuota};
struct Fake(Cell<u64>);
impl Clock for Fake {
    fn ticks(&self) -> u64 {
        self.0.get()
    }
}
const MS: u64 = 1_000_000;
#[test]
fn user_e5_spend_survives_close_and_idle_cannot_bank() {
    let clock = Fake(Cell::new(0));
    let q = CpuQuota::new(5 * MS, 20 * MS).unwrap();
    let b = Budget::new(
        Cost {
            tables: 4,
            objects: 1,
            slots: 1,
            ..Cost::default()
        },
        Cost::default(),
    )
    .unwrap();
    let mut slab = Slab::<_, 1>::new(Kind::Event);
    let o = slab.insert(&b, ()).unwrap();
    let mut caps = CSpaces::<_, 1, 1>::with_directory(slab, &b, 1).unwrap();
    let cap = caps.grant(0, &b, o, Rights::WAIT).unwrap();
    let start = clock.ticks();
    assert_eq!(q.slice(start), Ok(5 * MS));
    clock.0.set(5 * MS);
    assert_eq!(q.account(start, clock.ticks()), Ok(false));
    caps.close(0, cap).unwrap();
    assert_eq!(q.slice(clock.ticks()), Ok(0));
    assert_eq!(q.ready_at(clock.ticks()), Ok(20 * MS));
    assert_eq!(q.slice(20 * MS), Ok(5 * MS));
    assert_eq!(q.slice(2000 * MS), Ok(5 * MS));
}
#[test]
fn user_e5_boundaries_and_late_delivery() {
    let q = CpuQuota::new(5, 20).unwrap();
    assert_eq!(q.slice(18), Ok(2));
    assert_eq!(q.account(18, 23), Ok(false));
    assert_eq!(q.slice(23), Ok(2));
    assert_eq!(q.account(23, 66), Ok(true));
    assert_eq!(q.slice(66), Ok(0));
    assert_eq!(q.slice(80), Ok(5));
    assert_eq!(q.account(80, 85), Ok(false));
    assert_eq!(q.account(85, 87), Ok(true));
    assert_eq!(q.ready_at(87), Ok(100));
}
#[test]
fn user_e5_parent_limits_and_rollback() {
    let parent = CpuQuota::new(6, 20).unwrap();
    let a = parent.child(4, 20).unwrap();
    let b = parent.child(2, 10).unwrap();
    assert!(parent.child(4, 10).is_err());
    a.account(0, 4).unwrap();
    b.account(4, 6).unwrap();
    assert_eq!(a.slice(6), Ok(0));
    assert_eq!(b.ready_at(6), Ok(20));
    assert_eq!(b.slice(10), Ok(0));
    assert_eq!(a.account(5, 7), Err(Error::Invalid));
    assert_eq!(a.slice(6), Ok(0));
    assert_eq!(b.slice(20), Ok(2));
    assert_eq!(a.slice(20), Ok(4));
}
#[test]
fn user_e5_clock_edges() {
    for (q, p) in [(0, 5), (1, 0), (6, 5)] {
        assert!(CpuQuota::new(q, p).is_err())
    }
    let q = CpuQuota::new(1, 10).unwrap();
    let max = u64::MAX;
    assert_eq!(q.account(0, max - 1), Ok(true));
    assert_eq!(q.account(max, max - 1), Err(Error::Invalid));
    assert_eq!(q.ready_at(max - 1), Err(Error::Quota));
    assert_eq!(q.slice(max), Ok(0));
    let q = CpuQuota::new(max, max).unwrap();
    assert_eq!(q.account(0, max), Ok(false));
    assert_eq!(q.slice(max), Ok(0));
}

#[test]
fn user_e5_small_windows_match_tick_model() {
    for period in 1..=11 {
        for limit in 1..=period {
            let q = CpuQuota::new(limit, period).unwrap();
            let mut now = 0;
            let mut spent = 0u64;
            for n in 0..150 {
                let start = now + (n * 7) % 9;
                let end = start + (n * 19) % 31;
                if start / period != now / period {
                    spent = 0
                }
                let mut late = false;
                for tick in start..end {
                    if tick % period == 0 {
                        spent = 0
                    }
                    spent += 1;
                    late |= spent > limit;
                }
                if end % period == 0 {
                    spent = 0
                }
                assert_eq!(q.account(start, end), Ok(late));
                assert_eq!(
                    q.slice(end),
                    Ok(limit.saturating_sub(spent).min(period - end % period))
                );
                now = end;
            }
        }
    }
}
