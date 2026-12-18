//! Windows. Applications draw into private memory and copy finished regions
//! to a surface shared with the compositor; decorations, focus, stacking and
//! the pointer belong to the compositor alone.
use alloc::{string::String, vec, vec::Vec};
use ostd::{Client, Error, Mapping, Mem, Notif, Result};
use serde::{Deserialize, Serialize};

/// Registry classes of the `win` service.
pub const CLASS_APP: u16 = 1;
/// May create panels and lock screens and manage other windows.
pub const CLASS_SHELL: u16 = 2;

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Debug)]
pub enum Kind {
    Normal,
    /// Docked at the bottom of the screen, above everything. Shell only.
    Panel,
    /// Undecorated, at a fixed place above normal windows. Shell only.
    Popup { x: i32, y: i32 },
    /// Covers the screen and captures all input. Shell only.
    Lock,
}

#[derive(Serialize, Deserialize)]
pub enum Req {
    /// Attach a notification to signal when events are waiting. Replies with
    /// [`Created`] and the surface.
    Create { title: String, w: u32, h: u32, kind: Kind },
    Present { id: u32, x: u32, y: u32, w: u32, h: u32 },
    Events { id: u32 },
    Title { id: u32, title: String },
    /// After [`Ev::Resize`]: fetch the new surface.
    Surface { id: u32 },
    Close { id: u32 },
    /// Screen size; replies with the shared font file as well.
    Screen,
    // --- shell only ---
    List,
    Activate { id: u32 },
    Minimize { id: u32 },
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug)]
pub struct Created {
    pub id: u32,
    pub w: u32,
    pub h: u32,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct Info {
    pub id: u32,
    pub title: String,
    pub active: bool,
    pub minimized: bool,
}

pub const SHIFT: u8 = 1;
pub const CTRL: u8 = 2;
pub const ALT: u8 = 4;
pub const SUPER: u8 = 8;

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq)]
pub enum Ev {
    Key { code: u8, ch: Option<char>, mods: u8 },
    Move { x: i32, y: i32 },
    Down { x: i32, y: i32, button: u8 },
    Up { x: i32, y: i32, button: u8 },
    Wheel(i32),
    Leave,
    Resize { w: u32, h: u32 },
    Focus(bool),
    Close,
    /// Shell only: the set of windows or the active one changed.
    Windows,
    /// Shell only: the launcher key was pressed.
    Launcher,
}

pub struct Window {
    c: Client,
    pub id: u32,
    pub w: u32,
    pub h: u32,
    surface: Mapping,
}

impl Window {
    /// `wake` is signalled with bit 0 whenever events arrive.
    pub fn open(c: Client, title: &str, w: u32, h: u32, kind: Kind, wake: &Notif) -> Result<Window> {
        let q = Req::Create { title: title.into(), w, h, kind };
        let (r, mut hs): (Created, _) = c.call_with(&q, vec![wake.sender()?])?;
        let surface = hs.pop().map(Mem).ok_or(Error::Protocol)?.map()?;
        Ok(Window { c, id: r.id, w: r.w, h: r.h, surface })
    }
    /// The system font file, shared read-only by the compositor.
    pub fn fonts(c: &Client) -> Result<(u32, u32, &'static [u8])> {
        let ((w, h), mut hs): ((u32, u32), _) = c.call_with(&Req::Screen, vec![])?;
        Ok((w, h, hs.pop().map(Mem).ok_or(Error::Protocol)?.map_ro()?.leak_immutable()))
    }
    pub fn events(&self) -> Vec<Ev> {
        self.c.call(&Req::Events { id: self.id }).unwrap_or_default()
    }
    /// Adopt the size announced by [`Ev::Resize`].
    pub fn resized(&mut self) -> Result<()> {
        let (r, mut hs): (Created, _) = self.c.call_with(&Req::Surface { id: self.id }, vec![])?;
        self.surface = hs.pop().map(Mem).ok_or(Error::Protocol)?.map()?;
        (self.w, self.h) = (r.w, r.h);
        Ok(())
    }
    /// Publish a whole frame of `w * h` pixels.
    pub fn present(&self, px: &[u32]) {
        self.present_rect(px, 0, 0, self.w, self.h);
    }
    pub fn present_rect(&self, px: &[u32], x: u32, y: u32, w: u32, h: u32) {
        let (w, h) = (w.min(self.w.saturating_sub(x)), h.min(self.h.saturating_sub(y)));
        for row in y..y + h {
            let at = (row * self.w + x) as usize;
            self.surface.write_u32s(at * 4, &px[at..at + w as usize]);
        }
        let _ = self.c.call::<_, ()>(&Req::Present { id: self.id, x, y, w, h });
    }
    pub fn set_title(&self, t: &str) {
        let _ = self.c.call::<_, ()>(&Req::Title { id: self.id, title: t.into() });
    }
    pub fn close(self) {
        let _ = self.c.call::<_, ()>(&Req::Close { id: self.id });
    }
}
