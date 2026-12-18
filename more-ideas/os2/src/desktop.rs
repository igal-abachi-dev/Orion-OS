use crate::agent::{self, MAX_REPLY, Provider};
use crate::kernel::{Handle, Kernel, Op, Task};
use crate::keyboard::Key;
use crate::storage::{self, Disk, File, Mount, Volume};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Screen {
    Install,
    Confirm,
    Login,
    Live,
    Home,
    Error,
}
#[derive(Clone, Copy)]
struct Body {
    file: File,
    index: usize,
    provider: Provider,
}
struct Session {
    roots: [Handle; 3],
    handles: [Handle; 3],
}
impl Session {
    fn open(k: &mut Kernel<Body>) -> Self {
        // At most one session. Three roots and their three children fit in 16 slots.
        let roots = [Op::Read, Op::Write, Op::Ask].map(|op| k.mint(op).unwrap());
        let handles = roots.map(|h| k.delegate(Task::Supervisor, h, Task::Desktop).unwrap());
        Self { roots, handles }
    }
}
pub trait Devices {
    type Drive: Disk;
    fn disk(&mut self) -> Option<&mut Self::Drive>;
    fn install(&mut self, pass: &[u8]) -> Option<Volume>;
    fn send(&mut self, packet: &[u8]) -> bool;
    fn trace(&self, event: &str);
}
pub struct Desktop {
    pub screen: Screen,
    pub live: bool,
    pub status: &'static str,
    pub field: File,
    first: File,
    discard_armed: bool,
    pub notes: [File; 2],
    pub dirty: [bool; 2],
    pub index: usize,
    pub agent_focus: bool,
    pub offsets: [(i32, i32); 2],
    pub provider: Provider,
    pub answer: [u8; MAX_REPLY],
    pub answer_len: usize,
    pub page: usize,
    pub waiting: bool,
    seq: u32,
    volume: Volume,
    session: Option<Session>,
    kernel: Kernel<Body>,
}
impl Desktop {
    pub fn start(mount: Option<Result<Mount, storage::Fault>>) -> Self {
        let (screen, volume) = match mount {
            Some(Ok(Mount::Setup)) => (Screen::Install, Volume::live()),
            Some(Ok(Mount::Ready(v))) => (Screen::Login, v),
            Some(Err(_)) => (Screen::Error, Volume::live()),
            None => (Screen::Live, Volume::live()),
        };
        Self {
            screen,
            live: screen == Screen::Live,
            status: "",
            field: File::default(),
            first: File::default(),
            discard_armed: false,
            notes: [File::default(); 2],
            dirty: [false; 2],
            index: 0,
            agent_focus: false,
            offsets: [(0, 0); 2],
            provider: Provider::Claude,
            answer: [0; MAX_REPLY],
            answer_len: 0,
            page: 0,
            waiting: false,
            seq: 0,
            volume,
            session: None,
            kernel: Kernel::default(),
        }
    }
    fn unlock(&mut self, dev: &mut impl Devices) {
        self.session = Some(Session::open(&mut self.kernel));
        self.screen = Screen::Home;
        self.field = File::default();
        self.index = 0;
        self.agent_focus = false;
        self.call(Op::Read, dev);
        self.status = if self.live {
            "Live session   /   Files stay in RAM"
        } else {
            "Session unlocked"
        };
        dev.trace("desktop");
    }
    fn lock(&mut self, dev: &mut impl Devices) {
        if let Some(s) = self.session.take() {
            for root in s.roots {
                self.kernel.revoke(root)
            }
        }
        self.screen = if self.live {
            Screen::Live
        } else {
            Screen::Login
        };
        self.notes = [File::default(); 2];
        self.dirty = [false; 2];
        self.answer.fill(0);
        self.answer_len = 0;
        self.waiting = false;
        self.field = File::default();
        self.status = "";
        dev.trace("locked");
    }
    fn call(&mut self, op: Op, dev: &mut impl Devices) {
        let Some(s) = &self.session else { return };
        let h = s.handles[match op {
            Op::Read => 0,
            Op::Write => 1,
            Op::Ask => 2,
        }];
        let body = Body {
            file: if op == Op::Ask {
                self.field
            } else {
                self.notes[self.index]
            },
            index: self.index,
            provider: self.provider,
        };
        if self.kernel.send(Task::Desktop, h, op, body).is_err() {
            self.status = "Access denied";
            return;
        }
        match self.kernel.dispatch() {
            Some((Task::Files, Op::Read, _)) => self.notes = self.volume.files,
            Some((Task::Files, Op::Write, b)) => {
                if self.live {
                    self.volume.files[b.index] = b.file;
                    self.status = "Saved in RAM";
                } else if dev
                    .disk()
                    .is_some_and(|d| self.volume.save(d, b.index, b.file).is_ok())
                {
                    self.status = "Saved to disk";
                    dev.trace("saved");
                } else {
                    self.status = "Save failed   /   Check disk";
                    return;
                }
                self.dirty[b.index] = false;
            }
            Some((Task::Agent, Op::Ask, b)) => {
                if self.live {
                    self.status = "Relay unavailable in live mode";
                    return;
                }
                self.seq = self.seq.wrapping_add(1);
                let mut frame = [0; 1514];
                if agent::request(&mut frame, self.seq, b.provider, b.file.bytes())
                    .is_some_and(|p| dev.send(p))
                {
                    self.waiting = true;
                    self.status = "Waiting for host relay   /   F5 cancels";
                    self.answer_len = 0;
                    self.page = 0;
                    dev.trace("sent");
                } else {
                    self.status = "Network unavailable or empty prompt"
                }
            }
            _ => self.status = "Request rejected",
        }
    }
    pub fn receive(&mut self, frame: &[u8]) -> bool {
        if self.screen != Screen::Home || !self.waiting {
            return false;
        }
        let Some(body) = agent::response(frame, self.seq) else {
            return false;
        };
        self.answer[..body.len()].copy_from_slice(body);
        self.answer_len = body.len();
        self.waiting = false;
        self.status = "Reply received   /   F6 cycles pages";
        true
    }
    fn auth(&mut self, key: Key, dev: &mut impl Devices) {
        match (self.screen, key) {
            (Screen::Live, Key::Enter) => self.unlock(dev),
            (Screen::Live | Screen::Error, _) => (),
            (Screen::Install, Key::Enter) => {
                if self.field.bytes().len() < 8 {
                    self.status = "Use at least 8 characters";
                    return;
                }
                self.first = core::mem::take(&mut self.field);
                self.screen = Screen::Confirm;
                self.status = "";
            }
            (Screen::Confirm, Key::Esc) => {
                self.screen = Screen::Install;
                self.field = File::default();
                self.first = File::default();
                self.status = "";
            }
            (Screen::Confirm, Key::Enter) => {
                if self.first != self.field {
                    self.field = File::default();
                    self.status = "Passwords differ   /   Esc restarts";
                    return;
                }
                let installed = dev.install(self.field.bytes());
                self.first = File::default();
                self.field = File::default();
                if let Some(v) = installed {
                    self.volume = v;
                    self.screen = Screen::Login;
                    self.status = "Installed   /   Sign in to continue";
                    dev.trace("installed")
                } else {
                    self.screen = Screen::Error;
                    dev.trace("install failed")
                }
            }
            (Screen::Login, Key::Enter) => {
                let ok = self.volume.unlock(self.field.bytes());
                self.field = File::default();
                if ok {
                    self.unlock(dev)
                } else {
                    self.status = "Incorrect password";
                    dev.trace("rejected")
                }
            }
            (_, Key::Char(c)) => {
                if self.field.bytes().len() < 32 {
                    self.field.push(c);
                    self.status = ""
                } else {
                    self.status = "32 character limit"
                }
            }
            (_, Key::Backspace) => self.field.pop(),
            _ => (),
        }
    }
    pub fn key(&mut self, k: Key, dev: &mut impl Devices) {
        if self.screen != Screen::Home {
            self.auth(k, dev);
            return;
        }
        let focus = self.agent_focus;
        let confirmed = core::mem::take(&mut self.discard_armed);
        if confirmed {
            self.status = "";
        }
        match k {
            Key::Esc if self.dirty.iter().any(|b| *b) && !confirmed => {
                self.discard_armed = true;
                self.status = "Unsaved edits   /   Esc again discards"
            }
            Key::Esc => self.lock(dev),
            Key::F(4) if focus && !self.waiting => {
                self.field = File::default();
                self.status = ""
            }
            Key::Tab => self.agent_focus = !focus,
            Key::F(2) => {
                self.agent_focus = false;
                self.index ^= 1
            }
            Key::F(3) if !self.waiting => {
                self.agent_focus = true;
                self.provider.toggle();
                self.answer_len = 0;
                self.page = 0
            }
            Key::F(5) if self.waiting => {
                self.waiting = false;
                self.status = "Stopped waiting   /   Request may still run"
            }
            Key::F(6) if self.answer_len > 0 => {
                self.page = (self.page + 1) % self.answer_len.div_ceil(200)
            }
            Key::Arrow(d) => {
                let (x, y) = &mut self.offsets[focus as usize];
                *x = (*x
                    + match d {
                        0 => -20,
                        1 => 20,
                        _ => 0,
                    })
                .clamp(-260, 260);
                *y = (*y
                    + match d {
                        2 => -20,
                        3 => 20,
                        _ => 0,
                    })
                .clamp(-140, 140);
            }
            Key::Enter if !focus => self.call(Op::Write, dev),
            Key::Enter if !self.waiting => self.call(Op::Ask, dev),
            Key::Char(_) | Key::Backspace if !focus || !self.waiting => {
                self.status = "";
                let f = if focus {
                    &mut self.field
                } else {
                    self.dirty[self.index] = true;
                    &mut self.notes[self.index]
                };
                if let Key::Char(c) = k {
                    f.push(c)
                } else {
                    f.pop()
                }
            }
            _ => (),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    struct Offline;
    impl Disk for Offline {
        fn read(&mut self, _: u32) -> Result<storage::Sector, storage::Fault> {
            panic!("unexpected read")
        }
        fn write(&mut self, _: u32, _: &storage::Sector) -> Result<(), storage::Fault> {
            panic!("unexpected write")
        }
        fn flush(&mut self) -> Result<(), storage::Fault> {
            panic!("unexpected flush")
        }
    }
    impl Devices for Offline {
        type Drive = Self;
        fn disk(&mut self) -> Option<&mut Self> {
            panic!("unexpected disk access")
        }
        fn install(&mut self, _: &[u8]) -> Option<Volume> {
            panic!("unexpected installation")
        }
        fn send(&mut self, _: &[u8]) -> bool {
            panic!("unexpected network access")
        }
        fn trace(&self, _: &str) {}
    }
    #[test]
    fn live_sessions_revoke_handles_and_keep_only_committed_notes() {
        let mut ui = Desktop::start(None);
        for _ in 0..20 {
            ui.key(Key::Enter, &mut Offline);
            let old = ui.session.as_ref().unwrap().handles[0];
            ui.key(Key::Char(b'a'), &mut Offline);
            ui.key(Key::Enter, &mut Offline);
            ui.key(Key::Char(b'b'), &mut Offline);
            ui.key(Key::Esc, &mut Offline);
            assert_eq!(ui.screen, Screen::Home);
            ui.key(Key::Esc, &mut Offline);
            assert_eq!(ui.screen, Screen::Live);
            assert_eq!(ui.notes[0].bytes(), b"");
            assert!(ui.kernel.delegate(Task::Desktop, old, Task::Agent).is_err());
        }
        ui.key(Key::Enter, &mut Offline);
        assert_eq!(ui.notes[0].bytes(), &[b'a'; 20]);
        ui.key(Key::Tab, &mut Offline);
        ui.key(Key::Char(b'X'), &mut Offline);
        ui.key(Key::Enter, &mut Offline);
        assert!(!ui.waiting);
    }
    #[test]
    fn setup_checks_confirmation_before_any_device_write() {
        let mut ui = Desktop::start(Some(Ok(Mount::Setup)));
        ui.key(Key::Enter, &mut Offline);
        assert_eq!(ui.screen, Screen::Install);
        for b in b"disposable" {
            ui.key(Key::Char(*b), &mut Offline)
        }
        ui.key(Key::Enter, &mut Offline);
        ui.key(Key::Char(b'x'), &mut Offline);
        ui.key(Key::Enter, &mut Offline);
        assert_eq!(ui.screen, Screen::Confirm);
        assert!(ui.field.bytes().is_empty());
        ui.key(Key::Esc, &mut Offline);
        assert_eq!(ui.screen, Screen::Install);
        assert!(ui.first.bytes().is_empty());
    }
}
