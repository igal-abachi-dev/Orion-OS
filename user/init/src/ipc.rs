use orion_rt::{
    Thread,
    calls::{Action::*, *},
};
use quartz_abi::Error;
const FOREVER: u64 = u64::MAX;
pub(super) fn run(t: Thread<'_>, role: u64) -> ! {
    let h = t.boot.handles[0];
    let until = (1 << 63) - 2;
    let mut data = [0x77; 1024];
    let delayed = role >= 0x75;
    if role.is_multiple_of(2) {
        if Receive.short(h, 0, [0; 4]) != Err(Error::Denied.into()) {
            exit(1)
        }
        if Call.short(h, FOREVER, [99, 122, 133, 144]) != Ok([99, 0, 0, 0, 0, 0]) {
            exit(18)
        }
        for i in 1..=34 {
            if Call.short(h, FOREVER, [i, 122, 133, 144]) != Ok([i + 1, 222, 333, 444, 0, 0]) {
                exit(2)
            }
        }
        let msg = [0xaa; 1024];
        if Call.medium(h, until, &msg, &mut data) != Ok([3, 0, 0, 0, 0, 0])
            || data[..3] != *b"abc"
            || data[3..].iter().any(|&v| v != 0)
        {
            exit(3)
        }
        if Call.medium(h, until, b"too long", &mut []) != Err(Error::Invalid.into()) {
            exit(4)
        }
        if Call.medium(h, until, b"ok", &mut []) != Ok([0; 6]) {
            exit(16)
        }
        if close(h) != Ok(0) {
            exit(5)
        }
        exit(0x74)
    }
    let local = endpoint().unwrap_or_else(|_| exit(6));
    if close(local) != Ok(0) || Call.short(h, 0, [1; 4]) != Err(Error::Denied.into()) {
        exit(7)
    }
    // Keep a real call pending while the BSP timer interrupts synthetic
    // user work. A separate set observes the interrupt without clearing it.
    let irq = t.boot.handles[1];
    let notify = wait_set().unwrap_or_else(|_| exit(19));
    let both = wait_set().unwrap_or_else(|_| exit(20));
    let a = attach(both, 11, h, 1).unwrap_or_else(|_| exit(21));
    let b = attach(both, 22, irq, 1).unwrap_or_else(|_| exit(22));
    let c = attach(notify, 33, irq, 1).unwrap_or_else(|_| exit(23));
    let mut ready = false;
    for _ in 0..32 {
        for x in 0..500_000 {
            core::hint::black_box(x);
        }
        if wait_many(notify, 1, 0) == Ok([33, c | 1 << 32, 0, 0]) {
            ready = true;
            break;
        }
    }
    if !ready
        || wait_many(both, 2, 0) != Ok([11, a | 1 << 32, 22, b | 1 << 32])
        || wait_many(both, 2, 0) != Err(Error::Timeout.into())
        || event_wait(irq, 1, 0) != Ok(1)
    {
        exit(24)
    }
    let probe = Receive.short(h, 0, [0; 4]).unwrap_or_else(|_| exit(25));
    if probe[..5] != [99, 122, 133, 144, 0xbad6e]
        || close(notify) != Ok(0)
        || close(both) != Ok(0)
        || Reply.short(probe[5], 0, [99, 0, 0, 0]) != Ok([0; 6])
    {
        exit(26)
    }
    let mut msg = Receive
        .short(h, FOREVER, [0; 4])
        .unwrap_or_else(|_| exit(8));
    for i in 1..=34 {
        if msg[..5] != [i, 122, 133, 144, 0xbad6e] || msg[5] == 0 {
            exit(9)
        }
        // Process a batch of synthetic records in the delayed half.
        if (i > 17) != delayed {
            let mut sum = 0u64;
            for v in 0..32768 {
                sum = core::hint::black_box(sum.rotate_left(5) ^ v)
            }
            core::hint::black_box(sum);
        }
        let token = msg[5];
        let result = ReplyReceive.short(
            token,
            if i == 34 { 0 } else { FOREVER },
            [i + 1, 222, 333, 444],
        );
        if i == 34 {
            if result != Err(orion_rt::CallError::AfterReply(Error::Timeout as u64))
                || Reply.short(token, 0, [1; 4]) != Err(Error::Stale.into())
            {
                exit(10)
            }
        } else {
            msg = result.unwrap_or_else(|e| match e {
                orion_rt::CallError::AfterReply(code) => exit(0x100 + code),
                orion_rt::CallError::Known(e) => exit(0x200 + e as u64),
                _ => exit(11),
            })
        }
    }
    let out = Receive
        .medium(h, until, &[], &mut data)
        .unwrap_or_else(|_| exit(12));
    if out[..5] != [1024, 0, 0, 0, 0xbad6e]
        || data != [0xaa; 1024]
        || Reply.medium(out[5], 0, b"abc", &mut []) != Ok([0; 6])
    {
        exit(13)
    }
    let retry = Receive
        .medium(h, until, &[], &mut data[..2])
        .unwrap_or_else(|_| exit(14));
    if retry[..5] != [2, 0, 0, 0, 0xbad6e]
        || &data[..2] != b"ok"
        || data[2..].iter().any(|&v| v != 0xaa)
        || Reply.medium(retry[5], 0, &[], &mut []) != Ok([0; 6])
    {
        exit(17)
    }
    if Receive.short(h, FOREVER, [0; 4]) != Err(Error::PeerGone.into()) {
        exit(15)
    }
    exit(0x73)
}

