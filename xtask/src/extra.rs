//! Commands and built-in cases implemented in later modules.

use crate::cases::Outcome;
use crate::exit::Exit;

/// Dispatch commands beyond the core set. `None` means unknown.
pub fn dispatch(cmd: &str, rest: &[String]) -> Option<Exit> {
    match cmd {
        "__fake-qemu" => {
            let code = crate::qemu::fake::fake_qemu_main(rest.first().map(String::as_str).unwrap_or("ok"));
            std::process::exit(code)
        }
        _ => None,
    }
}

/// Run a built-in (boot) case.
pub fn run_builtin(name: &str, arch: Option<&str>) -> Outcome {
    let root = crate::repo::root();
    match (name, arch) {
        ("lab-c5", Some(a)) => crate::qemu::boot::lab_c5(&root, a),
        _ => Outcome::Blocked(format!("built-in case `{name}` is not registered")),
    }
}
