//! Shared driver scaffolding. A driver process receives only what its device
//! needs: the BAR, one interrupt, the right to translate its own buffers for
//! DMA, and a registry capability that can publish exactly one name.
#![no_std]
#![forbid(unsafe_code)]
extern crate alloc;

use alloc::{collections::BTreeMap, rc::Rc, string::String, vec, vec::Vec};
use ostd::{Error, Event, Irq, Mapping, Mem, Notif, Resource, Result, Server, env, println, time};
use proto::{
    blk,
    reg::{Registry, class_of},
};

/// Memory a device can reach: contiguous, with its physical address known.
pub struct Dma {
    pub m: Mapping,
    pub pa: u64,
    _mem: Mem,
}
impl Dma {
    pub fn new(hw: &Resource, len: usize) -> Dma {
        let mem = Mem::contiguous(len as u64).expect("DMA memory");
        Dma { pa: hw.paddr(&mem, 0).expect("DMA address"), m: mem.map().expect("mapping DMA memory"), _mem: mem }
    }
}

/// The hardware half of what devmgr gives to a PCI driver.
pub struct Device {
    pub regs: Mapping,
    pub irq: Irq,
    pub dma: Rc<Resource>,
}
/// The service half: where to publish, and how to report readiness.
pub struct Service {
    pub reg: Registry,
    dma: Rc<Resource>,
    ready: Notif,
}
impl Device {
    pub fn take() -> (Device, Service) {
        let dma = Rc::new(env::resource("dma").expect("DMA right"));
        let ready = Notif(env::take("ready").expect("ready signal"));
        (
            Device {
                regs: Mem(env::take("bar").expect("BAR")).map().expect("mapping the BAR"),
                irq: Irq(env::take("irq").expect("interrupt")),
                dma: dma.clone(),
            },
            Service { reg: Registry::get(), dma, ready },
        )
    }
}
impl Service {
    /// Tell devmgr that this driver has finished looking for hardware.
    pub fn ready(&self) {
        self.ready.signal(env::arg("bit").and_then(|b| b.parse().ok()).map_or(0, |b: u32| 1 << b));
    }
    pub fn unit(&self) -> &'static str {
        env::arg("unit").unwrap_or("0")
    }
}

/// Poll a condition until it holds or `ms` milliseconds pass.
pub fn wait_until(ms: u64, mut f: impl FnMut() -> bool) -> bool {
    let end = time::after(ms * time::MS);
    while !f() {
        if time::now() > end {
            return false;
        }
        time::sleep(50_000);
    }
    true
}

/// What a disk driver implements; `serve` does the rest.
pub trait BlockDevice {
    fn info(&self) -> blk::Info;
    /// Transfer between the disk and the given physical pages, starting
    /// `offset` bytes into the first. At most `max_sectors` per call.
    fn transfer(&mut self, write: bool, lba: u64, sectors: u32, pages: &[u64], offset: usize) -> Result<()>;
    fn max_sectors(&self) -> u32;
    fn flush(&mut self) -> Result<()>;
}

/// Serve the block protocol for every `(name, device)` pair, forever. The
/// registry class tells which device a client opened.
pub fn serve<D: BlockDevice>(mut devs: Vec<(String, D)>, hw: &Service) -> ! {
    let mut srv = Server::new().expect("endpoint");
    for (i, (name, d)) in devs.iter().enumerate() {
        let info = d.info();
        println!("{name}: {} ({} MiB)", info.model, info.sectors >> 11);
        hw.reg.publish(name, i as u16, srv.client(0).expect("client")).expect("publish");
    }
    hw.ready();
    // Per client: the shared buffer, kept alive by `Mem`, and its pages.
    let mut bufs: BTreeMap<u64, (Mem, Vec<u64>)> = BTreeMap::new();
    loop {
        match srv.next(time::FOREVER) {
            Event::Request(mut r) => {
                let Some((name, dev)) = devs.get_mut(class_of(r.badge) as usize) else { continue };
                match r.decode::<blk::Req>() {
                    Ok(blk::Req::Info) => r.reply.ok(&dev.info()),
                    Ok(blk::Req::Attach) => {
                        let pages = r.take_mem().and_then(|m| {
                            let n = m.size() / abi::PAGE;
                            let p: Result<Vec<u64>> = (0..n).map(|i| hw.dma.paddr(&m, i * abi::PAGE)).collect();
                            p.map(|p| (m, p))
                        });
                        let badge = r.badge;
                        r.reply.result(pages.map(|p| drop(bufs.insert(badge, p))));
                    }
                    Ok(blk::Req::Io { write, lba, sectors, offset }) => {
                        let done = match bufs.get(&r.badge) {
                            Some((_, pages)) => io(dev, write, lba, sectors, offset as usize, pages),
                            None => Err(Error::BadArg),
                        };
                        if let Err(e) = done {
                            let what = if write { "write" } else { "read" };
                            println!("{name}: {what} of {sectors} sectors at {lba} failed: {e:?}");
                        }
                        r.reply.result(done)
                    }
                    Ok(blk::Req::Flush) => r.reply.result(dev.flush()),
                    Err(e) => r.reply.err(e),
                }
            }
            Event::Closed(b) => drop(bufs.remove(&b)),
            _ => {}
        }
    }
}

fn io<D: BlockDevice>(dev: &mut D, write: bool, mut lba: u64, mut n: u32, mut off: usize, pages: &[u64]) -> Result<()> {
    let end = off.checked_add(n as usize * 512).ok_or(Error::BadArg)?;
    let past = lba.checked_add(n as u64).is_none_or(|e| e > dev.info().sectors);
    if n == 0 || off % 512 != 0 || end > pages.len() * 4096 || past {
        return Err(Error::BadArg);
    }
    while n > 0 {
        let now = n.min(dev.max_sectors());
        dev.transfer(write, lba, now, &pages[off / 4096..], off % 4096)?;
        (lba, n, off) = (lba + now as u64, n - now, off + now as usize * 512);
    }
    Ok(())
}

/// Read an ASCII field padded with spaces, as disks like to report.
pub fn ascii(b: &[u8]) -> String {
    String::from_utf8_lossy(b).trim_matches([' ', '\0']).into()
}

pub fn read_vec(m: &Mapping, off: usize, n: usize) -> Vec<u8> {
    let mut v = vec![0; n];
    m.read(off, &mut v);
    v
}
