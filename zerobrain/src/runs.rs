//! The runs log: `<data>/manager/runs/<day>.jsonl`, one row when a scheduled job starts and one when it ends.
//! Counts and short classes only, never customer or owner text. The retry count lives here (on disk), so a
//! restart neither resets it nor loses a job that crashed mid-run. Rows are copied to the Worker's manager_runs
//! (POST <worker>/runs) by `push_pending`.

use chrono::{DateTime, NaiveDate, Utc};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::io::Write;
use std::path::{Path, PathBuf};

pub const MAX_ATTEMPTS: u32 = 3;
/// Silent retries: the 2nd attempt 5 minutes after the 1st fails, the 3rd 15 minutes after the 2nd.
pub const RETRY_AFTER_MIN: [i64; 2] = [5, 15];

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct Row {
    pub run_id: String,
    pub job: String,
    /// started | done | failed | skipped
    pub event: String,
    pub at: i64,
    pub day: String,
    #[serde(default)]
    pub attempt: u32,
    /// failed: transient | permanent | crash; skipped: cloud_did_it | gave_up | ...
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub class: String,
    /// small counts (messages, items) only
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub count: Option<u64>,
}

#[derive(Clone)]
pub struct RunsLog {
    dir: PathBuf,
}

/// What the log says about one job today.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct JobDay {
    pub attempts: u32,
    pub done: bool,
    pub gave_up: bool,
    /// a started row with no end: the process died mid-run (only true when no run is live in this process)
    pub open: Option<Row>,
    pub crashes: u32,
    pub last_fail_at: Option<i64>,
    pub permanent: bool,
    /// the last end was a crash (a re-run starts at once)
    pub last_was_crash: bool,
}

/// Errors that a retry can't fix: never retried.
pub fn is_permanent(err: &str) -> bool {
    let t = err.to_lowercase();
    ["login", "log in", "sign in", "captcha", "401", "403", "forbidden", "unauthorized", "blocked page", "privacy_block", "rule check", "unknown kind", "no skill"].iter().any(|w| t.contains(w))
}

impl RunsLog {
    pub fn new(data_dir: &Path) -> RunsLog {
        RunsLog { dir: data_dir.join("manager").join("runs") }
    }
    pub fn dir(&self) -> &Path {
        &self.dir
    }
    fn file(&self, day: &str) -> PathBuf {
        self.dir.join(format!("{day}.jsonl"))
    }

    pub fn append(&self, row: &Row) {
        let Ok(line) = serde_json::to_string(row) else { return };
        if std::fs::create_dir_all(&self.dir).is_err() {
            return;
        }
        if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(self.file(&row.day)) {
            let _ = f.write_all(format!("{line}\n").as_bytes());
        }
    }

    pub fn rows(&self, day: &str) -> Vec<Row> {
        std::fs::read_to_string(self.file(day)).unwrap_or_default().lines().filter_map(|l| serde_json::from_str(l).ok()).collect()
    }

    pub fn job_day(&self, job: &str, day: &str) -> JobDay {
        let mut j = JobDay::default();
        let mut open: Vec<Row> = Vec::new();
        for r in self.rows(day).into_iter().filter(|r| r.job == job) {
            match r.event.as_str() {
                "started" => {
                    j.attempts += 1;
                    open.push(r);
                }
                "done" => {
                    j.done = true;
                    open.retain(|o| o.run_id != r.run_id);
                }
                "failed" => {
                    if r.class == "crash" {
                        j.crashes += 1;
                    }
                    if r.class == "permanent" {
                        j.permanent = true;
                    }
                    if j.last_fail_at.is_none_or(|a| r.at >= a) {
                        j.last_was_crash = r.class == "crash";
                    }
                    j.last_fail_at = Some(j.last_fail_at.map_or(r.at, |a| a.max(r.at)));
                    open.retain(|o| o.run_id != r.run_id);
                }
                "skipped" => {
                    if r.class == "gave_up" {
                        j.gave_up = true;
                    } else {
                        j.done = true; // e.g. the cloud did it: today's job is covered
                    }
                }
                _ => {}
            }
        }
        j.open = open.pop();
        j
    }

    /// Start a run: a started row with the next attempt number. Returns the run id.
    pub fn start(&self, job: &str, day: &str, now: DateTime<Utc>) -> (String, u32) {
        let attempt = self.job_day(job, day).attempts + 1;
        let run_id = format!("{job}-{day}-{attempt}-{}", now.timestamp_millis() % 100_000);
        self.append(&Row { run_id: run_id.clone(), job: job.into(), event: "started".into(), at: now.timestamp_millis(), day: day.into(), attempt, ..Default::default() });
        (run_id, attempt)
    }

