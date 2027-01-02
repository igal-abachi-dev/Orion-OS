#![no_std]
#![no_main]
#![forbid(unsafe_code)]
use orion_rt::{Thread, abort};
orion_rt::entry!(main);
#[cfg(feature = "lab")]
mod events;
#[cfg(feature = "lab")]
mod ipc;
#[cfg(feature = "lab")]
mod ring;
const NAME: [u8; 5] = *b"init\0";
fn main(mut thread: Thread<'_>, scenario: u64) -> ! {
    let label = thread
        .heap
        .allocate(core::alloc::Layout::new::<[u8; 5]>())
        .unwrap_or_else(|| abort());
    label.copy_from_slice(&NAME);
    thread.tls[..5].copy_from_slice(label);
    core::hint::black_box(&thread);
    #[cfg(not(feature = "lab"))]
    {
        if scenario != 0
            || thread.boot.count != 0
            || thread.boot.ipc_page != 0
            || !thread.archive().is_empty()
        {
            abort()
        }
        orion_rt::calls::exit(0)
    }
    #[cfg(feature = "lab")]
    {
        if matches!(scenario, 0x8b | 0x8c) {
            ipc::withdraw(thread, scenario == 0x8c)
        }
        if matches!(scenario, 0x87..=0x8a) {
            ring::run(thread, scenario - 0x87)
        }
        if matches!(scenario, 0x85 | 0x86) {
            ipc::futex(thread.boot.handles[0], scenario == 0x86)
        }
        if matches!(scenario, 0x83 | 0x84) {
            ipc::measure(thread.boot.handles[0], scenario == 0x84)
        }
        if matches!(scenario, 0x81 | 0x82) && thread.boot.count == 1 {
            ipc::exhaust(thread.boot.handles[0], scenario == 0x82)
        }
        if matches!(scenario, 0x7f..=0x81) {
            ipc::inherit(thread, scenario)
        }
        if matches!(scenario, 0x79..=0x7e) {
            ipc::cancel(thread.boot.handles[0], scenario)
        }
        if matches!(scenario, 0x77 | 0x78) {
            ipc::grants(thread.boot.handles[0], scenario == 0x78)
        }
        if matches!(scenario, 0x73..=0x76) {
            ipc::run(thread, scenario)
        }
        if matches!(scenario, 0x71 | 0x72) {
            events::run(thread, scenario)
        }
        if matches!(scenario, 0x60..=0x65) {
            workers::run(thread, scenario)
        }
        if scenario == 0x70 {
            if thread.boot.count != 0 {
                abort()
            }
            workers::progress();
            orion_rt::calls::exit(0)
        }
        if scenario >= 0x50 {
            use orion_rt::calls;
            if !thread.archive().is_empty() || thread.boot.ipc_page != 0 {
                calls::exit(1)
            }
            if scenario == 0x50 && thread.boot.count == 1 {
                for _ in 0..64 {
                    if calls::yield_now() != Ok(0) {
                        calls::exit(2)
                    }
                }
                if calls::close(thread.boot.handles[0]) != Ok(0) {
                    calls::exit(3)
                }
                calls::exit(0)
            }
            // The peer receives a number, never the other process's handle.
            if thread.boot.count != 0
                || calls::close(scenario) != Err(quartz_abi::Error::Denied.into())
            {
                calls::exit(4)
            }
            for _ in 0..4 {
                if calls::yield_now() != Ok(0) {
                    calls::exit(5)
                }
            }
            abort()
        }
        orion_rt::prove_entry(&thread.boot, scenario);
        if matches!(scenario, 8..=10) {
            services::run(&thread, scenario);
            orion_rt::finish()
        }

        if manager::run(&mut thread, scenario).is_err() {
            abort()
        }
        orion_rt::finish()
    }
}
#[cfg(feature = "lab")]
mod manager;
#[cfg(feature = "lab")]
mod services;

#[cfg(feature = "lab")]
mod workers;
