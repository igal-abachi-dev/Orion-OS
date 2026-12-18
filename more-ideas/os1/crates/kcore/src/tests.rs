//! Host-side tests: the real kernel core on a pretend machine.
extern crate std;
use crate::*;
use abi::{Error, IpcBuf, PAGE, event, nr, prot, rights};
use std::collections::BTreeMap;
use std::{vec, vec::Vec};

const RAM: usize = 16 << 20;

struct Mock {
    ram: Vec<u8>,
    now: u64,
    timer: u64,
    spaces: BTreeMap<u32, BTreeMap<u64, (u64, Prot)>>,
    next: u32,
    active: u32,
    masked: Vec<(u32, bool)>,
}
impl Hal for Mock {
    type Space = u32;
    fn space_new(&mut self, _: &mut Frames) -> Result<u32> {
        self.next += 1;
        self.spaces.insert(self.next, BTreeMap::new());
        Ok(self.next)
    }
    fn space_free(&mut self, _: &mut Frames, s: u32) {
        self.spaces.remove(&s);
    }
    fn space_activate(&mut self, s: &u32) {
        self.active = *s;
    }
    fn map(&mut self, _: &mut Frames, s: &mut u32, va: u64, pa: u64, p: Prot) -> Result<()> {
        assert!(self.spaces.get_mut(s).unwrap().insert(va, (pa, p)).is_none());
        Ok(())
    }
    fn unmap(&mut self, s: &mut u32, va: u64) {
        assert!(self.spaces.get_mut(s).unwrap().remove(&va).is_some());
    }
    fn translate(&self, s: &u32, va: u64) -> Option<(u64, Prot)> {
        self.spaces[s].get(&va).copied()
    }
    fn phys_read(&self, pa: u64, b: &mut [u8]) {
        b.copy_from_slice(&self.ram[pa as usize..pa as usize + b.len()]);
    }
    fn phys_write(&mut self, pa: u64, b: &[u8]) {
        self.ram[pa as usize..pa as usize + b.len()].copy_from_slice(b);
    }
    fn phys_copy(&mut self, d: u64, s: u64, n: usize) {
        self.ram.copy_within(s as usize..s as usize + n, d as usize);
    }
    fn phys_zero(&mut self, pa: u64, n: usize) {
        self.ram[pa as usize..pa as usize + n].fill(0);
    }
    fn now(&self) -> u64 {
        self.now
    }
    fn unix_base_ns(&self) -> u64 {
        0
    }
    fn set_timer(&mut self, d: u64) {
        self.timer = d;
    }
    fn irq_setup(&mut self, l: u32, flags: u64, _: u8) -> Result<(u32, bool)> {
        Ok((l, flags & abi::irqflag::LEVEL != 0))
    }
    fn irq_mask(&mut self, g: u32, m: bool) {
        self.masked.push((g, m));
    }
    fn msi_message(&self, v: u8) -> (u32, u32) {
        (0xFEE0_0000, v as u32)
    }
    fn port_in(&mut self, _: u16, _: u8) -> u32 {
        7
    }
    fn port_out(&mut self, _: u16, _: u8, _: u32) {}
    fn log(&mut self, _: &[u8]) {}
    fn klog_read(&self, _: &mut Vec<u8>) {}
    fn random(&mut self, b: &mut [u8]) {
        b.fill(4);
    }
    fn power(&mut self, _: u64) {}
    fn idle_frame(&self) -> Frame {
        Frame { cs: KERNEL_CS, ..Default::default() }
    }
}

/// A machine whose "user programs" are the test body itself.
struct Rig {
    k: Kernel<Mock>,
    f: Frame,
}
const DATA: u64 = 0x10_0000;

