use xtask::qdbg::decode;
#[test]
fn ops_a5_bounded_offline_decoder() {
    let build = "0123456789abcdef";
    let panic =
        "[QZ:PANIC] file=timer.rs line=32 reason=invariant build=0123456789abcdef run=lab-1";
    assert!(decode(panic, build).is_ok());
    let entry = format!("firmware[QZ:ENTRY] build={build} run=lab-1");
    assert!(decode(&format!("{entry}\n{panic}"), build).is_ok());
    for malformed in [
        format!("{}\n{panic}", entry.replace(build, "0000000000000000")),
        format!("{}\n{panic}", entry.replace("lab-1", "lab-2")),
        format!("{entry}\n{entry}\n{panic}"),
        panic.replace("timer.rs", "../secret.rs"),
        panic.replace("invariant", "user-data"),
        panic.replace("32", "-1"),
        panic.replace("lab-1", "lab-1 extra"),
        panic.repeat(2),
        "a".repeat(1_048_577),
    ] {
        assert!(decode(&malformed, build).is_err());
    }
    assert!(decode(panic, "0123456789abcdee").is_err());
    let a = "[QZ:QDBG] task=12 state=blocked wait=event peer=13 pages=1 slots=1 queued=0 build=0123456789abcdef run=lab-1";
    let b = a
        .replace("blocked", "ready")
        .replace("event", "none")
        .replace("peer=13", "peer=0");
    assert!(decode(&format!("{a}\n{b}"), build).is_ok());
    for bad in [
        a.replace("peer=13", "peer=0"),
        b.replace("state=ready", "state=memory"),
        b.replace("slots=1", "slots=0x1234"),
        b.replace("lab-1", "lab-2"),
    ] {
        assert!(decode(&format!("{a}\n{bad}"), build).is_err());
    }
}
