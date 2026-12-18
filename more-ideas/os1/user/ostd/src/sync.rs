use core::cell::UnsafeCell;
use core::sync::atomic::{AtomicBool, Ordering};

/// A small spin lock that yields the CPU while waiting.
pub struct Lock<T> {
    held: AtomicBool,
    v: UnsafeCell<T>,
}
#[allow(unsafe_code)]
// SAFETY: `with` hands out exclusive access guarded by `held`.
unsafe impl<T: Send> Sync for Lock<T> {}

impl<T> Lock<T> {
    pub const fn new(v: T) -> Lock<T> {
        Lock { held: AtomicBool::new(false), v: UnsafeCell::new(v) }
    }
    /// Run `f` with exclusive access. Not re-entrant.
    #[allow(unsafe_code)]
    pub fn with<R>(&self, f: impl FnOnce(&mut T) -> R) -> R {
        while self.held.swap(true, Ordering::Acquire) {
            let _ = crate::sys::call(abi::nr::YIELD, [0; 6]);
        }
        // SAFETY: `held` was false and is now ours.
        let r = f(unsafe { &mut *self.v.get() });
        self.held.store(false, Ordering::Release);
        r
    }
}
