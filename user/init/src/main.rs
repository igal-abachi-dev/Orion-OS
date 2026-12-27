#![no_std]
#![no_main]
#![forbid(unsafe_code)]
use orion_rt::{Thread, abort};
orion_rt::entry!(main);
const NAME: [u8; 5] = *b"init\0";
fn main(mut thread: Thread, scenario: u64) -> ! {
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
        orion_rt::prove_entry(&thread.boot, scenario);

        if manager::run(&mut thread, scenario).is_err() {
            abort()
        }
        orion_rt::finish()
    }
}
#[cfg(feature = "lab")]
mod manager;
