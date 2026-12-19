//! ABI v0. Only the kernel chooses the caller index and budget.
#![forbid(unsafe_code)]
use super::*;
use crate::cap::{Branch, Invalidate, Resolved};
use quartz_abi::{Syscall as Op, dispatch};

#[derive(Clone, Copy)]
struct MappingLease {
    authority: [Resolved; 2],
    grant: MapGrant,
    base: u64,
    bytes: u64,
    dead: bool,
}
pub struct Reply {
    pub status: u64,
    pub words: [u64; 4],
}
#[derive(Default)]
pub struct Calls {
    maps: [Option<MappingLease>; 8],
    #[cfg(feature = "lab-log")]
    logged: bool,
    observed: u64,
}
impl Invalidate for Calls {
    fn mappings(&mut self, branch: Branch) {
        for lease in self.maps.iter_mut().flatten() {
            lease.dead |= lease.authority.iter().any(|c| branch.contains(c))
        }
    }
    // No queued transfers or waits before the IPC subsystem starts.
    fn waits(&mut self, _: Branch) {}
    fn transfers(&mut self, _: Branch) {}
}
impl Calls {
    pub fn check(&self) -> Checked<()> {
        if self.observed != 0xff || self.maps.iter().any(Option::is_some) {
            return Err(Error::Invalid);
        }
        #[cfg(feature = "lab-log")]
        if !self.logged {
            return Err(Error::Denied);
        }
        Ok(())
    }
    pub fn handle<'a, H: Platform, E: Observer<H>>(
        &mut self,
        caps: &mut Caps<'a, H>,
        b: &'a Budget<'a>,
        op: u64,
        args: [u64; 6],
        task: &mut Child<'a, '_, H, E>,
    ) -> Reply {
        let mut outputs = [0; 4];
        let result = dispatch(op, 0, |tag| {
            Some(match tag {
                Op::ProcCreate
                | Op::ThreadCreate
                | Op::ThreadStart
                | Op::TaskStop
                | Op::FaultReply => task.request(caps, b, tag, args),
                Op::TaskWait => task.wait(caps, b, args[0]).map(|report| {
                    outputs = report;
                    report[0]
                }),
                Op::CapClose => task.close(caps, b, args[0]),
                _ => self.execute(caps, b, tag, args),
            })
        });
        self.observed |= match (Op::try_from(op), result) {
            (Err(Error::Unsupported), Err(Error::Unsupported)) => 1,
            (_, Err(Error::Invalid)) => 2,
            (_, Err(Error::Denied)) => 4,
            (Ok(Op::CapDerive), Ok(_)) => 8,
            (Ok(Op::VmMap), Ok(_)) => 16,
            (Ok(Op::VmProtect), Ok(_)) => 32,
            (Ok(Op::VmUnmap), Ok(_)) => 64,
            (Ok(Op::CapRevoke), Ok(_)) => 128,
            _ => 0,
        };
        outputs[0] = result.unwrap_or(0);
        Reply {
            status: result.err().map_or(0, |e| e as u64),
            words: outputs,
        }
    }
    fn execute<'a, H: Platform>(
        &mut self,
        caps: &mut Caps<'a, H>,
        b: &'a Budget<'a>,
        op: Op,
        [a, x, y, z, n, p]: [u64; 6],
    ) -> Checked<u64> {
        if !matches!(
            op,
            Op::CapDerive
                | Op::CapRevoke
                | Op::VmoSeal
                | Op::VmoCreate
                | Op::VmMap
                | Op::VmProtect
                | Op::VmUnmap
                | Op::DebugLog
        ) {
            return Err(Error::Unsupported);
        }
        let id = CapId::try_from(a)?;
        match op {
            Op::CapRevoke => {
                caps.revoke(0, id, self)?;
                for slot in &mut self.maps {
                    if let Some(m) = *slot
                        && m.dead
                    {
                        caps.store_mut().vm.unmap(m.grant, m.base, m.bytes)?;
                        *slot = None;
                    }
                }
            }
            Op::CapDerive => {
                let parent = caps.inspect(0, id)?;
                let rights = Rights::decode(parent.object.kind(), x)?;
                return Ok(caps.derive(0, b, id, rights, (y != 0).then_some(y))?.raw());
            }
            Op::VmoSeal => {
                if [y, z, n, p] != [0; 4] {
                    return Err(Error::Invalid);
                }
                caps.lookup(0, id, Kind::CodeFactory, Rights::MANAGE)?;
                let source = x.try_into()?;
                let object = caps
                    .lookup(
                        0,
                        source,
                        Kind::Vmo,
                        Rights::MANAGE | Rights::READ | Rights::MAP | Rights::DERIVE,
                    )?
                    .object;
                caps.store_mut().vm.can_seal(object)?;
                // The exclusive dispatch borrow spans both operations. No
                // new alias can appear between preflight and commit.
                let result = caps.issue_code(0, b, id, source)?;
                caps.store_mut()
                    .vm
                    .seal(object)
                    .expect("checked exclusive seal");
                return Ok(result.raw());
            }
            Op::VmoCreate => {
                let budget = caps.lookup(0, id, Kind::Budget, Rights::MANAGE)?;
                let owner = *caps.store_mut().budget.get(budget.object, Kind::Budget)?;
                let obj = caps.store_mut().vm.create(owner, budget.rights, x)?;
                let rights = Rights::READ
                    | Rights::WRITE
                    | Rights::MAP
                    | Rights::DERIVE
                    | Rights::REVOKE
                    | Rights::MANAGE;
                let cap = caps.grant(0, b, obj, rights);
                caps.store_mut().vm.close(obj)?;
                return Ok(cap?.raw());
            }
            Op::VmMap | Op::VmProtect | Op::VmUnmap => {
                let space = caps.lookup(0, id, Kind::AddressSpace, Rights::MAP)?;
                let object = caps.lookup(0, x.try_into()?, Kind::Vmo, Rights::MAP)?;
                let s = *caps
                    .store_mut()
                    .space
                    .get(space.object, Kind::AddressSpace)?;
                let g = MapGrant::new(s, space.rights, object.object, object.rights)?;
                let access = || match p {
                    1 => Ok(Access::Read),
                    3 => Ok(Access::ReadWrite),
                    5 => Ok(Access::ReadExecute),
                    _ => Err(Error::Invalid),
                };
                // User-managed window cannot fill stack guards or replace runtime pages.
                if y < 0x300_0000 || y.checked_add(n).ok_or(Error::Invalid)? > 0x400_0000 {
                    return Err(Error::Denied);
                }
                let vm = &mut caps.store_mut().vm;
                if op == Op::VmMap {
                    let slot = self
                        .maps
                        .iter_mut()
                        .find(|s| s.is_none())
                        .ok_or(Error::Quota)?;
                    vm.map(g, y, z, n, access()?)?;
                    *slot = Some(MappingLease {
                        authority: [space, object],
                        grant: g,
                        base: y,
                        bytes: n,
                        dead: false,
                    });
                } else {
                    if z != 0 {
                        return Err(Error::Invalid);
                    }
                    let slot = self
                        .maps
                        .iter_mut()
                        .find(|m| {
                            m.is_some_and(|m| {
                                !m.dead
                                    && m.base == y
                                    && m.bytes == n
                                    && m.authority[1].object == object.object
                            })
                        })
                        .ok_or(Error::Stale)?;
                    if op == Op::VmProtect {
                        vm.protect(g, y, n, access()?)?
                    } else {
                        vm.unmap(g, y, n)?;
                        *slot = None;
                    }
                }
            }
            Op::DebugLog => {
                #[cfg(not(feature = "lab-log"))]
                return Err(Error::Denied);
                #[cfg(feature = "lab-log")]
                {
                    caps.lookup(0, id, Kind::Debug, Rights::WRITE)?;
                    if y == 0 || y > 64 {
                        return Err(Error::Invalid);
                    }
                    if self.logged {
                        return Err(Error::Quota);
                    }
                    let mut bytes = [0u8; 64];
                    let bytes = &mut bytes[..y as usize];
                    caps.store_mut()
                        .vm
                        .copy(b, LAB, x, Buffer::FromUser(bytes))?;
                    if !bytes
                        .iter()
                        .all(|v| v.is_ascii_alphanumeric() || *v == b' ')
                    {
                        return Err(Error::Invalid);
                    }
                    let msg = core::str::from_utf8(bytes).map_err(|_| Error::Invalid)?;
                    caps.store_mut().vm.platform().debug(msg);
                    self.logged = true;
                }
            }
            _ => return Err(Error::Unsupported),
        }
        Ok(0)
    }
}
