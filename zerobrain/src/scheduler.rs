//! Persistent jobs in `schedules.json`: recurring reminders (5-field cron or `every 15m`)
//! and one-shot watches (file change, process exit). The file is the only state, so jobs
//! survive restarts; a job missed while down fires once if it is at most CATCHUP late.
//! A web watch (`watch_url`) checks a page on its schedule with no model call and tells the owner only when the
//! page's text changed (idea from Sentient's script watchers; our own code).

use anyhow::{anyhow, Result};
use chrono::{DateTime, Duration, FixedOffset, Utc};
use cron::Schedule;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::str::FromStr;
use std::sync::Mutex;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum JobKind {
    Reminder,
    WatchFile,
    WatchCmdExit,
    /// Recurring: fetch a web page on `schedule`; tell the owner only when its text changed.
    WatchUrl,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Job {
    pub id: String,
    pub kind: JobKind,
    /// Reminder: cron (5 fields) or "every <N>m|h". Watches: unused.
    #[serde(default)]
    pub schedule: Option<String>,
    pub message: String,
    /// WatchFile: path. WatchCmdExit: pid.
    #[serde(default)]
    pub target: Option<String>,
    /// WatchFile: fingerprint at creation.
    #[serde(default)]
    pub baseline: Option<String>,
    pub created: DateTime<Utc>,
    pub last_checked: DateTime<Utc>,
    /// WatchUrl: the page's text at the last check (cut), to say what changed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_text: Option<String>,
    /// WatchUrl: compare with digits masked, so a visitor counter or a clock does not count as a change.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub ignore_numbers: bool,
    /// WatchUrl: checks in a row that failed (the owner hears once, at 3).
    #[serde(default, skip_serializing_if = "is_zero")]
    pub failures: u32,
}

fn is_zero(n: &u32) -> bool {
    *n == 0
}

pub const MAX_WATCHES: usize = 20;
pub const MIN_WATCH_GAP_MINUTES: i64 = 15;
const WATCH_TEXT_CHARS: usize = 20_000;

/// A URL a watch may fetch: http(s), and never this laptop or its home network.
pub fn check_watch_url(url: &str) -> Result<()> {
    let u = url.trim();
    let rest = u.strip_prefix("https://").or_else(|| u.strip_prefix("http://")).ok_or_else(|| anyhow!("a watch needs an http(s) address"))?;
    let host_port = rest.split(['/', '?', '#']).next().unwrap_or("");
    if host_port.contains('@') {
        return Err(anyhow!("addresses with a user name are not watched"));
    }
    let host = if let Some(h) = host_port.strip_prefix('[') { h.split(']').next().unwrap_or("") } else { host_port.split(':').next().unwrap_or("") }.to_lowercase();
    let private = host.is_empty()
        || host == "localhost"
        || host.ends_with(".localhost")
        || host.ends_with(".local")
        || host.ends_with(".internal")
        || host == "0.0.0.0"
        || host == "::1"
        || host.starts_with("127.")
        || host.starts_with("10.")
        || host.starts_with("192.168.")
        || host.starts_with("169.254.")
        || host.starts_with("fc")
        || host.starts_with("fd")
        || host.starts_with("fe80")
        || (host.starts_with("172.") && host.split('.').nth(1).and_then(|o| o.parse::<u8>().ok()).is_some_and(|o| (16..=31).contains(&o)))
        || !host.contains('.') && !host.contains(':');
    if private {
        return Err(anyhow!("watches only look at public websites, not this computer or its network"));
    }
    Ok(())
}

/// The readable text of an HTML page: no scripts, styles or tags, one line per block, spaces collapsed.
pub fn page_text(html: &str) -> String {
    let mut s = html.to_string();
    for tag in ["script", "style", "noscript", "svg", "head"] {
        loop {
            let lower = s.to_lowercase();
            let Some(a) = lower.find(&format!("<{tag}")) else { break };
            let close = format!("</{tag}>");
            let end = lower[a..].find(&close).map_or(s.len(), |i| a + i + close.len());
            s.replace_range(a..end, " ");
        }
    }
    let mut out = String::with_capacity(s.len());
    let mut in_tag = false;
    let mut tag = String::new();
    for ch in s.chars() {
        match (in_tag, ch) {
            (false, '<') => {
                in_tag = true;
                tag.clear();
            }
            (true, '>') => {
                in_tag = false;
                let name: String = tag.trim_start_matches('/').chars().take_while(|c| c.is_ascii_alphanumeric()).collect::<String>().to_lowercase();
                if ["p", "div", "br", "li", "tr", "h1", "h2", "h3", "h4", "h5", "h6", "section", "article", "td", "th", "ul", "ol", "table"].contains(&name.as_str()) {
                    out.push('\n');
                } else {
                    out.push(' ');
                }
            }
            (true, c) => tag.push(c),
            (false, c) => out.push(c),
        }
    }
    let decoded = out.replace("&nbsp;", " ").replace("&amp;", "&").replace("&lt;", "<").replace("&gt;", ">").replace("&quot;", "\"").replace("&#39;", "'");
    let lines: Vec<String> = decoded.lines().map(|l| l.split_whitespace().collect::<Vec<_>>().join(" ")).filter(|l| !l.is_empty()).collect();
    let text = lines.join("\n");
    text.chars().take(WATCH_TEXT_CHARS).collect()
}

fn mask_digits(s: &str) -> String {
    s.chars().map(|c| if c.is_ascii_digit() { '#' } else { c }).collect()
}

/// What changed between two page texts: lines added and removed (at most 5 each, cut to 200 chars).
pub fn describe_change(old: &str, new: &str) -> String {
    let old_lines: std::collections::HashSet<&str> = old.lines().collect();
    let new_lines: std::collections::HashSet<&str> = new.lines().collect();
    let cut = |l: &str| if l.chars().count() > 200 { format!("{}…", l.chars().take(200).collect::<String>()) } else { l.to_string() };
    let added: Vec<String> = new.lines().filter(|l| !old_lines.contains(l)).take(5).map(|l| format!("➕ {}", cut(l))).collect();
    let removed: Vec<String> = old.lines().filter(|l| !new_lines.contains(l)).take(5).map(|l| format!("➖ {}", cut(l))).collect();
    let mut parts = added;
    parts.extend(removed);
    if parts.is_empty() {
        "the page's text moved around (same lines, new order)".into()
    } else {
        parts.join("\n")
    }
}

pub enum Sched {
    Cron(Box<Schedule>),
    Every(Duration),
    /// `once <RFC 3339 time>`: a one-shot reminder (a meeting's action item). Removed after it fires.
    Once(DateTime<Utc>),
}

/// The schedule text of a one-shot reminder at `at`.
pub fn once_spec(at: DateTime<Utc>) -> String {
    format!("once {}", at.to_rfc3339_opts(chrono::SecondsFormat::Secs, true))
}

/// Standard cron day-of-week (0/7=Sun, 1=Mon..6=Sat) -> `cron` crate (1=Sun..7=Sat).
fn translate_dow(field: &str) -> String {
    let map = |s: &str| match s.parse::<u32>() {
        Ok(n) if n <= 7 => (n % 7 + 1).to_string(),
        _ => s.to_string(), // names like MON-FRI, or '*' / '?'
    };
    field
        .split(',')
        .map(|part| {
            let (range, step) = match part.split_once('/') {
                Some((r, s)) => (r, Some(s)),
                None => (part, None),
            };
            let r = range.split('-').map(map).collect::<Vec<_>>().join("-");
            match step {
                Some(s) => format!("{r}/{s}"),
                None => r,
            }
        })
        .collect::<Vec<_>>()
        .join(",")
}

pub fn parse_schedule(spec: &str) -> Result<Sched> {
    let spec = spec.trim();
    if let Some(rest) = spec.strip_prefix("once ") {
        let at = DateTime::parse_from_rfc3339(rest.trim()).map_err(|_| anyhow!("bad one-shot time '{spec}' (want 'once 2026-12-20T09:00:00Z')"))?;
        return Ok(Sched::Once(at.with_timezone(&Utc)));
    }
    if let Some(rest) = spec.strip_prefix("every ") {
        let rest = rest.trim();
        let (num, unit) = rest.split_at(rest.find(|c: char| !c.is_ascii_digit()).unwrap_or(rest.len()));
        let n: i64 = num.parse().map_err(|_| anyhow!("bad interval '{spec}'"))?;
        let d = match unit.trim() {
            "m" | "min" | "mins" => Duration::try_minutes(n),
            "h" | "hr" | "hrs" => Duration::try_hours(n),
            _ => return Err(anyhow!("interval unit must be m or h: '{spec}'")),
        }
        .ok_or_else(|| anyhow!("interval too large: '{spec}'"))?;
        if d < Duration::minutes(1) {
            return Err(anyhow!("interval must be >= 1m"));
        }
        if d > Duration::days(366) {
            return Err(anyhow!("interval must be <= 366 days"));
        }
        return Ok(Sched::Every(d));
    }
    let f: Vec<&str> = spec.split_whitespace().collect();
    if f.len() != 5 {
        return Err(anyhow!("expected 5-field cron (min hour dom mon dow) or 'every 15m', got '{spec}'"));
    }
    let expr = format!("0 {} {} {} {} {}", f[0], f[1], f[2], f[3], translate_dow(f[4]));
    Ok(Sched::Cron(Box::new(Schedule::from_str(&expr).map_err(|e| anyhow!("bad cron '{spec}': {e}"))?)))
}

impl Sched {
    /// First occurrence strictly after `after`, evaluated at the given UTC offset.
    pub fn next_after(&self, after: DateTime<Utc>, tz: FixedOffset) -> Option<DateTime<Utc>> {
        match self {
            Sched::Every(d) => after.checked_add_signed(*d),
            Sched::Once(at) => (*at > after).then_some(*at),
            Sched::Cron(s) => s.after(&after.with_timezone(&tz)).next().map(|t| t.with_timezone(&Utc)),
        }
    }
}

/// Smallest gap between consecutive runs (used to refuse machine-gun schedules).
pub fn min_gap(spec: &str, tz_offset_minutes: i32, now: DateTime<Utc>) -> Result<Duration> {
    let s = parse_schedule(spec)?;
    match &s {
        Sched::Every(d) => return Ok(*d),
        // fires once: no gap to machine-gun anyone with
        Sched::Once(_) => return Ok(Duration::days(366)),
        Sched::Cron(_) => {}
    }
    let tz = FixedOffset::east_opt(tz_offset_minutes * 60).ok_or_else(|| anyhow!("bad tz"))?;
    let mut cur = now;
    let mut best = Duration::days(366);
    for _ in 0..5 {
        let Some(n) = s.next_after(cur, tz) else { break };
        if cur != now {
            best = best.min(n - cur);
        }
        cur = n;
    }
    Ok(best)
}

pub const MAX_JOBS: usize = 50;

pub struct Scheduler {
    path: PathBuf,
    tz: FixedOffset,
    catchup: Duration,
    jobs: Mutex<Vec<Job>>,
}

#[derive(Serialize, Deserialize, Default)]
struct File {
    jobs: Vec<Job>,
}

pub fn pid_alive(pid: &str) -> bool {
    if !pid.chars().all(|c| c.is_ascii_digit()) || pid.is_empty() {
        return false;
    }
    if cfg!(target_os = "linux") {
        Path::new(&format!("/proc/{pid}")).exists()
    } else {
        std::process::Command::new("kill").args(["-0", pid]).output().map(|o| o.status.success()).unwrap_or(false)
    }
}

pub fn fingerprint(path: &str) -> String {
    match std::fs::metadata(path) {
        Ok(m) => format!("{}:{:?}", m.len(), m.modified().ok()),
        Err(_) => "absent".into(),
    }
}

impl Scheduler {
    pub fn load(dir: &Path, tz_offset_minutes: i32, catchup_minutes: i64) -> Result<Scheduler> {
        let path = dir.join("schedules.json");
        let mut jobs = match std::fs::read_to_string(&path) {
            Ok(t) => match serde_json::from_str::<File>(&t) {
                Ok(f) => f.jobs,
                Err(e) => {
                    // Never refuse to boot over a corrupt file: keep it for inspection, start empty.
                    eprintln!("schedules.json is corrupt ({e}); moved to schedules.json.corrupt, starting empty");
                    let _ = std::fs::rename(&path, path.with_extension("json.corrupt"));
                    Vec::new()
                }
            },
            Err(_) => Vec::new(),
        };
        jobs.retain(|j| {
            let ok = !matches!(j.kind, JobKind::Reminder | JobKind::WatchUrl) || j.schedule.as_deref().is_some_and(|s| parse_schedule(s).is_ok());
            if !ok {
                eprintln!("dropping job {} with invalid schedule", j.id);
            }
            ok
        });
        Ok(Scheduler {
            path,
            tz: FixedOffset::east_opt(tz_offset_minutes * 60).ok_or_else(|| anyhow!("bad TZ_OFFSET_MINUTES"))?,
            catchup: Duration::minutes(catchup_minutes),
            jobs: Mutex::new(jobs),
        })
    }

    fn persist(&self, jobs: &[Job]) -> Result<()> {
        let tmp = self.path.with_extension("json.tmp");
        std::fs::write(&tmp, serde_json::to_vec_pretty(&File { jobs: jobs.to_vec() })?)?;
        std::fs::rename(&tmp, &self.path)?;
        Ok(())
    }

    pub fn add(&self, kind: JobKind, schedule: Option<&str>, message: &str, target: Option<&str>, now: DateTime<Utc>) -> Result<String> {
        match kind {
            JobKind::Reminder => {
                parse_schedule(schedule.ok_or_else(|| anyhow!("reminder needs a schedule"))?)?;
            }
            JobKind::WatchFile => {
                if !Path::new(target.unwrap_or("")).is_absolute() {
                    return Err(anyhow!("watch_file needs an absolute path"));
                }
            }
            JobKind::WatchCmdExit => {
                if !target.unwrap_or("").chars().all(|c| c.is_ascii_digit()) || target.unwrap_or("").is_empty() {
                    return Err(anyhow!("watch_cmd_exit needs a numeric pid"));
                }
            }
            JobKind::WatchUrl => {
                check_watch_url(target.unwrap_or(""))?;
                let spec = schedule.ok_or_else(|| anyhow!("a watch needs a schedule, like 'every 1h'"))?;
                if min_gap(spec, self.tz.local_minus_utc() / 60, now)? < Duration::minutes(MIN_WATCH_GAP_MINUTES) {
                    return Err(anyhow!("a watch checks at most every {MIN_WATCH_GAP_MINUTES} minutes"));
                }
                if self.jobs.lock().unwrap().iter().filter(|j| j.kind == JobKind::WatchUrl).count() >= MAX_WATCHES {
                    return Err(anyhow!("watch limit ({MAX_WATCHES}) reached; cancel some first"));
                }
            }
        }
        let mut jobs = self.jobs.lock().unwrap();
        if jobs.len() >= MAX_JOBS {
            return Err(anyhow!("job limit ({MAX_JOBS}) reached; cancel some first"));
        }
        let id = (1..).map(|n| format!("job-{n}")).find(|c| jobs.iter().all(|j| &j.id != c)).unwrap();
        jobs.push(Job {
            id: id.clone(),
            kind,
            schedule: schedule.map(String::from),
            message: message.into(),
            baseline: (kind == JobKind::WatchFile).then(|| fingerprint(target.unwrap_or(""))),
            target: target.map(String::from),
            created: now,
            last_checked: now,
            last_text: None,
            ignore_numbers: false,
            failures: 0,
        });
        self.persist(&jobs)?;
        Ok(id)
    }

    /// Like `add` for a web watch, with the option to ignore digits.
    pub fn add_watch(&self, url: &str, schedule: &str, message: &str, ignore_numbers: bool, now: DateTime<Utc>) -> Result<String> {
        let id = self.add(JobKind::WatchUrl, Some(schedule), message, Some(url.trim()), now)?;
        if ignore_numbers {
            let mut jobs = self.jobs.lock().unwrap();
            if let Some(j) = jobs.iter_mut().find(|j| j.id == id) {
                j.ignore_numbers = true;
            }
            self.persist(&jobs)?;
        }
        Ok(id)
    }

    /// Web watches whose next check is due (a missed check is made once, not once per missed slot).
    pub fn due_watches(&self, now: DateTime<Utc>) -> Vec<Job> {
        let jobs = self.jobs.lock().unwrap();
        jobs.iter()
            .filter(|j| j.kind == JobKind::WatchUrl)
            .filter(|j| {
                // the first check comes right away, to take the page's starting text
                j.last_text.is_none() && j.failures == 0
                    || j.schedule.as_deref().and_then(|s| parse_schedule(s).ok()).and_then(|s| s.next_after(j.last_checked, self.tz)).is_some_and(|n| n <= now)
            })
            .cloned()
            .collect()
    }

    /// Record a check's page text. Returns what changed, or None (first look, or nothing new).
    pub fn record_watch(&self, id: &str, now: DateTime<Utc>, text: &str) -> Result<Option<String>> {
        let mut jobs = self.jobs.lock().unwrap();
        let Some(j) = jobs.iter_mut().find(|j| j.id == id) else { return Ok(None) };
        let text: String = text.chars().take(WATCH_TEXT_CHARS).collect();
        let changed = match &j.last_text {
            None => None,
            Some(old) => {
                let same = if j.ignore_numbers { mask_digits(old) == mask_digits(&text) } else { *old == text };
                (!same).then(|| describe_change(old, &text))
            }
        };
        j.last_text = Some(text);
        j.last_checked = now;
        j.failures = 0;
        self.persist(&jobs)?;
        Ok(changed)
    }

    /// Record a failed check. Returns true exactly when the owner should hear about it (the 3rd failure in a row).
    pub fn watch_failed(&self, id: &str, now: DateTime<Utc>) -> Result<bool> {
        let mut jobs = self.jobs.lock().unwrap();
        let Some(j) = jobs.iter_mut().find(|j| j.id == id) else { return Ok(false) };
        j.failures += 1;
        j.last_checked = now;
        let tell = j.failures == 3;
        self.persist(&jobs)?;
        Ok(tell)
    }

    pub fn list(&self) -> Vec<Job> {
        self.jobs.lock().unwrap().clone()
    }

    pub fn remove(&self, id: &str) -> Result<bool> {
        let mut jobs = self.jobs.lock().unwrap();
        let n = jobs.len();
        jobs.retain(|j| j.id != id);
        let removed = jobs.len() != n;
        if removed {
            self.persist(&jobs)?;
        }
        Ok(removed)
    }

    /// Advance all jobs to `now`; returns `(job id, message)` to deliver. A reminder that was
    /// missed fires at most once (for its latest occurrence, if within the catch-up window),
    /// and the file is only rewritten when something actually changed.
    pub fn tick(&self, now: DateTime<Utc>) -> Result<Vec<(String, String)>> {
        let mut jobs = self.jobs.lock().unwrap();
        let mut fired = Vec::new();
        let mut finished = Vec::new();
        let mut dirty = false;
        for j in jobs.iter_mut() {
            match j.kind {
                JobKind::Reminder => {
                    let Some(s) = j.schedule.as_deref().and_then(|s| parse_schedule(s).ok()) else { continue };
                    if let Sched::Once(at) = s {
                        // a one-shot fires even when late (the laptop was off at the time): the item is still owed
                        if at <= now {
                            let late = if now - at > self.catchup { " (late: I was off at the time)" } else { "" };
                            fired.push((j.id.clone(), format!("⏰ {}{late}", j.message)));
                            finished.push(j.id.clone());
                        }
                        continue;
                    }
                    let Some(first) = s.next_after(j.last_checked, self.tz) else { continue };
                    if first > now {
                        continue;
                    }
                    // Latest occurrence <= now (bounded loop: clock jumps can't spin us).
                    let mut cur = first;
                    for _ in 0..100_000 {
                        match s.next_after(cur, self.tz) {
                            Some(n) if n <= now => cur = n,
                            _ => break,
                        }
                    }
                    if now - cur <= self.catchup {
                        fired.push((j.id.clone(), format!("⏰ {}", j.message)));
                        j.last_checked = cur;
                    } else {
                        j.last_checked = now;
                    }
                    dirty = true;
                }
                JobKind::WatchFile => {
                    let cur = fingerprint(j.target.as_deref().unwrap_or(""));
                    if Some(&cur) != j.baseline.as_ref() {
                        fired.push((j.id.clone(), format!("👀 {} ({})", j.message, j.target.clone().unwrap_or_default())));
                        finished.push(j.id.clone());
                    }
                }
                JobKind::WatchUrl => {} // checked by the daemon (it needs the network): due_watches / record_watch
                JobKind::WatchCmdExit => {
                    if !pid_alive(j.target.as_deref().unwrap_or("")) {
                        fired.push((j.id.clone(), format!("🏁 {}", j.message)));
                        finished.push(j.id.clone());
                    }
                }
            }
        }
        if !finished.is_empty() {
            jobs.retain(|j| !finished.contains(&j.id));
            dirty = true;
        }
        if dirty {
            self.persist(&jobs)?;
        }
        Ok(fired)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    fn utc(y: i32, m: u32, d: u32, h: u32, mi: u32) -> DateTime<Utc> {
        Utc.with_ymd_and_hms(y, m, d, h, mi, 0).unwrap()
    }

    #[test]
    fn a_one_shot_reminder_fires_once_even_late_and_is_removed() {
        let dir = tempfile::tempdir().unwrap();
        let s = Scheduler::load(dir.path(), 360, 10).unwrap();
        let t0 = utc(2026, 12, 19, 10, 0);
        let at = utc(2026, 12, 20, 3, 0);
        let id = s.add(JobKind::Reminder, Some(&once_spec(at)), "send the REHAB checklist", None, t0).unwrap();
        assert!(s.tick(at - Duration::minutes(1)).unwrap().is_empty());
        // the laptop was off for two hours past the time: it still fires, once, and says it is late
        let fired = s.tick(at + Duration::hours(2)).unwrap();
        assert_eq!(fired.len(), 1);
        assert!(fired[0].1.starts_with("⏰ send the REHAB checklist") && fired[0].1.contains("late"), "{fired:?}");
        assert!(s.list().iter().all(|j| j.id != id), "removed after firing");
        assert!(s.tick(at + Duration::hours(3)).unwrap().is_empty());
        assert!(parse_schedule("once tomorrow").is_err());
        assert_eq!(min_gap(&once_spec(at), 0, t0).unwrap(), Duration::days(366));
    }

    #[test]
    fn a_web_watch_speaks_only_when_the_text_changes() {
        let dir = tempfile::tempdir().unwrap();
        let s = Scheduler::load(dir.path(), 360, 10).unwrap();
        let t0 = utc(2026, 12, 18, 10, 0);
        let id = s.add_watch("https://example.com/price", "every 30m", "price of the flat", false, t0).unwrap();
        assert_eq!(s.due_watches(t0).len(), 1, "first look right away");
        assert_eq!(s.record_watch(&id, t0, "Flat A\nPrice 100").unwrap(), None, "first look only takes the baseline");
        assert!(s.due_watches(t0 + Duration::minutes(10)).is_empty());
        let t1 = t0 + Duration::minutes(31);
        assert_eq!(s.due_watches(t1).len(), 1);
        assert_eq!(s.record_watch(&id, t1, "Flat A\nPrice 100").unwrap(), None, "same text: quiet, no model, no message");
        let t2 = t1 + Duration::minutes(31);
        let change = s.record_watch(&id, t2, "Flat A\nPrice 90").unwrap().unwrap();
        assert!(change.contains("➕ Price 90") && change.contains("➖ Price 100"), "{change}");
        // survives a restart with its baseline
        let s2 = Scheduler::load(dir.path(), 360, 10).unwrap();
        assert_eq!(s2.record_watch(&id, t2 + Duration::hours(1), "Flat A\nPrice 90").unwrap(), None);
        // a reminder tick never touches a watch
        assert!(s2.tick(t2 + Duration::hours(5)).unwrap().is_empty());
    }

    #[test]
    fn a_watch_can_ignore_counters_and_clocks() {
        let dir = tempfile::tempdir().unwrap();
        let s = Scheduler::load(dir.path(), 0, 10).unwrap();
        let t0 = utc(2026, 12, 18, 10, 0);
        let id = s.add_watch("https://example.com", "every 1h", "news", true, t0).unwrap();
        s.record_watch(&id, t0, "Headline\nViews 120 · updated 10:01").unwrap();
        assert_eq!(s.record_watch(&id, t0 + Duration::hours(1), "Headline\nViews 455 · updated 11:02").unwrap(), None);
        assert!(s.record_watch(&id, t0 + Duration::hours(2), "New headline\nViews 455 · updated 11:02").unwrap().is_some());
    }

    #[test]
    fn watches_refuse_private_addresses_fast_schedules_and_too_many() {
        let dir = tempfile::tempdir().unwrap();
        let s = Scheduler::load(dir.path(), 0, 10).unwrap();
        let t = utc(2026, 12, 18, 10, 0);
        for bad in ["http://localhost:8080", "http://127.0.0.1/", "https://192.168.1.1", "http://10.0.0.2", "http://172.20.0.1", "file:///etc/passwd", "https://router", "http://[::1]/", "https://user@example.com"] {
            assert!(s.add_watch(bad, "every 1h", "x", false, t).is_err(), "{bad}");
        }
        assert!(s.add_watch("http://172.40.0.1/", "every 1h", "x", false, t).is_ok(), "172.40 is public");
        assert!(s.add_watch("https://example.com", "every 5m", "x", false, t).is_err(), "too often");
        assert!(s.add_watch("https://example.com", "*/5 * * * *", "x", false, t).is_err(), "too often as cron");
        for i in 0..MAX_WATCHES - 1 {
            s.add_watch(&format!("https://example.com/{i}"), "every 1h", "x", false, t).unwrap();
        }
        assert!(s.add_watch("https://example.com/last", "every 1h", "x", false, t).is_err(), "limit");
    }

    #[test]
    fn three_failed_checks_in_a_row_are_told_once() {
        let dir = tempfile::tempdir().unwrap();
        let s = Scheduler::load(dir.path(), 0, 10).unwrap();
        let t = utc(2026, 12, 18, 10, 0);
        let id = s.add_watch("https://example.com", "every 1h", "x", false, t).unwrap();
        let tells: Vec<bool> = (0..5).map(|i| s.watch_failed(&id, t + Duration::hours(i)).unwrap()).collect();
        assert_eq!(tells, vec![false, false, true, false, false]);
        s.record_watch(&id, t + Duration::hours(6), "ok").unwrap();
        assert_eq!(s.list()[0].failures, 0);
    }

    #[test]
    fn page_text_keeps_words_and_drops_code() {
        let html = "<html><head><title>T</title><script>var x=1</script></head><body><h1>Flat&nbsp;A</h1><p>Price <b>90</b> lakh</p><style>p{}</style><ul><li>2 beds</li></ul></body></html>";
        assert_eq!(page_text(html), "Flat A\nPrice 90 lakh\n2 beds");
    }

    #[test]
    fn standard_cron_weekdays_mean_mon_to_fri() {
        // 2026-12-06 is a Sunday: "0 9 * * 1-5" must next fire Monday 2026-12-07 09:00.
        let s = parse_schedule("0 9 * * 1-5").unwrap();
        let tz = FixedOffset::east_opt(0).unwrap();
        assert_eq!(s.next_after(utc(2026, 12, 6, 12, 0), tz), Some(utc(2026, 12, 7, 9, 0)));
        // After Friday 09:00 the next one is Monday, skipping the weekend.
        assert_eq!(s.next_after(utc(2026, 12, 11, 9, 0), tz), Some(utc(2026, 12, 14, 9, 0)));
        // 0 and 7 both mean Sunday.
        let sun = parse_schedule("0 9 * * 0").unwrap();
        assert_eq!(sun.next_after(utc(2026, 12, 7, 0, 0), tz), Some(utc(2026, 12, 13, 9, 0)));
        let sun7 = parse_schedule("0 9 * * 7").unwrap();
        assert_eq!(sun7.next_after(utc(2026, 12, 7, 0, 0), tz), Some(utc(2026, 12, 13, 9, 0)));
    }

    #[test]
    fn timezone_offset_applies() {
        let s = parse_schedule("0 9 * * *").unwrap();
        let tz = FixedOffset::east_opt(4 * 3600).unwrap();
        assert_eq!(s.next_after(utc(2026, 12, 6, 0, 0), tz), Some(utc(2026, 12, 6, 5, 0)));
    }

    #[test]
    fn rejects_bad_specs() {
        assert!(parse_schedule("* * * *").is_err());
        assert!(parse_schedule("every 0m").is_err());
        assert!(parse_schedule("every 5x").is_err());
        assert!(matches!(parse_schedule("every 15m"), Ok(Sched::Every(_))));
    }

    #[test]
    fn survives_restart_and_catchup_policy() {
        let dir = tempfile::tempdir().unwrap();
        let t0 = utc(2026, 12, 6, 12, 0);
        let s = Scheduler::load(dir.path(), 0, 10).unwrap();
        s.add(JobKind::Reminder, Some("every 15m"), "stretch", None, t0).unwrap();
        drop(s);
        // Restart: job still there.
        let s = Scheduler::load(dir.path(), 0, 10).unwrap();
        assert_eq!(s.list().len(), 1);
        // Not due yet.
        assert!(s.tick(t0 + Duration::minutes(10)).unwrap().is_empty());
        // 5 minutes late (within catch-up) -> fires once.
        let f = s.tick(t0 + Duration::minutes(20)).unwrap();
        assert_eq!(f.len(), 1);
        assert!(f[0].1.contains("stretch"));
        // Daemon down for 3 hours: missed runs are skipped, not replayed.
        // (latest missed occurrence is 12 min old > CATCHUP of 10 min)
        assert!(s.tick(t0 + Duration::hours(3) + Duration::minutes(12)).unwrap().is_empty());
        // ...and the cadence resumes afterwards.
        assert_eq!(s.tick(t0 + Duration::hours(3) + Duration::minutes(27)).unwrap().len(), 1);
        // Down for 3h but the latest occurrence is recent: exactly one catch-up fire, not twelve.
        let d2 = tempfile::tempdir().unwrap();
        let s2 = Scheduler::load(d2.path(), 0, 10).unwrap();
        s2.add(JobKind::Reminder, Some("every 15m"), "x", None, t0).unwrap();
        assert_eq!(s2.tick(t0 + Duration::hours(3) + Duration::minutes(3)).unwrap().len(), 1);
    }

    #[test]
    fn watches_fire_once_and_are_removed() {
        let dir = tempfile::tempdir().unwrap();
        let f = dir.path().join("build.log");
        let s = Scheduler::load(dir.path(), 0, 10).unwrap();
        let now = Utc::now();
        s.add(JobKind::WatchFile, None, "log changed", Some(f.to_str().unwrap()), now).unwrap();
        s.add(JobKind::WatchCmdExit, None, "script done", Some("999999999"), now).unwrap(); // no such pid
        assert!(s.add(JobKind::WatchFile, None, "x", Some("relative.log"), now).is_err());
        std::fs::write(&f, "x").unwrap();
        let fired = s.tick(now).unwrap();
        assert_eq!(fired.len(), 2);
        assert!(s.list().is_empty());
        assert!(s.tick(now).unwrap().is_empty());
    }

    #[test]
    fn cancel_job() {
        let dir = tempfile::tempdir().unwrap();
        let s = Scheduler::load(dir.path(), 0, 10).unwrap();
        let id = s.add(JobKind::Reminder, Some("0 9 * * *"), "m", None, Utc::now()).unwrap();
        assert!(s.remove(&id).unwrap());
        assert!(!s.remove(&id).unwrap());
    }

    #[test]
    fn huge_interval_rejected_without_panic() {
        for bad in ["every 99999999999999999h", "every 2000000000000m", "every 9999999999999999999999m", "every 600000m", "every 367d"] {
            assert!(parse_schedule(bad).is_err(), "{bad}");
        }
        assert!(parse_schedule("every 525600m").is_ok());
    }

    #[test]
    fn poisoned_or_corrupt_schedules_json_does_not_crash() {
        let dir = tempfile::tempdir().unwrap();
        let now = Utc::now();
        let poisoned = format!(
            r#"{{"jobs":[{{"id":"job-1","kind":"reminder","schedule":"every 2000000000000m","message":"x","created":"{0}","last_checked":"{0}"}}]}}"#,
            now.to_rfc3339()
        );
        std::fs::write(dir.path().join("schedules.json"), poisoned).unwrap();
        let s = Scheduler::load(dir.path(), 0, 10).unwrap();
        assert!(s.list().is_empty());
        assert!(s.tick(now + Duration::days(3000)).unwrap().is_empty());
        std::fs::write(dir.path().join("schedules.json"), "{not json").unwrap();
        let s = Scheduler::load(dir.path(), 0, 10).unwrap();
        assert!(s.list().is_empty());
        assert!(dir.path().join("schedules.json.corrupt").exists());
    }

    #[test]
    fn catchup_fires_once_for_frequent_job() {
        let dir = tempfile::tempdir().unwrap();
        let t0 = utc(2026, 12, 6, 12, 0);
        let s = Scheduler::load(dir.path(), 0, 10).unwrap();
        s.add(JobKind::Reminder, Some("every 1m"), "ping", None, t0).unwrap();
        let now = t0 + Duration::seconds(9 * 60 + 30);
        let total: usize = (0..20).map(|_| s.tick(now).unwrap().len()).sum();
        assert_eq!(total, 1, "twenty ticks at the same instant fire once");
    }

    #[test]
    fn idle_tick_does_not_write() {
        let dir = tempfile::tempdir().unwrap();
        let t0 = utc(2026, 12, 6, 12, 0);
        let s = Scheduler::load(dir.path(), 0, 10).unwrap();
        s.add(JobKind::Reminder, Some("every 60m"), "x", None, t0).unwrap();
        let p = dir.path().join("schedules.json");
        let before = std::fs::metadata(&p).unwrap().modified().unwrap();
        std::thread::sleep(std::time::Duration::from_millis(20));
        for i in 1..10 {
            s.tick(t0 + Duration::minutes(i)).unwrap();
        }
        assert_eq!(before, std::fs::metadata(&p).unwrap().modified().unwrap());
    }

    #[test]
    fn job_cap_and_min_gap() {
        let dir = tempfile::tempdir().unwrap();
        let s = Scheduler::load(dir.path(), 0, 10).unwrap();
        let now = Utc::now();
        for _ in 0..MAX_JOBS {
            s.add(JobKind::Reminder, Some("every 15m"), "x", None, now).unwrap();
        }
        assert!(s.add(JobKind::Reminder, Some("every 15m"), "x", None, now).is_err());
        assert_eq!(min_gap("every 15m", 0, now).unwrap(), Duration::minutes(15));
        assert!(min_gap("* * * * *", 0, now).unwrap() < Duration::minutes(5));
        assert!(min_gap("0 9 * * *", 0, now).unwrap() >= Duration::hours(24));
    }
}
