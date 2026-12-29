use core::sync::atomic::{AtomicU64, Ordering};
use orion_rt::{Thread, calls::*};
use quartz_abi::{Error, Rights, task::ThreadLayout};
static EVENT: AtomicU64 = AtomicU64::new(0);
pub(super) fn run(thread: Thread<'_>, tag: u64) -> ! {
    if tag == 0x72 {
        let h = EVENT.load(Ordering::Acquire);
        if event_wait(h, 4, u64::MAX) != Ok(4) || signal(h, 8, 0) != Ok(0) {
            exit(1)
        }
        exit(0x72)
    }
    let clock = Clock::open().unwrap_or_else(|_| exit(2));
    let early = clock.cached().unwrap_or_else(|_| exit(3));
    let h = event().unwrap_or_else(|_| exit(4));
    let set = wait_set().unwrap_or_else(|_| exit(5));
    let watch = derive(h, Rights::WAIT).unwrap_or_else(|_| exit(6));
    let a = attach(set, 11, watch, 1).unwrap_or_else(|_| exit(7));
    let b = attach(set, 22, watch, 2).unwrap_or_else(|_| exit(8));
    if signal(watch, 1, 0) != Err(Error::Denied.into())
        || signal(h, 3, 0) != Ok(0)
        || wait_many(set, 2, 0) != Ok([11, a | 1 << 32, 22, b | 1 << 32])
        || event_wait(h, 3, 0) != Ok(3)
    {
        exit(9)
    }
    if revoke(h) != Ok(0)
        || wait_many(set, 2, 0) != Ok([11, a | 2 << 32, 22, b | 2 << 32])
        || close(set) != Ok(0)
    {
        exit(10)
    }
    // A 10 ms deadline can expire during a quota refill before EventWait
    // is issued. Cover several 20 ms windows and still require the lab's
    // real idle transition, timeout and independent clock checks.
    let stop = clock_read().unwrap_or_else(|_| exit(11)) + 100_000_000;
    if event_wait(h, 1, stop) != Err(Error::Timeout.into())
        || !clock_read().is_ok_and(|n| n >= stop)
        || !clock.cached().is_ok_and(|n| n > early)
    {
        exit(12)
    }
    EVENT.store(h, Ordering::Release);
    let layout = ThreadLayout::worker(1).unwrap_or_else(|_| exit(13));
    let worker = thread_with_context(
        thread.boot.handles[0],
        0x400000,
        0x72,
        false,
        layout.stack(),
        layout.tls(),
    )
    .unwrap_or_else(|_| exit(14));
    if start(worker) != Ok(0) || signal(h, 4, 0) != Ok(0) || event_wait(h, 8, u64::MAX) != Ok(8) {
        exit(15)
    }
    let observe = derive(h, Rights::WAIT).unwrap_or_else(|_| exit(16));
    if close(h) != Ok(0) || event_wait(observe, 1, 0) != Err(Error::PeerGone.into()) {
        exit(17)
    }
    exit(0x71)
}
