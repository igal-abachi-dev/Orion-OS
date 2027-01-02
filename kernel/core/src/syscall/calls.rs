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

fn shared(op: Op) -> bool {
    matches!(
        op,
        Op::CapDerive
            | Op::CapRevoke
            | Op::VmoSeal
            | Op::VmoCreate
            | Op::VmMap
            | Op::VmProtect
            | Op::VmUnmap
            | Op::DebugLog
    )
}

pub struct Reply {
    pub status: u64,
    pub words: [u64; 4],
}
fn query<H: Platform>(
    caps: &mut Caps<'_, H>,
    owner: usize,
    args: [u64; 6],
    published: Option<CapId>,
) -> Reply {
    let result = (|| -> Checked<[u64; 4]> {
        if args[1..] != [0; 5] {
            return Err(Error::Invalid);
        }
        let id = args[0].try_into()?;
        let cap = caps.inspect(owner, id)?;
        let kind = cap.object.kind();
        if kind == Kind::Reply && Some(id) != published {
            return Err(Error::Stale);
        }
        let mut rights = cap.rights.bits();
        let mut extent = 0;
        if kind == Kind::Vmo {
            let (bytes, sealed) = caps.store_mut().vm.query(cap.object)?;
            if sealed {
                rights &= !Rights::WRITE.bits();
            }
            if cap.rights.require(Rights::READ).is_ok() {
                extent = bytes;
            }
        }
        Ok([kind.wire(), rights, extent, 0])
    })();
    Reply {
        status: result.err().map_or(0, |e| e as u64),
        words: result.unwrap_or_default(),
    }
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
    // References::revoke_waits owns the queues and releases issuer holds.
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
        task: &mut Child<'a, H, E>,
    ) -> Reply {
        if op == Op::ObjectQuery as u64 {
            return query(caps, 0, args, task.published_reply());
        }
        let mut outputs = [0; 4];
        let result = dispatch(op, 0, |tag| {
            let validation = if tag == Op::ProcLoad && task.named {
                if args[5] == 0 {
                    Ok(())
                } else {
                    Err(Error::Invalid)
                }
            } else {
                validate(tag, &args)
            };
            if let Err(error) = validation {
                return Some(Err(error));
            }
            Some(match tag {
                Op::ProcCreateEmpty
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
                _ => self.execute(caps, b, (0, task.parent), tag, args),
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
    /// The registry supplies identity and payer. No process management
    /// authority is implied by running on this path.
    pub fn local<'a, H: Platform>(
        &mut self,
        caps: &mut Caps<'a, H>,
        caller: &crate::task::Caller<'a>,
        op: u64,
        args: [u64; 6],
    ) -> Reply {
        let owner = caller.owner();
        if op == Op::ObjectQuery as u64 {
            return query(caps, owner, args, None);
        }
        let result = dispatch(op, 0, |tag| {
            if !matches!(tag, Op::ThreadYield | Op::CapClose) && !shared(tag) {
                return None;
            }
            Some((|| {
                validate(tag, &args)?;
                match tag {
                    Op::ThreadYield => crate::sched::yield_request(args).map(|()| 0),
                    Op::CapClose => caps.close(owner, args[0].try_into()?).map(|()| 0),
                    _ => self.execute(caps, caller.budget(), (owner, caller.space()), tag, args),
                }
            })())
        });
        Reply {
            status: result.err().map_or(0, |e| e as u64),
            words: [result.unwrap_or(0), 0, 0, 0],
        }
    }
    pub fn retire<H: Platform>(
        caps: &mut Caps<'_, H>,
        caller: &crate::task::Caller<'_>,
    ) -> Checked<()> {
        let vm = &mut caps.store_mut().vm;
        if vm.platform().active(caller.space()) {
            return Err(Error::Busy);
        }
        vm.retire_private(caller.space())?;
        ipc::retire(caps, caller.owner());
        events::retire(caps, caller.owner());
        caps.close_owner(caller.owner());
        Ok(())
    }
    fn execute<'a, H: Platform>(
        &mut self,
        caps: &mut Caps<'a, H>,
        b: &'a Budget<'a>,
        (caller, _current): (usize, Space),
        op: Op,
        [a, x, y, z, n, p]: [u64; 6],
    ) -> Checked<u64> {
        if !shared(op) {
            return Err(Error::Unsupported);
        }
        let id = CapId::try_from(a)?;
        match op {
            Op::CapRevoke => {
                caps.revoke(caller, id, self)?;
            }
            Op::CapDerive => {
                let parent = caps.inspect(caller, id)?;
                let rights = Rights::decode(parent.object.kind(), x)?;
                return Ok(caps
                    .derive(caller, b, id, rights, (y != 0).then_some(y))?
                    .raw());
            }
            Op::VmoSeal => {
                if [y, z, n, p] != [0; 4] {
                    return Err(Error::Invalid);
                }
                caps.lookup(caller, id, Kind::CodeFactory, Rights::MANAGE)?;
                let source = x.try_into()?;
                let object = caps
                    .lookup(
                        caller,
                        source,
                        Kind::Vmo,
                        Rights::MANAGE | Rights::READ | Rights::MAP | Rights::DERIVE,
                    )?
                    .object;
                caps.store_mut().vm.can_seal(object)?;
                // The exclusive dispatch borrow spans both operations. No
                // new alias can appear between preflight and commit.
                let result = caps.issue_code(caller, b, id, source)?;
                caps.store_mut()
                    .vm
                    .seal(object)
                    .expect("checked exclusive seal");
                return Ok(result.raw());
            }
            Op::VmoCreate => {
                let budget = caps.lookup(caller, id, Kind::Budget, Rights::MANAGE)?;
                let owner = *caps.store_mut().budget.get(budget.object, Kind::Budget)?;
                let obj = caps.store_mut().vm.create(owner, budget.rights, x)?;
                let rights = Rights::READ
                    | Rights::WRITE
                    | Rights::MAP
                    | Rights::DERIVE
                    | Rights::REVOKE
                    | Rights::MANAGE;
                let cap = caps.grant(caller, b, obj, rights);
                caps.store_mut().vm.close(obj)?;
                return Ok(cap?.raw());
            }
            Op::VmMap | Op::VmProtect | Op::VmUnmap => {
                let space = caps.lookup(caller, id, Kind::AddressSpace, Rights::MAP)?;
                let object = caps.lookup(caller, x.try_into()?, Kind::Vmo, Rights::MAP)?;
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
                if y < quartz_abi::task::MAP_START
                    || y.checked_add(n).ok_or(Error::Invalid)? > quartz_abi::task::MAP_END
                {
                    return Err(Error::Denied);
                }
                let vm = &mut caps.store_mut().vm;
                if op == Op::VmMap {
                    vm.map_billed(g, [y, z, n], access()?, Some([space, object]), b)?;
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
                    caps.lookup(caller, id, Kind::Debug, Rights::WRITE)?;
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
                        .copy(b, _current, x, Buffer::FromUser(bytes))?;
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
