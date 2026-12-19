use quartz_abi::Error;
use quartz_core::hal::*;
use std::collections::BTreeMap;

#[derive(Default)]
struct Fake {
    pages: BTreeMap<Frame, [u8; 4096]>,
    maps: BTreeMap<(Space, Page), Mapping>,
    interrupts: bool,
    now: u64,
    fail: bool,
    changes: Vec<(Space, Page, Option<Mapping>)>,
}
impl Frames for Fake {
    fn zero(&mut self, frame: Frame) -> Result<(), Error> {
        self.pages.get_mut(&frame).ok_or(Error::Invalid)?.fill(0);
        Ok(())
    }
}
impl Translation for Fake {
    fn replace(
        &mut self,
        space: Space,
        page: Page,
        old: Option<Mapping>,
        new: Option<Mapping>,
    ) -> Result<(), Error> {
        let k = (space, page);
        if self.maps.get(&k).copied() != old {
            return Err(Error::Stale);
        }
        if self.fail {
            return Err(Error::Quota);
        }
        if let Some(mapping) = new {
            if !self.pages.contains_key(&mapping.frame) {
                return Err(Error::Denied);
            }
            self.maps.insert(k, mapping);
        } else {
            self.maps.remove(&k);
        }
        self.changes.push((space, page, new));
        Ok(())
    }
}
impl Interrupts for Fake {
    type Saved = bool;
    fn mask(&mut self) -> bool {
        core::mem::take(&mut self.interrupts)
    }
    fn restore(&mut self, saved: bool) {
        self.interrupts = saved;
    }
}
impl Clock for Fake {
    fn ticks(&self) -> u64 {
        self.now
    }
}
#[test]
fn mem_a3_map_failure_is_atomic() {
    let mut hal = Fake::default();
    let f = Frame::from_address(1 << 33).unwrap();
    assert!(Frame::from_address(1).is_err());
    hal.pages.insert(f, [0xab; 4096]);
    let m = Mapping {
        frame: f,
        access: Access::Read,
        user: true,
    };
    let (space, page) = (Space(1), Page::from_address(0x1000).unwrap());
    hal.fail = true;
    let before = hal.pages.clone();
    assert_eq!(hal.replace(space, page, None, Some(m)), Err(Error::Quota));
    assert!(hal.changes.is_empty() && hal.maps.is_empty());
    assert_eq!(before, hal.pages);
    hal.fail = false;
    hal.zero(f).unwrap();
    hal.replace(space, page, None, Some(m)).unwrap();
    assert_eq!(hal.replace(space, page, None, None), Err(Error::Stale));
    hal.fail = true;
    assert_eq!(hal.replace(space, page, Some(m), None), Err(Error::Quota));
    assert_eq!(hal.maps[&(space, page)], m);
    hal.fail = false;
    hal.replace(space, page, Some(m), None).unwrap();
    assert_eq!(hal.changes, [(space, page, Some(m)), (space, page, None)]);
    assert_eq!(hal.pages[&f], [0; 4096]);
}
#[test]
fn mem_a3_nested_mask_restores_previous_state() {
    let mut hal = Fake {
        interrupts: true,
        ..Fake::default()
    };
    let outer = hal.mask();
    let inner = hal.mask();
    hal.restore(inner);
    assert!(!hal.interrupts);
    hal.restore(outer);
    assert!(hal.interrupts);
    let t = hal.ticks();
    hal.now += 1;
    assert!(hal.ticks() > t);
}
