//! Offline decoder for the bounded lab serial format. Raw input is
//! never printed, even on a parsing failure.
use std::{fs::File, io::Read, path::Path};
const LIMIT: usize = 1 << 20;
type Checked<T> = Result<T, &'static str>;
fn number(s: &str, prefix: &str) -> Checked<u64> {
    let s = s.strip_prefix(prefix).ok_or("missing field")?;
    let n = s.parse::<u64>().map_err(|_| "invalid integer")?;
    if n.to_string() != s {
        return Err("noncanonical integer");
    }
    Ok(n)
}
pub fn file(path: &Path, build: &str) -> Checked<Vec<String>> {
    let mut input = String::new();
    let source = File::open(path).map_err(|_| "cannot open log")?;
    if !source.metadata().is_ok_and(|m| m.is_file()) {
        return Err("regular log required");
    }
    source
        .take((LIMIT + 1) as u64)
        .read_to_string(&mut input)
        .map_err(|_| "cannot read lab log")?;
    decode(&input, build)
}
pub fn decode(input: &str, build: &str) -> Checked<Vec<String>> {
    if input.len() > LIMIT || build.len() != 16 || !build.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err("invalid build tag or oversized capture");
    }
    let mut run = None;
    let mut panic = false;
    let mut entry = false;
    let mut out = vec![];
    for line in input
        .lines()
        .filter(|l| l.contains("[QZ:PANIC]") || l.contains("[QZ:QDBG]") || l.contains("[QZ:ENTRY]"))
    {
        let line = if let Some((prefix, body)) = line.split_once("[QZ:ENTRY]") {
            if entry || !out.is_empty() || prefix.contains("[QZ:") {
                return Err("mixed capture");
            }
            entry = true;
            body
        } else {
            line
        };
        if line.len() > 256 || out.len() == 64 || panic {
            return Err("invalid record bound");
        }
        let (body, tag) = line.rsplit_once(" build=").ok_or("missing build")?;
        let (actual, id) = tag.split_once(" run=").ok_or("missing run")?;
        if actual != build
            || id.is_empty()
            || id.len() > 39
            || !id.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'-')
            || run.replace(id).is_some_and(|prior| prior != id)
        {
            return Err("build or run mismatch");
        }
        if body.is_empty() && entry {
            continue;
        }
        let fields: Vec<_> = body.split(' ').collect();
        match fields.as_slice() {
            ["[QZ:PANIC]", f, l, r] => {
                let file = f.strip_prefix("file=").ok_or("no file")?;
                let line = number(l, "line=")?;
                let reason = r.strip_prefix("reason=").ok_or("no reason")?;
                if file.len() > 64
                    || (file != "unknown"
                        && (!file.ends_with(".rs")
                            || file.contains("..")
                            || !file
                                .bytes()
                                .all(|c| c.is_ascii_alphanumeric() || b"._-".contains(&c))))
                    || line > u32::MAX.into()
                    || !matches!(
                        reason,
                        "injected"
                            | "assertion"
                            | "overflow"
                            | "bounds"
                            | "unreachable"
                            | "invariant"
                    )
                {
                    return Err("invalid panic record");
                }
                out.push(format!(
                    "Build {build} run {id} panic {reason} in {file} line {line}"
                ));
                panic = true;
            }
            ["[QZ:QDBG]", t, s, w, p, m, h, q] => {
                let task = number(t, "task=")?;
                let source = number(p, "peer=")?;
                let pages = number(m, "pages=")?;
                let slots = number(h, "slots=")?;
                let queued = number(q, "queued=")?;
                let state = s.strip_prefix("state=").ok_or("missing state")?;
                let wait = w.strip_prefix("wait=").ok_or("missing wait")?;
                if task == 0
                    || !matches!(
                        (state, wait, source),
                        ("blocked", "event" | "set", 1..)
                            | ("ready" | "running" | "dying" | "blocked", "none", 0)
                    )
                {
                    return Err("invalid task state");
                }
                out.push(format!("Build {build} run {id} task {task} {state} wait {wait} source {source} pages {pages} slots {slots} queued {queued}"));
            }
            _ => return Err("unknown diagnostic format"),
        }
    }
    if out.is_empty() {
        return Err("no lab records");
    }
    Ok(out)
}
