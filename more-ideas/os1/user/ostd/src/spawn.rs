use crate::sys::call;
use crate::{Handle, Mem, Proc, Result};
use abi::{Error, PAGE, STACK_SIZE, STACK_TOP, STARTUP_VA, nr, prot};
use alloc::{format, string::String, vec, vec::Vec};
use bootcore::elf::Elf;

/// Builder for a new process. It starts with exactly the capabilities listed
/// here and nothing else: there is no ambient authority to inherit.
pub struct Spawn<'a> {
    name: &'a str,
    image: &'a [u8],
    caps: Vec<(&'a str, Handle)>,
    args: String,
    prio: u64,
    pages: u64,
}

impl<'a> Spawn<'a> {
    pub fn new(name: &'a str, image: &'a [u8]) -> Spawn<'a> {
        Spawn { name, image, caps: Vec::new(), args: String::new(), prio: 4, pages: u64::MAX }
    }
    pub fn cap(mut self, name: &'a str, h: Handle) -> Self {
        self.caps.push((name, h));
        self
    }
    pub fn args(mut self, a: &str) -> Self {
        self.args.push_str(a);
        self
    }
    /// Scheduling class: 2 drivers and display, 3 services, 4 applications.
    pub fn priority(mut self, p: u64) -> Self {
        self.prio = p;
        self
    }
    pub fn memory_limit(mut self, bytes: u64) -> Self {
        self.pages = bytes / PAGE;
        self
    }

    pub fn start(self) -> Result<Proc> {
        let elf = Elf::parse(self.image).ok_or(Error::BadArg)?;
        let p = call(nr::PROC_CREATE, [self.name.as_ptr() as u64, self.name.len() as u64, self.pages, self.prio, 0, 0])?;
        let proc = Proc(Handle::from_raw(p as u32));
        for s in elf.segments() {
            let base = s.va & !(PAGE - 1);
            let mem = Mem::new((s.va + s.len).next_multiple_of(PAGE) - base)?;
            mem.map()?.write((s.va - base) as usize, s.data);
            mem.map_into(&proc, base, s.prot)?;
        }
        Mem::new(STACK_SIZE)?.map_into(&proc, STACK_TOP - STACK_SIZE, prot::R | prot::W)?;
        let mut given = Vec::new();
        for (n, h) in self.caps {
            let there = call(nr::PROC_GRANT, [proc.0.raw() as u64, h.raw() as u64, 0, 0, 0, 0])?;
            h.into_raw(); // moved into the child
            given.push((n, there as u32));
        }
        let mut page = vec![0u8; PAGE as usize];
        abi::startup_write(&mut page, &given, &format!("self={} {}", self.name, self.args))?;
        let st = Mem::new(PAGE)?;
        st.map()?.write(0, &page);
        st.map_into(&proc, STARTUP_VA, prot::R)?;
        call(nr::THREAD_START, [proc.0.raw() as u64, elf.entry, STACK_TOP - 16, STARTUP_VA, 0, 0])?;
        Ok(proc)
    }
}
