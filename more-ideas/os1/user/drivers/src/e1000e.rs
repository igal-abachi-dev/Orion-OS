//! Intel gigabit Ethernet: the 82574L (QEMU's `e1000e`) and the I217/I218/I219
//! controllers built into most Intel laptops and desktops with a wired port.
#![no_std]
#![no_main]
#![deny(unsafe_code)]
extern crate alloc;

use drivers::{Device, Dma, wait_until};
use ostd::{Event, Mapping, Notif, Server, println, time};
use proto::nic::{self, RX, SLOT, TX};

ostd::entry!(main);

const N: usize = 128;
const RX_BUF: usize = 0x1000;
const TX_RING: usize = RX_BUF + N * SLOT;
const TX_BUF: usize = TX_RING + 0x1000;
const DMA: usize = TX_BUF + N * SLOT;

const IRQ: u64 = 1;
const KICK: u64 = 2;

struct Nic {
    hw: Device,
    d: Dma,
    rx: usize,
    tx: usize,
    done: usize,
}

impl Nic {
    fn start(hw: Device) -> Nic {
        let r = &hw.regs;
        r.w32(0xD8, !0); // mask interrupts
        r.w32(0x100, 0); // receiver and transmitter off
        r.w32(0x400, 1 << 3);
        r.r32(8);
        time::sleep(10 * time::MS);
        r.w32(0, r.r32(0) | 1 << 26); // reset
        time::sleep(20 * time::MS);
        wait_until(100, || r.r32(0) & 1 << 26 == 0);
        r.w32(0xD8, !0);
        r.r32(0xC0);
        r.w32(0, r.r32(0) & !(1 << 31 | 1 << 3) | 1 << 6 | 1 << 5); // link up, auto speed
        (0..128).for_each(|i| r.w32(0x5200 + i * 4, 0));

        let d = Dma::new(&hw.dma, DMA);
        for i in 0..N {
            d.m.w64(i * 16, d.pa + (RX_BUF + i * SLOT) as u64);
        }
        for (reg, v) in [
            (0x2800, d.pa as u32),
            (0x2804, (d.pa >> 32) as u32),
            (0x2808, (N * 16) as u32),
            (0x2810, 0),
            (0x2818, N as u32 - 1),
            (0x3800, (d.pa + TX_RING as u64) as u32),
            (0x3804, ((d.pa + TX_RING as u64) >> 32) as u32),
            (0x3808, (N * 16) as u32),
            (0x3810, 0),
            (0x3818, 0),
            (0x410, 0x0060_2006),
            (0x400, 1 << 1 | 1 << 3 | 15 << 4 | 64 << 12 | 1 << 24), // TCTL: on, pad
            (0x100, 1 << 1 | 1 << 15 | 1 << 26),                     // RCTL: on, broadcast, strip CRC
        ] {
            r.w32(reg, v);
        }
        Nic { hw, d, rx: 0, tx: 0, done: 0 }
    }

    fn mac(&self) -> [u8; 6] {
        let (lo, hi) = (self.hw.regs.r32(0x5400).to_le_bytes(), self.hw.regs.r32(0x5404).to_le_bytes());
        [lo[0], lo[1], lo[2], lo[3], hi[0], hi[1]]
    }

    /// Move received frames to the client; true if there were any.
    fn receive(&mut self, ring: &Mapping) -> bool {
        let mut buf = [0; SLOT];
        let mut any = false;
        while self.d.m.r8(self.rx * 16 + 12) & 1 != 0 && !RX.is_full(ring) {
            let at = self.rx * 16;
            let len = (self.d.m.r16(at + 8) as usize).min(SLOT - 4);
            if self.d.m.r8(at + 13) == 0 {
                self.d.m.read(RX_BUF + self.rx * SLOT, &mut buf[..len]);
                RX.push(ring, &buf[..len]);
                any = true;
            }
            self.d.m.w64(at + 8, 0);
            self.hw.regs.w32(0x2818, self.rx as u32);
            self.rx = (self.rx + 1) % N;
        }
        any
    }

    fn transmit(&mut self, ring: &Mapping) {
        while self.done != self.tx && self.d.m.r8(TX_RING + self.done * 16 + 12) & 1 != 0 {
            self.done = (self.done + 1) % N;
        }
        let mut buf = [0; SLOT];
        let mut queued = false;
        while (self.tx + 1) % N != self.done {
            let Some(len) = TX.pop(ring, &mut buf) else { break };
            let at = TX_RING + self.tx * 16;
            self.d.m.write(TX_BUF + self.tx * SLOT, &buf[..len]);
            self.d.m.w64(at, self.d.pa + (TX_BUF + self.tx * SLOT) as u64);
            self.d.m.w64(at + 8, len as u64 | 0x0B << 24); // end of packet, insert CRC, report
            self.tx = (self.tx + 1) % N;
            queued = true;
        }
        if queued {
            self.hw.regs.w32(0x3818, self.tx as u32);
        }
    }
}

fn main() {
    let (hw, svc) = Device::take();
    let mut n = Nic::start(hw);
    let mut srv = Server::new().expect("endpoint");
    n.hw.irq.bind(&srv.notif, IRQ).expect("irq");
    let m = n.mac();
    println!("MAC {:02x}:{:02x}:{:02x}:{:02x}:{:02x}:{:02x}", m[0], m[1], m[2], m[3], m[4], m[5]);
    svc.reg.publish("nic", 0, srv.client(0).expect("client")).expect("publish");
    svc.ready();
    n.hw.regs.w32(0xD0, 1 << 7 | 1 << 4 | 1 << 2 | 1); // receive, low, link, transmit done
    let mut client: Option<(u64, Mapping, Notif)> = None;
    loop {
        // While the client's ring is full, look again soon instead of relying
        // on another interrupt.
        let busy = client.as_ref().is_some_and(|c| RX.is_full(&c.1));
        match srv.next(if busy { time::after(time::MS) } else { time::FOREVER }) {
            Event::Request(mut r) => match r.decode::<nic::Req>() {
                Ok(nic::Req::Info) => r.reply.ok(&nic::Info { mac: m, link: n.hw.regs.r32(8) & 2 != 0 }),
                Ok(nic::Req::Attach) => {
                    let got = r.take_mem().and_then(|m| Ok((m.map()?, r.take_notif()?)));
                    match (got, srv.notif.sender()) {
                        (Ok((map, wake)), Ok(kick)) if map.len() >= nic::MEM_SIZE => {
                            client = Some((r.badge, map, wake));
                            // The kick arrives as any bit other than IRQ.
                            r.reply.ok_with(&KICK, alloc::vec![kick]);
                        }
                        _ => r.reply.err(ostd::Error::BadArg),
                    }
                }
                Err(e) => r.reply.err(e),
            },
            Event::Closed(b) if client.as_ref().is_some_and(|c| c.0 == b) => client = None,
            Event::Notify(bits) if bits & IRQ != 0 => {
                n.hw.regs.r32(0xC0); // reading clears the cause
            }
            _ => {}
        }
        if let Some((_, ring, wake)) = &client {
            n.transmit(ring);
            if n.receive(ring) {
                wake.signal(1);
            }
        }
    }
}
