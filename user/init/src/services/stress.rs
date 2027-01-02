//! Seeded revocation and restart on the real single-CPU dispatcher.
use super::*;
use orion_rt::calls::Action::{Grant, Receive, Reply};
use quartz_abi::{
    launch::{AUX, CONTROL, DATA},
    task::MAP_START,
};

fn service(s: &Supervisor, budget: u64, back: u64, sealed: u64, check: bool) -> Instance {
    let process = checked(service_process(s.manager, budget), 30);
    let root = checked(endpoint(), 31);
    let client = checked(derive(root, R::CALL | R::DERIVE | R::GRANT), 32);
    let mut grants = [
        [SERVICE, root, R::RECEIVE.bits()],
        [DATA, sealed, (R::READ | R::MAP).bits()],
        [AUX, back, R::CALL.bits()],
        [CONTROL, process, R::MAP.bits()],
    ];
    if check {
        for invalid in [
            [CONTROL, s.manager, R::MAP.bits()],
            [CONTROL, process, R::MANAGE.bits()],
            [CONTROL, sealed, R::WRITE.bits()],
        ] {
            grants[3] = invalid;
            if load_service(process, &s.image, &grants) != Err(Error::Denied.into()) {
                exit(301)
            }
        }
        grants[3] = [CONTROL, process, R::MAP.bits()];
    }
    checked(load_service(process, &s.image, &grants), 33);
    checked(close(root), 34);
    let task = checked(thread(process, s.image[3], 22, SUPERVISE), 35);
    checked(start(task), 36);
    Instance {
        process,
        thread: task,
        client,
    }
}

fn ordinary(budget: u64, space: u64) {
    let data = checked(create(budget, 4096), 37);
    let info = checked(object_query(data), 38);
    if shared_page(space, data, MAP_START, 5) != Err(Error::Denied.into())
        || object_query(data) != Ok(info)
        || shared_page(space, data, MAP_START, 3) != Ok(0)
        || protect_page(space, data, MAP_START, 5) != Err(Error::Denied.into())
        || object_query(data) != Ok(info)
        || shared_page(space, data, MAP_START, 0) != Ok(0)
    {
        exit(302)
    }
    checked(close(data), 39);
}

pub(super) fn run(
    s: &Supervisor,
    budget: u64,
    sibling: u64,
    root: u64,
    sealed: u64,
    own: u64,
    space: u64,
) {
    ordinary(own, space);
    let peer = s.spawn(sibling, 23, false);
    let mut slot = Service::new(1000);
    let back = checked(endpoint(), 40);
    let mut seed = 0x6c31u32;
    let (mut generation, mut server) = slot
        .launch(|| service(s, budget, back, sealed, true))
        .unwrap_or_else(|| exit(303));
    if checked(
        Call.short(server.client, until(), [9, generation, 0, 0]),
        58,
    ) != [9, generation, 0, 0, 0, 0]
    {
        exit(315)
    }
    checked(yield_now(), 59);
    let read = R::READ | R::MAP;
    let offer = read | R::GRANT;
    for round in 0..1000 {
        seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
        let phase = (seed >> 8) % 3;
        let branch = checked(derive(root, offer | R::REVOKE | R::DERIVE), 41);
        let leaf = checked(derive(branch, offer), 42);
        let local = checked(derive(branch, read), 43);
        let sibling = checked(derive(root, read | R::GRANT), 44);
        let set = checked(wait_set(), 45);
        let key = checked(attach(set, 1, back, 1), 46);
        let msg = checked(
            Grant.transfer(
                server.client,
                until(),
                &[phase as u8],
                &mut [],
                &[(leaf, offer), (sibling, read)],
                0,
            ),
            47,
        );
        if msg != [0; 6] || object_query(leaf) != Err(Error::Stale.into()) {
            exit(304)
        }
        let request = checked(derive(server.client, R::CALL | R::GRANT), 48);
        checked(
            Grant.transfer(
                peer.client,
                until(),
                &[phase as u8],
                &mut [],
                &[(request, R::CALL)],
                0,
            ),
            49,
        );
        if checked(wait_many(set, 1, until()), 50) != [1, key | (1 << 32), 0, 0] {
            exit(305)
        }
        checked(revoke(branch), 51);
        if object_query(local) != Err(Error::Stale.into()) || object_query(root).is_err() {
            exit(306)
        }
        checked(close(set), 52);
        checked(close(branch), 53);
        // The server can signal here only after observing the cancelled move,
        // stale source, absent translation and still-live sibling alias.
        let ready = checked(Receive.short(back, until(), [0; 4]), 54);
        if ready[..4] != [0x6c31, phase as u64, 0, 0] {
            exit(307)
        }
        checked(stop(server.process), 55);
        if Reply.short(ready[5], 0, [0; 4]) != Err(Error::Stale.into()) {
            exit(308)
        }
        server.gone();
        if checked(wait(server.thread), 56) != [STOPPED, 0, 0, 0] {
            exit(309)
        }
        slot.retire(generation).unwrap_or_else(|| exit(310)).close();
        if checked(Call.short(peer.client, until(), [7; 4]), 57)
            != [7, phase as u64, round, 0, 0, 0]
        {
            exit(311)
        }
        let old = generation;
        (generation, server) = slot
            .launch(|| service(s, budget, back, sealed, false))
            .unwrap_or_else(|| exit(312));
        if generation <= old
            || slot.current(old).is_some()
            || checked(
                Call.short(server.client, until(), [9, generation, round, 0]),
                58,
            ) != [9, generation, round, 0, 0, 0]
        {
            exit(313)
        }
        checked(yield_now(), 59);
    }
    checked(stop(server.process), 60);
    slot.retire(generation).unwrap_or_else(|| exit(314)).close();
    checked(stop(peer.process), 61);
    peer.close();
    checked(close(back), 62);
}

