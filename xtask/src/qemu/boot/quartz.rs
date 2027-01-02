use super::*;
use crate::qemu::argv::DriveSpec;
use crate::{
    evidence::{Assertion, Mode, Record, Store},
    image,
};

pub(super) fn quartz_expectation(id: &str, markers: &[&str]) -> Expectation {
    let mut e = Expectation::new(markers);
    e.run_id = Some(id.into());
    e.boot_start = Some("[QZ:ENTRY]".into());
    e.quiet_period = Duration::from_millis(750);
    e.deadline = Duration::from_secs(30);
    e.progress_timeout = Duration::from_secs(18);
    e
}

#[test]
fn boot_c6_missing_or_foreign_stage_cannot_close_gate() {
    let e = quartz_expectation("lab", &["[QZ:ENTRY]", "[QZ:BOOT]"]);
    let data = "[QZ:ENTRY] build=aa run=lab\n[QZ:BOOT] build=aa run=lab\n";
    assert!(exact_trace(data, &e, "aa"));
    for bad in [
        data.replace("build=aa", "build=ab"),
        data.replace("run=lab", "run=old"),
        data.replace("[QZ:ENTRY]", ""),
        format!("{data}{data}"),
        format!("{data}[QZ:FAULT] build=aa run=lab\n"),
    ] {
        assert!(!exact_trace(&bad, &e, "aa"));
    }
}

#[test]
fn user_g4_exact_boot_outcomes() {
    for marker in [
        "[QZ:INIT] restricted exit=0",
        "[QZ:HALT] unqualified CPU",
        "[QZ:PROCESSES] concurrent=2 foreign=denied fault=6 survivor=0 reclaimed rollback",
        "[QZ:SWITCH] entries=4096 cpuid=0 cr3=2048 invalidated",
    ] {
        let e = quartz_expectation("lab", &["[QZ:ENTRY]", marker]);
        let data = format!("[QZ:ENTRY] build=aa run=lab\n{marker} build=aa run=lab\n");
        assert!(exact_trace(&data, &e, "aa"));
        for extra in ["1", " extra"] {
            assert!(!exact_trace(
                &data.replace(marker, &format!("{marker}{extra}")),
                &e,
                "aa"
            ));
        }
    }
}

#[test]
fn user_f11_reject_unstamped_panic_output() {
    let e = quartz_expectation(
        "lab",
        &[
            "[QZ:ENTRY]",
            "[QZ:PANIC] file=lib.rs line=1 reason=injected",
        ],
    );
    let data = "firmware[QZ:ENTRY] build=aa run=lab\r\n[QZ:PANIC] file=lib.rs line=1 reason=injected build=aa run=lab\r\n";
    assert!(exact_trace(data, &e, "aa"));
    for extra in ["extra\n", "extra", "\n", "\0"] {
        assert!(!exact_trace(
            &data.replace("[QZ:PANIC]", &format!("{extra}[QZ:PANIC]")),
            &e,
            "aa"
        ));
        assert!(!exact_trace(&format!("{data}{extra}"), &e, "aa"));
    }
}

fn exact_trace(data: &str, e: &Expectation, build: &str) -> bool {
    let Some(run) = e.run_id.as_deref() else {
        return false;
    };
    let suffix = format!(" build={build} run={run}");
    if e.markers.iter().any(|m| m.starts_with("[QZ:PANIC]")) {
        // Firmware escape sequences may precede ENTRY. From that point
        // on, reject even unmarked output around the panic record.
        let Some(start) = data.find("[QZ:ENTRY]") else {
            return false;
        };
        if !data[start..]
            .lines()
            .eq(e.markers.iter().map(|m| format!("{m}{suffix}")))
        {
            return false;
        }
    }
    let mut observed = data.lines().filter_map(|s| s.find("[QZ:").map(|p| &s[p..]));
    for marker in &e.markers {
        let Some(line) = observed.next() else {
            return false;
        };
        let isolation_record = marker.starts_with("[QZ:DEATH]")
            || marker.starts_with("[QZ:PANIC]")
            || marker.starts_with("[QZ:HEARTBEAT]")
            || marker.starts_with("[QZ:DISPATCH]")
            || marker.starts_with("[QZ:SWITCH]")
            || marker.starts_with("[QZ:PROCESSES]")
            || marker.starts_with("[QZ:PROCLOAD]")
            || marker.starts_with("[QZ:THREADS]")
            || marker.starts_with("[QZ:GROUP]")
            || marker == "[QZ:INIT] restricted exit=0"
            || marker == "[QZ:HALT] unqualified CPU"
            || marker.starts_with("[QZ:DENY]")
            || marker == "[QZ:LOG] stardust online"
            || marker.starts_with("[QZ:IPC] readonly")
            || marker == "[QZ:USER]";
        if isolation_record && line.strip_suffix(&suffix) != Some(marker.as_str()) {
            return false;
        }
        if !line.starts_with(marker)
            || !line.ends_with(&suffix)
            || line.matches("[QZ:").count() != 1
        {
            return false;
        }
    }
    observed.next().is_none()
}

fn stamp(elf: &mut [u8], id: &str) -> Result<(), String> {
    image::inspect(elf)?;
    if id.is_empty()
        || id.len() >= 40
        || !id.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'-')
    {
        return Err("invalid run ID".into());
    }
    let offset = u64::from_le_bytes(elf[128..136].try_into().unwrap()) as usize;
    let size = u64::from_le_bytes(elf[152..160].try_into().unwrap()) as usize;
    let ro = &mut elf[offset..offset + size];
    if !ro.starts_with(b"Quartz\0\0lab") || ro.len() < 72 || ro[11..72].iter().any(|b| *b != 0) {
        return Err("missing run identity".into());
    }
    ro[8..72].fill(0);
    ro[8..8 + id.len()].copy_from_slice(id.as_bytes());
    Ok(())
}