pub(super) fn grants(h: u64, client: bool) -> ! {
    use quartz_abi::{Kind, Rights as R};
    let end = (1 << 63) - 2;
    let mut payload = [0; 4];
    let info = Ok([Kind::Endpoint.wire(), R::CALL.bits(), 0, 0]);
    if client {
        let root = endpoint().unwrap_or_else(|_| exit(30));
        let make = || derive(root, R::CALL | R::GRANT).unwrap_or_else(|_| exit(31));
        let (x, y) = (make(), make());
        if Grant.transfer(h, end, b"bad", &mut [], &[(x, R::CALL), (x, R::CALL)], 0)
            != Err(Error::Invalid.into())
            || object_query(x).is_err()
            || object_query(y).is_err()
        {
            exit(32)
        }
        if Grant.transfer(
            h,
            end,
            b"move",
            &mut payload,
            &[(x, R::CALL), (y, R::CALL)],
            0,
        ) != Ok([2, 0, 0, 0, 0, 0])
            || payload != *b"ok\0\0"
            || object_query(x) != Err(Error::Stale.into())
            || object_query(y) != Err(Error::Stale.into())
        {
            exit(33)
        }
        if revoke(root) != Ok(0)
            || Call.short(h, FOREVER, [1; 4]) != Ok([2, 2, 2, 2, 0, 0])
            || close(h) != Ok(0)
        {
            exit(34)
        }
        exit(0x74)
    }
    let msg = Receive
        .transfer(h, end, &[], &mut payload, &[], 2)
        .unwrap_or_else(|_| exit(35));
    if msg[..2] != [4, 2]
        || msg[2] == msg[3]
        || msg[4] != 0xbad6e
        || payload != *b"move"
        || object_query(msg[2]) != info
        || object_query(msg[3]) != info
        || derive(msg[2], R::CALL) != Err(Error::Denied.into())
        || Reply.medium(msg[5], 0, b"ok", &mut []) != Ok([0; 6])
    {
        exit(36)
    }
    let after = Receive
        .short(h, FOREVER, [0; 4])
        .unwrap_or_else(|_| exit(37));
    if after[..5] != [1, 1, 1, 1, 0xbad6e]
        || object_query(msg[2]) != Err(Error::Stale.into())
        || object_query(msg[3]) != Err(Error::Stale.into())
        || Reply.short(after[5], 0, [2; 4]) != Ok([0; 6])
    {
        exit(38)
    }
    if Receive.short(h, FOREVER, [0; 4]) != Err(Error::PeerGone.into()) {
        exit(39)
    }
    exit(0x73)
}

