//! Run the real entry path under independent roots. INT3 is a controlled
//! software interrupt here. Hardware preemption is covered by IPC-A2.
use super::*;
use crate::mmu::user::RELOADS;
use core::sync::atomic::Ordering;
const CODE: u64 = 0x400000;

pub(super) fn prove<'a>(
    user: &'a mut User<'_>,
    pool: &'a Pool<'static>,
    b: &'a Budget<'a>,
) -> Checked<()> {
    let mut vm = Memory::new(pool, &mut *user);
    let spaces = [LAB, CHILD];
    let cpu = vm.platform().cpu()?;
    let mut states = [xstate::State::new(b, cpu)?, xstate::State::new(b, cpu)?];
    let mut frames = [
        ring::Frame::new(CODE, STACK, 17, TLS),
        ring::Frame::new(CODE, STACK, 39, TLS),
    ];
    let fallback = handoff::fault() == 22;
    for space in spaces {
        install_probe(&mut vm, b, space)?;
    }
    let paired = matches!(handoff::fault(), 24..=26);
    let queries = xstate::QUERIES.load(Ordering::Relaxed);
    let writes = RELOADS.load(Ordering::Relaxed);
    let mut visits = [0u64; 2];
    for n in 0..4096 {
        let i = if paired { (n / 2) % 2 } else { n % 2 };
        visits[i] += 1;
        vm.platform().switch(spaces[i])?;
        let f = &mut frames[i];
        entry::enter(&vm, spaces[i], f, &mut states[i])?;
        if fallback && n == 0 && f.vector == 7 {
            serial::line(format_args!("[QZ:XSTATE] trapped #NM"));
            return Ok(());
        }
        if fallback || f.vector != 3 || f.rbx != visits[i] || f.r15 != [17, 39][i] {
            serial::line(format_args!(
                "[QZ:CONTEXT] n={n} vector={} offset={}",
                f.vector,
                f.pc.wrapping_sub(CODE)
            ));
            return Err(Error::Invalid);
        }
    }
    let cpuid = xstate::QUERIES.load(Ordering::Relaxed) - queries;
    let cr3 = RELOADS.load(Ordering::Relaxed) - writes;
    if paired && (queries == 0 || cpuid != 0 || cr3 != 2048) {
        return Err(Error::Invalid);
    }
    vm.platform().switch(LAB)?;
    if paired {
        remap(&mut vm, b)?;
    }
    // Tear down both roots before reusing the context slot. The probe
    // checks every TLS and stack word before writing any test patterns.
    drop(vm);
    let mut vm = Memory::new(pool, user);
    install_probe(&mut vm, b, LAB)?;
    states[0].reset();
    let mut fresh = ring::Frame::new(CODE, STACK, 61, TLS);
    entry::enter(&vm, LAB, &mut fresh, &mut states[0])?;
    if fresh.vector != 3 || fresh.rbx != 1 || fresh.r15 != 61 {
        return Err(Error::Denied);
    }
    if paired {
        serial::line(format_args!(
            "[QZ:SWITCH] entries=4096 cpuid={cpuid} cr3={cr3} invalidated"
        ));
    } else {
        serial::line(format_args!(
            "[QZ:XSTATE] x87 sse avx tls 4096 switches clean"
        ));
    }
    Ok(())
}

fn install_probe<'a>(
    vm: &mut Memory<'a, '_>,
    b: &'a Budget<'a>,
    space: quartz_core::hal::Space,
) -> Checked<()> {
    vm.platform().switch(space)?;
    load_into(vm, b, space, CODE, PAGE, ring::probe(), Access::ReadExecute)?;
    for address in [TLS, STACK - PAGE] {
        load_into(vm, b, space, address, PAGE, &[], Access::ReadWrite)?;
    }
    Ok(())
}

// Warm a writable translation, retain its old frame, then replace the mapping
// at the same address. A stale translation would expose the old sentinel.
fn remap<'a>(vm: &mut Memory<'a, '_>, b: &'a Budget<'a>) -> Checked<()> {
    use quartz_core::{hal::Buffer, vm::MapGrant};
    let writes = RELOADS.load(Ordering::Relaxed);
    let mut held = None;
    for expected in [0x73, 0] {
        let id = vm.create(b, Rights::MANAGE, PAGE)?;
        let grant = MapGrant::new(
            LAB,
            Rights::MAP,
            id,
            Rights::MAP | Rights::READ | Rights::WRITE,
        )?;
        vm.map(grant, SCRATCH, 0, PAGE, Access::ReadWrite)?;
        vm.platform().switch(LAB)?;
        if expected != 0 {
            vm.copy(b, LAB, SCRATCH, Buffer::ToUser(&[expected]))?;
        }
        let mut byte = [0xff];
        vm.copy(b, LAB, SCRATCH, Buffer::FromUser(&mut byte))?;
        if byte != [expected] || RELOADS.load(Ordering::Relaxed) != writes {
            return Err(Error::Invalid);
        }
        vm.unmap(grant, SCRATCH, PAGE)?;
        if let Some(old) = held.replace(id) {
            vm.close(old)?;
        }
    }
    vm.close(held.ok_or(Error::Invalid)?)
}
