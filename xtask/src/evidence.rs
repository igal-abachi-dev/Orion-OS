//! RIG-A5: one structured evidence record per case, indexed by subtask.
//!
//! Records live under the ignored `out/evidence/<ID>/<run>/` tree. Aggregation is
//! strict: a missing required assertion, a record from another revision, or a mock
//! or reference result standing in for a live one all fail.

use crate::repo::Revision;
use crate::secrets::redact_text;
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

/// How a result was produced. Weaker modes can never satisfy stronger requirements.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    /// Fake peers and mock providers.
    Mock,
    /// Example (`more-ideas`) baseline; never a Quartz gate.
    Reference,
    /// Host-only deterministic check.
    Host,
    /// Real emulator run.
    Qemu,
    /// Physical hardware.
    Hardware,
    /// Real provider, approved synthetic job.
    Live,
}

impl Mode {
    /// Stable text form.
    pub fn name(self) -> &'static str {
        match self {
            Mode::Mock => "mock",
            Mode::Reference => "reference",
            Mode::Host => "host",
            Mode::Qemu => "qemu",
            Mode::Hardware => "hardware",
            Mode::Live => "live",
        }
    }

    fn parse(s: &str) -> Option<Mode> {
        [
            Mode::Mock,
            Mode::Reference,
            Mode::Host,
            Mode::Qemu,
            Mode::Hardware,
            Mode::Live,
        ]
        .into_iter()
        .find(|m| m.name() == s)
    }
}

/// One checked statement.
#[derive(Clone, Debug)]
pub struct Assertion {
    /// Name such as `serial-order`.
    pub name: String,
    /// Whether the card requires it.
    pub required: bool,
    /// Result.
    pub passed: bool,
    /// Short detail (redacted on write).
    pub detail: String,
}

/// An evidence record.
#[derive(Clone, Debug)]
pub struct Record {
    /// Card ID.
    pub case_id: String,
    /// Subtask IDs this record is indexed under.
    pub subtasks: Vec<String>,
    /// Source revision.
    pub revision: Revision,
    /// Hashes of inputs (name to sha256).
    pub input_hashes: BTreeMap<String, String>,
    /// Command line.
    pub command: Vec<String>,
    /// Seed.
    pub seed: u64,
    /// Target such as `x86_64/q35`.
    pub target: String,
    /// Mode.
    pub mode: Mode,
    /// Assertions.
    pub assertions: Vec<Assertion>,
    /// Run identifier.
    pub run_id: String,
}

impl Record {
    /// All required assertions passed and at least one exists.
    pub fn outcome(&self) -> bool {
        let req: Vec<&Assertion> = self.assertions.iter().filter(|a| a.required).collect();
        !req.is_empty() && req.iter().all(|a| a.passed)
    }

    fn to_json(&self) -> Value {
        json!({
            "schema": 1,
            "case_id": self.case_id,
            "subtasks": self.subtasks,
            "revision": {"commit": self.revision.commit, "dirty": self.revision.dirty},
            "input_hashes": self.input_hashes,
            "command": self.command.iter().map(|c| redact_text(c)).collect::<Vec<_>>(),
            "seed": self.seed,
            "target": self.target,
            "mode": self.mode.name(),
            "run_id": self.run_id,
            "outcome": if self.outcome() { "pass" } else { "fail" },
            "assertions": self.assertions.iter().map(|a| json!({
                "name": a.name, "required": a.required, "passed": a.passed, "detail": redact_text(&a.detail),
            })).collect::<Vec<_>>(),
        })
    }

    fn from_json(v: &Value) -> Option<Record> {
        Some(Record {
            case_id: v["case_id"].as_str()?.to_string(),
            subtasks: v["subtasks"]
                .as_array()?
                .iter()
                .filter_map(|s| s.as_str().map(str::to_string))
                .collect(),
            revision: Revision {
                commit: v["revision"]["commit"].as_str()?.to_string(),
                dirty: v["revision"]["dirty"].as_bool()?,
            },
            input_hashes: v["input_hashes"]
                .as_object()?
                .iter()
                .filter_map(|(k, x)| Some((k.clone(), x.as_str()?.to_string())))
                .collect(),
            command: v["command"]
                .as_array()?
                .iter()
                .filter_map(|s| s.as_str().map(str::to_string))
                .collect(),
            seed: v["seed"].as_u64()?,
            target: v["target"].as_str()?.to_string(),
            mode: Mode::parse(v["mode"].as_str()?)?,
            run_id: v["run_id"].as_str()?.to_string(),
            assertions: v["assertions"]
                .as_array()?
                .iter()
                .filter_map(|a| {
                    Some(Assertion {
                        name: a["name"].as_str()?.into(),
                        required: a["required"].as_bool()?,
                        passed: a["passed"].as_bool()?,
                        detail: a["detail"].as_str()?.into(),
                    })
                })
                .collect(),
        })
    }
}