fn without_kernel(root: &Path, run: &RunRoot) -> Result<DriveSpec, String> {
    let inputs = image::live::verified(root)?;
    let path = image::media::build(
        run,
        &[
            ("BOOTX64.EFI", &inputs["limine-binary/BOOTX64.EFI"]),
            ("limine.conf", image::live::CONFIG),
            ("BOOT.QZA", &image::live::programs(true)?),
            ("LICENSE", &inputs["limine-binary/LICENSE"]),
            ("NOTICES.TXT", &inputs["limine-binary/3RDPARTY.md"]),
        ],
    )
    .map_err(|e| e.to_string())?;
    if image::media::read_tree(&path)
        .map_err(|e| e.to_string())?
        .contains_key("EFI/BOOT/QUARTZ.ELF")
    {
        return Err("negative image contains ELF".into());
    }
    Ok(DriveSpec {
        id: "live".into(),
        path,
        readonly: true,
    })
}

#[test]
fn mem_c2_probe_needs_exact_fault() {
    let e = quartz_expectation("1", &["[QZ:MMU]", "[QZ:PROBE] guard error=0"]);
    let good = "[QZ:MMU] build=a run=1\n[QZ:PROBE] guard error=0 build=a run=1\n";
    assert!(exact_trace(good, &e, "a"));
    assert!(!exact_trace(&good.replace("error=0", "error=3"), &e, "a"));
    assert!(!exact_trace(&good.replace("guard", "alias"), &e, "a"));
}

fn add_child_markers(e: &mut Expectation) {
    let guard = "guard pf=4";
    let reasons = [
        "exit code=42",
        "stopped",
        guard,
        guard,
        guard,
        guard,
        "kernel pf=5",
        "device gp=0",
        "x87 nm=0",
        "sse nm=0",
        "umip gp=0",
        "tsd gp=0",
        "exit code=42",
    ];
    for (i, reason) in reasons.into_iter().enumerate() {
        e.markers
            .push(format!("[QZ:DEATH] child={} {reason}", i + 1));
        e.markers
            .push(format!("[QZ:HEARTBEAT] init child={} reclaimed", i + 1));
    }
}

