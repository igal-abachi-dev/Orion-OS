//! BSP compare-and-park. The exclusive borrow spans the checked copy and
//! publication, with no intervening user execution. SMP needs a shared
//! queue lock and an atomic word load before enabling concurrent writers.
use super::*;

pub(super) struct Wait {
    space: Space,
    address: u64,
    key: (ObjectId, u64),
    serial: u64,
    claimed: bool,
}
impl Wait {
    pub(super) fn result<H: Platform>(
        &self,
        vm: &Memory<'_, H>,
        deadline: u64,
        now: u64,
    ) -> Option<Answer> {
        if self.claimed {
            return Some(Ok([0; 4]));
        }
        if vm.word(self.space, self.address, false) != Ok((self.key.0, self.key.1, self.serial)) {
            return Some(Err(Error::Cancelled));
        }
        (deadline != u64::MAX && now >= deadline).then_some(Err(Error::Timeout))
    }
}

pub(super) fn request<H: Platform>(
    store: &mut Inventory<'_, H>,
    caller: &Caller<'_>,
    thread: ObjectId,
    op: Op,
    [address, value, deadline, ..]: [u64; 6],
    now: u64,
) -> Checked<Option<Words>> {
    let value = u32::try_from(value).map_err(|_| Error::Invalid)?;
    if op == Op::FutexWake && value == 0 {
        return Err(Error::Invalid);
    }
    let space = caller.space();
    let vm = &mut store.vm;
    let sleepers = &mut store.signals.sleepers;
    let (id, offset, serial) = vm.word(space, address, op == Op::FutexWake)?;
    let key = (id, offset);
    if op == Op::FutexWake {
        let mut count = 0;
        for row in sleepers.iter_mut().flatten() {
            if let Some(word) = &mut row.word
                && word.key == key
                && word.result(vm, row.deadline, now).is_none()
            {
                word.claimed = true;
                count += 1;
                if count == value {
                    break;
                }
            }
        }
        return Ok(Some([u64::from(count), 0, 0, 0]));
    }
    if sleepers.iter().flatten().any(|w| w.thread == thread) {
        return Err(Error::Busy);
    }
    let mut bytes = [0; 4];
    vm.copy(
        caller.budget(),
        space,
        address,
        Buffer::FromUser(&mut bytes),
    )?;
    if u32::from_le_bytes(bytes) != value {
        return Err(Error::NotReady);
    }
    if deadline != u64::MAX && now >= deadline {
        return Err(Error::Timeout);
    }
    let slot = sleepers
        .iter_mut()
        .find(|w| w.is_none())
        .ok_or(Error::Quota)?;
    *slot = Some(Sleep {
        owner: caller.owner(),
        thread,
        deadline,
        word: Some(Wait {
            space,
            address,
            key,
            serial,
            claimed: false,
        }),
        mask: 0,
        source: None,
        cancelled: false,
    });
    Ok(None)
}
