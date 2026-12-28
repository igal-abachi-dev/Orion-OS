#![no_std]
#![no_main]
#![forbid(unsafe_code)]
use orion_rt::{Thread, abort, calls};
#[cfg(feature = "lab")]
use quartz_abi::Error;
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
