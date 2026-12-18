extern crate std;
use super::*;
use std::collections::BTreeMap as Map;

/// A disk that remembers writes since the last flush, so a test can pretend
/// the power failed and any subset of them was lost.
#[derive(Clone)]
struct Ram {
    data: Vec<u8>,
    pending: Vec<(u64, Vec<u8>)>,
    /// Snapshot of (durable, pending) taken after this many more writes.
    fuse: Option<u32>,
    crash: Option<(Vec<u8>, Vec<(u64, Vec<u8>)>)>,
}
impl Ram {
    fn new(blocks: usize) -> Ram {
        Ram { data: vec![0x5A; blocks * BLOCK], pending: vec![], fuse: None, crash: None }
    }
    fn apply(d: &mut [u8], b: u64, w: &[u8]) {
        d[b as usize * BLOCK..b as usize * BLOCK + w.len()].copy_from_slice(w);
    }
    fn tick(&mut self) {
        if let Some(f) = &mut self.fuse {
            if *f == 0 {
                self.crash = Some((self.data.clone(), self.pending.clone()));
                self.fuse = None;
            } else {
                *f -= 1;
            }
        }
    }
}
impl Disk for Ram {
    fn blocks(&self) -> u64 {
        (self.data.len() / BLOCK) as u64
    }
    fn read(&mut self, b: u64, buf: &mut [u8]) -> Result<()> {
        let mut v = self.data[b as usize * BLOCK..b as usize * BLOCK + buf.len()].to_vec();
        for (pb, w) in &self.pending {
            for (i, c) in w.chunks(BLOCK).enumerate() {
                let at = pb + i as u64;
                if at >= b && at < b + (buf.len() / BLOCK) as u64 {
                    v[(at - b) as usize * BLOCK..][..BLOCK].copy_from_slice(c);
                }
            }
        }
        buf.copy_from_slice(&v);
        Ok(())
    }
    fn write(&mut self, b: u64, buf: &[u8]) -> Result<()> {
        self.tick();
        self.pending.push((b, buf.to_vec()));
        Ok(())
    }
    fn flush(&mut self) -> Result<()> {
        self.tick();
        for (b, w) in core::mem::take(&mut self.pending) {
            Ram::apply(&mut self.data, b, &w);
        }
        Ok(())
    }
}

struct Rng(u64);
impl Rng {
    fn n(&mut self, max: u64) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0 % max
    }
}

type Model = Map<String, Option<Vec<u8>>>; // None = directory

fn dump<D: Disk>(fs: &mut Fs<D>) -> Model {
    let mut m = Map::new();
    let mut todo = vec![String::new()];
    while let Some(d) = todo.pop() {
        for (n, s) in fs.list(&d).unwrap() {
            let p = std::format!("{d}/{n}");
            if s.kind == Kind::Dir {
                todo.push(p.clone());
                m.insert(p, None);
            } else {
                let mut b = vec![0; s.size as usize];
                assert_eq!(fs.read(&p, 0, &mut b).unwrap(), b.len());
                m.insert(p, Some(b));
            }
        }
    }
    m
}

fn parent_ok(m: &Model, p: &str) -> bool {
    let d = &p[..p.rfind('/').unwrap()];
    d.is_empty() || m.get(d) == Some(&None)
}

/// Apply one random operation to both and compare the outcome.
fn step<D: Disk>(fs: &mut Fs<D>, m: &mut Model, r: &mut Rng) {
    let name = |r: &mut Rng| {
        let mut p = String::new();
        for _ in 0..1 + r.n(3) {
            p.push_str(&std::format!("/{}", ["a", "b", "c", "dd"][r.n(4) as usize]));
        }
        p
    };
    let p = name(r);
    match r.n(10) {
        0..=4 => {
            let off = if r.n(3) == 0 { r.n(40_000) } else { r.n(1_500_000) * (r.n(8) == 0) as u64 };
            let data: Vec<u8> = (0..r.n(12_000)).map(|_| r.n(256) as u8).collect();
            let cut = r.n(3) == 0;
            let ok = parent_ok(m, &p) && m.get(&p) != Some(&None);
            assert_eq!(fs.write(&p, off, &data, cut, 1).is_ok(), ok, "write {p}");
            if ok {
                let f = m.entry(p).or_insert(Some(vec![])).as_mut().unwrap();
                if cut {
                    f.clear();
                }
                let end = off as usize + data.len();
                if f.len() < end {
                    f.resize(end, 0);
                }
                f[off as usize..end].copy_from_slice(&data);
            }
        }
        5 | 6 => {
            let ok = parent_ok(m, &p) && !m.contains_key(&p);
            assert_eq!(fs.mkdir(&p, 1).is_ok(), ok, "mkdir {p}");
            if ok {
                m.insert(p, None);
            }
        }
        7 => {
            let ok = m.contains_key(&p);
            assert_eq!(fs.remove(&p, 1).is_ok(), ok, "remove {p}");
            m.retain(|k, _| *k != p && !k.starts_with(&std::format!("{p}/")));
        }
        _ => {
            let q = name(r);
            let ok = m.contains_key(&p)
                && parent_ok(m, &q)
                && (p == q || !std::format!("{q}/").starts_with(&std::format!("{p}/")))
                && (p == q || m.get(&q).is_none_or(|t| t.is_some() && m[&p].is_some()));
            assert_eq!(fs.rename(&p, &q, 1).is_ok(), ok, "rename {p} {q}");
            if ok && p != q {
                let moved: Vec<_> = m.keys().filter(|k| **k == p || k.starts_with(&std::format!("{p}/"))).cloned().collect();
                for k in moved {
                    let v = m.remove(&k).unwrap();
                    m.insert(std::format!("{q}{}", &k[p.len()..]), v);
                }
            }
        }
    }
}

