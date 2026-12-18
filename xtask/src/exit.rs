//! Distinct process results so scripts and CI can tell *why* a command stopped.

use std::process::ExitCode;

/// Every `cargo xtask` exit status. The numbers are part of the harness contract.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Exit {
    /// Everything requested passed.
    Ok = 0,
    /// A check ran and failed.
    Failed = 1,
    /// Bad command line: unknown command, option or missing argument.
    Usage = 2,
    /// `--case` named an ID that is not in the manifest.
    UnknownCase = 3,
    /// The selection ran no tests at all. An empty run never counts as a pass.
    EmptySelection = 4,
    /// An environment prerequisite is missing. The check is skipped and stays open.
    Blocked = 5,
    /// The case manifest or an input manifest is malformed.
    Manifest = 6,
}

impl Exit {
    /// Numeric process status.
    pub fn code(self) -> u8 {
        self as u8
    }
}

impl From<Exit> for ExitCode {
    fn from(e: Exit) -> ExitCode {
        ExitCode::from(e.code())
    }
}
