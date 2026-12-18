//! A window onto the guest's screen. Windows reports keys as scan codes, which
//! is exactly what a PC keyboard controller speaks, so no translation is lost.
use crate::{dev::Devices, vm::Machine};
use std::ptr::{null, null_mut};
use std::sync::{Arc, Mutex, OnceLock};
use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

struct State {
    m: Arc<Machine>,
    d: Arc<Mutex<Devices>>,
    buttons: Mutex<u8>,
}
static STATE: OnceLock<State> = OnceLock::new();

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}

unsafe extern "system" fn handle(w: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let Some(s) = STATE.get() else { return unsafe { DefWindowProcW(w, msg, wp, lp) } };
    let mouse = |change: &dyn Fn(u8) -> u8, wheel: i8| {
        let mut b = s.buttons.lock().unwrap();
        *b = change(*b);
        let mut r = RECT { left: 0, top: 0, right: 1, bottom: 1 };
        unsafe { GetClientRect(w, &mut r) };
        let at = |v: i16, size: i32, guest: u32| (v as i32 * guest as i32 / size.max(1)).clamp(0, guest as i32 - 1);
        let pos = (wheel == 0).then(|| (at(lp as i16, r.right, s.m.width), at((lp >> 16) as i16, r.bottom, s.m.height)));
        s.d.lock().unwrap().point(*b, pos, wheel);
    };
    match msg {
        WM_KEYDOWN | WM_KEYUP | WM_SYSKEYDOWN | WM_SYSKEYUP => {
            let (code, ext, up) = ((lp >> 16) as u8, lp >> 24 & 1 != 0, lp >> 31 & 1 != 0);
            let mut v = if ext { vec![0xE0] } else { vec![] };
            v.push(code | (up as u8) << 7);
            s.d.lock().unwrap().key(&v);
            return 0;
        }
        WM_MOUSEMOVE => mouse(&|b| b, 0),
        WM_LBUTTONDOWN => {
            unsafe { windows_sys::Win32::UI::Input::KeyboardAndMouse::SetCapture(w) };
            mouse(&|b| b | 1, 0)
        }
        WM_LBUTTONUP => {
            unsafe { windows_sys::Win32::UI::Input::KeyboardAndMouse::ReleaseCapture() };
            mouse(&|b| b & !1, 0)
        }
        WM_RBUTTONDOWN => mouse(&|b| b | 2, 0),
        WM_RBUTTONUP => mouse(&|b| b & !2, 0),
        WM_MOUSEWHEEL => mouse(&|b| b, ((wp >> 16) as i16 / 120) as i8),
        // The guest draws its own pointer.
        WM_SETCURSOR if lp as u16 == HTCLIENT as u16 => {
            unsafe { SetCursor(null_mut()) };
            return 1;
        }
        WM_TIMER => unsafe {
            let dc = GetDC(w);
            let mut r = RECT { left: 0, top: 0, right: 0, bottom: 0 };
            GetClientRect(w, &mut r);
            let (gw, gh) = (s.m.width as i32, s.m.height as i32);
            let mut bi: BITMAPINFO = std::mem::zeroed();
            bi.bmiHeader.biSize = size_of::<BITMAPINFOHEADER>() as u32;
            (bi.bmiHeader.biWidth, bi.bmiHeader.biHeight) = (gw, -gh);
            (bi.bmiHeader.biPlanes, bi.bmiHeader.biBitCount) = (1, 32);
            let px = s.m.screenshot();
            SetStretchBltMode(dc, HALFTONE);
            StretchDIBits(dc, 0, 0, r.right, r.bottom, 0, 0, gw, gh, px.as_ptr() as _, &bi, DIB_RGB_COLORS, SRCCOPY);
            ReleaseDC(w, dc);
            return 0;
        },
        WM_DESTROY => {
            println!("[vm] window closed");
            std::process::exit(0)
        }
        _ => {}
    }
    unsafe { DefWindowProcW(w, msg, wp, lp) }
}

/// Open the window and process its messages. Runs on its own thread.
pub fn run(m: Arc<Machine>, d: Arc<Mutex<Devices>>) {
    let (w, h) = (m.width as i32, m.height as i32);
    let _ = STATE.set(State { m, d, buttons: Mutex::new(0) });
    // SAFETY: plain Win32 window creation; all pointers outlive the calls.
    unsafe {
        SetProcessDPIAware();
        let (class, title) = (wide("orion-vm"), wide("Orion"));
        let inst = GetModuleHandleW(null());
        let wc = WNDCLASSW {
            style: CS_HREDRAW | CS_VREDRAW,
            lpfnWndProc: Some(handle),
            cbClsExtra: 0,
            cbWndExtra: 0,
            hInstance: inst,
            hIcon: null_mut(),
            hCursor: null_mut(),
            hbrBackground: null_mut(),
            lpszMenuName: null(),
            lpszClassName: class.as_ptr(),
        };
        RegisterClassW(&wc);
        let mut r = RECT { left: 0, top: 0, right: w, bottom: h };
        AdjustWindowRect(&mut r, WS_OVERLAPPEDWINDOW, 0);
        let style = WS_OVERLAPPEDWINDOW | WS_VISIBLE;
        let (cw, ch) = (r.right - r.left, r.bottom - r.top);
        let win = CreateWindowExW(
            0, class.as_ptr(), title.as_ptr(), style, CW_USEDEFAULT, CW_USEDEFAULT, cw, ch, null_mut(), null_mut(), inst, null(),
        );
        if win.is_null() {
            return println!("[vm] cannot open a window; use --script or standard input");
        }
        SetTimer(win, 1, 16, None);
        let mut msg: MSG = std::mem::zeroed();
        while GetMessageW(&mut msg, null_mut(), 0, 0) > 0 {
            DispatchMessageW(&msg);
        }
    }
}

#[link(name = "user32")]
unsafe extern "system" {
    fn SetProcessDPIAware() -> i32;
}