/// 43 loses an acknowledgement, 44 and 45 lose the receiver on
/// opposite sides of delivery. Each role has a single successful exit.
pub(super) fn cancel(h: u64, role: u64) -> ! {
    use orion_rt::mutation::{Unconfirmed, send};
    let id = core::num::NonZeroU64::new(55).unwrap_or_else(|| exit(40));
    if role.is_multiple_of(2) {
        let (deadline, cause) = if role == 0x7a {
            (
                clock_read().unwrap_or_else(|_| exit(41)) + 300_000_000,
                Error::Timeout,
            )
        } else {
            (FOREVER, Error::PeerGone)
        };
        let result = send(id, [1, 7, 0], |words| Call.short(h, deadline, words));
        if result
            != Err(Unconfirmed {
                id,
                cause: Some(cause.into()),
            })
        {
            exit(42)
        }
        if role == 0x7a {
            // Query the same operation, never repeat the mutation.
            if Call.short(h, FOREVER, [id.get(), 2, 0, 0]) != Ok([55, 7, 0, 0, 0, 0]) {
                exit(43)
            }
        } else if Call.short(h, FOREVER, [id.get(), 2, 0, 0]) != Err(Error::PeerGone.into()) {
            exit(44)
        }
        exit(0x74)
    }
    let set = wait_set().unwrap_or_else(|_| exit(45));
    let generation = attach(set, 8, h, 1).unwrap_or_else(|_| exit(46));
    if role == 0x7d {
        if wait_many(set, 1, FOREVER) != Ok([8, generation | (1 << 32), 0, 0]) {
            exit(47)
        }
        exit(0x73)
    }
    let first = Receive
        .short(h, FOREVER, [0; 4])
        .unwrap_or_else(|_| exit(48));
    if first[..5] != [55, 1, 7, 0, 0xbad6e] {
        exit(49)
    }
    if role == 0x7b {
        exit(0x73)
    }
    let query = Receive
        .short(h, FOREVER, [0; 4])
        .unwrap_or_else(|_| exit(50));
    if query[..5] != [55, 2, 0, 0, 0xbad6e]
        || first[5] == query[5]
        || Reply.short(first[5], 0, [55, 7, 0, 0]) != Err(Error::Stale.into())
        || Reply.short(query[5], 0, [first[0], first[2], 0, 0]) != Ok([0; 6])
        || wait_many(set, 1, FOREVER) != Ok([8, generation | (4 << 32), 0, 0])
        || rearm(set, 8, generation) != Ok(0)
        || wait_many(set, 1, 0) != Err(Error::Timeout.into())
        || Receive.short(h, 0, [0; 4]) != Err(Error::PeerGone.into())
    {
        exit(51)
    }
    exit(0x73)
}

pub(super) fn inherit(t: Thread<'_>, role: u64) -> ! {
    let [h, back, ..] = t.boot.handles;
    match role {
        0x81 => {
            if t.boot.count != 0 {
                exit(52)
            }
            for _ in 0..8 {
                if yield_now() != Ok(0) {
                    exit(53)
                }
            }
            exit(0x75)
        }
        0x80 => {
            if Call.short(h, FOREVER, [55; 4]) != Ok([66, 66, 66, 66, 0, 0]) {
                exit(54)
            }
            exit(0x74)
        }
        _ => {
            let msg = Receive
                .short(h, FOREVER, [0; 4])
                .unwrap_or_else(|_| exit(55));
            if msg[..5] != [55, 55, 55, 55, 0xbad6e] {
                exit(56)
            }
            match Call.short(back, FOREVER, [0; 4]) {
                Err(orion_rt::CallError::Known(Error::Busy)) => {}
                Err(orion_rt::CallError::Known(e)) => exit(100 + e as u64),
                _ => exit(57),
            }
            match Reply.short(msg[5], 0, [66; 4]) {
                Ok([0, 0, 0, 0, 0, 0]) => {}
                Err(orion_rt::CallError::Known(e)) => exit(200 + e as u64),
                _ => exit(58),
            }
            if Receive.short(h, FOREVER, [0; 4]) != Err(Error::PeerGone.into()) {
                exit(59)
            }
            exit(0x73)
        }
    }
}