#[test]
fn user_d6_dispatch_counts_are_exact() {
    let marker = "[QZ:DISPATCH] started=12 completed=12 child-traps=36";
    let e = quartz_expectation("1", &[marker]);
    assert!(exact_trace(&format!("{marker} build=a run=1\n"), &e, "a"));
    assert!(!exact_trace(&format!("{marker}0 build=a run=1\n"), &e, "a"));
}
#[test]
fn user_c5_require_every_reason_heartbeat_and_final_marker() {
    let mut e = quartz_expectation("1", &[]);
    add_child_markers(&mut e);
    e.markers.push("[QZ:USER]".into());
    let data = e
        .markers
        .iter()
        .map(|s| format!("{s} build=a run=1\n"))
        .collect::<String>();
    assert!(exact_trace(&data, &e, "a"));
    for line in data.lines() {
        assert!(!exact_trace(&data.replace(line, ""), &e, "a"));
        assert!(!exact_trace(
            &data.replace(line, &format!("{line}\n{line}")),
            &e,
            "a"
        ));
    }
    for bad in [
        data.replace("kernel pf=5", "kernel pf=50"),
        data.replace("guard pf=4", "guard pf=5"),
        data.replace("child=8 reclaimed", "child=7 reclaimed"),
        data.replace("device gp=0", "early exit"),
        data.replace("[QZ:USER]", "[QZ:USER] failed"),
    ] {
        assert!(!exact_trace(&bad, &e, "a"));
    }
}
fn vendor_mask(serial: &str, vendor: &str) -> Option<u8> {
    let prefix = format!("[QZ:VENDOR] {vendor} policy=");
    let value = serial
        .lines()
        .find_map(|s| s.strip_prefix(&prefix))?
        .split_once(" build=")?
        .0;
    match value.as_bytes() {
        [n @ b'0'..=b'3'] => Some(n - b'0'),
        _ => None,
    }
}
#[test]
fn user_f10_vendor_mask_is_exact() {
    let line = "[QZ:VENDOR] Amd policy=1 build=foo run=test";
    assert_eq!(vendor_mask(line, "Amd"), Some(1));
    assert_eq!(vendor_mask(line, "Intel"), None);
    for bad in ["4", "01", "1 extra", "-1"] {
        assert_eq!(vendor_mask(&line.replace('1', bad), "Amd"), None);
    }
}
#[test]
fn ipc_b5_validate_latency() {
    let row = "[QZ:HANDOFF] fast=1 p50=8 p95=10 p99=11 batch64=40 cpu=8 switches=256 direct=256 idle=0 pairs=386 ibpb=0 mask=0 build=abc run=test";
    assert_eq!(handoff_sample(row), Some(1));
    for (from, to) in [
        ("p95=10", "p95=6"),
        ("direct=256", "direct=0"),
        ("mask=0", "mask=1"),
        ("cpu=8", "cpu=0"),
        ("pairs=386", "pairs=1"),
        ("switches=256", "switches=255"),
    ] {
        assert_eq!(handoff_sample(&row.replace(from, to)), None);
    }
}
#[test]
fn ipc_c2_ring_counts_require_one_complete_sample() {
    let row = "[QZ:RING] batch=64 bytes=1500 rounds=16 data=16 credit=15 p99=8 build=abc run=test";
    assert_eq!(ring_sample(row, 52), Some(()));
    assert_eq!(ring_sample(row, 51), None);
    assert_eq!(ring_sample(&format!("{row}\n{row}"), 52), None);
    for (old, new) in [
        ("credit=15", "credit=16"),
        ("data=16", "data=0"),
        ("p99=8", "p99=0"),
        ("bytes=1500", "bytes=64"),
        ("rounds=16", "rounds=1"),
    ] {
        assert_eq!(ring_sample(&row.replace(old, new), 52), None);
    }
}
fn add_recovery_markers(e: &mut Expectation) {
    e.markers.extend(
        [
            "[QZ:LOG] stardust online",
            "[QZ:DENY] vmo write",
            "[QZ:DENY] disk control",
            "[QZ:IPC] readonly revoked peer-gone reconnected reclaimed",
        ]
        .map(String::from),
    );
}
#[test]
fn ipc_c5_requires_both_denials_and_final_recovery() {
    let mut e = quartz_expectation("lab", &[]);
    add_recovery_markers(&mut e);
    let expected = [
        "[QZ:LOG] stardust online",
        "[QZ:DENY] vmo write",
        "[QZ:DENY] disk control",
        "[QZ:IPC] readonly revoked peer-gone reconnected reclaimed",
    ];
    let check = |rows: &[&str]| {
        exact_trace(
            &rows
                .iter()
                .map(|s| format!("{s} build=aa run=lab\n"))
                .collect::<String>(),
            &e,
            "aa",
        )
    };
    assert!(check(&expected));
    for i in 0..expected.len() {
        let mut partial = expected.to_vec();
        partial.remove(i);
        assert!(!check(&partial));
        let mut forged = expected;
        forged[i] = match i {
            1 => "[QZ:DENY] vmo write skipped",
            2 => "[QZ:DENY] disk control skipped",
            _ => "unexpected",
        };
        assert!(!check(&forged));
    }
}
#[test]
fn ipc_c6_reconnect_evidence_is_complete_and_bounded() {
    let good = "[QZ:STRESS] seed=6c31 rounds=1000 unmapped=1000 balanced=1000 phases=333,328,339 us=1,2,3,4 build=b run=r";
    assert!(stress_sample(good).is_some());
    for bad in [
        good.replace("333,328,339", "332,329,339"),
        good.replace("1,2,3,4", "1,2,23189,23190"),
        good.replace("1,2,3,4", "1,2,3,130609"),
        good.replace("balanced=1000", "balanced=999"),
        good.replace("1,2,3,4", "1,3,2,4"),
        good.replace("1,2,3,4", "1,2,3,999999999"),
        good.replace("unmapped=1000", "unmapped=999"),
        format!("{good}\n{good}"),
    ] {
        assert!(stress_sample(&bad).is_none(), "{bad}");
    }
}
fn stress_sample(serial: &str) -> Option<()> {
    let mut lines = serial.lines().filter(|l| l.contains("[QZ:STRESS]"));
    let row = lines
        .next()?
        .strip_prefix("[QZ:STRESS] seed=6c31 rounds=1000 unmapped=1000 balanced=1000 phases=")?;
    let (phases, tail) = row.split_once(" us=")?;
    let (times, _) = tail.split_once(" build=")?;
    let parse = |s: &str| {
        s.split(',')
            .map(str::parse::<u32>)
            .collect::<Result<Vec<_>, _>>()
            .ok()
    };
    let phases = parse(phases)?;
    let times = parse(times)?;
    (lines.next().is_none()
        && phases == [333,328,339]
        && times.len() == 4
        && times.is_sorted()
        && times[0] > 0
        // Q35 baseline with scheduling margins in ipc-recovery.md.
        && times[2] <= 4*5797 && times[3] <= 16*8163)
        .then_some(())
}
fn ring_sample(serial: &str, variant: u8) -> Option<()> {
    let mut rows = serial.lines().filter_map(|s| s.strip_prefix("[QZ:RING] "));
    let mut fields = rows
        .next()?
        .split_once(" build=")?
        .0
        .split_ascii_whitespace();
    let mut value = |key: &str| fields.next()?.strip_prefix(key)?.parse::<u64>().ok();
    let batch = value("batch=")?;
    let bytes = value("bytes=")?;
    let rounds = value("rounds=")?;
    let data = value("data=")?;
    let credit = value("credit=")?;
    let tail = value("p99=")?;
    (matches!(
        (variant, batch, bytes, credit),
        (51, 1, 64, 0) | (52, 64, 1500, 0..=15)
    ) && rounds == 16
        && (1..=16).contains(&data)
        && tail > 0
        && fields.next().is_none()
        && rows.next().is_none())
    .then_some(())
}
fn handoff_sample(row: &str) -> Option<u8> {
    let mut fields = row
        .strip_prefix("[QZ:HANDOFF] ")?
        .split_once(" build=")?
        .0
        .split_ascii_whitespace();
    let mut value = |key: &str| fields.next()?.strip_prefix(key)?.parse::<u64>().ok();
    let fast = value("fast=")?;
    let p50 = value("p50=")?;
    let p95 = value("p95=")?;
    let p99 = value("p99=")?;
    let batch = value("batch64=")?;
    let cpu = value("cpu=")?;
    let switches = value("switches=")?;
    let direct = value("direct=")?;
    let _idle = value("idle=")?;
    let pairs = value("pairs=")?;
    let ibpb = value("ibpb=")?;
    let mask = value("mask=")?;
    (fields.next().is_none()
        && fast <= 1
        && p50 > 0
        && p50 <= p95
        && p95 <= p99
        && batch > 0
        && cpu > 0
        && switches == 256
        && pairs >= 385
        && direct <= switches
        && (direct != 0) == (fast == 1)
        && mask < 4
        && ibpb == pairs.checked_mul(2 * (mask & 1))?)
    .then_some(fast as u8)
}
fn cpu_sample(serial: &str) -> Option<(u8, u64)> {
    let fields = serial
        .lines()
        .find_map(|s| s.strip_prefix("[QZ:CPU] tsd pce-off policy="))?
        .split_once(" build=")?
        .0;
    let (policy, ticks) = fields.split_once(" ticks64=")?;
    let mask = policy.parse::<u8>().ok()?;
    let time = ticks.parse::<u64>().ok()?;
    (mask < 4 && time > 0).then_some((mask, time))
}
#[test]
fn user_e7_validate_cpu_sample() {
    let sample = "[QZ:CPU] tsd pce-off policy=0 ticks64=42 build=aa run=test";
    assert_eq!(cpu_sample(sample), Some((0, 42)));
    assert_eq!(cpu_sample(&sample.replace("=0", "=4")), None);
    assert_eq!(cpu_sample(&sample.replace("=42", "=0")), None);
}
struct LayoutSample {
    image: String,
    stamp: String,
    tag: String,
}
fn check(
    root: &Path,
    case: &str,
    tools: &Toolset,
    variant: u8,
    previous: &mut Option<LayoutSample>,
) -> Result<(), String> {
    let bare = case == "USER-G4"
        || matches!(
            case,
            "USER-D2" | "USER-F3" | "USER-F4" | "USER-E8" | "OPS-A4" | "USER-F11" | "OPS-A5"
        ) && variant == 9;
    let negative = matches!(variant, 29 | 30)
        || variant != 0
            && variant != 39
            && !case.starts_with("IPC-")
            && !matches!(
                case,
                "USER-G3" | "USER-G5" | "USER-G8" | "USER-G9" | "USER-G10"
            )
            && variant != 18
            && !bare
            && !matches!(case, "USER-E6" | "USER-F10" | "USER-E1" | "USER-E4");
    let isolation = !bare && !case.starts_with("BOOT-");
    let out = root.join("out/runs");
    let run = RunRoot::create(&out, case)?;
    let mut elf = image::build_kernel(
        root,
        !bare,
        !bare
            && (case.starts_with("USER-") || case == "IPC-C5")
            && case != "USER-F11"
            && case != "USER-B3"
            && !matches!(case, "USER-C1")
            && variant != 8,
    )?;
    if matches!(case, "USER-F3" | "USER-F4" | "USER-E8" | "USER-G4") {
        for needle in [
            "[QZ:DISPATCH]",
            "load fault injection",
            "missing denial trace",
            "[QZ:CHILD]",
            "[QZ:USER]",
        ] {
            if elf.windows(needle.len()).any(|w| w == needle.as_bytes()) == bare {
                return Err(format!("wrong lab evidence profile for {needle}"));
            }
        }
    }
    let build = crate::hashing::sha256_hex(&elf);
    if matches!(case, "OPS-A4" | "USER-F11" | "OPS-A5")
        && bare
        && ["injected failure", "[QZ:PANIC] file=", "[QZ:QDBG]"]
            .iter()
            .any(|s| elf.windows(s.len()).any(|w| w == s.as_bytes()))
    {
        return Err("lab panic detail in bare image".into());
    }
    let repeat = previous.is_some();
    // E6 compares byte-identical media. The host still creates a fresh
    // serial log, vars copy, run directory and evidence record per boot.
    let stamp_id = previous
        .as_ref()
        .map_or(run.run_id(), |s| s.stamp.as_str())
        .to_owned();
    stamp(&mut elf, &stamp_id)?;
    let off = u64::from_le_bytes(elf[128..136].try_into().unwrap()) as usize;
    elf[off + 48..off + 64].copy_from_slice(&build.as_bytes()[..16]);
    if bare {
        elf[off + 70] = 9;
        stamp_fault(
            &mut elf,
            if matches!(case, "OPS-A4" | "USER-F11" | "OPS-A5") {
                17
            } else {
                2
            },
        );
    }
    let (drive, expectation) = if matches!(case, "OPS-A4" | "USER-F11" | "OPS-A5")
        && !bare
        && variant != 39
    {
        stamp_fault(&mut elf, 17);
        let mut e = quartz_expectation(&stamp_id, &["[QZ:ENTRY]"]);
        e.fault = Some("[QZ:PANIC] file=lib.rs line=".into());
        e.panic_patterns.push("[QZ:BOOT]".into());
        (image::live::package(root, &run, &elf, true)?, e)
    } else if isolation {
        let stage = match case {
            "USER-F8" | "MEM-C2" => 1,
            "MEM-C3" => 2,
            "MEM-C4" => 3,
            "USER-B3" => 4,
            "OPS-A5" | "USER-C1" | "IPC-A1" | "IPC-A2" | "IPC-A3" | "IPC-B1" | "IPC-B2"
            | "IPC-B3" | "IPC-B4" | "IPC-B5" | "IPC-C1" | "IPC-C2" | "IPC-C3" | "IPC-C4"
            | "IPC-C5" | "IPC-C6" | "USER-G3" | "USER-G5" | "USER-G9" => 5,
            "USER-C2" => 6,
            "USER-E8" if variant == 18 => 7,
            "USER-C3" | "USER-E4" => 7,
            "USER-C4" => 8,
            "USER-F4" | "USER-F3" | "USER-D2" | "USER-D3" | "USER-D4" | "USER-D6" | "USER-E6"
            | "USER-E1" | "USER-F10" | "USER-E7" | "USER-C5" | "USER-E8" | "USER-G8"
            | "USER-G10" => 9,
            _ => return Err("unknown isolation stage".into()),
        };
        elf[off + 70] = stage;
        stamp_fault(&mut elf, variant);
        let mut e = quartz_expectation(
            &stamp_id,
            &[
                "[QZ:ENTRY]",
                "[QZ:MEM] pages=",
                "[QZ:ARCHIVE]",
                "[QZ:TRAP] vector=3",
                "[QZ:RESUME]",
                "[QZ:TICK] 1 ",
                "[QZ:TICK] 2 ",
                "[QZ:TICK] 3 ",
                "[QZ:DISPLAY] ready",
                "[QZ:BOOT]",
                "[QZ:MMU] rx ro-nx rw-nx wp",
            ],
        );
        e.markers[2] = format!(
            "[QZ:ARCHIVE] {}",
            crate::hashing::sha256_hex(&image::live::programs(!bare)?)
        );
        e.panic_patterns
            .extend(["[QZ:HALT]".into(), "[QZ:FAULT]".into()]);
        if case == "USER-E6" {
            e.markers.insert(2, "[QZ:KASLR] tag=".into());
        }
        if case == "USER-E1" {
            e.markers
                .push("[QZ:TABLES] 645 shared quota rollback reclaimed".into());
        }
        if stage >= 2 {
            e.markers
                .push("[QZ:VMO] shared protected rollback unmapped".into());
        }
        if stage >= 3 {
            e.markers.push(
                "[QZ:COPY] cross-page bounds permissions busy released ac-clear fixup cross-root"
                    .into(),
            );
        }
        if case == "USER-F10" {
            let vendor = if variant == 15 { "Intel" } else { "Amd" };
            e.markers.push(format!("[QZ:VENDOR] {vendor} policy="));
        }
        if case == "USER-E7" {
            e.markers.push("[QZ:CPU] tsd pce-off".into());
        }
        if case == "IPC-C5" {
            add_recovery_markers(&mut e);
        }
        if case == "IPC-C6" {
            e.deadline = Duration::from_secs(240);
            e.progress_timeout = Duration::from_secs(210);
            e.markers.push(
                "[QZ:STRESS] seed=6c31 rounds=1000 unmapped=1000 balanced=1000 phases=".into(),
            );
        }
        if case == "IPC-C4" {
            e.markers.push(
                "[QZ:RESTART] named siblings fault stale discarded=1 reconnected ceiling subtree"
                    .into(),
            );
        }
        if case == "IPC-C3" {
            e.markers
                .push("[QZ:REVOKE] alias gone queued cancelled sibling live".into());
        }
        if case == "IPC-C2" {
            let (batch, size) = if variant == 51 { (1, 64) } else { (64, 1500) };
            e.markers.push(format!(
                "[QZ:RING] batch={batch} bytes={size} rounds=16 data="
            ));
        }
        if case == "IPC-C1" {
            e.markers
                .push("[QZ:FUTEX] aliases compare timeout wake".into());
        }
        if case == "IPC-B5" {
            for i in [0, 1] {
                e.markers.push(format!(
                    "[QZ:HANDOFF] fast={} ",
                    i ^ u8::from(variant == 49)
                ));
            }
        }
        if case == "IPC-B4" && variant == 47 {
            e.markers
                .push("[QZ:INHERIT] reserve exhausted stale reply".into());
        }
        if case == "IPC-B4" && variant == 46 {
            e.markers
                .push("[QZ:INHERIT] input server display cycle rejected".into());
        }
        if case == "IPC-B3" {
            e.markers
                .push(format!("[QZ:CANCEL] scenario={variant} peers=2"));
        }
        if case == "IPC-B2" {
            e.markers
                .push("[QZ:GRANT] pair moved query rollback revoke reclaimed".into());
        }
        if case == "IPC-B1" {
            for i in [0, 1] {
                e.markers.push(format!(
                    "[QZ:IPC] delayed={} entries=34 cold_ns=",
                    i ^ u8::from(variant == 41)
                ));
            }
        }
        if variant == 39 {
            e.markers.push("[QZ:QDBG] task=".into());
            e.markers.push("[QZ:QDBG] task=".into());
        }
        if case == "IPC-A3" || variant == 39 {
            e.markers
                .push("[QZ:EVENT] clock ro batch revoke peer-gone timeout idle recovered pending stale expired".into());
        }
        if case == "IPC-A2" {
            e.markers.push(
                "[QZ:SCHED] preempt=32 workers=2 yield blocked stopped idle watchdog spurious"
                    .into(),
            );
        }
        if case == "USER-G9" {
            e.markers.push(
                "[QZ:THREADS] shared-root tls registers preempt guard reused reclaimed".into(),
            );
        }
        if variant == 36 {
            e.markers.push("[QZ:SCALE] unrelated=8000 reclaimed".into());
        } else if case == "USER-G5" {
            e.markers.push(
                "[QZ:PROCESSES] concurrent=2 foreign=denied fault=6 survivor=0 reclaimed rollback"
                    .into(),
            );
        }
        if case == "USER-G3" {
            e.markers
                .push("[QZ:SWITCH] entries=4096 cpuid=0 cr3=2048 invalidated".into());
        }
        if case == "IPC-A1" {
            e.markers.push(if variant == 22 {
                "[QZ:XSTATE] trapped #NM".into()
            } else {
                "[QZ:XSTATE] x87 sse avx tls 4096 switches clean".into()
            });
        }
        if stage >= 6 && variant != 8 {
            e.markers.push("[QZ:LOG] init alive".into());
        }
        if variant == 18 {
            e.markers
                .push("[QZ:VMO-CHILD] typed wait denied exit=42 reclaimed".into());
        }
        if stage >= 9 {
            add_child_markers(&mut e);
            let dispatch = match variant {
                34 => {
                    e.markers
                        .push("[QZ:GROUP] processes=3 workers=2 yields=256 each reclaimed".into());
                    "[QZ:DISPATCH] started=13 completed=12 stopped=1 child-traps=41 async local preempted"
                }
                35 => "[QZ:DISPATCH] started=13 completed=13 rejected=1 child-traps=36 survivor",
                _ => "[QZ:DISPATCH] started=12 completed=12 child-traps=36",
            };
            e.markers.push(dispatch.into());
        }
        if stage >= 4 {
            e.markers
                .push("[QZ:INIT] bss stack tls bootstrap grants rollback".into());
        }
        if stage >= 5 {
            e.markers
                .push("[QZ:RING3] cpl3 syscall resumed invalid-return stopped".into());
        }
        if stage >= 6 {
            if variant == 8 {
                e.markers.push("[QZ:LOG] disabled".into());
            }
            e.markers
                .push("[QZ:ABI] caps vmo invalid denied unsupported".into());
        }
        if stage >= 7 {
            e.markers
                .push("[QZ:CHILD] private-root explicit-grant started once".into());
        }
        if stage >= 8 {
            e.markers
                .push("[QZ:EXIT] normal stopped guard stale-reply reclaimed".into());
        }
        if case == "USER-G8" {
            e.markers
                .push("[QZ:PROCLOAD] sealed private-data retired=16".into());
        }
        if stage >= 9 {
            e.markers.push("[QZ:USER]".into());
        }
        match variant {
            12 => e.markers.extend([
                "[QZ:IST] nmi stack".into(),
                "[QZ:IST] nested machine-check stack".into(),
            ]),
            7 => e.markers.push("[QZ:PROBE] unmapped error=0".into()),
            5 => e.markers.push("[QZ:PROBE] guard error=0".into()),
            6 => e.markers.push("[QZ:PROBE] alias error=3".into()),
            _ => {}
        }
        (image::live::package(root, &run, &elf, !bare)?, e)
    } else if case == "BOOT-C6" && negative {
        stamp_fault(&mut elf, 1);
        let mut e = quartz_expectation(run.run_id(), &["[QZ:ENTRY]", "[QZ:HALT] range"]);
        e.panic_patterns
            .extend(["[QZ:MEM]".into(), "[QZ:BOOT]".into()]);
        (image::live::package(root, &run, &elf, !bare)?, e)
    } else if case != "BOOT-C1" {
        let mut e = if negative && case == "BOOT-C2" {
            stamp_fault(&mut elf, 1);
            let mut e = quartz_expectation(run.run_id(), &["[QZ:ENTRY]", "[QZ:HALT] range"]);
            e.panic_patterns
                .extend(["[QZ:MEM]".into(), "[QZ:BOOT]".into()]);
            e
        } else {
            let mut e = quartz_expectation(
                run.run_id(),
                &["[QZ:ENTRY]", "[QZ:MEM] pages=", "[QZ:ARCHIVE]"],
            );
            e.panic_patterns
                .extend(["[QZ:HALT]".into(), "[QZ:MEM] pages=0".into()]);
            e
        };
        if !negative || case != "BOOT-C2" {
            e.markers[2] = format!(
                "[QZ:ARCHIVE] {}",
                crate::hashing::sha256_hex(&image::live::programs(!bare)?)
            );
        }
        if bare {
            e.panic_patterns.extend([
                "[QZ:TRAP]".into(),
                "[QZ:RESUME]".into(),
                "[QZ:FAULT]".into(),
            ]);
        } else if case >= "BOOT-C3" {
            e.markers
                .extend(["[QZ:TRAP] vector=3".into(), "[QZ:RESUME]".into()]);
            if negative && case == "BOOT-C3" {
                stamp_fault(&mut elf, 2);
                e.markers.push("[QZ:FAULT] vector=14 pc=+".into());
                e.panic_patterns.push("[QZ:BOOT]".into());
            } else {
                e.panic_patterns.push("[QZ:FAULT]".into());
            }
        }
        if case >= "BOOT-C4" {
            if negative && case == "BOOT-C4" {
                stamp_fault(&mut elf, 3);
                e.panic_patterns.retain(|p| p != "[QZ:HALT]");
                e.markers.push("[QZ:HALT] calibration".into());
                e.panic_patterns
                    .extend(["[QZ:TICK]".into(), "[QZ:BOOT]".into()]);
            } else {
                for n in 1..=3 {
                    e.markers.push(format!("[QZ:TICK] {n} "));
                }
            }
        }
        if case >= "BOOT-C5" {
            if negative && !bare {
                stamp_fault(&mut elf, 4);
                e.markers.push("[QZ:DISPLAY] serial".into());
            } else {
                e.markers.push("[QZ:DISPLAY] ready".into());
            }
        }
        if bare || case == "BOOT-C6" {
            e.markers.push("[QZ:BOOT]".into());
        }
        if bare {
            e.markers.push("[QZ:MMU] rx ro-nx rw-nx wp".into());
            if matches!(variant, 29 | 30) {
                e.panic_patterns.retain(|p| p != "[QZ:HALT]");
                e.panic_patterns.push("[QZ:INIT]".into());
                e.markers.push("[QZ:HALT] unqualified CPU".into());
            } else {
                e.markers.push("[QZ:INIT] restricted exit=0".into());
            }
        }
        (image::live::package(root, &run, &elf, !bare)?, e)
    } else if negative {
        let mut e = Expectation::new(&["BdsDxe: starting"]);
        e.quiet_period = Duration::from_secs(6);
        e.panic_patterns.push("[QZ:ENTRY]".into());
        e.deadline = Duration::from_secs(25);
        (without_kernel(root, &run)?, e)
    } else {
        (
            image::live::package(root, &run, &elf, !bare)?,
            quartz_expectation(run.run_id(), &["[QZ:ENTRY]"]),
        )
    };
    let guard = HashGuard::new(&drive.path).map_err(|e| e.to_string())?;
    use crate::qemu::argv::X86Model;
    let plan = Plan {
        x86_model: match variant {
            13 | 19 | 24 | 27 => X86Model::Milan,
            14 | 20 | 25 | 28 | 37 => X86Model::Turin,
            15 | 21 | 26 | 38 | 41 => X86Model::GraniteRapids,
            22 => X86Model::NoXsave,
            29 => X86Model::Unqualified,
            30 => X86Model::NoArchCaps,
            _ if bare => X86Model::Milan,
            _ => X86Model::Max,
        },
        root,
        out: &out,
        case,
        arch: Arch::X86_64,
        expectation,
    };
    println!("{} {} negative={negative}", case, run.run_id());
    let mut sample = None;
    let mut observed_vendor = None;
    let result = launch(&plan, tools, &run, Some(drive)).and_then(|rep| {
        if bare || case == "BOOT-C6" || isolation {
            let serial = std::fs::read_to_string(&rep.serial_log)
                .map_err(|e| BootError::Setup(e.to_string()))?;
            if case == "USER-E6" {
                let tag = serial
                    .lines()
                    .find_map(|l| l.strip_prefix("[QZ:KASLR] tag="))
                    .and_then(|s| s.split_once(" build="))
                    .map(|p| p.0)
                    .filter(|t| t.len() == 16 && t.bytes().all(|x| x.is_ascii_hexdigit()))
                    .ok_or_else(|| BootError::GuestEvent("missing layout evidence".into()))?;
                if previous
                    .as_ref()
                    .is_some_and(|prior| prior.image != guard.sha256() || prior.tag == tag)
                {
                    return Err(BootError::GuestEvent(
                        "disk image changed or layout repeated".into(),
                    ));
                }
                *previous = Some(LayoutSample {
                    stamp: stamp_id.clone(),
                    image: guard.sha256().into(),
                    tag: tag.into(),
                });
            }
            if case == "USER-F10" {
                let vendor = if variant == 15 { "Intel" } else { "Amd" };
                let mask = vendor_mask(&serial, vendor)
                    .ok_or_else(|| BootError::GuestEvent("missing CPU policy".into()))?;
                observed_vendor = Some((vendor, mask));
            }
            if case == "USER-E7" {
                sample = Some(
                    cpu_sample(&serial)
                        .ok_or_else(|| BootError::GuestEvent("invalid CPU sample".into()))?,
                );
            }
            if case=="IPC-C6" && stress_sample(&serial).is_none(){
                return Err(BootError::GuestEvent("invalid restart distribution".into()));
            }
            if case=="IPC-C2" && ring_sample(&serial,variant).is_none(){
                return Err(BootError::GuestEvent("invalid ring metrics".into()));
            }
            if case=="IPC-B5" {
                let mut modes=serial.lines().filter_map(handoff_sample);
                let first=u8::from(variant==49);
                if modes.next()!=Some(first) || modes.next()!=Some(first^1) || modes.next().is_some(){
                    return Err(BootError::GuestEvent("invalid handoff metrics".into()));
                }
            }
            if case=="IPC-B1"{
                let samples=serial.lines().filter(|s|s.starts_with("[QZ:IPC] ")).filter(|line|{
                    let field=|key:&str|line.split_whitespace().find_map(|s|s.strip_prefix(key)?.parse::<u64>().ok());
                    matches!((field("cold_ns="),field("median_ns="),field("max_ns=")),(Some(1..),Some(median @ 1..),Some(max)) if max>=median)
                }).count();
                if samples!=2{return Err(BootError::GuestEvent("missing latency pairs".into()))}
            }
            if variant==36 {
                let sample=serial.lines().find_map(|s|s.strip_prefix("[QZ:SCALE] unrelated=8000 reclaimed "));
                let field=|key:&str| sample?.split_whitespace().find_map(|s|s.strip_prefix(key)?.parse::<u64>().ok());
                if !matches!((field("used="),field("charged="),field("largest="),field("revoke_ns="),field("warm_max_ns="),field("probe_pages=")),(Some(used),Some(billed),Some(1..),Some(1..),Some(1..),Some(129)) if used>1024 && billed>=used){
                    return Err(BootError::GuestEvent("invalid G6 occupancy or revoke sample".into()));
                }
            }
            let mut expected = plan.expectation.clone();
            if matches!(case, "OPS-A4" | "USER-F11" | "OPS-A5") && !bare && variant!=39 {
                let src = std::fs::read_to_string(root.join("kernel/hal/x86_64/src/lib.rs"))
                    .map_err(|e| BootError::Setup(e.to_string()))?;
                let line = src
                    .lines()
                    .position(|l| l.contains("panic!(\"injected failure\")"))
                    .ok_or_else(|| BootError::GuestEvent("no panic probe".into()))?
                    + 1;
                expected.markers.push(format!(
                    "[QZ:PANIC] file=lib.rs line={line} reason=injected"
                ));
            }
            if case=="OPS-A5" && !bare{
                let decoded=crate::qdbg::decode(&serial,&build[..16]).map_err(|e|BootError::GuestEvent(e.into()))?;
                if variant==39 {
                    if !matches!(&decoded[..],[a,b] if a.contains(" blocked wait event ") && b.contains(" ready wait none ") && a.split_once(" blocked").map(|x|x.0)==b.split_once(" ready").map(|x|x.0)){
                        return Err(BootError::GuestEvent("missing task transition".into()))
                    }
                }else if !matches!(&decoded[..],[p] if p.contains(" panic injected ")){
                    return Err(BootError::GuestEvent("missing decoded panic".into()))
                }
            }
            if !exact_trace(&serial, &expected, &build[..16]) {
                return Err(BootError::GuestEvent(
                    "unexpected boot sequence or build identity".into(),
                ));
            }
        }
        Ok(rep)
    });
    guard.verify()?;
    let ok = result.is_ok();
    let mut detail = match &result {
        Ok(rep) => format!("{} {:?} {:.2}s", rep.status, rep.matched, rep.seconds),
        Err(e) => e.to_string(),
    };
    if let Some(sample) = previous.as_ref()
        && ok
    {
        detail.push_str(&format!(" pair={} layout-tag={}", sample.stamp, sample.tag));
    }
    if let Some((vendor, mask)) = observed_vendor {
        detail.push_str(&format!(" vendor={vendor} policy={mask}"));
    }
    if let Some((policy, ticks)) = sample {
        detail.push_str(&format!(" policy={policy} ticks64={ticks}"));
    }
    let rec = Record {
        case_id: case.into(),
        subtasks: vec![case.into()],
        revision: repo::revision(root),
        input_hashes: [
            ("kernel".into(), build),
            ("image".into(), guard.sha256().into()),
            ("firmware".into(), tools.firmware.code.sha256.clone()),
            ("vars".into(), tools.firmware.vars.sha256.clone()),
            ("qemu".into(), tools.qemu_sha256.clone()),
        ]
        .into(),
        command: [
            "cargo",
            "xtask",
            "test-boot",
            "--arch",
            "x86_64",
            "--case",
            case,
        ]
        .map(String::from)
        .to_vec(),
        seed: if case == "IPC-C6" { 0x6c31 } else { 1 },
        target: "x86_64/q35".into(),
        mode: Mode::Qemu,
        assertions: vec![Assertion {
            name: match (case, negative) {
                ("USER-E8", _) if bare => "baseline-bare",
                ("USER-E8", _) if variant == 18 => "baseline-vmo",
                ("USER-E8", true) => "baseline-no-log",
                ("USER-E8", false) => "baseline-isolation",
                ("USER-E4", _) => "synthetic-vmo-child",
                ("USER-E1", _) => "frame-backed-tables",
                ("USER-F8", _) => "nested-ist",
                ("OPS-A4" | "USER-F11" | "OPS-A5", _) if bare => "bare-no-panic-detail",
                ("OPS-A5", _) if variant == 39 => "scoped-wait-snapshot",
                ("OPS-A4" | "USER-F11" | "OPS-A5", _) => "lab-panic-location",
                ("USER-F10" | "IPC-A1" | "IPC-A3" | "USER-G3" | "USER-G4", _) => {
                    plan.x86_model.name()
                }
                ("IPC-A2", _) => "timer-preemption",
                ("USER-E7", _) => "cpu-domain-controls",
                ("USER-E6", _) if !repeat => "kernel-layout-baseline",
                ("USER-E6", _) => "distinct-kernel-layout",
                ("MEM-C3", true) => "unmapped",
                ("USER-B3", false) => "init-image",
                ("USER-C1", false) => "ring3-return",
                ("USER-C2", false) => "syscall",
                ("USER-C2", true) => "no-debug",
                ("USER-C3", false) => "suspended-child",
                ("USER-C3", true) => "child-no-log",
                ("USER-C4", false) => "fault-reply",
                ("USER-F4" | "USER-F3" | "USER-D2", _) if bare => "bare-ignores-probes",
                (
                    "USER-F4" | "USER-F3" | "USER-D2" | "USER-D3" | "USER-D4" | "USER-D6"
                    | "USER-C5",
                    false,
                ) => "user-isolation",
                (
                    "USER-F4" | "USER-F3" | "USER-D2" | "USER-D3" | "USER-D4" | "USER-D6"
                    | "USER-C5",
                    true,
                ) => "user-isolation-no-log",
                ("IPC-C5", _) => "readonly-denials-revoke-reconnect",
                ("IPC-C6", _) => "seeded-revoke-restart",
                ("IPC-C4", _) => "supervised-restart",
                ("MEM-C4", false) => "user-copy",
                ("MEM-C3", false) => "shared-rollback",
                ("MEM-C2", _) => match variant {
                    5 => "guard",
                    6 => "alias",
                    _ => "page-walk",
                },
                ("BOOT-C1", true) => "missing-elf",
                ("BOOT-C1", false) => "entry",
                ("BOOT-C3", true) => "page-fault",
                ("BOOT-C3", false) => "breakpoint-return",
                ("BOOT-C4", true) => "invalid-calibration",
                ("BOOT-C4", false) => "apic-one-shot",
                ("BOOT-C5", true) => "serial-fallback",
                ("BOOT-C5", false) => "framebuffer",
                ("BOOT-C6", false) => "ordered-boot",
                (_, true) => "bad-range",
                _ => "handoff",
            }
            .into(),
            required: true,
            passed: ok,
            detail: detail.clone(),
        }],
        run_id: run.run_id().into(),
    };
    Store::new(&root.join("out/evidence")).write(&rec)?;
    println!("{detail}");
    result.map(|_| ()).map_err(|e| e.to_string())
}

