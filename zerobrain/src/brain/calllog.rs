//! Private log of owner turns: what the owner asked, what the bot answered, which model answered and which
//! Data Center notes it was shown, plus the owner's `/wrong` corrections. Raw material for report-card
//! questions and, later, for training a small local model.
//!
//! Owner turns only (forwarded messages and tool output are never stored here), secrets redacted, files
//! mode 600 under `<data_dir>/calllog/`, one JSONL file per local day. Never loaded into a prompt.

use crate::config::redact;
use anyhow::Result;
use chrono::{DateTime, Duration, Utc};
use serde_json::{json, Value};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

pub struct CallLog {
    dir: PathBuf,
    tz_min: i32,
    secrets: Vec<String>,
    /// id of the last logged turn (what `/wrong` refers to)
    last: Mutex<Option<String>>,
}

impl CallLog {
    pub fn open(data_dir: &Path, tz_min: i32, secrets: Vec<String>) -> CallLog {
        CallLog { dir: data_dir.join("calllog"), tz_min, secrets, last: Mutex::new(None) }
    }

    fn file_for(&self, at: DateTime<Utc>) -> PathBuf {
        let day = (at + Duration::minutes(self.tz_min as i64)).format("%Y-%m-%d");
        self.dir.join(format!("{day}.jsonl"))
    }

    fn append(&self, at: DateTime<Utc>, v: &Value) -> Result<()> {
        std::fs::create_dir_all(&self.dir)?;
        let path = self.file_for(at);
        let mut o = std::fs::OpenOptions::new();
        o.create(true).append(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            o.mode(0o600);
        }
        let mut f = o.open(&path)?;
        writeln!(f, "{}", serde_json::to_string(v)?)?;
        Ok(())
    }

    /// Log one owner turn; returns its id.
    pub fn turn(&self, question: &str, answer: &str, outcome: &str, model: Option<&str>, notes: &[String], method: &str) -> String {
        self.turn_at(Utc::now(), question, answer, outcome, model, notes, method)
    }

    #[allow(clippy::too_many_arguments)]
    pub fn turn_at(&self, at: DateTime<Utc>, question: &str, answer: &str, outcome: &str, model: Option<&str>, notes: &[String], method: &str) -> String {
        self.turn_with_id(&Self::new_id(at), at, question, answer, outcome, model, notes, method)
    }

    /// A turn id made before the turn runs, so the engine ledger's rows for that turn carry it and a later
    /// /wrong or 👍 on the turn finds them.
    pub fn new_id(at: DateTime<Utc>) -> String {
        format!("t{}", at.format("%Y%m%d%H%M%S%3f"))
    }

    #[allow(clippy::too_many_arguments)]
    pub fn turn_with_id(&self, id: &str, at: DateTime<Utc>, question: &str, answer: &str, outcome: &str, model: Option<&str>, notes: &[String], method: &str) -> String {
        let id = id.to_string();
        let v = json!({
            "id": id, "ts": at.to_rfc3339(), "kind": "turn", "outcome": outcome,
            "q": redact(question, &self.secrets), "a": redact(answer, &self.secrets),
            "model": model, "notes": notes, "search": method,
        });
        if let Err(e) = self.append(at, &v) {
            eprintln!("call log: {e}");
        }
        *self.last.lock().unwrap() = Some(id.clone());
        id
    }

    /// The owner says the last answer was wrong. Err when there is nothing to correct yet.
    pub fn wrong(&self, correction: &str) -> Result<String> {
        self.wrong_at(Utc::now(), correction)
    }

    /// The turn `/wrong`, `/good` or `/bad` would refer to now.
    pub fn last_turn(&self) -> Option<String> {
        self.last.lock().unwrap().clone()
    }

    pub fn wrong_at(&self, at: DateTime<Utc>, correction: &str) -> Result<String> {
        let Some(of) = self.last.lock().unwrap().clone() else { anyhow::bail!("no answer to correct yet (since the last restart)") };
        let v = json!({ "ts": at.to_rfc3339(), "kind": "correction", "of": of, "correction": redact(correction, &self.secrets) });
        self.append(at, &v)?;
        Ok(of)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    #[test]
    fn turns_and_corrections_land_in_the_local_day_file_redacted() {
        let d = tempfile::tempdir().unwrap();
        let l = CallLog::open(d.path(), 360, vec!["supersecretvalue".into()]); // UTC+6
        let at = Utc.with_ymd_and_hms(2026, 12, 10, 20, 0, 0).unwrap(); // 02:00 on the 11th in Dhaka
        assert!(l.wrong_at(at, "x").is_err(), "nothing to correct yet");
        let id = l.turn_at(at, "key supersecretvalue?", "answer", "answered", Some("gemini-x"), &["Fiscal baselines".into()], "hybrid");
        assert_eq!(l.wrong_at(at, "stamp duty is 1.5%").unwrap(), id);
        let text = std::fs::read_to_string(d.path().join("calllog/2026-12-11.jsonl")).unwrap();
        assert!(!text.contains("supersecretvalue"));
        let lines: Vec<Value> = text.lines().map(|l| serde_json::from_str(l).unwrap()).collect();
        assert_eq!(lines[0]["model"], "gemini-x");
        assert_eq!(lines[0]["notes"][0], "Fiscal baselines");
        assert_eq!(lines[1]["of"], id.as_str());
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let m = std::fs::metadata(d.path().join("calllog/2026-12-11.jsonl")).unwrap().permissions().mode();
            assert_eq!(m & 0o777, 0o600);
        }
    }
}
