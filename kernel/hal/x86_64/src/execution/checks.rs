//! Lab assertions kept separate from task policy. Observe completed
//! operations and real fault frames, never select a reason from the fixture.
use super::*;

pub(super) fn denials(trace: &Trace, build: u64) -> bool {
    use quartz_abi::Syscall;
    use quartz_core::trace::Record;
    [Syscall::TaskStop, Syscall::DeviceControl]
        .into_iter()
        .all(|op| {
            trace.count(Some(op), Error::Denied) > 0
                && trace.latest_denial(op).is_some_and(|raw| {
                    Record::decode(&raw).is_some_and(|r| {
                        r.build == build
                            && r.cpu == 0
                            && r.tick >= 3
                            && r.operation == Some(op)
                            && r.reason == Error::Denied
                    })
                })
        })
}
use quartz_abi::task::{FAULT, STOPPED};
use quartz_core::{hal::Buffer, task::Lifecycle};

#[derive(Default)]
pub(super) struct Evidence {
    pub repeat: bool,
    pub denied: bool,
    pub denials: u8,
    pub consumed: Option<CapId>,
    pub stale: bool,
    waited: Option<[u64; 4]>,
    baseline: Option<(Cost, u64, usize)>,
    complete: usize,
    failed: bool,
}
fn usage(caps: &mut syscall::Caps<'_, &mut User<'_>>, b: &Budget<'_>) -> (Cost, u64, usize) {
    let vm = &caps.store_mut().vm;
    let h = vm.platform();
    (b.used(), vm.free_pages(), h.table_count())
}
impl syscall::Observer<&mut User<'_>> for Evidence {
    fn event(&mut self, event: syscall::Event) {
        use syscall::Event::*;
        match event {
            Consumed(id) => self.consumed = Some(id),
            Repeat => self.repeat = true,
            Denied => self.denied = true,
            Stale(id) => self.stale |= self.consumed == Some(id),
            Refused(kind) => self.denials |= if kind == Kind::Process { 1 } else { 2 },
        }
    }

    fn begin(&mut self, caps: &mut syscall::Caps<'_, &mut User<'_>>, b: &Budget<'_>) {
        self.baseline = Some(usage(caps, b));
        self.waited = None;
        self.denials = 0;
        self.repeat = false;
    }
    fn wait(
        &mut self,
        caps: &mut syscall::Caps<'_, &mut User<'_>>,
        b: &Budget<'_>,
        report: [u64; 4],
        terminal: bool,
    ) {
        // Clear the lab mailbox before returning the first terminal report.
        // An acknowledgement written before the child died cannot satisfy it.
        if handoff::stage() == 9
            && terminal
            && self.waited.is_none_or(|old| old[3] != 0)
            && caps
                .store_mut()
                .vm
                .copy(
                    b,
                    quartz_core::hal::Space(3),
                    TLS + PAGE,
                    Buffer::ToUser(&[0; 32]),
                )
                .is_err()
        {
            self.failed = true;
        }
        self.waited = Some(report);
    }
    // Fixture failures are sticky until the final boot check. They cannot
    // change CapClose's result or hold a released slot in a terminal state.
    fn reaped(
        &mut self,
        caps: &mut syscall::Caps<'_, &mut User<'_>>,
        b: &Budget<'_>,
        life: &Lifecycle,
    ) {
        if self.validate(caps, b, life).is_err() {
            self.failed = true;
        }
    }
}
impl Evidence {
    fn validate(
        &mut self,
        caps: &mut syscall::Caps<'_, &mut User<'_>>,
        b: &Budget<'_>,
        life: &Lifecycle,
    ) -> Checked<()> {
        if !life.terminal() || self.baseline.take() != Some(usage(caps, b)) {
            return Err(Error::Busy);
        }
        let h = caps.store_mut().vm.platform();
        // All lower-half children of the reusable PML4 must have been detached.
        if !h.empty_root(quartz_core::hal::Space(4)) {
            return Err(Error::Busy);
        }
        let [reason, address, error, token] = life.wait(Rights::WAIT)?;
        if token != 0 || self.waited != Some([reason, address, error, 0]) || !self.repeat {
            return Err(Error::Invalid);
        }
        if reason != STOPPED && self.denials != 3 {
            return Err(Error::Denied);
        }
        let guard = [FAULT + 14, syscall::TOP - STACK_BYTES - 1, 4];
        let expected = match self.complete {
            0 | 12 => [42, 0, 0],
            1 => [STOPPED, 0, 0],
            2..=5 => guard,
            6 => [FAULT + 14, 0xffff_ffff_8000_0000, 5],
            7 | 10 | 11 => [FAULT + 13, 0, 0],
            8 | 9 => [FAULT + 7, 0, 0],
            _ => return Err(Error::Invalid),
        };
        if [reason, address, error] != expected {
            return Err(Error::Invalid);
        }
        if handoff::stage() == 9 {
            let child = self.complete as u64 + 1;
            let label = match [reason, address, error] {
                [42, 0, 0] => "exit code=42",
                [STOPPED, 0, 0] => "stopped",
                [_, _, 4] => "guard pf=4",
                [_, _, 5] => "kernel pf=5",
                [_, 0, 0] if child == 9 => "x87 nm=0",
                [_, 0, 0] if child == 10 => "sse nm=0",
                [_, 0, 0] if child == 11 => "umip gp=0",
                [_, 0, 0] if child == 12 => "tsd gp=0",
                [_, 0, 0] => "device gp=0",
                _ => return Err(Error::Invalid),
            };
            serial::line(format_args!("[QZ:DEATH] child={child} {label}"));
            let mut bytes = [0u8; 32];
            caps.store_mut().vm.copy(
                b,
                quartz_core::hal::Space(3),
                TLS + PAGE,
                Buffer::FromUser(&mut bytes),
            )?;
            let words = core::array::from_fn(|i| {
                u64::from_le_bytes(bytes[i * 8..i * 8 + 8].try_into().expect("heartbeat word"))
            });
            if words != [child, reason, address, error] {
                return Err(Error::Invalid);
            }
            serial::line(format_args!("[QZ:HEARTBEAT] init child={child} reclaimed"));
        }
        self.complete += 1;
        Ok(())
    }
    pub fn check(&self) -> Checked<()> {
        let advanced = handoff::stage() >= 8;
        if self.failed
            || !self.denied
            || self.complete
                != match handoff::stage() {
                    7 => 1,
                    8 => 6,
                    9 => 13,
                    _ => return Err(Error::Invalid),
                }
            || advanced && !self.stale
        {
            return Err(Error::Invalid);
        }
        Ok(())
    }
}
