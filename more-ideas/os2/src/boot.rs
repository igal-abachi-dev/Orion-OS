//! All firmware pointer handling and the transition to native execution.
use crate::io;
use core::ptr::{addr_of_mut, null_mut};
use orion::{graphics::Canvas, keyboard::Key};
use r_efi::efi::{
    self,
    protocols::{graphics_output as gop, simple_text_input as keyboard},
};

const CAP: usize = 1200 * 800;
static mut BACK: [u32; CAP] = [0; CAP];
static mut FRONT: [u32; CAP] = [0; CAP];
static mut MAP: [u64; 32768] = [0; 32768];
pub struct Display {
    pub canvas: Canvas<'static>,
    front: &'static mut [u32],
    base: *mut u32,
    stride: usize,
    rgb: bool,
    first: bool,
}
impl Display {
    /// SAFETY: called only once on the BSP with live UEFI boot services.
    pub unsafe fn open(bs: &efi::BootServices) -> Result<Self, efi::Status> {
        let mut ptr = null_mut();
        let mut guid = gop::PROTOCOL_GUID;
        // SAFETY: firmware returns a GOP interface on success, with the mode
        // and info fields valid until the next mode change.
        let (mode, info) = unsafe {
            let status = (bs.locate_protocol)(&mut guid, null_mut(), &mut ptr);
            if status.is_error() || ptr.is_null() {
                return Err(efi::Status::UNSUPPORTED);
            }
            let mode = &*(*ptr.cast::<gop::Protocol>()).mode;
            (mode, &*mode.info)
        };
        let (w, h, s) = (
            info.horizontal_resolution as usize,
            info.vertical_resolution as usize,
            info.pixels_per_scan_line as usize,
        );
        let base = mode.frame_buffer_base as usize;
        if info.pixel_format > 1
            || w < 800
            || h < 600
            || s < w
            || base == 0
            || !base.is_multiple_of(4)
            || s.checked_mul(h)
                .and_then(|n| n.checked_mul(4))
                .is_none_or(|n| n > mode.frame_buffer_size)
            || base.checked_add(mode.frame_buffer_size).is_none()
        {
            return Err(efi::Status::UNSUPPORTED);
        }
        let (width, height) = (w.min(1200), h.min(800));
        let offset = (h - height) / 2 * s + (w - width) / 2;
        // SAFETY: exclusive ownership of the static buffers from this point.
        let (back, front) = unsafe { (&mut *addr_of_mut!(BACK), &mut *addr_of_mut!(FRONT)) };
        let base = base as *mut u32;
        for y in 0..h {
            for x in 0..w {
                // SAFETY: dimensions, stride and framebuffer size checked above.
                unsafe { base.add(y * s + x).write_volatile(0x081122) }
            }
        }
        Ok(Self {
            canvas: Canvas {
                pixels: back,
                width,
                height,
            },
            front,
            base: base.wrapping_add(offset),
            stride: s,
            rgb: info.pixel_format == 0,
            first: true,
        })
    }
    pub fn present(&mut self) {
        let c = &self.canvas;
        for y in 0..c.height {
            for x in 0..c.width {
                let i = y * c.width + x;
                let color = c.pixels[i];
                if !self.first && self.front[i] == color {
                    continue;
                }
                self.front[i] = color;
                let pixel = if self.rgb {
                    color.swap_bytes() >> 8
                } else {
                    color
                };
                // SAFETY: the centered canvas is a subset of the validated mode.
                unsafe { self.base.add(y * self.stride + x).write_volatile(pixel) }
            }
        }
        self.first = false;
    }
}
pub unsafe fn firmware_key(input: *mut keyboard::Protocol) -> Option<Key> {
    let mut k = keyboard::InputKey::default();
    // SAFETY: input belongs to the active firmware console before handoff.
    if input.is_null() || unsafe { ((*input).read_key_stroke)(input, &mut k) }.is_error() {
        return None;
    }
    Some(match k.unicode_char {
        8 => Key::Backspace,
        13 => Key::Enter,
        9 => Key::Tab,
        32..=126 => Key::Char(k.unicode_char as u8),
        _ => match k.scan_code {
            1 => Key::Arrow(2),
            2 => Key::Arrow(3),
            3 => Key::Arrow(1),
            4 => Key::Arrow(0),
            11..=20 => Key::F(k.scan_code as u8 - 10),
            23 => Key::Esc,
            _ => return None,
        },
    })
}
/// SAFETY: BSP only, all firmware device calls are complete.
pub unsafe fn exit(handle: efi::Handle, bs: &efi::BootServices) {
    let (mut key, mut stride, mut ver) = (0, 0, 0);
    for _ in 0..3 {
        let mut size = 32768 * 8;
        // SAFETY: MAP is aligned, exclusive and size is in bytes. No allocations
        // or other boot services may intervene between these two calls.
        unsafe {
            let status = (bs.get_memory_map)(
                &mut size,
                addr_of_mut!(MAP).cast(),
                &mut key,
                &mut stride,
                &mut ver,
            );
            if status.is_error() {
                break;
            }
            let status = (bs.exit_boot_services)(handle, key);
            if status == efi::Status::SUCCESS {
                core::arch::asm!("cli", options(nostack, nomem));
                return;
            }
            if status != efi::Status::INVALID_PARAMETER {
                break;
            }
        }
    }
    io::trace("handoff failed");
    io::halt();
}