    pub fn end(&self, run_id: &str, job: &str, day: &str, now: DateTime<Utc>, ok: bool, class: &str, count: Option<u64>) {
        let attempt = self.job_day(job, day).attempts;
        self.append(&Row { run_id: run_id.into(), job: job.into(), event: if ok { "done" } else { "failed" }.into(), at: now.timestamp_millis(), day: day.into(), attempt, class: class.into(), count });
    }

    pub fn skip(&self, job: &str, day: &str, now: DateTime<Utc>, class: &str) {
        self.append(&Row { run_id: format!("{job}-{day}-skip"), job: job.into(), event: "skipped".into(), at: now.timestamp_millis(), day: day.into(), class: class.into(), ..Default::default() });
    }

    /// Close a run that a crash left open (a failed row of class crash).
    pub fn close_crashed(&self, open: &Row, now: DateTime<Utc>) {
        self.append(&Row { run_id: open.run_id.clone(), job: open.job.clone(), event: "failed".into(), at: now.timestamp_millis(), day: open.day.clone(), attempt: open.attempt, class: "crash".into(), count: None });
    }

    fn sent_file(&self, day: &str) -> PathBuf {
        self.dir.join(format!(".sent-{day}"))
    }

    /// The day's runs in the manager's shape (one row per run, keyed by its start), when the log grew since the
    /// last send. Returns (lines in the log now, rows).
    pub fn unsent(&self, day: &str) -> (usize, Vec<Value>) {
        let sent: usize = std::fs::read_to_string(self.sent_file(day)).ok().and_then(|s| s.trim().parse().ok()).unwrap_or(0);
        let all = self.rows(day);
        if all.len() <= sent {
            return (all.len(), vec![]);
        }
        (all.len(), manager_rows(&all))
    }

    pub fn mark_sent(&self, day: &str, upto: usize) {
        let _ = std::fs::write(self.sent_file(day), upto.to_string());
    }
}

/// The manager's job id for a laptop job (edge/src/manager.ts JOB_IDS); anything else becomes a slug.
pub fn job_id(job: &str) -> String {
    match job {
        "mra-written-posts" => "posts".into(),
        "mra-visual-posts" => "picture".into(),
        "mra-property-scout" => "scout".into(),
        "mra-weekly-manager" => "weekly".into(),
        "mra-chrome-helper" => "chrome_helper".into(),
        "mra-website-manager" => "website".into(),
        "lead-desk-land" => "leaddesk".into(),
        j => j.chars().map(|c| if c.is_ascii_alphanumeric() { c.to_ascii_lowercase() } else { '_' }).take(40).collect(),
    }
}

fn slug(s: &str) -> Option<String> {
    let t: String = s.chars().map(|c| if c.is_ascii_alphanumeric() { c.to_ascii_lowercase() } else { '_' }).take(40).collect();
    (!t.is_empty()).then_some(t)
}

/// One row per run: {day, job, where, started, ended, ok, checks_passed, checks_total, failed_check, calls}.
pub fn manager_rows(rows: &[Row]) -> Vec<Value> {
    let mut out: Vec<Value> = Vec::new();
    let mut started: std::collections::HashMap<String, usize> = Default::default();
    for r in rows {
        match r.event.as_str() {
            "started" => {
                started.insert(r.run_id.clone(), out.len());
                out.push(serde_json::json!({"day": r.day, "job": job_id(&r.job), "where": "laptop", "started": r.at, "ended": null, "ok": 0, "checks_passed": 0, "checks_total": 0, "failed_check": null, "calls": 0}));
            }
            "done" | "failed" => {
                if let Some(&i) = started.get(&r.run_id) {
                    out[i]["ended"] = r.at.into();
                    out[i]["ok"] = (if r.event == "done" { 1 } else { 0 }).into();
                    out[i]["failed_check"] = if r.event == "done" { Value::Null } else { slug(&r.class).map(Value::from).unwrap_or(Value::Null) };
                }
            }
            "skipped" if r.class != "gave_up" => {
                // covered without a run here (e.g. the cloud drafted the posts): a passed row with no work
                let ok = !r.class.starts_with("missed");
                out.push(serde_json::json!({"day": r.day, "job": job_id(&r.job), "where": if r.class.starts_with("missed") || r.class == "ran" || r.class == "cant_tell" { "claude" } else { "laptop" }, "started": r.at, "ended": r.at, "ok": if ok && r.class != "cant_tell" { 1 } else { 0 }, "checks_passed": 0, "checks_total": 0, "failed_check": if ok && r.class != "cant_tell" { Value::Null } else { slug(&r.class).map(Value::from).unwrap_or(Value::Null) }, "calls": 0}));
            }
            _ => {}
        }
    }
    out
}

