//! Commands and built-in cases implemented in later modules.

use crate::cases::Outcome;
use crate::exit::Exit;

/// Dispatch commands beyond the core set. `None` means unknown.
pub fn dispatch(_cmd: &str, _rest: &[String]) -> Option<Exit> {
    None
}

/// Run a built-in (boot) case.
pub fn run_builtin(name: &str, _arch: Option<&str>) -> Outcome {
    Outcome::Blocked(format!("built-in case `{name}` is not registered"))
}
