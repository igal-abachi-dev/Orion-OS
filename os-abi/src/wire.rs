//! ABI v0 decoders operate on snapshots, never on shared mutable pages.
use crate::Error;
use core::mem::{align_of, offset_of, size_of};

#[repr(C)]
#[derive(Clone, Copy)]
pub struct Header {
    pub major: u16,
    pub minor: u16,
    pub size: u32,
    pub features: u64,
}
impl Header {
    const fn new<T>() -> Self {
        Self {
            major: 0,
            minor: 0,
            size: size_of::<T>() as u32,
            features: 0,
        }
    }
    fn check<T>(b: &[u8]) -> Result<Self, Error> {
        if b.len() != size_of::<T>() || get(b, 0) != (b.len() as u64) << 32 || get(b, 8) != 0 {
            return Err(Error::Invalid);
        }
        Ok(Self::new::<T>())
    }
    fn init<T>(&self, b: &mut [u8]) -> Result<(), Error> {
        if self.major != 0
            || self.minor != 0
            || self.features != 0
            || self.size as usize != size_of::<T>()
        {
            return Err(Error::Invalid);
        }
        put(b, 0, (self.size as u64) << 32);
        Ok(())
    }
}
fn get(b: &[u8], i: usize) -> u64 {
    u64::from_le_bytes(b[i..i + 8].try_into().unwrap())
}
fn put(b: &mut [u8], i: usize, v: u64) {
    b[i..i + 8].copy_from_slice(&v.to_le_bytes());
}
fn zero(b: &[u8]) -> Result<(), Error> {
    if b.iter().any(|v| *v != 0) {
        Err(Error::Invalid)
    } else {
        Ok(())
    }
}

#[repr(C, align(4096))]
pub struct Bootstrap {
    pub header: Header,
    pub archive_base: u64,
    pub archive_size: u64,
    pub count: u64,
    pub ipc_page: u64,
    pub handles: [u64; 16],
    reserved: [u8; 3920],
}
impl Bootstrap {
    pub const fn new() -> Self {
        Self {
            header: Header::new::<Self>(),
            archive_base: 0,
            archive_size: 0,
            count: 0,
            ipc_page: 0,
            handles: [0; 16],
            reserved: [0; 3920],
        }
    }
    pub fn decode(b: &[u8]) -> Result<Self, Error> {
        let header = Header::check::<Self>(b)?;
        let count = get(b, 32);
        if count > 16 {
            return Err(Error::Invalid);
        }
        zero(&b[48 + count as usize * 8..])?;
        let mut v = Self {
            header,
            archive_base: get(b, 16),
            archive_size: get(b, 24),
            count,
            ipc_page: get(b, 40),
            ..Self::new()
        };
        v.archive_base
            .checked_add(v.archive_size)
            .ok_or(Error::Invalid)?;
        for (i, handle) in v.handles[..count as usize].iter_mut().enumerate() {
            *handle = crate::CapId::try_from(get(b, 48 + i * 8))?.raw();
        }
        Ok(v)
    }
    pub fn encode(&self) -> Result<[u8; 4096], Error> {
        let mut b = [0; 4096];
        self.header.init::<Self>(&mut b)?;
        for (i, x) in [
            self.archive_base,
            self.archive_size,
            self.count,
            self.ipc_page,
        ]
        .into_iter()
        .chain(self.handles)
        .enumerate()
        {
            put(&mut b, 16 + i * 8, x);
        }
        Self::decode(&b)?;
        Ok(b)
    }
}
impl Default for Bootstrap {
    fn default() -> Self {
        Self::new()
    }
}

#[repr(C)]
#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub struct Transfer {
    pub source: u64,
    pub destination: u64,
    pub rights: u64,
}
#[repr(C, align(4096))]
pub struct IpcPage {
    pub header: Header,
    pub request_id: u64,
    pub deadline_ns: u64,
    pub count: u64,
    pub transfers: [Transfer; 2],
    reserved: [u8; 4008],
}
impl IpcPage {
    pub fn new() -> Self {
        Self {
            header: Header::new::<Self>(),
            request_id: 0,
            deadline_ns: 0,
            count: 0,
            transfers: [Transfer::default(); 2],
            reserved: [0; 4008],
        }
    }
    pub fn decode(b: &[u8]) -> Result<Self, Error> {
        let header = Header::check::<Self>(b)?;
        let count = get(b, 32);
        if count > 2 {
            return Err(Error::Invalid);
        }
        zero(&b[40 + count as usize * 24..])?;
        let mut p = Self {
            header,
            request_id: get(b, 16),
            deadline_ns: get(b, 24),
            count,
            ..Self::new()
        };
        for (i, transfer) in p.transfers[..count as usize].iter_mut().enumerate() {
            let at = 40 + i * 24;
            let t = Transfer {
                source: get(b, at),
                destination: get(b, at + 8),
                rights: get(b, at + 16),
            };
            crate::CapId::try_from(t.source)?;
            if t.rights & !0xfff != 0 || t.destination > u32::MAX as u64 {
                return Err(Error::Invalid);
            }
            *transfer = t;
        }
        Ok(p)
    }
    pub fn encode(&self) -> Result<[u8; 4096], Error> {
        let mut b = [0; 4096];
        self.header.init::<Self>(&mut b)?;
        put(&mut b, 16, self.request_id);
        put(&mut b, 24, self.deadline_ns);
        put(&mut b, 32, self.count);
        for (i, t) in self.transfers.iter().enumerate() {
            let at = 40 + i * 24;
            put(&mut b, at, t.source);
            put(&mut b, at + 8, t.destination);
            put(&mut b, at + 16, t.rights);
        }
        Self::decode(&b)?;
        Ok(b)
    }
}
impl Default for IpcPage {
    fn default() -> Self {
        Self::new()
    }
}

#[repr(C)]
pub struct SysResult {
    pub header: Header,
    pub status: u64,
    pub words: [u64; 4],
}
impl SysResult {
    pub fn decode(b: &[u8]) -> Result<Self, Error> {
        let header = Header::check::<Self>(b)?;
        let status = get(b, 16);
        if status != 0 {
            // Register-only extensions do not change the v0 wire format.
            if status > 9 {
                return Err(Error::Invalid);
            }
            zero(&b[24..])?;
        }
        Ok(Self {
            header,
            status,
            words: core::array::from_fn(|i| get(b, 24 + i * 8)),
        })
    }
}

const _: () = {
    assert!(
        size_of::<crate::CapId>() == 8
            && size_of::<Header>() == 16
            && offset_of!(Header, features) == 8
    );
    assert!(
        size_of::<Bootstrap>() == 4096
            && align_of::<Bootstrap>() == 4096
            && offset_of!(Bootstrap, handles) == 48
            && offset_of!(Bootstrap, reserved) == 176
    );
    assert!(size_of::<Transfer>() == 24 && offset_of!(Transfer, rights) == 16);
    assert!(
        size_of::<IpcPage>() == 4096
            && align_of::<IpcPage>() == 4096
            && offset_of!(IpcPage, transfers) == 40
            && offset_of!(IpcPage, reserved) == 88
    );
    assert!(size_of::<SysResult>() == 56 && offset_of!(SysResult, words) == 24);
};
