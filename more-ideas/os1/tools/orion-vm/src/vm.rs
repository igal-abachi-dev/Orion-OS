use crate::{dev::Devices, net, script, uefi, window};
use std::ffi::c_void;
use std::fs::{File, OpenOptions};
use std::io::Write;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, mpsc};
use windows_sys::Win32::System::Hypervisor::*;
use windows_sys::Win32::System::Memory::{MEM_COMMIT, MEM_RESERVE, PAGE_READWRITE, VirtualAlloc};

pub const FB_BASE: u64 = 0xC000_0000;
pub const FB_SIZE: u64 = 16 << 20;
pub const ECAM_BASE: u64 = 0xE000_0000;
pub const IOAPIC: u64 = 0xFEC0_0000;

/// Guest memory and interrupt injection, shared by every thread.
pub struct Machine {
    pub part: WHV_PARTITION_HANDLE,
    ram: *mut u8,
    pub ram_size: u64,
    fb: *mut u8,
    pub width: u32,
    pub height: u32,
}
// SAFETY: guest memory is plain bytes that the running guest mutates anyway;
// all access goes through bounds-checked raw copies, never references.
unsafe impl Send for Machine {}
unsafe impl Sync for Machine {}

impl Machine {
    fn at(&self, pa: u64, len: usize) -> Option<*mut u8> {
        let end = pa.checked_add(len as u64)?;
        // SAFETY: offsets are checked against the allocation sizes.
        unsafe {
            if end <= self.ram_size {
                Some(self.ram.add(pa as usize))
            } else if pa >= FB_BASE && end <= FB_BASE + FB_SIZE {
                Some(self.fb.add((pa - FB_BASE) as usize))
            } else {
                None
            }
        }
    }
    pub fn read(&self, pa: u64, buf: &mut [u8]) {
        match self.at(pa, buf.len()) {
            Some(p) => unsafe { std::ptr::copy_nonoverlapping(p, buf.as_mut_ptr(), buf.len()) },
            None => buf.fill(0xFF),
        }
    }
    pub fn write(&self, pa: u64, buf: &[u8]) {
        if let Some(p) = self.at(pa, buf.len()) {
            unsafe { std::ptr::copy_nonoverlapping(buf.as_ptr(), p, buf.len()) }
        }
    }
    pub fn r64(&self, pa: u64) -> u64 {
        let mut b = [0; 8];
        self.read(pa, &mut b);
        u64::from_le_bytes(b)
    }
    pub fn w64(&self, pa: u64, v: u64) {
        self.write(pa, &v.to_le_bytes());
    }
    pub fn w32(&self, pa: u64, v: u32) {
        self.write(pa, &v.to_le_bytes());
    }
    pub fn interrupt(&self, vector: u8) {
        let c = WHV_INTERRUPT_CONTROL { _bitfield: 0, Destination: 0, Vector: vector as u32 };
        unsafe { WHvRequestInterrupt(self.part, &c, size_of::<WHV_INTERRUPT_CONTROL>() as u32) };
    }
    pub fn screenshot(&self) -> Vec<u8> {
        let mut px = vec![0; (self.width * self.height * 4) as usize];
        self.read(FB_BASE, &mut px);
        px
    }
    pub fn get(&self, names: &[i32]) -> Vec<WHV_REGISTER_VALUE> {
        let mut v = vec![WHV_REGISTER_VALUE { Reg64: 0 }; names.len()];
        let hr = unsafe { WHvGetVirtualProcessorRegisters(self.part, 0, names.as_ptr(), names.len() as u32, v.as_mut_ptr()) };
        assert!(hr >= 0, "get registers: {hr:#x}");
        v
    }
    pub fn set(&self, regs: &[(i32, WHV_REGISTER_VALUE)]) {
        let names: Vec<i32> = regs.iter().map(|r| r.0).collect();
        let vals: Vec<WHV_REGISTER_VALUE> = regs.iter().map(|r| r.1).collect();
        let hr = unsafe { WHvSetVirtualProcessorRegisters(self.part, 0, names.as_ptr(), names.len() as u32, vals.as_ptr()) };
        assert!(hr >= 0, "set registers: {hr:#x}");
    }
    pub fn gprs(&self) -> [u64; 18] {
        let names: Vec<i32> = (0..18).collect();
        let v = self.get(&names);
        std::array::from_fn(|i| unsafe { v[i].Reg64 })
    }
}
pub fn r64(v: u64) -> WHV_REGISTER_VALUE {
    WHV_REGISTER_VALUE { Reg64: v }
}