/// The on-disk store.
pub struct Store {
    root: PathBuf,
}

impl Store {
    /// Store rooted at `dir` (normally `out/evidence`).
    pub fn new(dir: &Path) -> Store {
        Store {
            root: dir.to_path_buf(),
        }
    }

    /// Directory for one case run, created if needed.
    pub fn run_dir(&self, case_id: &str, run_id: &str) -> Result<PathBuf, String> {
        let d = self.root.join(case_id).join(run_id);
        fs::create_dir_all(&d).map_err(|e| e.to_string())?;
        Ok(d)
    }

    /// Persist a record and update the subtask index. Returns the record path.
    pub fn write(&self, rec: &Record) -> Result<PathBuf, String> {
        let dir = self.run_dir(&rec.case_id, &rec.run_id)?;
        let path = dir.join("record.json");
        crate::util::write_json(&path, &rec.to_json()).map_err(|e| e.to_string())?;
        let index_path = self.root.join("index.json");
        let mut index: Value = fs::read_to_string(&index_path)
            .ok()
            .and_then(|t| serde_json::from_str(&t).ok())
            .unwrap_or_else(|| json!({}));
        let rel = format!("{}/{}/record.json", rec.case_id, rec.run_id);
        for id in rec.subtasks.iter().chain(std::iter::once(&rec.case_id)) {
            let list = index[id.as_str()].as_array().cloned().unwrap_or_default();
            if !list.iter().any(|x| x == &json!(rel)) {
                let mut list = list;
                list.push(json!(rel));
                index[id.as_str()] = Value::Array(list);
            }
        }
        crate::util::write_json(&index_path, &index).map_err(|e| e.to_string())?;
        Ok(path)
    }

    /// Save redacted serial text next to a record.
    pub fn write_serial(&self, case_id: &str, run_id: &str, text: &str) -> Result<PathBuf, String> {
        let p = self.run_dir(case_id, run_id)?.join("serial.redacted.log");
        fs::write(&p, redact_text(text)).map_err(|e| e.to_string())?;
        Ok(p)
    }

    /// All records indexed under `id`.
    pub fn records_for(&self, id: &str) -> Vec<Record> {
        let Some(index) = fs::read_to_string(self.root.join("index.json"))
            .ok()
            .and_then(|t| serde_json::from_str::<Value>(&t).ok())
        else {
            return vec![];
        };
        index[id]
            .as_array()
            .map(|a| {
                a.iter()
                    .filter_map(|p| fs::read_to_string(self.root.join(p.as_str()?)).ok())
                    .filter_map(|t| serde_json::from_str::<Value>(&t).ok())
                    .filter_map(|v| Record::from_json(&v))
                    .collect()
            })
            .unwrap_or_default()
    }
}