pub(super) fn exhaust(h: u64, client: bool) -> ! {
    if client {
        if Call.short(h, FOREVER, [70; 4]) != Err(Error::Quota.into()) {
            exit(61)
        }
        if close(h) != Ok(0) {
            exit(62)
        }
        exit(0x74)
    }
    let start = clock_read().unwrap_or_else(|_| exit(63));
    let m = Receive
        .short(h, FOREVER, [0; 4])
        .unwrap_or_else(|_| exit(64));
    if m[..5] != [70, 70, 70, 70, 0xbad6e] {
        exit(65)
    }
    // Consume the loan and the bounded reserve over multiple real
    // quanta. A killed transaction cannot be revived at refill.
    loop {
        match clock_read() {
            Ok(now) if now.saturating_sub(start) >= 300_000_000 => break,
            Ok(_) | Err(orion_rt::CallError::Known(Error::Quota)) => {}
            _ => exit(66),
        }
        if yield_now() != Ok(0) {
            exit(67)
        }
    }
    if Reply.short(m[5], 0, [0; 4]) != Err(Error::Stale.into())
        || Receive.short(h, FOREVER, [0; 4]) != Err(Error::PeerGone.into())
    {
        exit(68)
    }
    exit(0x73)
}

pub(super) fn measure(h: u64, client: bool) -> ! {
    // Per mode: eight warmups, 64 individually timed calls and 64
    // back-to-back calls. The next call transports the previous duration.
    const TAG: u64 = 0xb500;
    if client {
        let clock = || clock_read().unwrap_or_else(|_| exit(71));
        let mut delta = 0;
        let mut start = 0;
        for i in 0..=272 {
            let phase = i % 136;
            if i == 0 || (1..=72).contains(&phase) {
                start = clock();
            }
            if Call.short(h, FOREVER, [TAG + i, delta, 0, 0]) != Ok([TAG + i, 0, 0, 0, 0, 0]) {
                exit(72)
            }
            if phase < 72 || phase == 135 {
                let stop = clock();
                delta = stop.checked_sub(start).unwrap_or_else(|| exit(73));
                start = stop;
            }
        }
        exit(0x74)
    }
    let mut msg = Receive
        .short(h, FOREVER, [0; 4])
        .unwrap_or_else(|_| exit(74));
    for i in 0..=272 {
        if msg[0] != TAG + i || msg[2..5] != [0, 0, 0xbad6e] {
            exit(75)
        }
        let reply = [TAG + i, 0, 0, 0];
        if i == 272 {
            if Reply.short(msg[5], 0, reply) != Ok([0; 6])
                || Receive.short(h, FOREVER, [0; 4]) != Err(Error::PeerGone.into())
            {
                exit(76)
            }
        } else {
            msg = ReplyReceive
                .short(msg[5], FOREVER, reply)
                .unwrap_or_else(|_| exit(77))
        }
    }
    exit(0x73)
}

