//! Lab server and second client. No management authority in either actor.
use orion_rt::{
    Thread,
    calls::{Action::*, *},
};
use quartz_abi::{
    Error, Rights as R,
    launch::{AUX, CONTROL, DATA},
    task::MAP_START as A,
};
const B: u64 = A + 4096;
fn get<T>(r: Result<T, orion_rt::CallError>, step: u64) -> T {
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
fn end() -> u64 {
    get(clock_read(), 400) + 2_000_000_000
}

fn client(h: u64) -> ! {
    let mut round = 0;
    loop {
        let mut buf = [0];
        let msg = get(
            Receive.transfer(h, (1 << 63) - 2, &[], &mut buf, &[], 1),
            401,
        );
        if msg[..2] != [1, 1] || Reply.medium(msg[5], 0, &[], &mut []) != Ok([0; 6]) {
            exit(402)
        }
        let phase = u64::from(buf[0]);
        let result = Call.short(msg[2], end(), [8; 4]);
        if result
            != if phase == 2 {
                Ok([6, 6, 6, 6, 0, 0])
            } else {
                Err(Error::PeerGone.into())
            }
        {
            exit(403)
        }
        get(close(msg[2]), 404);
        let done = get(Receive.short(h, end(), [0; 4]), 405);
        if done[..4] != [7; 4] || Reply.short(done[5], 0, [7, phase, round, 0]) != Ok([0; 6]) {
            exit(406)
        }
        round += 1;
    }
}

pub(super) fn run(t: &Thread<'_>, h: u64, mode: u64) -> ! {
    if mode == 23 {
        client(h)
    }
    let name = |tag| t.names.get(tag).unwrap_or_else(|| exit(407)).raw();
    if mode == 24 {
        demo(h, name(CONTROL), name(AUX))
    }
    let (space, back, code) = (name(CONTROL), name(AUX), name(DATA));
    let info = get(object_query(code), 408);
    if shared_page(space, code, A, 3) != Err(Error::Denied.into())
        || object_query(code) != Ok(info)
        || shared_page(space, code, A, 1) != Ok(0)
        || protect_page(space, code, A, 3) != Err(Error::Denied.into())
        || object_query(code) != Ok(info)
        || shared_page(space, code, A, 0) != Ok(0)
    {
        exit(409)
    }
    let ping = get(Receive.short(h, end(), [0; 4]), 417);
    if ping[0] != 9 || Reply.short(ping[5], 0, [9, ping[1], ping[2], 0]) != Ok([0; 6]) {
        exit(418)
    }
    let mut buf = [0];
    let msg = get(
        Receive.transfer(h, (1 << 63) - 2, &[], &mut buf, &[], 2),
        410,
    );
    let [_, n, x, y, _, reply] = msg;
    let read = R::READ | R::MAP;
    if n != 2 {
        exit(411)
    }
    let denial = Grant.transfer(back, end(), &[], &mut [], &[(reply, R::CALL)], 0);
    if denial != Err(Error::Denied.into()) {
        get(denial, 420);
        exit(421)
    }
    if Reply.medium(reply, 0, &[], &mut []) != Ok([0; 6]) {
        exit(412)
    }
    // No inherited execution time is needed to inspect the delivered pages.
    if shared_page(space, x, A, 3) != Err(Error::Denied.into()) {
        exit(422)
    }
    get(shared_page(space, x, A, 1), 423);
    get(shared_page(space, y, B, 1), 424);
    if futex_wait(A, 0, 0) != Err(Error::Timeout.into()) {
        exit(425)
    }
    if Grant.transfer(back, end(), &[], &mut [], &[(x, read)], 0) != Err(Error::Cancelled.into())
        || object_query(x) != Err(Error::Stale.into())
        || shared_page(space, x, A, 1) != Err(Error::Stale.into())
        || futex_wait(A, 0, 0) != Err(Error::Invalid.into())
        || futex_wait(B, 0, 0) != Err(Error::Timeout.into())
        || shared_page(space, y, B, 0) != Ok(0)
    {
        exit(413)
    }
    let phase = u64::from(buf[0]);
    if phase == 0 {
        let set = get(wait_set(), 426);
        let key = get(attach(set, 1, h, 1), 427);
        if get(wait_many(set, 1, end()), 428) != [1, key | (1 << 32), 0, 0] {
            exit(429)
        }
        get(close(set), 430);
    } else {
        let m = get(Receive.short(h, end(), [0; 4]), 414);
        if m[..4] != [8; 4] || phase == 2 && Reply.short(m[5], 0, [6; 4]) != Ok([0; 6]) {
            exit(415)
        }
    }
    get(Call.short(back, end(), [0x6c31, phase, 0, 0]), 416);
    exit(416)
}

fn demo(h: u64, space: u64, back: u64) -> ! {
    let mut request = [0; 2];
    let [len, count, page, _, _, token] =
        get(Receive.transfer(h, end(), &[], &mut request, &[], 1), 440);
    let read = R::READ | R::MAP;
    let info = get(object_query(page), 441);
    if request != *b"ro" || len != 2 || count != 1 || info[1] != (read | R::GRANT).bits() {
        exit(442)
    }
    if shared_page(space, page, A, 3) != Err(Error::Denied.into())
        || object_query(page) != Ok(info)
        || device_check(page) != Err(Error::Denied.into())
        || object_query(page) != Ok(info)
    {
        exit(443)
    }
    get(shared_page(space, page, A, 1), 444);
    if futex_wait(A, 0, 0) != Err(Error::Timeout.into()) {
        exit(445)
    }
    get(Reply.medium(token, 0, b"ok", &mut []), 446);
    if Grant.transfer(back, end(), &[], &mut [], &[(page, read)], 0) != Err(Error::Cancelled.into())
        || object_query(page) != Err(Error::Stale.into())
        || shared_page(space, page, A, 1) != Err(Error::Stale.into())
        || futex_wait(A, 0, 0) != Err(Error::Invalid.into())
    {
        exit(447)
    }
    let confirm = get(Receive.short(h, end(), [0; 4]), 448);
    if confirm[..4] != [3; 4] {
        exit(449)
    }
    get(Reply.short(confirm[5], 0, [4; 4]), 450);
    if get(Receive.short(h, end(), [0; 4]), 451)[..4] != [2; 4] {
        exit(452)
    }
    orion_rt::fault_probe(2);
    exit(453)
}