fn stamp_fault(elf: &mut [u8], fault: u8) {
    let off = u64::from_le_bytes(elf[128..136].try_into().unwrap()) as usize;
    elf[off + 71] = fault;
}

pub fn quartz(root: &Path, case: &str) -> Outcome {
    let tools = match InputManifest::load(root)
        .and_then(|m| resolve_toolset(&m, "x86_64", root, &process_env, false))
    {
        Ok(t) => t,
        Err(e) => return Outcome::Blocked(e.to_string()),
    };
    if let Err(e) = image::live::verified(root) {
        return Outcome::Blocked(e);
    }
    let variants: &[u8] = match case {
        "OPS-A4" | "USER-F11" => &[17, 9],
        "OPS-A5" => &[17, 39, 9],
        "USER-E6" => &[10, 10],
        "USER-E8" => &[9, 18, 0, 8],
        "USER-E4" => &[18],
        "USER-E1" => &[16],
        "USER-F8" => &[12],
        "USER-F10" => &[13, 14, 15],
        "IPC-A1" => &[19, 20, 21, 22],
        "IPC-A3" => &[37, 38],
        "IPC-B1" => &[40, 41],
        "IPC-B2" => &[42],
        "IPC-B3" => &[43, 44, 45],
        "IPC-B4" => &[46, 47],
        "IPC-B5" => &[48, 49],
        "IPC-C1" => &[50],
        "IPC-C2" => &[51, 52],
        "IPC-C3" => &[53],
        "IPC-C4" => &[54],
        "IPC-C6" => &[55],
        "IPC-C5" => &[56],
        "IPC-A2" => &[23],
        "USER-G3" => &[24, 25, 26],
        "USER-G4" => &[27, 28, 29, 30],
        "USER-G5" => &[31, 36],
        "USER-G8" => &[32],
        "USER-G9" => &[33],
        "USER-G10" => &[34, 35],
        "USER-E7" => &[11],
        "MEM-C2" => &[0, 5, 6],
        "MEM-C3" => &[0, 7],
        "USER-B3" => &[0],
        "USER-C1" => &[0],
        "USER-C2" => &[0, 8],
        "USER-C3" => &[0, 8],
        "USER-C4" => &[0],
        "USER-F4" | "USER-F3" | "USER-D2" => &[9, 0, 8],
        "USER-D3" | "USER-D4" | "USER-D6" | "USER-C5" => &[0, 8],
        "MEM-C4" => &[0],
        _ => &[0, 1],
    };
    let mut previous = None;
    for &variant in variants {
        if let Err(e) = check(root, case, &tools, variant, &mut previous) {
            return Outcome::Fail(e);
        }
    }
    Outcome::Pass {
        ran: variants.len() as u32,
    }
}