pub(super) fn futex(h: u64, client: bool) -> ! {
    let addr = quartz_abi::task::MAP_START + u64::from(client) * 4096 + 4;
    let now = || clock_read().unwrap_or_else(|_| exit(10));
    let end = now() + 2_000_000_000;
    if client {
        if futex_wake(addr - 4, 1) != Ok(0) {
            exit(11)
        }
        // Force a wake without a store. The waiter must recheck the word.
        loop {
            match futex_wake(addr, 1) {
                Ok(1) => break,
                Ok(0) if now() < end => {
                    yield_now().unwrap_or_else(|_| exit(12));
                }
                _ => exit(13),
            }
        }
        // Last-client loss follows address-space teardown on process exit.
        if futex_wake(addr, 1) != Ok(0) {
            exit(14)
        }
        exit(0x74)
    }
    if futex_wait(addr, 1, end) != Err(Error::NotReady.into())
        || futex_wait(addr, 0, 0) != Err(Error::Timeout.into())
        || futex_wake(addr, 1) != Err(Error::Denied.into())
        || futex_wait(addr, 0, end) != Ok(0)
        || futex_wait(addr, 1, end) != Err(Error::NotReady.into())
        || Receive.short(h, FOREVER, [0; 4]) != Err(Error::PeerGone.into())
    {
        exit(15)
    }
    exit(0x73)
}

pub(super) fn withdraw(t: Thread<'_>, issuer: bool) -> ! {
    use quartz_abi::{Rights as R, task::MAP_START as A};
    let [h, back, grant, ..] = t.boot.handles;
    let read = R::READ | R::MAP;
    let offer = read | R::GRANT;
    let end = clock_read().unwrap_or_else(|_| exit(91)) + 3_000_000_000;
    if issuer {
        let branch = derive(grant, offer | R::DERIVE | R::REVOKE).unwrap_or_else(|_| exit(92));
        let leaf = derive(branch, offer).unwrap_or_else(|_| exit(93));
        let sibling = derive(grant, offer).unwrap_or_else(|_| exit(94));
        let set = wait_set().unwrap_or_else(|_| exit(95));
        let gen_id = attach(set, 1, back, 1).unwrap_or_else(|_| exit(96));
        match Grant.transfer(h, end, &[], &mut [], &[(leaf, offer), (sibling, read)], 0) {
            Ok([0, 0, 0, 0, 0, 0]) => (),
            Err(orion_rt::CallError::Known(e)) => exit(110 + e as u64),
            _ => exit(97),
        }
        if wait_many(set, 1, end) != Ok([1, gen_id | (1 << 32), 0, 0]) {
            exit(98)
        }
        if revoke(branch) != Ok(0) {
            exit(99)
        }
        if Call.short(h, end, [3; 4]) != Ok([4, 4, 4, 4, 0, 0]) {
            exit(100)
        }
        exit(0x74)
    }
    let msg = Receive
        .transfer(h, end, &[], &mut [], &[], 2)
        .unwrap_or_else(|_| exit(101));
    let [_, count, x, y, badge, token] = msg;
    let b = A + 4096;
    if count != 2 || badge != 0xbad6e || shared_page(grant, x, A, 3) != Err(Error::Denied.into()) {
        exit(102)
    }
    if shared_page(grant, x, A, 1) != Ok(0)
        || shared_page(grant, y, b, 1) != Ok(0)
        || futex_wait(A, 0, 0) != Err(Error::Timeout.into())
    {
        exit(103)
    }
    if Reply.medium(token, 0, &[], &mut []) != Ok([0; 6]) {
        exit(104)
    }
    if Grant.transfer(back, end, &[], &mut [], &[(x, read)], 0) != Err(Error::Cancelled.into()) {
        exit(105)
    }
    if object_query(x) != Err(Error::Stale.into())
        || futex_wait(A, 0, 0) != Err(Error::Invalid.into())
        || shared_page(grant, x, A, 1) != Err(Error::Stale.into())
        || futex_wait(b, 0, 0) != Err(Error::Timeout.into())
        || shared_page(grant, y, b, 0) != Ok(0)
    {
        exit(106)
    }
    let end_msg = Receive.short(h, end, [0; 4]).unwrap_or_else(|_| exit(107));
    if end_msg[..4] != [3; 4]
        || Reply.short(end_msg[5], 0, [4; 4]) != Ok([0; 6])
        || Receive.short(h, end, [0; 4]) != Err(Error::PeerGone.into())
    {
        exit(108)
    }
    exit(0x73)
}
