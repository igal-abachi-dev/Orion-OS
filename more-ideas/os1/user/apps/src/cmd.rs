//! The command interpreter behind the terminal, also used by the assistant's
//! `run_command` tool. It is an ordinary library: commands act through the
//! capabilities of whichever process calls it, so running one can never do
//! more than that process was allowed to do.
use crate::clock;
use alloc::{format, string::String, vec::Vec};
use ostd::{Error, time};
use proto::{fs::Fs, net::Net, sys::Sys};

pub struct Env {
    pub home: Fs,
    pub cwd: String,
    pub sys: Option<Sys>,
    pub net: Option<Net>,
}

pub const HELP: &str = "\
files    ls [dir]  cd dir  pwd  tree [dir]  cat file..  mkdir dir
         cp from to  mv from to  rm path  stat path  df
text     echo text  grep word  head [n]  tail [n]  sort  wc
system   ps  free  uptime  date  dmesg  caps  log text
network  net  resolve host
Combine with |, > and >>.  Example: dmesg | grep nvme > log.txt";

/// Split into words, honouring single and double quotes.
fn words(s: &str) -> Vec<String> {
    let (mut out, mut cur, mut quote, mut any) = (Vec::new(), String::new(), None, false);
    for c in s.chars() {
        match (quote, c) {
            (Some(q), c) if c == q => quote = None,
            (Some(_), c) => cur.push(c),
            (None, '"' | '\'') => (quote, any) = (Some(c), true),
            (None, c) if c.is_whitespace() => {
                if any || !cur.is_empty() {
                    out.push(core::mem::take(&mut cur));
                }
                any = false;
            }
            (None, c) => cur.push(c),
        }
    }
    if any || !cur.is_empty() {
        out.push(cur);
    }
    out
}

/// Split at an operator that is not inside quotes.
fn split(s: &str, op: char) -> Vec<&str> {
    let (mut quote, mut start, mut out) = (None, 0, Vec::new());
    for (i, c) in s.char_indices() {
        match quote {
            Some(q) if c == q => quote = None,
            Some(_) => {}
            None if c == '"' || c == '\'' => quote = Some(c),
            None if c == op => {
                out.push(&s[start..i]);
                start = i + 1;
            }
            None => {}
        }
    }
    out.push(&s[start..]);
    out
}

pub fn explain(e: Error) -> &'static str {
    match e {
        Error::NotFound => "not found",
        Error::Denied => "permission denied",
        Error::Exists => "already exists",
        Error::Quota => "no space left",
        Error::WrongKind => "wrong type (file or directory)",
        Error::BadArg => "invalid name",
        Error::Protocol => "not a text file",
        Error::PeerClosed | Error::TimedOut => "the service is not answering",
        _ => "input/output error",
    }
}

impl Env {
    /// Absolute path (within this user's files) for what was typed.
    pub fn path(&self, p: &str) -> String {
        let from_root = p.starts_with(['/', '~']);
        let mut parts: Vec<&str> =
            if from_root { Vec::new() } else { self.cwd.split('/').filter(|p| !p.is_empty()).collect() };
        for s in p.trim_start_matches('~').split('/') {
            match s {
                "" | "." => {}
                ".." => drop(parts.pop()),
                s => parts.push(s),
            }
        }
        format!("/{}", parts.join("/"))
    }

    /// Run one line; the result is its output or an error message.
    pub fn run(&mut self, line: &str) -> Result<String, String> {
        let (line, target, append) = match split(line, '>')[..] {
            [a] => (a, None, false),
            [a, b] => (a, Some(b.trim()), false),
            [a, "", b] => (a, Some(b.trim()), true),
            _ => return Err("more than one redirection".into()),
        };
        let mut data = String::new();
        for (i, stage) in split(line, '|').into_iter().enumerate() {
            data = self.stage(&words(stage), (i > 0).then_some(data))?;
        }
        let Some(t) = target else { return Ok(data) };
        let to = self.path(words(t).first().ok_or("missing file name after >")?);
        if !data.is_empty() && !data.ends_with('\n') {
            data.push('\n');
        }
        let old = if append { self.home.read(&to).unwrap_or_default() } else { Vec::new() };
        let all = [&old[..], data.as_bytes()].concat();
        self.home.write(&to, &all).map_err(|e| format!("{to}: {}", explain(e)))?;
        Ok(String::new())
    }

