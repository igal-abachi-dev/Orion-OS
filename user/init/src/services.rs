//! Ring 3 supervisor. Only init holds the process and service budget handles.
use orion_rt::{
    Thread,
    calls::{Action::Call, *},
};
use quartz_abi::{
    Error, Rights as R,
    launch::SERVICE,
    task::{FAULT, STOPPED, SUPERVISE},
};
use stardust_ipc::Service;
mod stress;

#[derive(Clone, Copy)]
struct Instance {
    process: u64,
    thread: u64,
    client: u64,
}
struct Supervisor {
    manager: u64,
    image: [u64; 21],
}
fn checked<T>(r: Result<T, orion_rt::CallError>, step: u64) -> T {
    r.unwrap_or_else(|e| {
        exit(
            step * 100
                + match e {
                    orion_rt::CallError::Known(k) => k as u64,
                    _ => 99,
                },
        )
    })
}
fn until() -> u64 {
    checked(clock_read(), 1) + 2_000_000_000
}
impl Supervisor {
    fn start(
        &self,
        slot: &mut Service<Instance>,
        budget: u64,
        mode: u64,
        probe: bool,
    ) -> Option<(u64, Instance)> {
        slot.launch(|| self.spawn(budget, mode, probe))
    }
    fn spawn(&self, budget: u64, mode: u64, probe: bool) -> Instance {
        let process = checked(service_process(self.manager, budget), 2);
        let root = checked(endpoint(), 3);
        let client = checked(derive(root, R::CALL), 4);
        let row = [SERVICE, root, R::RECEIVE.bits()];
        if probe {
            if load_service(process, &self.image, &[row, row]) != Err(Error::Invalid.into()) {
                exit(51)
            }
            // The first grant has already been staged when the second fails.
            if load_service(
                process,
                &self.image,
                &[row, [SERVICE + 1, client, R::RECEIVE.bits()]],
            ) != Err(Error::Denied.into())
            {
                exit(52)
            }
        }
        checked(load_service(process, &self.image, &[row]), 6);
        checked(close(root), 7);
        let task = checked(thread(process, self.image[3], mode, SUPERVISE), 8);
        checked(start(task), 9);
        Instance {
            process,
            thread: task,
            client,
        }
    }
}
struct ResultRecord {
    generation: u64,
    reply: [u64; 6],
}
impl ResultRecord {
    fn deliver(self, slot: &mut Service<Instance>, state: &mut u64) -> bool {
        slot.apply(self.generation, |_| *state = self.reply[2])
    }
}
impl Instance {
    fn ping(self, generation: u64, count: u64, value: u64) -> ResultRecord {
        let reply = checked(
            Call.short(self.client, until(), [1, generation, value, 0]),
            10,
        );
        if reply != [generation, count, value, 20, 0, 0] {
            exit(53)
        }
        ResultRecord { generation, reply }
    }
    fn gone(self) {
        if Call.short(self.client, until(), [1; 4]) != Err(Error::PeerGone.into()) {
            exit(54)
        }
    }
    fn close(self) {
        checked(close(self.thread), 11);
        checked(close(self.process), 12);
        checked(close(self.client), 13);
    }
    fn fault(self) -> u64 {
        let report = checked(wait(self.process), 14);
        if report[0] != FAULT + 14 || report[3] == 0 || checked(wait(self.thread), 15) != report {
            exit(55)
        }
        report[3]
    }
}
pub(super) fn run(t: &Thread<'_>, scenario: u64) {
    let b = &t.boot;
    let n = b.count as usize - if scenario >= 9 { 2 } else { 0 };
    let [budget, sibling] = [b.handles[n - 2], b.handles[n - 1]];
    let archive = quartz_boot::archive::Archive::parse(t.archive()).unwrap_or_else(|_| exit(56));
    let image = orion_elf::package::decode(archive.get("child").unwrap_or_else(|| exit(57)))
        .unwrap_or_else(|_| exit(58));
    let supervisor = Supervisor {
        manager: b.handles[n - 3],
        image: image.manifest(
            b.handles[n - 6..n - 3]
                .try_into()
                .unwrap_or_else(|_| exit(59)),
        ),
    };
    if scenario == 10 {
        stress::demo(&supervisor, budget, b.handles[n], b.handles[n + 1]);
        return;
    }
    if scenario == 9 {
        stress::run(
            &supervisor,
            budget,
            sibling,
            b.handles[n],
            b.handles[n + 1],
            b.handles[0],
            b.handles[1],
        );
        return;
    }
    let mut slot = Service::new(2);
    let mut side = Service::new(0);
    let (first, a) = supervisor
        .start(&mut slot, budget, 20, true)
        .unwrap_or_else(|| exit(60));
    let (peer, other) = supervisor
        .start(&mut side, sibling, 20, false)
        .unwrap_or_else(|| exit(61));
    let deferred = a.ping(first, 1, 17);
    other.ping(peer, 1, 18);
    if wait(other.process) != Err(Error::Busy.into())
        || service_process(supervisor.manager, budget) != Err(Error::Busy.into())
        || create(budget, 96 * 4096) != Err(Error::Quota.into())
        || stop(b.handles[0]) != Err(Error::Denied.into())
    {
        exit(62)
    }
    // A committed call faults before reply. Do not automatically retry it.
    if Call.short(a.client, until(), [2, first, 0, 0]) != Err(Error::PeerGone.into()) {
        exit(63)
    }
    a.gone();
    let token = a.fault();
    checked(terminate(token), 16);
    slot.retire(first).unwrap_or_else(|| exit(64)).close();
    other.ping(peer, 2, 19);
    let (second, failed) = supervisor
        .start(&mut slot, budget, 21, false)
        .unwrap_or_else(|| exit(65));
    failed.gone();
    let next = failed.fault();
    if token == next || terminate(token) != Err(Error::Stale.into()) {
        exit(66)
    }
    checked(terminate(next), 17);
    slot.retire(second).unwrap_or_else(|| exit(67)).close();
    let (third, live) = supervisor
        .start(&mut slot, budget, 20, false)
        .unwrap_or_else(|| exit(68));
    let mut state = 0;
    if wait(live.process) != Err(Error::Busy.into())
        || !live.ping(third, 1, 20).deliver(&mut slot, &mut state)
        || deferred.deliver(&mut slot, &mut state)
        || slot.late() != 1
        || state != 20
    {
        exit(69)
    }
    other.ping(peer, 3, 21);
    checked(stop(sibling), 18);
    checked(stop(sibling), 19);
    if checked(wait(other.thread), 20) != [STOPPED, 0, 0, 0]
        || create(sibling, 4096) != Err(Error::Denied.into())
        || service_process(supervisor.manager, sibling) != Err(Error::Denied.into())
    {
        exit(71)
    }
    other.gone();
    side.retire(peer).unwrap_or_else(|| exit(75)).close();
    live.ping(third, 2, 22);
    if Call.short(live.client, until(), [2, third, 0, 0]) != Err(Error::PeerGone.into()) {
        exit(72)
    }
    checked(terminate(live.fault()), 21);
    slot.retire(third).unwrap_or_else(|| exit(73)).close();
    // The kernel still accepts construction. Only the restart ceiling refuses it.
    if supervisor.start(&mut slot, budget, 20, false).is_some() {
        exit(74)
    }
    let empty = checked(service_process(supervisor.manager, budget), 22);
    checked(close(empty), 23);
    checked(stop(budget), 24);
}
