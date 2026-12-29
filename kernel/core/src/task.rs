//! Task lifecycle and scheduling. The owner serializes transitions and tears down
//! mappings only after leaving the task's stack and address space.
pub mod dispatch;
mod registry;
use quartz_abi::{
    CapId, Error, Rights,
    task::{FAULT, STOPPED},
};
pub use registry::{Caller, Dispatch, Registry};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Death {
    Exit(u32),
    Fault {
        vector: u8,
        address: u64,
        error: u64,
    },
}
#[derive(Default, PartialEq, Eq)]
enum Execution {
    #[default]
    Suspended,
    Running,
    Halted,
}
#[derive(Clone, Copy)]
enum Report {
    Stopped,
    Death(Death),
}
/// A report remains queryable after delivery. Only a pending supervision
/// token defers teardown of an already halted thread.
#[derive(Default)]
pub struct Lifecycle {
    execution: Execution,
    report: Option<Report>,
    reply: Option<CapId>,
    delivered: bool,
}
impl Lifecycle {
    pub fn start(&mut self, rights: Rights) -> Result<(), Error> {
        rights.require(Rights::MANAGE)?;
        if self.execution != Execution::Suspended {
            return Err(Error::Busy);
        }
        self.execution = Execution::Running;
        Ok(())
    }
    pub(crate) fn running(&self) -> bool {
        self.execution == Execution::Running
    }
    pub fn finish(&mut self, death: Death, reply: Option<CapId>) -> Result<(), Error> {
        if !self.running() {
            return Err(Error::Busy);
        }
        if reply.is_some() && matches!(death, Death::Exit(_)) {
            return Err(Error::Invalid);
        }
        self.execution = Execution::Halted;
        self.report = Some(Report::Death(death));
        self.reply = reply;
        Ok(())
    }
    pub fn pending(&self) -> Option<CapId> {
        self.reply
    }
    pub fn terminal(&self) -> bool {
        self.execution == Execution::Halted && self.reply.is_none()
    }
    pub fn stop(&mut self, rights: Rights) -> Result<(), Error> {
        rights.require(Rights::MANAGE)?;
        if self.terminal() {
            return Err(Error::Stale);
        }
        self.execution = Execution::Halted;
        self.report.get_or_insert(Report::Stopped);
        self.reply = None;
        Ok(())
    }
    pub fn reply(&mut self, id: CapId, rights: Rights) -> Result<(), Error> {
        rights.require(Rights::CALL)?;
        if self.pending() != Some(id) {
            return Err(Error::Stale);
        }
        self.reply = None;
        Ok(())
    }
    pub fn delivered(&self) -> bool {
        self.delivered
    }
    /// Commit delivery only after a successful authorized read. The bit
    /// records whether anyone received the reason, independent of token use.
    pub fn deliver(&mut self, rights: Rights) -> Result<[u64; 4], Error> {
        let words = self.wait(rights)?;
        self.delivered = true;
        Ok(words)
    }
    pub fn wait(&self, rights: Rights) -> Result<[u64; 4], Error> {
        rights.require(Rights::WAIT)?;
        match self.report.ok_or(Error::Busy)? {
            Report::Stopped => Ok([STOPPED, 0, 0, 0]),
            Report::Death(Death::Exit(code)) => Ok([u64::from(code), 0, 0, 0]),
            Report::Death(Death::Fault {
                vector,
                address,
                error,
            }) => {
                let token = if rights.require(Rights::MANAGE).is_ok() {
                    self.reply.map_or(0, CapId::raw)
                } else {
                    0
                };
                Ok([FAULT + u64::from(vector), address, error, token])
            }
        }
    }
}
