use quartz_abi::{Error, Rights as R};
extern crate alloc;
use crate::{hal::*, mem::*, vm::*};
use alloc::{vec, vec::Vec};
const A: u64 = 0x400000;
const S: Space = Space(1);
#[derive(Default)]
struct Mock {
    leaves: Vec<(Page, Mapping)>,
    bytes: Vec<u8>,
    calls: usize,
    bad: Option<u64>,
    fault: bool,
}
impl Frames for Mock {
    fn zero(&mut self, _: Frame) -> Result<(), Error> {
        Ok(())
    }
}
impl Translation for Mock {
    fn replace(
        &mut self,
        s: Space,
        p: Page,
        old: Option<Mapping>,
        new: Option<Mapping>,
    ) -> Result<(), Error> {
        assert_eq!(s, S);
        assert_eq!(self.leaves.iter().find(|l| l.0 == p).map(|l| l.1), old);
        self.leaves.retain(|l| l.0 != p);
        if let Some(m) = new {
            self.leaves.push((p, m))
        }
        Ok(())
    }
}
impl UserAccess for Mock {
    fn verify(&self, s: Space, p: Page, m: Mapping) -> Result<(), Error> {
        if self.bad == Some(p.address()) || !m.user || s != S || !self.leaves.contains(&(p, m)) {
            return Err(Error::Denied);
        }
        Ok(())
    }
    fn transfer(&mut self, space: Space, addr: u64, b: Buffer<'_>) -> Result<(), Error> {
        assert_eq!(space, S);
        self.calls += 1;
        if self.fault {
            return Err(Error::Invalid);
        }
        let offset = (addr - A) as usize;
        match b {
            Buffer::FromUser(data) => {
                data.copy_from_slice(&self.bytes[offset..offset + data.len()])
            }
            Buffer::ToUser(data) => self.bytes[offset..offset + data.len()].copy_from_slice(data),
        }
        Ok(())
    }
}
type Machine<'a> = Vm<'a, 'a, Mock, 2, 5, 6>;
fn fixture(pins: u64, h: Mock, f: impl for<'a> FnOnce(&mut Machine<'a>, MapGrant, &'a Budget<'a>)) {
    let mut w = [0; 2];
    let pool = Pool::new(
        Bitmap::seed(&mut w, Frame::from_address(0).unwrap(), &[(0, 64 * 4096)]).unwrap(),
    );
    let b = Budget::new(
        Cost {
            pages: 6,
            tables: 24,
            objects: 2,
            pinned: pins,
            ..Cost::default()
        },
        Cost::default(),
    )
    .unwrap();
    let mut m = Vm::<_, 2, 5, 6>::new(
        &pool,
        Mock {
            bytes: vec![0; 20480],
            ..h
        },
    );
    let id = m.create(&b, R::MANAGE, 20480).unwrap();
    let g = MapGrant::new(S, R::MAP, id, R::MAP | R::READ | R::WRITE | R::EXECUTE).unwrap();
    m.map(g, A, 0, 8192, Access::ReadWrite).unwrap();
    f(&mut m, g, &b);
    assert_eq!(b.used().pinned, 0);
}
#[test]
fn mem_c4_every_cross_page_split() {
    fixture(2, Mock::default(), |m, _, b| {
        for shift in 0..=128 {
            let addr = A + 4096 - shift;
            let data = [shift as u8; 128];
            let mut dst = [0; 128];
            m.copy(b, S, addr, Buffer::ToUser(&data)).unwrap();
            m.copy(b, S, addr, Buffer::FromUser(&mut dst)).unwrap();
            assert_eq!(dst, data);
            assert_eq!(b.used().pinned, 0);
        }
    })
}
#[test]
fn mem_c4_wrap_kernel_guard_foreign_space() {
    fixture(4, Mock::default(), |m, _, b| {
        for addr in [
            0,
            A - 1,
            A + 8191,
            A + 8192,
            (1 << 47) - 1,
            1 << 47,
            0xffff800000000000,
            u64::MAX - 1,
            u64::MAX,
        ] {
            assert!(m.copy(b, S, addr, Buffer::ToUser(&[1, 2])).is_err());
            let mut dst = [77; 2];
            assert!(m.copy(b, S, addr, Buffer::FromUser(&mut dst)).is_err());
            assert_eq!(dst, [77; 2]);
        }
        assert!(m.copy(b, Space(2), A, Buffer::ToUser(&[1])).is_err());
        assert!(m.copy(b, S, A, Buffer::ToUser(&[])).is_err());
        assert_eq!(m.platform().calls, 0);
    })
}
#[test]
fn mem_c4_check_entire_range_before_writing() {
    fixture(4, Mock::default(), |m, g, b| {
        assert_eq!(
            m.map(g, A + 8192, 8192, 4096, Access::ReadExecute),
            Err(Error::Denied)
        );
        let code = m.create(b, R::MANAGE, 4096).unwrap();
        m.seal(code).unwrap();
        let rx = MapGrant::new(S, R::MAP, code, R::MAP | R::READ | R::EXECUTE).unwrap();
        for (g, offset, access) in [(g, 8192, Access::Read), (rx, 0, Access::ReadExecute)] {
            m.map(g, A + 8192, offset, 4096, access).unwrap();
            assert_eq!(
                m.copy(b, S, A + 8191, Buffer::ToUser(&[1, 2])),
                Err(Error::Denied)
            );
            m.copy(b, S, A + 8191, Buffer::FromUser(&mut [0; 2]))
                .unwrap();
            m.unmap(g, A + 8192, 4096).unwrap();
        }
        assert_eq!(m.platform().calls, 2);
        assert_eq!(m.platform().bytes[8191], 0);
    })
}
#[test]
fn mem_c4_disagreeing_hardware_walk() {
    for bad in [A, A + 4096] {
        fixture(
            2,
            Mock {
                bad: Some(bad),
                ..Default::default()
            },
            |m, _, b| {
                assert_eq!(
                    m.copy(b, S, A + 4095, Buffer::ToUser(&[1, 2])),
                    Err(Error::Denied)
                );
                assert_eq!(m.platform().calls, 0)
            },
        )
    }
}
#[test]
fn mem_c4_pins_block_only_overlapping_mutations() {
    fixture(2, Mock::default(), |m, g, b| {
        m.map(g, A + 8192, 8192, 4096, Access::Read).unwrap();
        {
            let mut window = m.pin_copy(b, S, A + 4095, Buffer::ToUser(&[1, 2])).unwrap();
            assert_eq!(b.used().pinned, 2);
            assert_eq!(window.unmap(g, A, 8192), Err(Error::Busy));
            assert_eq!(window.protect(g, A, 8192, Access::Read), Err(Error::Busy));
            window.unmap(g, A + 8192, 4096).unwrap();
            window.finish().unwrap();
        }
        m.unmap(g, A, 8192).unwrap()
    })
}
#[test]
fn mem_c4_quota_and_span_limit() {
    fixture(1, Mock::default(), |m, _, b| {
        assert_eq!(
            m.copy(b, S, A + 4095, Buffer::ToUser(&[1, 2])),
            Err(Error::Quota)
        )
    });
    fixture(5, Mock::default(), |m, g, b| {
        m.map(g, A + 8192, 8192, 12288, Access::Read).unwrap();
        m.copy(b, S, A, Buffer::FromUser(&mut [0; 16384])).unwrap();
        assert_eq!(
            m.copy(b, S, A + 1, Buffer::FromUser(&mut [0; 16384])),
            Err(Error::Quota)
        );
        assert_eq!(m.platform().calls, 1);
    })
}
#[test]
fn mem_c4_error_and_abandoned_window_release_pins() {
    fixture(
        2,
        Mock {
            fault: true,
            ..Default::default()
        },
        |m, g, b| {
            drop(m.pin_copy(b, S, A, Buffer::ToUser(&[1])).unwrap());
            assert_eq!(b.used().pinned, 0);
            assert!(m.copy(b, S, A, Buffer::ToUser(&[1])).is_err());
            m.unmap(g, A, 8192).unwrap();
        },
    )
}

#[test]
fn user_g1_seal_checks_all_cpu_and_device_writers() {
    fixture(2, Mock::default(), |m, g, b| {
        let (id, frame) = m.last_frame_for_test(g).unwrap();
        assert_eq!(m.seal(id), Err(Error::Busy));
        m.protect(g, A, 8192, Access::Read).unwrap();
        m.device_test().dma_write(b, frame).unwrap();
        assert_eq!(m.seal(id), Err(Error::Busy));
        m.device_test().dma_end(b, frame).unwrap();
        m.seal(id).unwrap();
        assert_eq!(m.seal(id), Err(Error::Busy));
        assert_eq!(m.protect(g, A, 8192, Access::ReadWrite), Err(Error::Denied));
        let foreign = MapGrant::new(Space(2), R::MAP, id, R::READ | R::MAP | R::WRITE).unwrap();
        assert_eq!(
            m.map(foreign, A, 0, 4096, Access::ReadWrite),
            Err(Error::Denied)
        );
    })
}