/// Send the unsent days' runs to the Worker. Ok(n) = rows sent.
pub async fn push_pending(log: &RunsLog, cloud: &crate::cloud::Cloud, days: &[NaiveDate]) -> anyhow::Result<usize> {
    let mut n = 0;
    for d in days {
        let day = d.to_string();
        let (total, rows) = log.unsent(&day);
        if rows.is_empty() {
            continue;
        }
        cloud.push_runs(&rows).await?;
        n += rows.len();
        log.mark_sent(&day, total);
    }
    Ok(n)
}

/// When may the next attempt start? None = not yet / not today.
pub fn retry_ready(j: &JobDay, now: DateTime<Utc>) -> bool {
    if j.done || j.gave_up || j.permanent || j.attempts >= MAX_ATTEMPTS {
        return false;
    }
    if j.last_was_crash {
        return true; // a run cut off by a restart goes again at once
    }
    match (j.attempts, j.last_fail_at) {
        (0, _) => true,
        (_, None) => true, // a crash row is closed before this is asked; nothing to wait for
        (a, Some(t)) => {
            let wait = RETRY_AFTER_MIN[((a as usize).saturating_sub(1)).min(RETRY_AFTER_MIN.len() - 1)];
            now.timestamp_millis() >= t + wait * 60_000
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    fn t(min: i64) -> DateTime<Utc> {
        Utc.with_ymd_and_hms(2026, 12, 30, 9, 0, 0).unwrap() + chrono::Duration::minutes(min)
    }

    #[test]
    fn attempts_and_backoff_come_from_disk() {
        let d = tempfile::tempdir().unwrap();
        let log = RunsLog::new(d.path());
        let day = "2026-12-30";
        let (id, a) = log.start("posts", day, t(0));
        assert_eq!(a, 1);
        log.end(&id, "posts", day, t(1), false, "transient", None);
        // a new RunsLog (a restart) sees the same count
        let log2 = RunsLog::new(d.path());
        let j = log2.job_day("posts", day);
        assert_eq!((j.attempts, j.done), (1, false));
        assert!(!retry_ready(&j, t(5)), "5 minutes after the failure, not before");
        assert!(retry_ready(&j, t(6)));
        let (id, _) = log2.start("posts", day, t(6));
        log2.end(&id, "posts", day, t(7), false, "transient", None);
        let j = log2.job_day("posts", day);
        assert!(!retry_ready(&j, t(20)) && retry_ready(&j, t(22)), "15 minutes before the 3rd");
        let (id, _) = log2.start("posts", day, t(22));
        log2.end(&id, "posts", day, t(23), false, "transient", None);
        assert!(!retry_ready(&log2.job_day("posts", day), t(600)), "3 attempts a day at most");
    }

    #[test]
    fn a_crash_leaves_an_open_row_and_permanent_errors_stop_at_once() {
        let d = tempfile::tempdir().unwrap();
        let log = RunsLog::new(d.path());
        log.start("posts", "2026-12-30", t(0));
        let j = log.job_day("posts", "2026-12-30");
        let open = j.open.clone().expect("open run");
        log.close_crashed(&open, t(3));
        let j = log.job_day("posts", "2026-12-30");
        assert!(j.open.is_none() && j.crashes == 1 && retry_ready(&j, t(3)), "a crashed run goes again at once");
        assert!(is_permanent("the site asked for a login") && is_permanent("HTTP 403") && !is_permanent("timed out"));
    }

    #[test]
    fn rows_are_counts_only_and_unsent_rows_are_tracked() {
        let d = tempfile::tempdir().unwrap();
        let log = RunsLog::new(d.path());
        let (id, _) = log.start("mra-written-posts", "2026-12-30", t(0));
        log.end(&id, "mra-written-posts", "2026-12-30", t(2), true, "", Some(13));
        let (id, _) = log.start("mra-visual-posts", "2026-12-30", t(3));
        log.end(&id, "mra-visual-posts", "2026-12-30", t(4), false, "transient", None);
        log.skip("did-it-run", "2026-12-30", t(5), "gave_up");
        let (total, rows) = log.unsent("2026-12-30");
        assert_eq!((total, rows.len()), (5, 2), "one row per run in the manager's shape; a give-up adds none");
        assert_eq!(rows[0], serde_json::json!({"day":"2026-12-30","job":"posts","where":"laptop","started":t(0).timestamp_millis(),"ended":t(2).timestamp_millis(),"ok":1,"checks_passed":0,"checks_total":0,"failed_check":null,"calls":0}));
        assert_eq!((rows[1]["job"].as_str(), rows[1]["ok"].as_i64(), rows[1]["failed_check"].as_str()), (Some("picture"), Some(0), Some("transient")));
        log.mark_sent("2026-12-30", total);
        assert!(log.unsent("2026-12-30").1.is_empty());
    }
}
