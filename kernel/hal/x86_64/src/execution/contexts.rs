//! Run the real entry path under independent roots. INT3 is a controlled
//! software interrupt here. Hardware preemption is covered by IPC-A2.
use super::*;
const CODE: u64 = 0x400000;

pub(super) fn prove<'a>(
    user: &'a mut User<'_>,
    pool: &'a Pool<'static>,
    b: &'a Budget<'a>,
) -> Checked<()> {
    let mut vm = Memory::new(pool, &mut *user);
    let spaces = [LAB, CHILD];
    let mut states = [xstate::State::new(b)?, xstate::State::new(b)?];
    let mut frames = [
        ring::Frame::new(CODE, STACK, 17, TLS),
        ring::Frame::new(CODE, STACK, 39, TLS),
    ];
    let fallback = handoff::fault() == 22;
    for space in spaces {
        install_probe(&mut vm, b, space)?;
    }
    for n in 0..4096 {
        let i = n % 2;
        vm.platform().switch(spaces[i])?;
        let f = &mut frames[i];
        entry::enter(&vm, spaces[i], f, &mut states[i])?;
        if fallback && n == 0 && f.vector == 7 {
            serial::line(format_args!("[QZ:XSTATE] trapped #NM"));
            return Ok(());
        }
        if fallback || f.vector != 3 || f.rbx != n as u64 / 2 + 1 || f.r15 != [17, 39][i] {
            serial::line(format_args!(
                "[QZ:CONTEXT] n={n} vector={} offset={}",
                f.vector,
                f.pc.wrapping_sub(CODE)
            ));
            return Err(Error::Invalid);
        }
    }
    vm.platform().switch(LAB)?;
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
    serial::line(format_args!(
        "[QZ:XSTATE] x87 sse avx tls 4096 switches clean"
    ));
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
