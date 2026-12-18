//! No-secret artifact policy: detect and redact credential-shaped content.
//!
//! Used by the evidence store before anything is written, and by `cargo xtask
//! secret-scan` before CI uploads artifacts.

use std::fs;
use std::path::{Path, PathBuf};

/// A suspected secret.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Finding {
    /// File, when scanning a directory.
    pub path: Option<PathBuf>,
    /// 1-based line.
    pub line: usize,
    /// Category.
    pub kind: &'static str,
}

fn run_of(s: &str, ok: impl Fn(char) -> bool) -> usize {
    s.chars().take_while(|c| ok(*c)).count()
}

/// Positions `(start, end, kind)` of secrets inside one line.
pub fn spans(line: &str) -> Vec<(usize, usize, &'static str)> {
    let mut out = vec![];
    type Token = (&'static str, usize, &'static str, fn(char) -> bool);
    let tokens: &[Token] = &[
        ("sk-ant-", 16, "anthropic-key", |c| {
            c.is_ascii_alphanumeric() || c == '-' || c == '_'
        }),
        ("sk-", 32, "api-key", |c| {
            c.is_ascii_alphanumeric() || c == '-' || c == '_'
        }),
        ("ghp_", 30, "github-token", |c| c.is_ascii_alphanumeric()),
        ("github_pat_", 30, "github-token", |c| {
            c.is_ascii_alphanumeric() || c == '_'
        }),
        ("AKIA", 16, "aws-key", |c| {
            c.is_ascii_uppercase() || c.is_ascii_digit()
        }),
        ("xoxb-", 20, "slack-token", |c| {
            c.is_ascii_alphanumeric() || c == '-'
        }),
        ("AIza", 35, "google-key", |c| {
            c.is_ascii_alphanumeric() || c == '-' || c == '_'
        }),
    ];
    for (prefix, min, kind, ok) in tokens {
        let mut from = 0;
        while let Some(p) = line[from..].find(prefix) {
            let s = from + p;
            let body = &line[s + prefix.len()..];
            let n = run_of(body, ok);
            if n + prefix.len() >= *min && n >= 12 {
                out.push((s, s + prefix.len() + n, *kind));
                from = s + prefix.len() + n;
            } else {
                from = s + prefix.len();
            }
        }
    }
    if let Some(p) = line.find("-----BEGIN ") {
        if line[p..].contains("PRIVATE KEY-----") {
            out.push((p, line.len(), "private-key"));
        }
    }
    let lower = line.to_ascii_lowercase();
    for marker in ["bearer ", "x-api-key: ", "x-api-key=", "authorization: "] {
        if let Some(p) = lower.find(marker) {
            let start = p + marker.len();
            let n = run_of(&line[start..], |c| {
                c.is_ascii_alphanumeric() || "-._~+/=".contains(c)
            });
            if n >= 20 {
                out.push((start, start + n, "bearer-token"));
            }
        }
    }
    out.sort();
    let mut kept: Vec<(usize, usize, &'static str)> = vec![];
    for sp in out {
        if kept.last().is_none_or(|l| sp.0 >= l.1) {
            kept.push(sp);
        }
    }
    kept
}

/// Findings in a block of text.
pub fn scan_text(text: &str) -> Vec<Finding> {
    text.lines()
        .enumerate()
        .flat_map(|(i, l)| {
            spans(l).into_iter().map(move |(_, _, kind)| Finding {
                path: None,
                line: i + 1,
                kind,
            })
        })
        .collect()
}

/// Replace secrets and local user names so evidence can be shared.
pub fn redact_text(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for (n, line) in text.split_inclusive('\n').enumerate() {
        let _ = n;
        let body = line.trim_end_matches(['\r', '\n']);
        let tail = &line[body.len()..];
        let mut s = body.to_string();
        let mut sp = spans(body);
        sp.sort_by_key(|s| std::cmp::Reverse(s.0));
        let mut last_start = usize::MAX;
        for (a, b, kind) in sp {
            if b <= last_start {
                s.replace_range(a..b, &format!("[REDACTED:{kind}]"));
                last_start = a;
            }
        }
        out.push_str(&redact_user_paths(&s));
        out.push_str(tail);
    }
    out
}

fn redact_user_paths(s: &str) -> String {
    let mut r = s.to_string();
    for (marker, sep) in [("\\Users\\", '\\'), ("/Users/", '/'), ("/home/", '/')] {
        let mut from = 0;
        while let Some(p) = r[from..].find(marker) {
            let start = from + p + marker.len();
            let end = r[start..].find(sep).map(|e| start + e).unwrap_or(r.len());
            if start < end && &r[start..end] != "<user>" {
                r.replace_range(start..end, "<user>");
            }
            from = start + "<user>".len().min(r.len() - start);
        }
    }
    r
}

const SECRET_NAMES: &[&str] = &[".env", "id_rsa", "id_ed25519", "credentials.json"];
const SECRET_EXTS: &[&str] = &["pem", "key", "p12", "pfx", "pkcs8", "jks"];

/// Scan every file below `dir`. Binary files are scanned as lossy text.
pub fn scan_dir(dir: &Path) -> Vec<Finding> {
    let mut out = vec![];
    let mut stack = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        let Ok(rd) = fs::read_dir(&d) else { continue };
        for e in rd.flatten() {
            let p = e.path();
            if p.is_dir() {
                stack.push(p);
                continue;
            }
            let name = p
                .file_name()
                .map(|n| n.to_string_lossy().to_ascii_lowercase())
                .unwrap_or_default();
            let ext = p
                .extension()
                .map(|n| n.to_string_lossy().to_ascii_lowercase())
                .unwrap_or_default();
            if SECRET_NAMES.contains(&name.as_str()) || SECRET_EXTS.contains(&ext.as_str()) {
                out.push(Finding {
                    path: Some(p.clone()),
                    line: 0,
                    kind: "secret-filename",
                });
            }
            if fs::metadata(&p).map(|m| m.len() > 16 << 20).unwrap_or(true) {
                continue;
            }
            if let Ok(bytes) = fs::read(&p) {
                for mut f in scan_text(&String::from_utf8_lossy(&bytes)) {
                    f.path = Some(p.clone());
                    out.push(f);
                }
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lab_c4_detects_credential_shapes() {
        let text = "ok line\nkey=sk-ant-api03-abcdefghijklmnopqrstuvwxyz0123\nAKIAABCDEFGHIJKLMNOP\n-----BEGIN PRIVATE KEY-----\nAuthorization: Bearer abcdefghijklmnopqrstuvwxyz123456\nghp_abcdefghijklmnopqrstuvwxyz0123456789\n";
        let kinds: Vec<&str> = scan_text(text).iter().map(|f| f.kind).collect();
        assert_eq!(
            kinds,
            [
                "anthropic-key",
                "aws-key",
                "private-key",
                "bearer-token",
                "github-token"
            ]
        );
        assert!(scan_text("nothing to see: sk-short, task-id, desk-lamp").is_empty());
    }

    #[test]
    fn lab_c4_redaction_removes_secrets_and_user_names() {
        let r = redact_text(
            "token sk-ant-api03-abcdefghijklmnopqrstuvwxyz0123 at C:\\Users\\Alice\\work\\x.txt\nnext /home/bob/src\n",
        );
        assert!(
            !r.contains("abcdefghijkl") && !r.contains("Alice") && !r.contains("bob"),
            "{r}"
        );
        assert!(
            r.contains("[REDACTED:anthropic-key]")
                && r.contains("C:\\Users\\<user>\\work")
                && r.contains("/home/<user>/src"),
            "{r}"
        );
        assert!(scan_text(&r).is_empty());
    }

    #[test]
    fn lab_c4_directory_scan_flags_files_and_content() {
        let d = crate::tmp::TempDir::new("secrets");
        std::fs::write(d.path().join("ok.txt"), "hello").unwrap();
        assert!(scan_dir(d.path()).is_empty());
        std::fs::write(d.path().join("server.pem"), "x").unwrap();
        std::fs::write(
            d.path().join("log.txt"),
            "-----BEGIN OPENSSH PRIVATE KEY-----",
        )
        .unwrap();
        let kinds: Vec<&str> = scan_dir(d.path()).iter().map(|f| f.kind).collect();
        assert!(
            kinds.contains(&"secret-filename") && kinds.contains(&"private-key"),
            "{kinds:?}"
        );
    }
}