impl Rig {
    fn new() -> Rig {
        let mut fr = Frames::new(RAM as u64);
        fr.add_ram(0, RAM as u64, true);
        let m = Mock {
            ram: vec![0; RAM],
            now: 1,
            timer: 0,
            spaces: BTreeMap::new(),
            next: 0,
            active: 0,
            masked: vec![],
        };
        let mut k = Kernel::new(m, fr);
        k.spawn_root(0x40_0000, &[(DATA, &[], 0x8000, prot::R | prot::W)], &[], "").unwrap();
        let mut f = Frame::default();
        k.trap(&mut f, Event::Nothing);
        assert_eq!(f.rip, 0x40_0000);
        Rig { k, f }
    }
    /// Issue a system call from whichever thread is running.
    fn raw(&mut self, n: u64, a: &[u64]) {
        let g = |i: usize| a.get(i).copied().unwrap_or(0);
        let f = &mut self.f;
        (f.rax, f.rdi, f.rsi, f.rdx, f.r10, f.r8, f.r9) = (n, g(0), g(1), g(2), g(3), g(4), g(5));
        self.k.trap(&mut self.f, Event::Syscall);
    }
    fn res(&self) -> Result<u64> {
        if (self.f.rax as i64) < 0 { Err(Error::from_raw(self.f.rax as i64)) } else { Ok(self.f.rax) }
    }
    fn sys(&mut self, n: u64, a: &[u64]) -> Result<u64> {
        self.raw(n, a);
        self.res()
    }
    fn pa(&self, va: u64) -> usize {
        let m = &self.k.hal;
        m.spaces[&m.active][&(va & !0xFFF)].0 as usize + (va & 0xFFF) as usize
    }
    fn poke(&mut self, va: u64, b: &[u8]) {
        let p = self.pa(va);
        self.k.hal.ram[p..p + b.len()].copy_from_slice(b);
    }
    fn peek(&self, va: u64, n: usize) -> Vec<u8> {
        let p = self.pa(va);
        self.k.hal.ram[p..p + n].to_vec()
    }
    fn poke_ipc(&mut self, va: u64, b: IpcBuf) {
        let mut v = Vec::new();
        v.extend(b.tx_ptr.to_le_bytes());
        v.extend(b.rx_ptr.to_le_bytes());
        for d in [b.tx_len, b.rx_cap, b.tx_n, b.reply_to, b.tx_h[0], b.tx_h[1], b.tx_h[2], b.tx_h[3]] {
            v.extend(d.to_le_bytes());
        }
        self.poke(va, &v);
    }
    fn out(&self, va: u64) -> IpcBuf {
        let b = self.peek(va + 48, 48);
        let d = |o: usize| u32::from_le_bytes(b[o..o + 4].try_into().unwrap());
        let q = |o: usize| u64::from_le_bytes(b[o..o + 8].try_into().unwrap());
        IpcBuf {
            kind: d(0),
            rx_len: d(4),
            rx_n: d(8),
            reply: d(12),
            badge: q(16),
            bits: q(24),
            rx_h: [d(32), d(36), d(40), d(44)],
            ..Default::default()
        }
    }
    /// Start a second process at equal priority with its own data pages.
    fn child(&mut self) -> u64 {
        let p = self.sys(nr::PROC_CREATE, &[DATA, 0, u64::MAX, 2]).unwrap();
        let m = self.sys(nr::MEM_CREATE, &[0x8000, 0]).unwrap();
        self.sys(nr::MEM_MAP, &[p, m, DATA, 0, 0, prot::R | prot::W]).unwrap();
        self.sys(nr::CLOSE, &[m]).unwrap();
        p
    }
    fn mint(&mut self, h: u64, r: u32, badge: u64) -> u64 {
        self.sys(nr::MINT, &[h, r as u64, badge]).unwrap()
    }
}

#[test]
fn rights_only_shrink() {
    let mut r = Rig::new();
    let m = r.sys(nr::MEM_CREATE, &[PAGE, 0]).unwrap();
    let ro = r.mint(m, rights::READ | rights::DUP, 0);
    assert!(r.sys(nr::MEM_MAP, &[0, ro, 0, 0, 0, prot::R]).is_ok());
    assert_eq!(r.sys(nr::MEM_MAP, &[0, ro, 0, 0, 0, prot::R | prot::W]), Err(Error::Denied));
    let back = r.mint(ro, rights::ALL, 0);
    assert_eq!(r.sys(nr::MEM_MAP, &[0, back, 0, 0, 0, prot::R | prot::W]), Err(Error::Denied));
    assert_eq!(r.sys(nr::MEM_MAP, &[0, m, 0, 0, 0, 7]), Err(Error::BadArg), "W^X");
}