/// Decide whether the stored evidence satisfies a gate for the current revision.
pub fn aggregate(
    store: &Store,
    id: &str,
    required: &[&str],
    current: &Revision,
    mode: Mode,
) -> Result<(), String> {
    let records = store.records_for(id);
    if records.is_empty() {
        return Err(format!("no evidence recorded for {id}"));
    }
    let mut reasons = vec![];
    for rec in records.iter().rev() {
        if rec.revision != *current {
            reasons.push(format!(
                "run {} is from revision {} (current {})",
                rec.run_id,
                rec.revision.label(),
                current.label()
            ));
            continue;
        }
        if rec.mode != mode {
            reasons.push(format!(
                "run {} is a {} result and cannot satisfy a {} requirement",
                rec.run_id,
                rec.mode.name(),
                mode.name()
            ));
            continue;
        }
        let missing: Vec<&&str> = required
            .iter()
            .filter(|r| !rec.assertions.iter().any(|a| a.name == **r && a.passed))
            .collect();
        if missing.is_empty() && rec.outcome() {
            return Ok(());
        }
        reasons.push(format!(
            "run {} lacks passing assertion(s) {missing:?}",
            rec.run_id
        ));
    }
    Err(format!("{id} is not satisfied: {}", reasons.join("; ")))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rev(c: &str) -> Revision {
        Revision {
            commit: c.into(),
            dirty: false,
        }
    }

    fn rec(run: &str, rev: Revision, mode: Mode, names: &[(&str, bool)]) -> Record {
        Record {
            case_id: "RIG-A5".into(),
            subtasks: vec!["RIG-A".into()],
            revision: rev,
            input_hashes: BTreeMap::from([("code".to_string(), "ab".repeat(32))]),
            command: vec!["cargo".into(), "xtask".into()],
            seed: 7,
            target: "x86_64/q35".into(),
            mode,
            assertions: names
                .iter()
                .map(|(n, p)| Assertion {
                    name: n.to_string(),
                    required: true,
                    passed: *p,
                    detail: String::new(),
                })
                .collect(),
            run_id: run.into(),
        }
    }

    #[test]
    fn rig_a5_round_trip_and_index_by_subtask() {
        let d = crate::tmp::TempDir::new("evidence");
        let s = Store::new(d.path());
        s.write(&rec(
            "r1",
            rev("aaa"),
            Mode::Qemu,
            &[("serial-order", true)],
        ))
        .unwrap();
        assert_eq!(s.records_for("RIG-A5").len(), 1);
        assert_eq!(
            s.records_for("RIG-A").len(),
            1,
            "indexed under the parent subtask too"
        );
        assert_eq!(s.records_for("RIG-A5")[0].seed, 7);
    }

    #[test]
    fn rig_a5_missing_required_assertion_fails_aggregation() {
        let d = crate::tmp::TempDir::new("evidence-missing");
        let s = Store::new(d.path());
        s.write(&rec(
            "r1",
            rev("aaa"),
            Mode::Qemu,
            &[("serial-order", true)],
        ))
        .unwrap();
        assert!(aggregate(&s, "RIG-A5", &["serial-order"], &rev("aaa"), Mode::Qemu).is_ok());
        let e = aggregate(
            &s,
            "RIG-A5",
            &["serial-order", "disk-hash"],
            &rev("aaa"),
            Mode::Qemu,
        )
        .unwrap_err();
        assert!(e.contains("disk-hash"), "{e}");
        s.write(&rec(
            "r2",
            rev("aaa"),
            Mode::Qemu,
            &[("serial-order", false)],
        ))
        .unwrap();
        assert!(
            aggregate(&s, "RIG-A5", &["serial-order"], &rev("aaa"), Mode::Qemu).is_ok(),
            "an older passing run still counts"
        );
    }

    #[test]
    fn rig_a5_previous_revision_or_mock_cannot_satisfy_a_live_case() {
        let d = crate::tmp::TempDir::new("evidence-rev");
        let s = Store::new(d.path());
        s.write(&rec("old", rev("aaa"), Mode::Live, &[("reply", true)]))
            .unwrap();
        let e = aggregate(&s, "RIG-A5", &["reply"], &rev("bbb"), Mode::Live).unwrap_err();
        assert!(e.contains("from revision aaa"), "{e}");
        s.write(&rec("mock", rev("bbb"), Mode::Mock, &[("reply", true)]))
            .unwrap();
        let e = aggregate(&s, "RIG-A5", &["reply"], &rev("bbb"), Mode::Live).unwrap_err();
        assert!(e.contains("mock result and cannot satisfy a live"), "{e}");
        let dirty = Revision {
            commit: "bbb".into(),
            dirty: true,
        };
        assert!(
            aggregate(&s, "RIG-A5", &["reply"], &dirty, Mode::Mock).is_err(),
            "a dirty tree is a different revision"
        );
    }

    #[test]
    fn rig_a5_secrets_are_redacted_on_write() {
        let d = crate::tmp::TempDir::new("evidence-redact");
        let s = Store::new(d.path());
        let mut r = rec("r1", rev("aaa"), Mode::Host, &[("x", true)]);
        r.assertions[0].detail =
            "saw sk-ant-api03-abcdefghijklmnopqrstuvwxyz0123 in C:\\Users\\Alice\\f".into();
        let p = s.write(&r).unwrap();
        let text = fs::read_to_string(p).unwrap();
        assert!(
            !text.contains("abcdefghijkl") && !text.contains("Alice"),
            "{text}"
        );
        let serial = s
            .write_serial(
                "RIG-A5",
                "r1",
                "boot ok\nAuthorization: Bearer abcdefghijklmnopqrstuvwxyz123456\n",
            )
            .unwrap();
        assert!(
            !fs::read_to_string(serial)
                .unwrap()
                .contains("abcdefghijklmnop")
        );
    }

    #[test]
    fn rig_a5_a_record_with_no_required_assertions_is_not_a_pass() {
        let r = rec("r1", rev("aaa"), Mode::Host, &[]);
        assert!(!r.outcome());
    }
}