fn part_of(c: *const c_void) -> WHV_PARTITION_HANDLE {
    // SAFETY: the context pointer is the `Ctx` that outlives the emulator.
    unsafe { (&*(c as *const Ctx)).m.part }
}

struct Ctx {
    m: Arc<Machine>,
    dev: Arc<Mutex<Devices>>,
}

unsafe extern "system" fn cb_io(c: *const c_void, a: *mut WHV_EMULATOR_IO_ACCESS_INFO) -> i32 {
    let (c, a) = unsafe { (&*(c as *const Ctx), &mut *a) };
    let mut d = c.dev.lock().unwrap();
    if a.Direction == 1 { d.port_out(a.Port, a.AccessSize as u8, a.Data) } else { a.Data = d.port_in(a.Port, a.AccessSize as u8) }
    0
}
unsafe extern "system" fn cb_mem(c: *const c_void, a: *mut WHV_EMULATOR_MEMORY_ACCESS_INFO) -> i32 {
    let (c, a) = unsafe { (&*(c as *const Ctx), &mut *a) };
    let n = a.AccessSize as usize;
    if c.m.at(a.GpaAddress, n).is_some() {
        if a.Direction == 1 { c.m.write(a.GpaAddress, &a.Data[..n]) } else { c.m.read(a.GpaAddress, &mut a.Data[..n]) }
        return 0;
    }
    let mut d = c.dev.lock().unwrap();
    if a.Direction == 1 {
        let mut b = [0; 8];
        b[..n].copy_from_slice(&a.Data[..n]);
        d.mmio_write(a.GpaAddress, n, u64::from_le_bytes(b));
    } else {
        a.Data = d.mmio_read(a.GpaAddress, n).to_le_bytes();
    }
    0
}
unsafe extern "system" fn cb_get(c: *const c_void, n: *const i32, cnt: u32, v: *mut WHV_REGISTER_VALUE) -> i32 {
    unsafe { WHvGetVirtualProcessorRegisters(part_of(c), 0, n, cnt, v) }
}
unsafe extern "system" fn cb_set(c: *const c_void, n: *const i32, cnt: u32, v: *const WHV_REGISTER_VALUE) -> i32 {
    unsafe { WHvSetVirtualProcessorRegisters(part_of(c), 0, n, cnt, v) }
}
unsafe extern "system" fn cb_tr(c: *const c_void, gva: u64, f: WHV_TRANSLATE_GVA_FLAGS, r: *mut WHV_TRANSLATE_GVA_RESULT_CODE, gpa: *mut u64) -> i32 {
    unsafe {
        let mut res: WHV_TRANSLATE_GVA_RESULT = std::mem::zeroed();
        let hr = WHvTranslateGva(part_of(c), 0, gva, f, &mut res, gpa);
        *r = res.ResultCode;
        hr
    }
}

fn check(hr: i32, what: &str) {
    if hr < 0 {
        eprintln!("{what} failed: {hr:#010x}. Is the \"Windows Hypervisor Platform\" feature enabled?");
        std::process::exit(2);
    }
}

fn alloc(size: u64) -> *mut u8 {
    let p = unsafe { VirtualAlloc(std::ptr::null(), size as usize, MEM_COMMIT | MEM_RESERVE, PAGE_READWRITE) };
    assert!(!p.is_null(), "cannot allocate guest memory");
    p as *mut u8
}

pub struct DiskFile(pub File);
impl disk::Dev for DiskFile {
    type Err = std::io::Error;
    fn sectors(&self) -> u64 {
        self.0.metadata().map_or(0, |m| m.len() / 512)
    }
    fn read(&mut self, l: u64, b: &mut [u8]) -> std::io::Result<()> {
        use std::io::{Read, Seek, SeekFrom};
        self.0.seek(SeekFrom::Start(l * 512))?;
        self.0.read_exact(b)
    }
    fn write(&mut self, l: u64, b: &[u8]) -> std::io::Result<()> {
        use std::io::{Seek, SeekFrom};
        self.0.seek(SeekFrom::Start(l * 512))?;
        self.0.write_all(b)
    }
}

