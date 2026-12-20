//! Independent append-only event history. No production slot table,
//! attenuation helper or ancestor representation is used by the oracle.
use quartz_abi::{CapId, Kind, Rights as R};
use quartz_core::{cap::*, mem::*};

struct Empty;
impl<H: References> Invalidate<H> for Empty {
    fn mappings(&mut self, _: Branch, _: &mut H) {}
    fn transfers(&mut self, _: Branch) {}
    fn waits(&mut self, _: Branch) {}
}
const ALL: u8 = 15;
fn rights(bits: u8) -> R {
    [R::WAIT, R::SIGNAL, R::DERIVE, R::REVOKE]
        .into_iter()
        .enumerate()
        .filter(|(i, _)| bits & (1 << i) != 0)
        .fold(R::NONE, |a, (_, r)| a | r)
}
struct Record {
    parent: Option<usize>,
    object: usize,
    id: CapId,
    mask: u8,
    live: bool,
}
#[derive(Clone, Copy, Debug)]
enum Op {
    Root(usize, u8),
    Child(usize, u8),
    Close(usize),
    Revoke(usize),
}
fn descendant(log: &[Record], mut child: usize, parent: usize) -> bool {
    while let Some(p) = log[child].parent {
        if p == parent {
            return true;
        }
        child = p;
    }
    false
}
fn next(log: &[Record]) -> Option<CapId> {
    for slot in 0..4 {
        let mut count = 0;
        let mut used = false;
        for e in log.iter().filter(|e| e.id.slot() == slot) {
            used |= e.live;
            count += 1
        }
        if !used && count < 3 {
            return Some(CapId::new(slot, count + 1).unwrap());
        }
    }
    None
}
fn run(history: &[Op], mutant: bool) -> Result<(), usize> {
    let b = Budget::new(
        Cost {
            objects: 2,
            tables: 2,
            slots: 4,
            ..Cost::default()
        },
        Cost::default(),
    )
    .unwrap();
    let mut store = Slab::<_, 2>::new(Kind::Event);
    let objects = [store.insert(&b, ()).unwrap(), store.insert(&b, ()).unwrap()];
    let mut sys = CSpaces::<_, 1, 4, 3>::new(store);
    let mut log: Vec<Record> = vec![];
    for (step, &op) in history.iter().enumerate() {
        let issue = match op {
            Op::Root(o, m) => Some((None, o, m, true, sys.grant(0, &b, objects[o], rights(m)))),
            Op::Child(k, m) => {
                let i = k % log.len();
                let p = &log[i];
                let mut depth = 0;
                let mut ancestor = p.parent;
                while let Some(j) = ancestor {
                    depth += 1;
                    ancestor = log[j].parent;
                }
                let ok = p.live && p.mask & 4 != 0 && m & !p.mask == 0 && depth < 8;
                let requested = if mutant { m | 2 } else { m };
                Some((
                    Some(i),
                    p.object,
                    m,
                    ok,
                    sys.derive(0, &b, p.id, rights(requested), None),
                ))
            }
            Op::Close(k) => {
                let i = k % log.len();
                if sys.close(0, log[i].id).is_ok() != log[i].live {
                    return Err(step);
                }
                log[i].live = false;
                None
            }
            Op::Revoke(k) => {
                let i = k % log.len();
                let allowed = log[i].live && log[i].mask & 8 != 0;
                let actual = sys.revoke(0, log[i].id, &mut Empty);
                let mut n = 0;
                if allowed {
                    for j in 0..log.len() {
                        if log[j].live && descendant(&log, j, i) {
                            log[j].live = false;
                            n += 1;
                        }
                    }
                }
                if actual.ok() != allowed.then_some(n) {
                    return Err(step);
                }
                None
            }
        };
        if let Some((parent, object, mask, valid, result)) = issue {
            let expected = next(&log).filter(|_| valid);
            if result.ok() != expected {
                return Err(step);
            }
            if let Some(id) = expected {
                log.push(Record {
                    parent,
                    object,
                    id,
                    mask,
                    live: true,
                });
            }
        }
        if b.used().slots != log.iter().filter(|r| r.live).count() as u64 {
            return Err(step);
        }
        // Compare the entire handle domain including retired and never-issued IDs.
        for slot in 0..4 {
            for generation in 1..=3 {
                let id = CapId::new(slot, generation).unwrap();
                let expected = log
                    .iter()
                    .find(|r| r.live && r.id == id)
                    .map(|r| (objects[r.object], rights(r.mask)));
                let actual = sys
                    .lookup(0, id, Kind::Event, R::NONE)
                    .ok()
                    .map(|c| (c.object, c.rights));
                if actual != expected {
                    return Err(step);
                }
            }
        }
    }
    Ok(())
}
fn generate(mut seed: u64) -> Vec<Op> {
    let mut ops = vec![Op::Root(0, ALL)];
    for _ in 0..95 {
        seed = seed
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        let index = (seed >> 32) as usize;
        let mask = ((seed >> 16) & 15) as u8;
        ops.push(match (seed >> 24) & 7 {
            0 => Op::Root(index % 2, ALL),
            1 => Op::Root(index % 2, mask),
            2 | 3 => Op::Child(index, mask),
            4 => Op::Child(index, ALL),
            5 | 6 => Op::Close(index),
            _ => Op::Revoke(index),
        });
    }
    ops
}
pub fn campaign() {
    let first = std::env::var("ORION_TEST_SEED")
        .map(|s| s.parse().unwrap())
        .unwrap_or(1u64);
    for offset in 0..128 {
        let seed = first.wrapping_add(offset);
        let history = generate(seed);
        if let Err(step) = run(&history, false) {
            // Every prefix is checked, so this is the shortest failing prefix for seed.
            let dir =
                std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../out/evidence/QA-A1");
            std::fs::create_dir_all(&dir).unwrap();
            std::fs::write(
                dir.join(format!("seed-{seed}.txt")),
                format!(
                    "ORION_TEST_SEED={seed}\nsteps={}\n{:?}",
                    step + 1,
                    &history[..=step]
                ),
            )
            .unwrap();
            panic!("seed {seed} first failed at operation {step}")
        }
    }
}
pub fn mutation() {
    let h = [Op::Root(0, ALL), Op::Child(0, 1)];
    assert_eq!(run(&h, false), Ok(()));
    assert_eq!(run(&h, true), Err(1));
}
pub fn fixtures() {
    use Op::*;
    run(
        &[
            Root(0, ALL),
            Child(0, ALL),
            Child(1, 1),
            Close(1),
            Root(1, ALL),
            Revoke(0),
            Close(2),
        ],
        false,
    )
    .unwrap();
    let mut exhaust = vec![];
    for i in 0..12 {
        exhaust.extend([Root(0, ALL), Close(i)])
    }
    exhaust.push(Root(1, ALL));
    run(&exhaust, false).unwrap();
}
