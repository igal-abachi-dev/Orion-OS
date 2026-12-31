//! Real Ring 3 SPSC workload. Setup and the final report use the endpoint.
use orion_rt::{
    Thread,
    calls::{Action::*, *},
};
use quartz_abi::Error;
use stardust_ipc::{Consumer, Fault, MAX, Producer};

fn check<T, E>(r: Result<T, E>) -> T {
    r.unwrap_or_else(|_| exit(80))
}
fn now() -> u64 {
    check(clock_read())
}
struct Door {
    set: u64,
    event: u64,
    generation: u64,
    end: u64,
}
impl Door {
    fn new(event: u64, end: u64) -> Self {
        let set = check(wait_set());
        let generation = check(attach(set, 1, event, 1));
        Self {
            set,
            event,
            generation,
            end,
        }
    }
    fn sleep(&self) {
        if check(wait_many(self.set, 1, self.end)) != [1, self.generation | (1 << 32), 0, 0]
            || check(event_wait(self.event, 1, 0)) != 1
        {
            exit(81)
        }
        check(rearm(self.set, 1, self.generation));
    }
}
pub(super) fn run(thread: Thread<'_>, role: u64) -> ! {
    let mem = thread.ring.unwrap_or_else(|| exit(82));
    let [h, data, credit, ..] = thread.boot.handles;
    let (batch, len) = if role < 2 { (1, 64) } else { (64, MAX) };
    let end = now() + 4_000_000_000;
    let mut signals = 0;
    if role % 2 == 1 {
        let mut tx = check(Producer::new(mem, 0));
        let door = Door::new(credit, end);
        check(Call.short(h, end, [0; 4]));
        for i in 0..16u8 {
            let mut src = [i; MAX];
            src[..8].copy_from_slice(&now().to_le_bytes());
            let packets = [&src[..len]; 64];
            loop {
                match tx.publish(&packets[..batch]) {
                    Ok(notify) => {
                        if notify {
                            check(signal(data, 1, 0));
                            signals += 1;
                        }
                        break;
                    }
                    Err(Fault::Full) => {
                        if check(tx.arm(batch)) {
                            door.sleep();
                        }
                    }
                    _ => exit(83),
                }
            }
        }
        let done = check(Call.short(h, end, [0xc1, signals, 0, 0]));
        check(Call.short(h, end, [0xc2, signals, done[0], done[1]]));
        exit(0x74)
    }
    let mut rx = check(Consumer::new(mem, 0));
    let door = Door::new(data, end);
    let hello = check(Receive.short(h, end, [0; 4]));
    if !check(rx.arm()) {
        exit(84)
    }
    check(Reply.short(hello[5], 0, [0; 4]));
    door.sleep();
    let mut tail = 0;
    for i in 0..16 * batch {
        let pkt = loop {
            match rx.receive() {
                Ok(p) => break p,
                Err(Fault::Empty) => {
                    if check(rx.arm()) {
                        door.sleep();
                    }
                }
                _ => exit(85),
            }
        };
        if pkt.notify {
            check(signal(credit, 1, 0));
            signals += 1;
        }
        let bytes = pkt.payload();
        if pkt.sequence != i as u64
            || bytes.len() != len
            || bytes[8..].iter().any(|&v| v != (i / batch) as u8)
        {
            exit(86)
        }
        if (i + 1) % batch == 0 {
            let start = u64::from_le_bytes(check(bytes[..8].try_into()));
            tail = tail.max(now().checked_sub(start).unwrap_or_else(|| exit(87)));
        }
    }
    let done = check(Receive.short(h, end, [0; 4]));
    if done[0] != 0xc1 || done[1] == 0 || !matches!(rx.receive(), Err(Fault::Empty)) {
        exit(88)
    }
    check(Reply.short(done[5], 0, [signals, tail, 0, 0]));
    let report = check(Receive.short(h, end, [0; 4]));
    if report[..4] != [0xc2, done[1], signals, tail] {
        exit(89)
    }
    check(Reply.short(report[5], 0, [0; 4]));
    if Receive.short(h, u64::MAX, [0; 4]) != Err(Error::PeerGone.into()) {
        exit(90)
    }
    exit(0x73)
}