const USAGE: &str = "orion-vm [--usb live.img] [--disk disk.img] [--mem MiB] [--size WxH] [--script file] [--log file] [--no-net] [--usb-input] [--sata]
Boots from --usb if given, otherwise from the first disk partition of --disk.
--usb-input replaces the PS/2 keyboard and mouse by USB ones; --sata replaces NVMe by AHCI.
Without a script, opens a window with a USB keyboard and mouse; script commands
(see tools/orion-vm/src/script.rs) are then also accepted on standard input.";

pub fn main() {
    let mut args = std::env::args().skip(1);
    let (mut usb, mut hdd, mut mem, mut size) = (None, PathBuf::from("build/vm-disk.img"), 1024u64, (1280u32, 800u32));
    let (mut script_file, mut log_file, mut networking) = (None, PathBuf::from("build/vm.log"), true);
    let (mut usb_input, mut sata) = (false, false);
    while let Some(a) = args.next() {
        let mut val = || args.next().unwrap_or_else(|| panic!("{a} needs a value"));
        match a.as_str() {
            "--usb" => usb = Some(PathBuf::from(val())),
            "--disk" => hdd = val().into(),
            "--mem" => mem = val().parse().expect("--mem MiB"),
            "--size" => {
                let v = val();
                let (w, h) = v.split_once('x').expect("--size WxH");
                size = (w.parse().unwrap(), h.parse().unwrap());
            }
            "--script" => script_file = Some(val()),
            "--log" => log_file = val().into(),
            "--no-net" => networking = false,
            "--usb-input" => usb_input = true,
            "--sata" => sata = true,
            _ => {
                println!("{USAGE}");
                return;
            }
        }
    }
    // An absolute pointer is what a window needs.
    usb_input |= script_file.is_none();
    if !hdd.exists() {
        File::create(&hdd).and_then(|f| f.set_len(1 << 30)).expect("cannot create the virtual disk");
    }
    let disk = OpenOptions::new().read(true).write(true).open(&hdd).expect("cannot open the virtual disk");
    let boot = match &usb {
        Some(u) => File::open(u).expect("cannot open the USB image"),
        None => File::open(&hdd).unwrap(),
    };

    let ram_size = mem.min(3000) << 20;
    let mut part: WHV_PARTITION_HANDLE = 0;
    let m = unsafe {
        check(WHvCreatePartition(&mut part), "creating the VM");
        let prop = |code, p: WHV_PARTITION_PROPERTY, n: u32| {
            WHvSetPartitionProperty(part, code, &p as *const _ as *const c_void, n)
        };
        check(prop(WHvPartitionPropertyCodeProcessorCount, WHV_PARTITION_PROPERTY { ProcessorCount: 1 }, 4), "CPU count");
        let mode = WHvX64LocalApicEmulationModeX2Apic;
        if prop(WHvPartitionPropertyCodeLocalApicEmulationMode, WHV_PARTITION_PROPERTY { LocalApicEmulationMode: mode }, 4) < 0 {
            let mode = WHvX64LocalApicEmulationModeXApic;
            let p = WHV_PARTITION_PROPERTY { LocalApicEmulationMode: mode };
            check(prop(WHvPartitionPropertyCodeLocalApicEmulationMode, p, 4), "local APIC emulation");
        }
        check(WHvSetupPartition(part), "VM set-up");
        let (ram, fb) = (alloc(ram_size), alloc(FB_SIZE));
        let rwx = WHvMapGpaRangeFlagRead | WHvMapGpaRangeFlagWrite | WHvMapGpaRangeFlagExecute;
        check(WHvMapGpaRange(part, ram as _, 0, ram_size, rwx), "mapping RAM");
        check(WHvMapGpaRange(part, fb as _, FB_BASE, FB_SIZE, rwx), "mapping the framebuffer");
        check(WHvCreateVirtualProcessor(part, 0, 0), "creating the CPU");
        Arc::new(Machine { part, ram, ram_size, fb, width: size.0, height: size.1 })
    };

    let (to_net, from_guest) = mpsc::channel();
    let log = File::create(&log_file).expect("cannot create the log file");
    let dev = Arc::new(Mutex::new(Devices::new(m.clone(), disk, to_net, log, script_file.is_none(), usb_input, sata)));
    if networking {
        let d = dev.clone();
        std::thread::spawn(move || net::run(from_guest, d));
    }
    let mut fw = uefi::Firmware::new(m.clone(), DiskFile(boot));
    fw.start();
    if script_file.is_none() {
        let (m, d) = (m.clone(), dev.clone());
        std::thread::spawn(move || window::run(m, d));
    }
    {
        let (m, d) = (m.clone(), dev.clone());
        std::thread::spawn(move || script::run(script_file, m, d));
    }
    run(m, dev, fw);
}