    fn text(&self, p: &str) -> Result<String, String> {
        let p = self.path(p);
        self.home.read_text(&p).map_err(|e| format!("{p}: {}", explain(e)))
    }

    fn stage(&mut self, w: &[String], input: Option<String>) -> Result<String, String> {
        let Some(cmd) = w.first() else { return Ok(String::new()) };
        let args: Vec<&str> = w[1..].iter().map(|s| s.as_str()).collect();
        let arg = |i: usize, what: &str| args.get(i).copied().ok_or(format!("{cmd}: missing {what}"));
        let fail = |p: &str, e: Error| format!("{p}: {}", explain(e));
        // Filters read from the pipe, or from a file named last.
        let feed = |from: usize| match (&input, args.get(from)) {
            (_, Some(f)) => self.text(f),
            (Some(i), None) => Ok(i.clone()),
            (None, None) => Err(format!("{cmd}: nothing to read")),
        };
        Ok(match cmd.as_str() {
            "help" => HELP.into(),
            "echo" => args.join(" "),
            "log" => {
                let t = if args.is_empty() { feed(0)? } else { args.join(" ") };
                t.lines().for_each(|l| ostd::println!("{l}"));
                String::new()
            }
            "pwd" => format!("~{}", self.cwd.trim_end_matches('/')),
            "ls" => {
                let p = self.path(args.first().copied().unwrap_or("."));
                let l = self.home.list(&p).map_err(|e| fail(&p, e))?;
                let line = |e: &proto::fs::Entry| {
                    let t = clock::at(e.stat.modified).stamp();
                    let size = if e.stat.dir { "-".into() } else { size(e.stat.size) };
                    format!("{t}  {size:>9}  {}{}", e.name, if e.stat.dir { "/" } else { "" })
                };
                l.iter().map(line).collect::<Vec<_>>().join("\n")
            }
            "cd" => {
                let p = self.path(args.first().copied().unwrap_or("~"));
                if !self.home.stat(&p).map_err(|e| fail(&p, e))?.dir {
                    return Err(format!("{p}: not a directory"));
                }
                self.cwd = p;
                String::new()
            }
            "tree" => {
                let mut out = Vec::new();
                self.tree(&self.path(args.first().copied().unwrap_or(".")), 0, &mut out)?;
                out.join("\n")
            }
            "cat" => {
                arg(0, "file")?;
                args.iter().map(|f| self.text(f)).collect::<Result<Vec<_>, _>>()?.concat()
            }
            "mkdir" => {
                let p = self.path(arg(0, "directory")?);
                self.home.mkdir(&p).map_err(|e| fail(&p, e))?;
                String::new()
            }
            "rm" => {
                for a in [arg(0, "path")?].iter().chain(args.iter().skip(1)) {
                    let p = self.path(a);
                    self.home.remove(&p).map_err(|e| fail(&p, e))?;
                }
                String::new()
            }
            "cp" | "mv" => {
                let (from, mut to) = (self.path(arg(0, "source")?), self.path(arg(1, "destination")?));
                if self.home.stat(&to).is_ok_and(|s| s.dir) {
                    to = format!("{}/{}", to.trim_end_matches('/'), from.rsplit('/').next().unwrap_or(""));
                }
                if cmd == "mv" {
                    self.home.rename(&from, &to).map_err(|e| fail(&from, e))?;
                } else {
                    let d = self.home.read(&from).map_err(|e| fail(&from, e))?;
                    self.home.write(&to, &d).map_err(|e| fail(&to, e))?;
                }
                String::new()
            }
            "stat" => {
                let p = self.path(arg(0, "path")?);
                let s = self.home.stat(&p).map_err(|e| fail(&p, e))?;
                let kind = if s.dir { "directory" } else { "file" };
                format!("{p}: {kind}, {}, modified {}", size(s.size), clock::at(s.modified).stamp())
            }
            "df" => {
                let i = self.home.info().map_err(|e| fail("volume", e))?;
                let (total, free) = (i.total_kib * 1024, i.free_kib * 1024);
                format!("{}: {} free of {}", i.device, size(free), size(total))
            }
            "grep" => {
                let pat = arg(0, "word")?.to_lowercase();
                let t = feed(1)?;
                t.lines().filter(|l| l.to_lowercase().contains(&pat)).collect::<Vec<_>>().join("\n")
            }
            "head" | "tail" => {
                let n = args.first().and_then(|a| a.trim_start_matches('-').parse::<usize>().ok());
                let t = feed(n.is_some() as usize)?;
                let l: Vec<&str> = t.lines().collect();
                let n = n.unwrap_or(10).min(l.len());
                if cmd == "head" { l[..n].join("\n") } else { l[l.len() - n..].join("\n") }
            }
            "sort" => {
                let t = feed(0)?;
                let mut l: Vec<&str> = t.lines().collect();
                l.sort();
                l.join("\n")
            }
            "wc" => {
                let t = feed(0)?;
                format!("{} lines, {} words, {} bytes", t.lines().count(), t.split_whitespace().count(), t.len())
            }
            "date" => format!("{} {} UTC", clock::now().date(), clock::now().hm()),
            "caps" => {
                let mut v: Vec<&str> = ostd::env::cap_names().collect();
                v.sort();
                format!("This program holds exactly these capabilities:\n{}", v.join("  "))
            }
            "ps" => {
                let mut l = self.sys()?.procs().map_err(|e| fail("ps", e))?;
                l.sort_by_key(|p| core::cmp::Reverse(p.cpu_ns));
                let rows = l.iter().map(|p| {
                    let ms = p.cpu_ns / time::MS;
                    format!("{:4}  {:<12} {:>7}  {:>5}  {:>6} ms", p.id, p.name, size(p.kib * 1024), p.handles, ms)
                });
                let head = format!("{:>4}  {:<12} {:>7}  {:>5}  {:>9}", "id", "name", "memory", "caps", "cpu");
                core::iter::once(head).chain(rows).collect::<Vec<_>>().join("\n")
            }
            "free" | "uptime" => {
                let m = self.sys()?.memory().map_err(|e| fail("memory", e))?;
                if cmd == "free" {
                    format!("{} free of {}", size(m.free_kib * 1024), size(m.total_kib * 1024))
                } else {
                    let s = m.uptime_ns / time::SEC;
                    let idle = m.idle_ns * 100 / m.uptime_ns.max(1);
                    format!("up {}h {:02}m {:02}s, {idle}% idle", s / 3600, s / 60 % 60, s % 60)
                }
            }
            "dmesg" => self.sys()?.log().map_err(|e| fail("log", e))?,
            "net" => {
                let s = self.net()?.status().map_err(|e| fail("network", e))?;
                let ip = |a: Option<[u8; 4]>| a.map_or("none".into(), |a| format!("{}.{}.{}.{}", a[0], a[1], a[2], a[3]));
                if !s.present {
                    return Ok("no network card".into());
                }
                let mac: Vec<String> = s.mac.iter().map(|b| format!("{b:02x}")).collect();
                format!(
                    "card     {}\naddress  {}\ngateway  {}\ndns      {}\ntraffic  {} in, {} out",
                    mac.join(":"),
                    ip(s.addr),
                    ip(s.gateway),
                    ip(s.dns),
                    size(s.rx_bytes),
                    size(s.tx_bytes)
                )
            }
            "resolve" => {
                let h = arg(0, "host name")?;
                let a = self.net()?.resolve(h).map_err(|e| fail(h, e))?;
                format!("{h} is {}.{}.{}.{}", a[0], a[1], a[2], a[3])
            }
            _ => return Err(format!("{cmd}: unknown command (try help)")),
        })
    }

    fn sys(&self) -> Result<&Sys, String> {
        self.sys.as_ref().ok_or_else(|| "this program may not read system information".into())
    }
    fn net(&self) -> Result<&Net, String> {
        self.net.as_ref().ok_or_else(|| "this program has no network access".into())
    }

    fn tree(&self, p: &str, depth: usize, out: &mut Vec<String>) -> Result<(), String> {
        let l = self.home.list(p).map_err(|e| format!("{p}: {}", explain(e)))?;
        for e in l {
            out.push(format!("{}{}{}", "  ".repeat(depth), e.name, if e.stat.dir { "/" } else { "" }));
            if e.stat.dir && depth < 8 && out.len() < 500 {
                self.tree(&format!("{}/{}", p.trim_end_matches('/'), e.name), depth + 1, out)?;
            }
        }
        Ok(())
    }
}

pub fn size(b: u64) -> String {
    match b {
        0..1024 => format!("{b} B"),
        1024..1_048_576 => format!("{} KB", b / 1024),
        1_048_576..1_073_741_824 => format!("{}.{} MB", b >> 20, (b >> 10 & 1023) * 10 / 1024),
        _ => format!("{}.{} GB", b >> 30, (b >> 20 & 1023) * 10 / 1024),
    }
}