/// One supervisor/client and one service, with the service replaced on fault.
pub(super) fn demo(s: &Supervisor, budget: u64, root: u64, logger: u64) {
    checked(log(logger, b"stardust online"), 70);
    checked(close(logger), 71);
    let mut slot = Service::new(1);
    let back = checked(endpoint(), 72);
    let (first, server) = slot
        .launch(|| {
            let process = checked(service_process(s.manager, budget), 73);
            let channel = checked(endpoint(), 74);
            let client = checked(derive(channel, R::CALL), 75);
            let rows = [
                [SERVICE, channel, R::RECEIVE.bits()],
                [AUX, back, R::CALL.bits()],
                [CONTROL, process, R::MAP.bits()],
            ];
            checked(load_service(process, &s.image, &rows), 76);
            checked(close(channel), 77);
            let task = checked(thread(process, s.image[3], 24, SUPERVISE), 78);
            checked(start(task), 79);
            Instance {
                process,
                thread: task,
                client,
            }
        })
        .unwrap_or_else(|| exit(320));
    let set = checked(wait_set(), 80);
    let key = checked(attach(set, 1, back, 1), 81);
    let read = R::READ | R::MAP | R::GRANT;
    let leaf = checked(derive(root, read), 82);
    let mut ack = [0; 2];
    let result = checked(
        Grant.transfer(server.client, until(), b"ro", &mut ack, &[(leaf, read)], 0),
        83,
    );
    if result != [2, 0, 0, 0, 0, 0]
        || ack != *b"ok"
        || object_query(leaf) != Err(Error::Stale.into())
    {
        exit(321)
    }
    if checked(wait_many(set, 1, until()), 84) != [1, key | (1 << 32), 0, 0] {
        exit(322)
    }
    checked(revoke(root), 85);
    checked(close(set), 86);
    checked(close(root), 87);
    if checked(Call.short(server.client, until(), [3; 4]), 88) != [4, 4, 4, 4, 0, 0] {
        exit(323)
    }
    if Call.short(server.client, until(), [2; 4]) != Err(Error::PeerGone.into()) {
        exit(324)
    }
    server.gone();
    checked(terminate(server.fault()), 89);
    slot.retire(first).unwrap_or_else(|| exit(325)).close();
    checked(close(back), 90);
    let (next, replacement) = s
        .start(&mut slot, budget, 20, false)
        .unwrap_or_else(|| exit(326));
    if next <= first
        || replacement.client == server.client
        || object_query(server.client) != Err(Error::Stale.into())
    {
        exit(327)
    }
    replacement.ping(next, 1, 42);
    checked(stop(replacement.process), 91);
    if checked(wait(replacement.thread), 92) != [STOPPED, 0, 0, 0] {
        exit(328)
    }
    slot.retire(next).unwrap_or_else(|| exit(329)).close();
}