fn run(m: Arc<Machine>, dev: Arc<Mutex<Devices>>, mut fw: uefi::Firmware) {
    let ctx = Ctx { m: m.clone(), dev: dev.clone() };
    let cp = &ctx as *const Ctx as *const c_void;
    let cbs = WHV_EMULATOR_CALLBACKS {
        Size: size_of::<WHV_EMULATOR_CALLBACKS>() as u32,
        Reserved: 0,
        WHvEmulatorIoPortCallback: Some(cb_io),
        WHvEmulatorMemoryCallback: Some(cb_mem),
        WHvEmulatorGetVirtualProcessorRegisters: Some(cb_get),
        WHvEmulatorSetVirtualProcessorRegisters: Some(cb_set),
        WHvEmulatorTranslateGvaPage: Some(cb_tr),
    };
    let mut emu = std::ptr::null_mut();
    unsafe { check(WHvEmulatorCreateEmulator(&cbs, &mut emu), "instruction emulator") };
    loop {
        let mut e: WHV_RUN_VP_EXIT_CONTEXT = unsafe { std::mem::zeroed() };
        let hr = unsafe { WHvRunVirtualProcessor(m.part, 0, &mut e as *mut _ as *mut c_void, size_of_val(&e) as u32) };
        check(hr, "running the CPU");
        let mut st = WHV_EMULATOR_STATUS { AsUINT32: 0 };
        #[allow(non_upper_case_globals)]
        match e.ExitReason {
            WHvRunVpExitReasonMemoryAccess => {
                let hr = unsafe { WHvEmulatorTryMmioEmulation(emu, cp, &e.VpContext, &e.Anonymous.MemoryAccess, &mut st) };
                if hr < 0 || unsafe { st.AsUINT32 } & 1 == 0 {
                    let a = unsafe { e.Anonymous.MemoryAccess };
                    die(&m, &format!("MMIO emulation failed at gpa {:#x} gva {:#x}", a.Gpa, a.Gva));
                }
            }
            WHvRunVpExitReasonX64IoPortAccess => {
                let a = unsafe { e.Anonymous.IoPortAccess };
                if a.PortNumber == uefi::CALL_PORT {
                    fw.call(a.Rax as u32);
                    m.set(&[(WHvX64RegisterRip, r64(e.VpContext.Rip + 2))]);
                    continue;
                }
                let hr = unsafe { WHvEmulatorTryIoEmulation(emu, cp, &e.VpContext, &e.Anonymous.IoPortAccess, &mut st) };
                if hr < 0 || unsafe { st.AsUINT32 } & 1 == 0 {
                    die(&m, &format!("port access failed, port {:#x}", a.PortNumber));
                }
            }
            WHvRunVpExitReasonX64Halt | WHvRunVpExitReasonCanceled => std::thread::sleep(std::time::Duration::from_millis(1)),
            r => die(&m, &format!("unexpected VM exit {r:#x}")),
        }
    }
}

fn die(m: &Machine, why: &str) -> ! {
    println!("\n*** {why}");
    let g = m.gprs();
    let names = ["rax", "rcx", "rdx", "rbx", "rsp", "rbp", "rsi", "rdi", "r8", "r9", "r10", "r11", "r12", "r13", "r14", "r15", "rip", "rfl"];
    for (i, (n, v)) in names.iter().zip(g).enumerate() {
        print!("{n:>3}={v:016x}{}", if i % 4 == 3 { "\n" } else { " " });
    }
    let c = m.get(&[WHvX64RegisterCr0, 29, 30, 31]);
    unsafe { println!("\ncr0={:x} cr2={:x} cr3={:x} cr4={:x}", c[0].Reg64, c[1].Reg64, c[2].Reg64, c[3].Reg64) };
    std::process::exit(3)
}
