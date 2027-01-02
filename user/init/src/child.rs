#![no_std]
#![no_main]
#![forbid(unsafe_code)]
use orion_rt::{Thread, abort, calls};
#[cfg(feature = "lab")]
use quartz_abi::Error;
#[cfg(feature = "lab")]
mod recovery;
orion_rt::entry!(child);
const NAME: [u8; 6] = *b"child\0";
fn child(mut thread: Thread<'_>, _mode: u64) -> ! {
    let name = thread
        .heap
        .allocate(core::alloc::Layout::new::<[u8; 6]>())
        .unwrap_or_else(|| abort());
    name.copy_from_slice(&NAME);
    core::hint::black_box(&thread);
    if thread.boot.count != 1 || thread.boot.archive_size != 0 {
        abort()
    }

    #[cfg(feature = "lab")]
    {
        if let Some(endpoint) = thread.names.get(quartz_abi::launch::SERVICE) {
            if matches!(_mode, 22..=24) {
                recovery::run(&thread, endpoint.raw(), _mode)
            }
            serve(endpoint.raw(), _mode, thread.boot.handles[0])
        }
        use core::sync::atomic::{AtomicU64, Ordering::Relaxed};
        static BSS: AtomicU64 = AtomicU64::new(0);
        static DATA: AtomicU64 = AtomicU64::new(73);
        if BSS.swap(1, Relaxed) != 0 || DATA.swap(74, Relaxed) != 73 {
            calls::exit(99)
        }
        let grant = thread.boot.handles[0];
        if calls::stop(grant) != Err(Error::Denied.into())
            || calls::device_check(grant) != Err(Error::Denied.into())
        {
            abort()
        }
        #[cfg(feature = "lab")]
        if _mode == 11 {
            loop {
                core::hint::spin_loop()
            }
        }
        if _mode == 10 {
            if calls::create(grant, 4096) != Err(Error::Denied.into())
                || calls::close(grant) != Ok(0)
                || calls::close(grant) != Err(Error::Stale.into())
            {
                calls::exit(98)
            }

            for _ in 0..256 {
                if calls::yield_now() != Ok(0) {
                    abort()
                }
            }
        } else {
            orion_rt::fault_probe(_mode);
        }
    }
    calls::exit(42)
}
#[cfg(feature = "lab")]
fn serve(h: u64, mode: u64, me: u64) -> ! {
    use calls::Action::{Receive, Reply};
    if calls::stop(me) != Err(Error::Denied.into())
        || calls::derive(h, quartz_abi::Rights::CALL) != Err(Error::Denied.into())
    {
        calls::exit(120)
    }
    if mode == 21 {
        orion_rt::fault_probe(2)
    }
    let mut seen = 0;
    loop {
        let m = Receive
            .short(h, u64::MAX, [0; 4])
            .unwrap_or_else(|_| calls::exit(121));
        if m[0] == 2 {
            orion_rt::fault_probe(2)
        }
        seen += 1;
        if Reply.short(m[5], 0, [m[1], seen, m[2], mode]) != Ok([0; 6]) {
            calls::exit(122)
        }
    }
}