#[test]
fn forged_and_stale_handles_fail() {
    let mut r = Rig::new();
    for h in [0, 999, 0xFFFF_FFFF, 1 << 40] {
        assert_eq!(r.sys(nr::SIGNAL, &[h, 1]), Err(Error::BadHandle));
    }
    let n = r.sys(nr::NOTIF_CREATE, &[]).unwrap();
    r.sys(nr::CLOSE, &[n]).unwrap();
    let n2 = r.sys(nr::NOTIF_CREATE, &[]).unwrap();
    assert_eq!(n & 0xFFFF, n2 & 0xFFFF, "slot is reused");
    assert_eq!(r.sys(nr::SIGNAL, &[n, 1]), Err(Error::BadHandle), "old handle must not alias");
    assert_eq!(r.sys(nr::MEM_SIZE, &[n2]), Err(Error::WrongKind));
}

#[test]
fn revoke_reaches_handles_and_mappings() {
    let mut r = Rig::new();
    let free = r.k.frames.available();
    let m = r.sys(nr::MEM_CREATE, &[PAGE, 0]).unwrap();
    let a = r.mint(m, rights::ALL, 0);
    let b = r.mint(a, rights::ALL, 0);
    let own = r.sys(nr::MEM_MAP, &[0, m, 0, 0, 0, prot::R]).unwrap();
    let shared = r.sys(nr::MEM_MAP, &[0, b, 0, 0, 0, prot::R]).unwrap();
    r.sys(nr::REVOKE, &[m]).unwrap();
    assert_eq!(r.sys(nr::MEM_SIZE, &[a]), Err(Error::BadHandle));
    assert_eq!(r.sys(nr::MEM_SIZE, &[b]), Err(Error::BadHandle));
    assert_eq!(r.sys(nr::MEM_UNMAP, &[shared]), Err(Error::NotFound), "derived mapping torn down");
    assert!(r.sys(nr::MEM_SIZE, &[m]).is_ok());
    r.sys(nr::MEM_UNMAP, &[own]).unwrap();
    let again = r.mint(m, rights::ALL, 0);
    assert!(r.sys(nr::MEM_SIZE, &[again]).is_ok(), "new children are fine");
    r.sys(nr::CLOSE, &[again]).unwrap();
    r.sys(nr::CLOSE, &[m]).unwrap();
    assert_eq!(r.k.frames.available(), free, "no page leaked");
}

/// Set up init as a client and a child as the server of one endpoint.
fn client_server(r: &mut Rig, badge: u64) -> (u64, u64, u64) {
    let p = r.child();
    let ep = r.sys(nr::EP_CREATE, &[]).unwrap();
    let cli = r.mint(ep, rights::SEND | rights::DUP | rights::GRANT, badge);
    let sh = r.sys(nr::PROC_GRANT, &[p, ep]).unwrap();
    r.sys(nr::THREAD_START, &[p, 0x50_0000, 0x60_0000, sh]).unwrap();
    (p, cli, sh)
}

#[test]
fn call_reply_moves_bytes_and_caps() {
    let mut r = Rig::new();
    let (_, cli, sh) = client_server(&mut r, 77);
    let gift = r.sys(nr::NOTIF_CREATE, &[]).unwrap();
    r.poke(DATA + 0x1FFE, b"pi");
    r.poke(DATA + 0x2000, b"ng");
    r.poke_ipc(
        DATA,
        IpcBuf {
            tx_ptr: DATA + 0x1FFE,
            tx_len: 4,
            rx_ptr: DATA + 0x3000,
            rx_cap: 16,
            tx_n: 1,
            tx_h: [gift as u32, 0, 0, 0],
            ..Default::default()
        },
    );
    r.raw(nr::CALL, &[cli, DATA, u64::MAX]);
    // The caller blocked, so the server runs now.
    assert_eq!((r.f.rip, r.f.rdi), (0x50_0000, sh));
    r.poke_ipc(DATA, IpcBuf { rx_ptr: DATA + 0x1000, rx_cap: 64, ..Default::default() });
    r.sys(nr::RECV, &[sh, 0, DATA, u64::MAX]).unwrap();
    let o = r.out(DATA);
    assert_eq!((o.kind, o.badge, o.rx_len, o.rx_n), (event::MESSAGE, 77, 4, 1));
    assert_eq!(r.peek(DATA + 0x1000, 4), b"ping", "copied across a page boundary");
    r.sys(nr::SIGNAL, &[o.rx_h[0] as u64, 1]).unwrap();
    r.poke(DATA + 0x1000, b"pong!");
    r.poke_ipc(
        DATA,
        IpcBuf {
            tx_ptr: DATA + 0x1000,
            tx_len: 5,
            reply_to: o.reply,
            rx_ptr: DATA + 0x1000,
            rx_cap: 64,
            ..Default::default()
        },
    );
    r.raw(nr::RECV, &[sh, 0, DATA, u64::MAX]);
    // Server blocked again; the client resumes with the answer.
    assert_eq!(r.f.rip, 0x40_0000);
    assert_eq!(r.res(), Ok(0));
    assert_eq!(r.out(DATA).rx_len, 5);
    assert_eq!(r.peek(DATA + 0x3000, 5), b"pong!");
    assert_eq!(r.sys(nr::SIGNAL, &[gift, 1]), Err(Error::BadHandle), "capability moved, not copied");
}

