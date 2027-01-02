//! Q35 only. Measure from the stop trap through the first verified reply.
use super::*;
#[derive(Default)]
pub(super) struct Stress {
    start: Option<u64>,
    costs: Option<[Cost; 4]>,
    receivers: Option<[u64; 3]>,
    mapped: bool,
    removed: usize,
    actual: Option<usize>,
    announced: Option<usize>,
    phases: [u32; 3],
    times: [[u32; 32]; 32],
    rounds: usize,
}
impl Stress {
    pub(super) fn syscall(
        &mut self,
        op: u64,
        supervisor: &Budget<'_>,
        banks: &[Budget<'_>],
    ) -> Checked<()> {
        if op == Syscall::TaskStop as u64 && self.rounds < 1000 {
            let actual = self.actual.ok_or(Error::Invalid)?;
            if self.announced.take() != Some(actual) || self.start.replace(timer::now()).is_some() {
                return Err(Error::Invalid);
            }
            self.phases[actual] += 1;
        }
        if op != Syscall::ThreadYield as u64 {
            return Ok(());
        }
        let now = timer::now();
        let mut cost = [
            supervisor.used(),
            banks[0].used(),
            banks[1].used(),
            banks[2].used(),
        ];
        // A woken client can run before either peer re-enters Receive.
        // Match each queue debit against a live registration, then compare
        // the entire remaining ledger with the warm service baseline.
        for (bank, expected) in cost[1..].iter_mut().zip(self.receivers.ok_or(Error::Busy)?) {
            if bank.queued != expected {
                return Err(Error::Busy);
            }
            bank.queued -= expected;
        }
        if let Some(old) = self.costs {
            if cost != old {
                serial::line(format_args!(
                    "[QZ:BUDGET-DIFF] round={} old={old:?} new={cost:?}",
                    self.rounds
                ));
                return Err(Error::Busy);
            }
            let us = now
                .saturating_sub(self.start.take().ok_or(Error::Invalid)?)
                .div_ceil(1000);
            let i = self.rounds;
            *self
                .times
                .as_flattened_mut()
                .get_mut(i)
                .ok_or(Error::Invalid)? = u32::try_from(us).map_err(|_| Error::Invalid)?;
            self.rounds += 1;
        } else {
            self.costs = Some(cost)
        }
        Ok(())
    }
    pub(super) fn observe(&mut self, n: &Notice, caps: &mut Caps<'_, '_>) -> Checked<()> {
        match n {
            Notice::Drained => {
                self.actual = syscall::ipc::restart_phase(caps);
                self.receivers = syscall::ipc::restart_receivers(caps);
                let hw = caps.store_mut().vm.platform();
                let space = quartz_core::hal::Space(4);
                let a = quartz_abi::task::MAP_START;
                let first = !hw.unmapped(space, a);
                let second = !hw.unmapped(space, a + PAGE);
                if first && second {
                    self.mapped = true
                }
                if self.mapped && !first && second {
                    self.mapped = false;
                    self.removed += 1;
                }
            }
            Notice::ChildTrap(Trap::Call(op, [_, _, 0x6c31, phase, 0, 0]))
                if *op == Syscall::IpcCall as u64 =>
            {
                if self.announced.replace(*phase as usize).is_some() {
                    return Err(Error::Invalid);
                }
            }
            Notice::ChildTrap(Trap::Call(op, args)) if *op == Syscall::ThreadExit as u64 => {
                serial::line(format_args!(
                    "[QZ:SERVICE-ERR] round={} code={}",
                    self.rounds, args[0]
                ));
            }
            _ => {}
        }
        Ok(())
    }
    pub(super) fn check(&self) -> Checked<()> {
        let [a, b, c] = self.phases;
        if self.rounds != 1000
            || self.removed != 1000
            || a + b + c != 1000
            || self.phases.contains(&0)
        {
            return Err(Error::Invalid);
        }
        let mut times = self.times;
        let t = &mut times.as_flattened_mut()[..1000];
        t.sort_unstable();
        serial::line(format_args!(
            "[QZ:STRESS] seed=6c31 rounds=1000 unmapped=1000 balanced=1000 phases={a},{b},{c} us={},{},{},{}",
            t[499], t[949], t[989], t[999]
        ));
        Ok(())
    }
}
