#![cfg_attr(target_os = "uefi", no_std, no_main)]
#[cfg(not(target_os = "uefi"))]
fn main() {
    println!("Build the EFI image with python tools/orion.py build");
}

#[cfg(target_os = "uefi")]
mod ata;
#[cfg(target_os = "uefi")]
mod boot;
#[cfg(target_os = "uefi")]
mod io;
#[cfg(target_os = "uefi")]
mod ne2000;

#[cfg(target_os = "uefi")]
mod native {
    use crate::{ata::Ata, boot, boot::Display, io, ne2000::Nic};
    use orion::{
        desktop::{Desktop, Devices, Screen},
        keyboard::{Key, Keyboard},
        storage::{self, Volume},
    };
    use r_efi::efi;
    struct Pc {
        disk: Option<Ata>,
        nic: Option<Nic>,
    }
    impl Devices for Pc {
        type Drive = Ata;
        fn disk(&mut self) -> Option<&mut Ata> {
            self.disk.as_mut()
        }
        fn install(&mut self, pass: &[u8]) -> Option<Volume> {
            io::trace("installing");
            let mut src = Ata::source()
                .inspect_err(|_| io::trace("source probe"))
                .ok()?;
            storage::install(&mut src, self.disk.as_mut()?, pass)
                .inspect_err(|e| {
                    io::trace(match e {
                        storage::Fault::Io => "ata io",
                        storage::Fault::Unmarked => "unmarked",
                        _ => "corrupt",
                    })
                })
                .ok()
        }
        fn send(&mut self, packet: &[u8]) -> bool {
            self.nic.as_mut().is_some_and(|n| n.send(packet))
        }
        fn trace(&self, event: &str) {
            io::trace(event)
        }
    }

    #[unsafe(no_mangle)]
    pub unsafe extern "efiapi" fn efi_main(
        handle: efi::Handle,
        st: *mut efi::SystemTable,
    ) -> efi::Status {
        // SAFETY: UEFI provides the system table for the duration of boot services.
        let (bs, input) = unsafe { (&*(*st).boot_services, (*st).con_in) };
        let mut display = match unsafe { Display::open(bs) } {
            Ok(d) => d,
            Err(s) => return s,
        };
        // SAFETY: disable firmware watchdog during the optional interactive preview.
        unsafe { (bs.set_watchdog_timer)(0, 0, 0, core::ptr::null_mut()) };
        let sandbox = io::tcg();
        let mut pc = Pc {
            disk: None,
            nic: None,
        };
        if !sandbox {
            let mut desktop = Desktop::start(None);
            loop {
                display.canvas.draw(&desktop, true);
                display.present();
                let key = loop {
                    // SAFETY: services remain valid here, and only here.
                    if let Some(key) = unsafe { boot::firmware_key(input) } {
                        break key;
                    }
                    unsafe { (bs.stall)(10000) };
                };
                if desktop.screen == Screen::Live {
                    if key == Key::Esc {
                        return efi::Status::SUCCESS;
                    }
                    if key == Key::F(10) {
                        break;
                    }
                }
                desktop.key(key, &mut pc);
            }
        }
        // SAFETY: no further UEFI calls. Keep firmware identity mappings and
        // the image/stack reserved, without recycling any memory.
        unsafe { boot::exit(handle, bs) }
        io::trace("native");
        let mount = if sandbox {
            pc.disk = Ata::target().ok();
            pc.nic = Nic::init();
            if pc.nic.is_some() {
                io::trace("ne2000")
            }
            Some(
                pc.disk
                    .as_mut()
                    .ok_or(storage::Fault::Unmarked)
                    .and_then(storage::mount),
            )
        } else {
            None
        };
        let mut desktop = Desktop::start(mount);
        let mut keyboard = Keyboard::default();
        let mut packet = [0; 1514];
        let mut dirty = true;
        let mut last_screen = None;
        loop {
            if dirty {
                display.canvas.draw(&desktop, false);
                display.present();
                dirty = false;
                if last_screen != Some(desktop.screen) {
                    last_screen = Some(desktop.screen);
                    match desktop.screen {
                        Screen::Install => io::trace("setup"),
                        Screen::Login => io::trace("login"),
                        Screen::Error => io::trace("disk error"),
                        _ => (),
                    }
                }
            }
            while let Some(byte) = io::key() {
                if let Some(key) = keyboard.feed(byte) {
                    desktop.key(key, &mut pc);
                    dirty = true;
                }
            }
            if let Some(n) = pc.nic.as_mut().and_then(|nic| nic.poll(&mut packet))
                && desktop.receive(&packet[..n])
            {
                io::trace("reply");
                dirty = true
            }
            core::hint::spin_loop();
        }
    }
    #[panic_handler]
    fn panic(_: &core::panic::PanicInfo) -> ! {
        io::trace("panic");
        io::halt()
    }
}