#[test]
fn server_death_unblocks_callers_and_client_death_is_reported() {
    let mut r = Rig::new();
    let (p, cli, sh) = client_server(&mut r, 5);
    r.poke_ipc(DATA, IpcBuf::default());
    r.raw(nr::CALL, &[cli, DATA, u64::MAX]);
    r.poke_ipc(DATA, IpcBuf::default());
    r.sys(nr::RECV, &[sh, 0, DATA, u64::MAX]).unwrap();
    r.raw(nr::EXIT, &[3]); // dies holding the reply capability
    assert_eq!(r.res(), Err(Error::PeerClosed));
    assert_eq!(r.sys(nr::PROC_STATUS, &[p]), Ok(0));
    assert_eq!(r.f.rdx, 3);
    assert_eq!(r.sys(nr::CALL, &[cli, DATA, u64::MAX]), Err(Error::PeerClosed));

    let (_, cli, sh) = client_server(&mut r, 9);
    r.raw(nr::WAIT, &[0, 0]); // bad handle: stays current
    r.k.hal.now += 10_000_000;
    r.k.trap(&mut r.f, Event::Timer); // server's turn
    assert_eq!(r.f.rdi, sh);
    r.poke_ipc(DATA, IpcBuf::default());
    r.raw(nr::RECV, &[sh, 0, DATA, u64::MAX]);
    assert_eq!(r.f.rip, 0x40_0000);
    r.raw(nr::CLOSE, &[cli]);
    r.k.hal.now += 10_000_000;
    r.k.trap(&mut r.f, Event::Timer);
    let o = r.out(DATA);
    assert_eq!((o.kind, o.badge), (event::CLOSED, 9));
}

#[test]
fn recv_merges_notifications_and_timeouts() {
    let mut r = Rig::new();
    let ep = r.sys(nr::EP_CREATE, &[]).unwrap();
    let n = r.sys(nr::NOTIF_CREATE, &[]).unwrap();
    r.poke_ipc(DATA, IpcBuf::default());
    assert_eq!(r.sys(nr::RECV, &[ep, n, DATA, 0]), Err(Error::TimedOut), "poll");
    r.sys(nr::SIGNAL, &[n, 0b101]).unwrap();
    r.sys(nr::RECV, &[ep, n, DATA, u64::MAX]).unwrap();
    assert_eq!((r.out(DATA).kind, r.out(DATA).bits), (event::NOTIFY, 0b101));
    r.raw(nr::WAIT, &[n, 5_000]);
    assert_eq!(r.f.cs, KERNEL_CS, "nothing to run: idle");
    assert_eq!(r.k.hal.timer, 5_000);
    r.k.hal.now = 5_000;
    r.k.trap(&mut r.f, Event::Timer);
    assert_eq!(r.res(), Err(Error::TimedOut));
}

