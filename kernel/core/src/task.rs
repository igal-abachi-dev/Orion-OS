//! One cooperative task. The owner serializes transitions and tears down
//! mappings only after leaving the task's stack and address space.
use quartz_abi::{
    CapId, Error, Rights,
    task::{FAULT, STOPPED},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Death {
    Exit(u32),
    Fault {
        vector: u8,
        address: u64,
        error: u64,
    },
}
#[derive(Default)]
enum State {
    #[default]
    Suspended,
    Running,
    Stopped,
    Report {
        death: Death,
        reply: Option<CapId>,
    },
}
#[derive(Default)]
pub struct Lifecycle(State);
impl Lifecycle {
    pub fn start(&mut self, rights: Rights) -> Result<(), Error> {
        rights.require(Rights::MANAGE)?;
        if !matches!(self.0, State::Suspended) {
            return Err(Error::Busy);
        }
        self.0 = State::Running;
        Ok(())
    }
    pub fn finish(&mut self, death: Death, reply: Option<CapId>) -> Result<(), Error> {
        if !matches!(self.0, State::Running) {
            return Err(Error::Busy);
        }
        if reply.is_some() && matches!(death, Death::Exit(_)) {
            return Err(Error::Invalid);
        }
        self.0 = State::Report { death, reply };
        Ok(())
    }
    pub fn pending(&self) -> Option<CapId> {
        match self.0 {
            State::Report { reply, .. } => reply,
            _ => None,
        }
    }
    pub fn terminal(&self) -> bool {
        matches!(self.0, State::Stopped | State::Report { reply: None, .. })
    }
    pub fn stop(&mut self, rights: Rights) -> Result<(), Error> {
        rights.require(Rights::MANAGE)?;
        match &mut self.0 {
            State::Suspended | State::Running => self.0 = State::Stopped,
            State::Report { reply, .. } if reply.is_some() => *reply = None,
            _ => return Err(Error::Stale),
        }
        Ok(())
    }
    pub fn reply(&mut self, id: CapId, rights: Rights) -> Result<(), Error> {
        rights.require(Rights::CALL)?;
        if self.pending() != Some(id) {
            return Err(Error::Stale);
        }
        if let State::Report { reply, .. } = &mut self.0 {
            *reply = None
        }
        Ok(())
    }
    pub fn wait(&self, rights: Rights) -> Result<[u64; 4], Error> {
        rights.require(Rights::WAIT)?;
        match self.0 {
            State::Running | State::Suspended => Err(Error::Busy),
            State::Stopped => Ok([STOPPED, 0, 0, 0]),
            State::Report {
                death: Death::Exit(code),
                ..
            } => Ok([u64::from(code), 0, 0, 0]),
            State::Report {
                death:
                    Death::Fault {
                        vector,
                        address,
                        error,
                    },
                reply,
            } => {
                let token = if rights.require(Rights::MANAGE).is_ok() {
                    reply.map_or(0, CapId::raw)
                } else {
                    0
                };
                Ok([FAULT + u64::from(vector), address, error, token])
            }
        }
    }
}
