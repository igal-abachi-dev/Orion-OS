use stardust_ipc::*;
use std::sync::atomic::{AtomicU64, Ordering::SeqCst};

fn memory() -> Vec<AtomicU64> {
    (0..WORDS).map(|_| AtomicU64::new(0)).collect()
}
#[test]
fn ipc_c2_saturation_wrap_and_credits() {
    let mem = memory();
    let start = u64::MAX - 31;
    mem[0].store(start, SeqCst);
    mem[8].store(start, SeqCst);
    let mut tx = Producer::new(&mem, start).unwrap();
    let mut rx = Consumer::new(&mem, start).unwrap();
    let mut bytes = [0; MAX];
    for n in [1, 64, 511, 1500] {
        assert!(rx.arm().unwrap());
        for i in 0..64 {
            bytes[..n].fill(i);
            assert_eq!(tx.publish(&[&bytes[..n]]), Ok(i == 0));
        }
        assert_eq!(tx.publish(&[b"x"]), Err(Fault::Full));
        assert!(tx.arm(64).unwrap());
        for i in 0..64 {
            let pkt = rx.receive().unwrap();
            assert_eq!(pkt.payload(), &[i; MAX][..n]);
            assert_eq!(pkt.notify, i == 63);
        }
        assert_eq!(rx.receive().err(), Some(Fault::Empty));
    }
}
#[test]
fn ipc_c2_single_snapshot_and_bad_descriptors() {
    let mem = memory();
    let mut tx = Producer::new(&mem, 0).unwrap();
    let mut rx = Consumer::new(&mem, 0).unwrap();
    assert_eq!(tx.publish(&[b"valid", &[0; MAX + 1]]), Err(Fault::Invalid));
    assert_eq!(rx.receive().err(), Some(Fault::Empty));
    tx.publish(&[b"safe", b"next"]).unwrap();
    let packet = rx.receive().unwrap();
    for x in &mem[16..16 + STRIDE] {
        x.store(u64::MAX, SeqCst);
    }
    assert_eq!(packet.payload(), b"safe");
    mem[16 + STRIDE + 1].store(u64::MAX, SeqCst);
    assert_eq!(rx.receive().err(), Some(Fault::Corrupt));
    mem[16 + STRIDE + 1].store(4, SeqCst);
    mem[16 + STRIDE].store(0, SeqCst);
    assert_eq!(rx.receive().err(), Some(Fault::Corrupt));
}
#[test]
fn ipc_c2_hostile_indices_and_undo_arm() {
    let mem = memory();
    let mut tx = Producer::new(&mem, 0).unwrap();
    let mut rx = Consumer::new(&mem, 0).unwrap();
    assert!(Producer::new(&mem[..WORDS - 1], 0).is_err());
    assert!(Consumer::new(&mem[..3], 0).is_err());
    for bad in [65, 1 << 32, u64::MAX] {
        mem[0].store(bad, SeqCst);
        assert_eq!(rx.arm(), Err(Fault::Corrupt));
        assert_eq!(rx.receive().err(), Some(Fault::Corrupt));
    }
    mem[0].store(0, SeqCst);
    mem[8].store(1, SeqCst);
    assert_eq!(tx.arm(1), Err(Fault::Corrupt));
    assert_eq!(tx.publish(&[b"x"]), Err(Fault::Corrupt));
    mem[8].store(0, SeqCst);
    assert!(!tx.publish(&[b"x"]).unwrap());
    assert!(!rx.arm().unwrap());
    assert!(!rx.receive().unwrap().notify);
}

// Interleave each ordered arm/recheck/sleep with publish/test/signal.
// The writer may disappear at any boundary including after stealing the
// armed bit. The last SIGNAL capability going away is itself observable.
#[test]
fn ipc_c2_model_no_stranded_waiter() {
    #[derive(Default, Clone, Copy)]
    struct State {
        reader: u8,
        writer: u8,
        armed: bool,
        ready: bool,
        ring: bool,
        event: bool,
        gone: bool,
        seen: bool,
    }
    fn visit(s: State) -> usize {
        let mut count = 0;
        if s.reader < 3 {
            let mut n = s;
            n.reader += 1;
            match s.reader {
                0 => n.armed = true,
                1 if s.ready => {
                    n.seen = true;
                    n.armed = false;
                }
                1 => (),
                _ => n.seen = s.seen || s.event || s.gone,
            }
            count += visit(n);
        }
        if !s.gone && s.writer < 3 {
            count += visit(State { gone: true, ..s });
            let mut n = s;
            n.writer += 1;
            match s.writer {
                0 => n.ready = true,
                1 => {
                    n.ring = s.armed;
                    n.armed = false;
                }
                _ => n.event = s.ring,
            }
            count += visit(n);
        }
        if count == 0 {
            assert!(s.seen || s.event || s.gone);
            return 1;
        }
        count
    }
    // 20 complete shuffles, plus 4, 10 and 20 with writer death.
    assert_eq!(visit(State::default()), 20 + 4 + 10 + 20);
}

#[test]
fn ipc_c2_batches_signal_only_armed_peers() {
    for (batch, length) in [(1, 64), (64, 1500)] {
        let mem = memory();
        let mut tx = Producer::new(&mem, 0).unwrap();
        let mut rx = Consumer::new(&mem, 0).unwrap();
        let src = [0x55; MAX];
        let packets = [&src[..length]; 64];
        for round in 0..16 {
            assert!(rx.arm().unwrap());
            assert!(tx.publish(&packets[..batch]).unwrap());
            if batch == 64 {
                assert!(tx.arm(64).unwrap());
            }
            for (j, expected) in packets[..batch].iter().enumerate() {
                let p = rx.receive().unwrap();
                assert_eq!(p.sequence, (round * batch + j) as u64);
                assert_eq!(p.payload(), *expected);
                assert_eq!(p.notify, batch == 64 && j == 63);
            }
        }
    }
}

#[test]
fn ipc_c2_one_notification_at_requested_capacity() {
    for needed in 1..=64 {
        let mem = memory();
        let mut tx = Producer::new(&mem, 0).unwrap();
        let mut rx = Consumer::new(&mem, 0).unwrap();
        tx.publish(&[b"x".as_slice(); 64]).unwrap();
        assert!(tx.arm(needed).unwrap());
        for freed in 1..=64 {
            assert_eq!(rx.receive().unwrap().notify, freed == needed);
        }
    }
}