#[test]
fn interrupts_become_notifications() {
    let mut r = Rig::new();
    let res = 1; // first handle given to init
    let irq = r.sys(nr::IRQ_CREATE, &[res, 4, abi::irqflag::LEVEL]).unwrap();
    let vector = r.f.rdx as u8;
    let n = r.sys(nr::NOTIF_CREATE, &[]).unwrap();
    r.sys(nr::IRQ_BIND, &[irq, n, 8]).unwrap();
    r.raw(nr::WAIT, &[n, u64::MAX]);
    r.k.trap(&mut r.f, Event::Irq(vector));
    assert_eq!((r.res(), r.f.rdx), (Ok(0), 8));
    assert_eq!(r.k.hal.masked.last(), Some(&(4, true)), "level line masked until acknowledged");
    r.sys(nr::IRQ_ACK, &[irq]).unwrap();
    assert_eq!(r.k.hal.masked.last(), Some(&(4, false)));
}

#[test]
fn device_memory_cannot_alias_ram() {
    let mut r = Rig::new();
    assert_eq!(r.sys(nr::MEM_PHYS, &[1, 0x20_0000, PAGE, 0]), Err(Error::Denied));
    assert!(r.sys(nr::MEM_PHYS, &[1, 0xF000_0000, PAGE, 2]).is_ok());
    let weak = r.mint(1, rights::RES_LOG, 0);
    assert_eq!(r.sys(nr::MEM_PHYS, &[weak, 0xF000_0000, PAGE, 2]), Err(Error::Denied));
}

#[test]
fn bad_pointers_and_quotas() {
    let mut r = Rig::new();
    assert_eq!(r.sys(nr::RANDOM, &[0xDEAD_0000, 8]), Err(Error::Fault));
    assert_eq!(r.sys(nr::RANDOM, &[abi::PHYSMAP, 8]), Err(Error::Fault));
    assert_eq!(r.sys(nr::RANDOM, &[abi::STARTUP_VA, 8]), Err(Error::Fault), "read-only page");
    let p = r.sys(nr::PROC_CREATE, &[DATA, 0, 4, 2]).unwrap();
    r.sys(nr::THREAD_START, &[p, 0x50_0000, 0x60_0000, 0]).unwrap();
    r.k.hal.now += 10_000_000;
    r.k.trap(&mut r.f, Event::Timer);
    assert_eq!(r.f.rip, 0x50_0000, "time slice expired");
    assert_eq!(r.sys(nr::MEM_CREATE, &[5 * PAGE, 0]), Err(Error::Quota));
    assert!(r.sys(nr::MEM_CREATE, &[4 * PAGE, 0]).is_ok());
}

#[test]
fn process_teardown_returns_everything() {
    let mut r = Rig::new();
    let (objs, pages) = (r.k.object_count(), r.k.frames.available());
    for _ in 0..50 {
        let (p, cli, _) = client_server(&mut r, 1);
        r.sys(nr::PROC_KILL, &[p]).unwrap();
        r.sys(nr::CLOSE, &[cli]).unwrap();
        r.sys(nr::CLOSE, &[p]).unwrap();
    }
    assert_eq!((r.k.object_count(), r.k.frames.available()), (objs, pages));
}

/// Throw random system calls at the kernel: it may refuse, never panic.
#[test]
fn fuzz_syscalls() {
    let mut seed = 0x9E37_79B9_7F4A_7C15u64;
    let mut rnd = move || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed
    };
    let mut ran = 0;
    for _ in 0..60 {
        let mut r = Rig::new();
        client_server(&mut r, 3);
        for _ in 0..3000 {
            let n = rnd() % 48;
            if n == nr::EXIT || n == nr::PROC_KILL {
                continue;
            }
            let mut arg = || match rnd() % 8 {
                0..=3 => rnd() % 24,
                4 => DATA + (rnd() % 8) * 0x400,
                5 => (rnd() % 40) * PAGE,
                6 => rnd(),
                _ => r.k.hal.now + rnd() % 1_000_000,
            };
            let a = [arg(), arg(), arg(), arg(), arg(), arg()];
            r.k.hal.now += 1000;
            r.raw(n, &a);
            ran += 1;
            if r.f.cs == KERNEL_CS {
                r.k.hal.now = r.k.hal.timer.min(r.k.hal.now + (1 << 40));
                r.k.trap(&mut r.f, Event::Timer);
                if r.f.cs == KERNEL_CS {
                    break; // everyone is asleep forever
                }
            }
        }
    }
    assert!(ran > 5_000, "fuzzer barely ran: {ran}");
}
