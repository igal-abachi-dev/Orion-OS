//! ABI v0. Only the kernel chooses the caller index and budget.
#![forbid(unsafe_code)]
use super::*;
use crate::cap::{Branch, Invalidate};
use quartz_abi::{Syscall as Op, dispatch};

// Only validate an implemented profile. Missing operations take precedence
// over any interpretation of user arguments.
fn validate(tag: Op, args: &[u64; 6]) -> Checked<()> {
    let used = match tag {
        Op::CapClose | Op::CapRevoke | Op::TaskWait | Op::TaskStop | Op::ThreadStart => 1,
        Op::VmoSeal | Op::VmoCreate | Op::FaultReply => 2,
        Op::CapDerive | Op::DebugLog | Op::ProcLoad => 3,
        Op::ThreadCreate if args[3] & quartz_abi::task::PRIVATE_CONTEXT != 0 => 6,
        Op::ProcCreateEmpty | Op::ThreadCreate => 4,
        Op::VmProtect | Op::VmUnmap if args[3] != 0 => return Err(Error::Invalid),
        Op::VmUnmap => 5,
        _ => return Ok(()),
    };
    if args[used..].iter().any(|&word| word != 0) {
        return Err(Error::Invalid);
    }
    Ok(())
}

pub struct Reply {
    pub status: u64,
    pub words: [u64; 4],
}
#[derive(Default)]
pub struct Calls {
    #[cfg(feature = "lab-log")]
    logged: bool,
    #[cfg(feature = "lab")]
    observed: u64,
}
impl<H: Platform> Invalidate<Inventory<'_, H>> for Calls {
    fn mappings(&mut self, branch: Branch<'_>, store: &mut Inventory<'_, H>) -> bool {
        store.vm.revoke_branch(branch)
    }
    // No queued transfers or waits before the IPC subsystem starts.
    fn waits(&mut self, _: Branch<'_>) {}
    fn transfers(&mut self, _: Branch<'_>) {}
}
impl Calls {
    #[cfg(feature = "lab")]
    pub fn check<H: Platform>(&self, vm: &Memory<'_, H>) -> Checked<()> {
        if self.observed != 0xff || vm.has_user_regions() {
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
            if let Err(error) = validate(tag, &args) {
                return Some(Err(error));
            }
            Some(match tag {
                Op::ProcCreate
                | Op::ProcCreateEmpty
                | Op::ProcLoad
                | Op::ThreadCreate
                | Op::ThreadStart
                | Op::TaskStop
                | Op::FaultReply => task.request(caps, b, tag, args),
                Op::TaskWait => task.wait(caps, b, args[0]).map(|report| {
                    outputs = report;
                    report[0]
                }),
                Op::ThreadYield => crate::sched::yield_request(args).map(|()| 0),
                Op::CapClose => task.close(caps, b, args[0]),
                _ => self.execute(caps, b, tag, args),
            })
        });
        #[cfg(feature = "lab")]
        {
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
        }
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
                    vm.map_with_authority(g, y, z, n, access()?, Some([space, object]))?;
                } else {
                    if z != 0 {
                        return Err(Error::Invalid);
                    }
                    vm.user_region(g, y, n)?;
                    if op == Op::VmProtect {
                        vm.protect(g, y, n, access()?)?
                    } else if let Some(authorities) = vm.unmap_authority(g, y, n)? {
                        for cap in authorities {
                            caps.collect_snapshot(cap);
                        }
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