#[test]
fn checksum_known_answers() {
    assert_eq!(checksum(b""), 0xEF46_DB37_51D8_E999);
    assert_eq!(checksum(b"abc"), 0x44BC_2CF5_AD77_0999);
    assert_eq!(checksum(b"Nobody inspects the spammish repetition"), 0xFBCE_A83C_8A37_8BF1);
}

#[test]
fn behaves_like_a_map_of_files() {
    let mut r = Rng(42);
    let mut fs = Fs::format(Ram::new(8192), "test", 0).unwrap();
    let (empty, mut m) = (fs.free_blocks(), Model::new());
    for i in 0..1500 {
        step(&mut fs, &mut m, &mut r);
        if i % 97 == 0 {
            fs.commit().unwrap();
            let free = fs.free_blocks();
            fs = Fs::mount(fs.into_disk()).unwrap();
            assert_eq!(fs.free_blocks(), free, "space accounting survives a remount");
            assert!(dump(&mut fs) == m);
        }
    }
    assert!(dump(&mut fs) == m);
    for p in m.keys().filter(|k| k.matches('/').count() == 1) {
        fs.remove(p, 1).unwrap();
    }
    fs.commit().unwrap();
    assert!(fs.free_blocks() + 4 >= empty, "everything is freed: {} of {empty}", fs.free_blocks());
}

#[test]
fn survives_power_loss_at_any_point() {
    let mut r = Rng(7);
    let (mut old, mut new) = (0, 0);
    for round in 0..1500 {
        let mut fs = Fs::format(Ram::new(4096), "crash", 0).unwrap();
        let mut m = Model::new();
        (0..20).for_each(|_| step(&mut fs, &mut m, &mut r));
        fs.commit().unwrap();
        let before = m.clone();
        (0..1 + r.n(10)).for_each(|_| step(&mut fs, &mut m, &mut r));
        fs.dev.fuse = Some(r.n(6) as u32);
        fs.commit().unwrap();
        let Some((mut disk, pending)) = fs.dev.crash.take() else { continue };
        // Unflushed writes may reach the disk in any combination, even torn.
        for (b, w) in &pending {
            for (i, c) in w.chunks(BLOCK).enumerate() {
                match r.n(3) {
                    0 => Ram::apply(&mut disk, b + i as u64, c),
                    1 => Ram::apply(&mut disk, b + i as u64, &c[..r.n(BLOCK as u64) as usize]),
                    _ => {}
                }
            }
        }
        let dev = Ram { data: disk, pending: vec![], fuse: None, crash: None };
        let mut fs = Fs::mount(dev).unwrap_or_else(|e| panic!("round {round}: {e:?}"));
        let now = dump(&mut fs);
        assert!(now == before || now == m, "round {round}: neither the old nor the new state");
        if now == before { old += 1 } else { new += 1 }
    }
    assert!(old > 100 && new > 50, "both outcomes were exercised: {old} / {new}");
}

#[test]
fn damage_is_detected() {
    let mut fs = Fs::format(Ram::new(1024), "bits", 0).unwrap();
    let data: Vec<u8> = (0..50_000).map(|i| (i * 31) as u8).collect();
    fs.write("/file", 0, &data, true, 0).unwrap();
    fs.commit().unwrap();
    let clean = fs.into_disk();
    let mut hit = 0;
    for b in 2..60 {
        let mut d = clean.clone();
        d.data[b * BLOCK + 100] ^= 4;
        let bad = match Fs::mount(d) {
            Err(Error::Corrupt) => true,
            Err(e) => panic!("{e:?}"),
            Ok(mut fs) => {
                let mut buf = vec![0; data.len()];
                match fs.read("/file", 0, &mut buf) {
                    Ok(_) => {
                        assert_eq!(buf, data, "silently wrong data");
                        false
                    }
                    Err(e) => e == Error::Corrupt,
                }
            }
        };
        hit += bad as u32;
    }
    assert!(hit >= 13, "{hit} blocks detected");
}

#[test]
fn paths_cannot_escape_and_full_disks_stay_consistent() {
    let mut fs = Fs::format(Ram::new(200), "tiny", 0).unwrap();
    for p in ["/../x", "/a/./b", "/a\nb"] {
        assert_eq!(fs.write(p, 0, b"x", true, 0), Err(Error::BadName));
    }
    let mut n = 0;
    while fs.write(&std::format!("/f{n}"), 0, &[n as u8; 30_000], true, 0).is_ok() {
        n += 1;
    }
    assert!(n > 10);
    fs.commit().unwrap();
    let mut fs = Fs::mount(fs.into_disk()).unwrap();
    for i in 0..n {
        let mut b = vec![0; 30_000];
        fs.read(&std::format!("/f{i}"), 0, &mut b).unwrap();
        assert!(b.iter().all(|x| *x == i as u8));
        fs.remove(&std::format!("/f{i}"), 0).unwrap();
    }
    assert!(fs.write("/again", 0, &[1; 100_000], true, 0).is_ok());
}
