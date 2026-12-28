//! Plain replies for the laptop's menu buttons (Jobs > Recent tasks, Schedules, Skills; Memory > What you know
//! about me, My ventures, Remember, Forget, Tidy). Written for a phone and for someone who never types a command:
//! short lines, no internal names (fact slugs, task ids, skill names), no cut-off text, and buttons instead of
//! typed syntax. Every button's callback data is a laptop command (it comes back as his own message), or a
//! "p:<kind>" one-line prompt the cloud already knows; Telegram allows at most 64 bytes, checked here.

use crate::brain::store::Fact;
use crate::brain::ventures::{Venture, Ventures};
use crate::daemon::Daemon;
use crate::memory::markdown::{Status, Task};
use crate::scheduler::{Job, JobKind};
use crate::skills::schedule::{ScheduleSpec, SkillState};
use crate::skills::Skill;
use chrono::{DateTime, Datelike, Duration, NaiveDate, NaiveDateTime, NaiveTime, Utc};
use serde_json::{json, Value};

/// Telegram's limit on a button's callback data.
pub const MAX_CALLBACK_BYTES: usize = 64;
/// One /memory page stays well under Telegram's 4096 characters.
const PAGE_CHARS: usize = 2600;
const PAGE_FACTS: usize = 10;
/// How long a "What should I note for ...?" question waits for its one-line answer.
pub const NOTE_PROMPT_MINUTES: i64 = 10;

/// A reply and its buttons.
#[derive(Debug, Clone, PartialEq)]
pub struct Out {
    pub text: String,
    pub keyboard: Option<Value>,
}

impl Out {
    pub fn text(t: impl Into<String>) -> Out {
        Out { text: t.into(), keyboard: None }
    }
}

/// An inline keyboard from rows of (label, callback data). Buttons over Telegram's limit are left out (a message
/// with one bad button is refused whole); empty rows are dropped; no rows at all is no keyboard.
pub fn keyboard(rows: Vec<Vec<(String, String)>>) -> Option<Value> {
    let rows: Vec<Value> = rows
        .into_iter()
        .map(|r| r.into_iter().filter(|(_, d)| !d.is_empty() && d.len() <= MAX_CALLBACK_BYTES).map(|(t, d)| json!({"text": t, "callback_data": d})).collect::<Vec<_>>())
        .filter(|r| !r.is_empty())
        .map(Value::Array)
        .collect();
    (!rows.is_empty()).then(|| json!({ "inline_keyboard": rows }))
}

fn b(label: impl Into<String>, data: impl Into<String>) -> (String, String) {
    (label.into(), data.into())
}

/// Buttons in rows of `n`.
fn rows_of(v: Vec<(String, String)>, n: usize) -> Vec<Vec<(String, String)>> {
    v.chunks(n.max(1)).map(|c| c.to_vec()).collect()
}

/// "3:00 PM"
pub fn clock(t: NaiveTime) -> String {
    t.format("%-I:%M %p").to_string()
}

/// "today 3:00 PM", "tomorrow 3:00 PM", "Fri 8:28 PM", "Mon 5 Jan 9:00 AM"
pub fn when(at: NaiveDateTime, today: NaiveDate) -> String {
    let d = at.date();
    let day = if d == today {
        "today".to_string()
    } else if d == today + Duration::days(1) {
        "tomorrow".to_string()
    } else if d < today + Duration::days(7) && d > today {
        d.format("%a").to_string()
    } else {
        d.format("%a %-d %b").to_string()
    };
    format!("{day} {}", clock(at.time()))
}

/// "24 Dec"
pub fn day_month(d: NaiveDate) -> String {
    d.format("%-d %b").to_string()
}

/// A skill's name as he would say it: "mra-written-posts" -> "Written posts".
pub fn routine_name(name: &str) -> String {
    let base = name.strip_prefix("mra-").unwrap_or(name).replace(['-', '_'], " ");
    let mut c = base.trim().chars();
    match c.next() {
        Some(f) => f.to_uppercase().collect::<String>() + c.as_str(),
        None => name.to_string(),
    }
}

/// The next time a schedule will fire (local to the schedule), or None if it never can.
pub fn next_run(sc: &ScheduleSpec, now: DateTime<Utc>, last: Option<NaiveDate>) -> Option<NaiveDateTime> {
    let at = NaiveTime::parse_from_str(&sc.time, "%H:%M").ok()?;
    let days = sc.day_set().ok()?;
    let l = sc.local(now);
    for ahead in 0..8 {
        let d = l.date() + Duration::days(ahead);
        if !days.contains(&d.weekday()) {
            continue;
        }
        if ahead == 0 && (last == Some(d) || l > d.and_time(at) + Duration::minutes(sc.catchup_minutes)) {
            continue; // already ran today, or today's window has passed
        }
        return Some(d.and_time(at));
    }
    None
}

// ---------- Skills and Schedules ----------

/// One line per routine: on or off, when it runs next, when it last ran (when that was not today or yesterday).
fn routine_line(s: &Skill, st: &SkillState, now: DateTime<Utc>) -> String {
    let mut name = routine_name(&s.meta.name);
    if s.meta.kind == "laptop" {
        name.push_str(" reminder");
    }
    let Some(sc) = &s.meta.schedule else { return format!("• {name}: when you ask") };
    if !st.is_enabled(&s.meta.name) {
        let why = if s.meta.kind == "claude" { " here (it runs as a Claude scheduled task)" } else { "" };
        return format!("• {name}: off{why}");
    }
    let today = sc.local(now).date();
    let next = next_run(sc, now, st.last(&s.meta.name)).map(|t| format!(", next {}", when(t, today))).unwrap_or_default();
    let last = match st.last(&s.meta.name) {
        Some(d) if d >= today - Duration::days(1) => String::new(),
        Some(d) => format!(" (last ran {})", day_month(d)),
        None => " (hasn't run yet)".to_string(),
    };
    format!("• {name}: on{next}{last}")
}

/// A reminder or watch as one line ("Reminder: call the bank, next tomorrow 9:00 AM").
fn job_line(j: &Job, now: DateTime<Utc>, tz_min: i32) -> String {
    let tz = chrono::FixedOffset::east_opt(tz_min * 60).unwrap_or_else(|| chrono::FixedOffset::east_opt(0).unwrap());
    let today = (now + Duration::minutes(tz_min as i64)).date_naive();
    let msg = first_sentence(&j.message, 70);
    match j.kind {
        JobKind::Reminder => {
            let next = j.schedule.as_deref().and_then(|s| crate::scheduler::parse_schedule(s).ok()).and_then(|s| s.next_after(now, tz));
            match next {
                Some(t) => format!("• Reminder: {msg}, next {}", when((t + Duration::minutes(tz_min as i64)).naive_utc(), today)),
                None => format!("• Reminder: {msg}"),
            }
        }
        JobKind::WatchUrl => format!("• Watching a web page: {msg}"),
        JobKind::WatchFile => format!("• Watching a file: {msg}"),
        JobKind::WatchCmdExit => format!("• Waiting for a job to finish: {msg}"),
    }
}

/// /skills (`run_buttons`) and /jobs: every routine on one line, then the reminders and watches the laptop keeps.
/// Run buttons only for the routines that are safe to run again by hand: written posts and picture posts.
/// (The scout and the weekly review email people; a second run would email them twice.)
pub fn routines(skills: &[Skill], st: &SkillState, jobs: &[Job], now: DateTime<Utc>, tz_min: i32, run_buttons: bool) -> Out {
    let mut lines: Vec<String> = Vec::new();
    let mut btns: Vec<(String, String)> = Vec::new();
    let mut shown: Vec<&Skill> = skills.iter().collect();
    // scheduled and on first, then the rest, each by name
    shown.sort_by_key(|s| (!(s.meta.schedule.is_some() && st.is_enabled(&s.meta.name)), routine_name(&s.meta.name)));
    if !run_buttons {
        shown.retain(|s| s.meta.schedule.is_some());
    }
    for s in &shown {
        lines.push(routine_line(s, st, now));
        if run_buttons {
            match s.meta.kind.as_str() {
                "native:posts" => btns.push(b(format!("Run {}", routine_name(&s.meta.name).to_lowercase()), format!("/skill {}", s.meta.name))),
                "native:visual" => btns.push(b("🖼 Make a picture post", "p:design")),
                _ => {}
            }
        }
    }
    let mut text = if run_buttons { "🛠 Your routines\n".to_string() } else { "⏰ What runs by itself\n".to_string() };
    if lines.is_empty() {
        text.push_str("No routines are set up yet.");
    } else {
        text.push_str(&lines.join("\n"));
    }
    let mut cancel: Vec<(String, String)> = Vec::new();
    if !jobs.is_empty() {
        text.push_str("\n\nReminders and watches on the laptop\n");
        let shown_jobs: Vec<&Job> = jobs.iter().take(10).collect();
        text.push_str(&shown_jobs.iter().enumerate().map(|(i, j)| format!("{} {}", i + 1, job_line(j, now, tz_min).trim_start_matches("• "))).collect::<Vec<_>>().join("\n"));
        if !run_buttons {
            cancel = shown_jobs.iter().enumerate().map(|(i, j)| b(format!("✖ Stop {}", i + 1), format!("/cancel {}", j.id))).collect();
        }
    } else if !run_buttons {
        text.push_str("\n\nNo reminders are set on the laptop. Reminders you set in My day are kept in the cloud.");
    }
    if run_buttons && !btns.is_empty() {
        text.push_str("\n\nTap one to run it now.");
    }
    let mut rows = rows_of(btns, 2);
    rows.extend(rows_of(cancel, 4));
    Out { text, keyboard: keyboard(rows) }
}

// ---------- Recent tasks ----------

/// The first sentence of a text, on one line, at most about `max` characters, cut at a word.
pub fn first_sentence(s: &str, max: usize) -> String {
    let one = s.split('\n').map(str::trim).find(|l| !l.is_empty()).unwrap_or("").to_string();
    let one = one.split(". ").next().unwrap_or(&one).trim_end_matches('.').trim().to_string();
    if one.chars().count() <= max {
        return one;
    }
    let mut out = String::new();
    for w in one.split_whitespace() {
        if out.chars().count() + w.chars().count() + 1 > max {
            break;
        }
        if !out.is_empty() {
            out.push(' ');
        }
        out.push_str(w);
    }
    format!("{}…", out.trim_end_matches([',', ';', ':']))
}

/// A task's directive as a short title: "Read-only: list the folders in x" -> "List the folders in x".
pub fn task_title(directive: &str) -> String {
    let mut t = directive.trim();
    for p in ["Read-only:", "read-only:", "Read only:", "READ-ONLY:"] {
        if let Some(r) = t.strip_prefix(p) {
            t = r.trim();
        }
    }
    let s = first_sentence(t, 60);
    let mut c = s.chars();
    match c.next() {
        Some(f) => f.to_uppercase().collect::<String>() + c.as_str(),
        None => "A job".into(),
    }
}

fn outcome(s: Status) -> &'static str {
    match s {
        Status::Completed => "✅ Done",
        Status::Failed => "❌ Didn't work",
        Status::InProgress => "🔄 Working on it",
        Status::PendingClaude | Status::PendingDaemon => "⏳ Waiting",
    }
}

/// The date in a task id (TASK-YYYYMMDD-HHMMSS, UTC), in local time.
fn task_day(id: &str, tz_min: i32) -> Option<NaiveDate> {
    let stamp = id.strip_prefix("TASK-")?.get(..15)?;
    let t = NaiveDateTime::parse_from_str(stamp, "%Y%m%d-%H%M%S").ok()?;
    Some((t + Duration::minutes(tz_min as i64)).date())
}

/// /tasks: the newest first, one line each: date, outcome, short title.
pub fn tasks_text(newest_first: &[&Task], tz_min: i32) -> String {
    if newest_first.is_empty() {
        return "No tasks yet. Jobs you give Claude Code show up here.".into();
    }
    let mut s = String::from("🗂 Recent tasks\n");
    for t in newest_first.iter().take(8) {
        let day = task_day(&t.id, tz_min).map(day_month).unwrap_or_default();
        s.push_str(&format!("• {day} · {} · {}\n", outcome(t.status), task_title(&t.directive)));
    }
    s.trim_end().to_string()
}

// ---------- My ventures ----------

/// Is this fact about that venture (tagged with its key, or named "<key>-...")?
pub fn is_about(f: &Fact, v: &Venture) -> bool {
    let k = v.key.as_str();
    let pre = format!("{k}-");
    f.tags.iter().any(|t| t == k || t.starts_with(&pre)) || f.slug.starts_with(&pre)
}

/// What a venture is, in its own first words ("Dhaka property brokerage").
fn what_it_is(v: &Venture) -> String {
    let s = v.summary.split([':', '.']).next().unwrap_or(&v.summary).trim();
    if s.is_empty() { v.name.clone() } else { s.to_string() }
}

fn notes_count(n: usize) -> String {
    match n {
        0 => "No notes yet".into(),
        1 => "1 note".into(),
        n => format!("{n} notes"),
    }
}

/// /ventures: one line per venture and a button to add a note to each.
pub fn ventures(v: &Ventures, facts: &[Fact]) -> Out {
    let mut s = String::from("🏢 Your ventures\n");
    let mut btns = Vec::new();
    for ven in &v.list {
        let n = facts.iter().filter(|f| !f.slug.starts_with("lesson-") && is_about(f, ven)).count();
        s.push_str(&format!("• {}: {}. {}.\n", ven.name, what_it_is(ven), notes_count(n)));
        btns.push(b(format!("📝 {}", ven.name), format!("/venture {}", ven.key)));
    }
    s.push_str("\nTap a venture to add a note to it.");
    Out { text: s, keyboard: keyboard(rows_of(btns, 2)) }
}

/// The one-line question after a venture button. His reply (the next plain message) becomes the note.
pub fn note_prompt(ven: &Venture) -> Out {
    Out {
        text: format!("What should I note for {}? Reply here in one message.", ven.name),
        keyboard: Some(json!({ "force_reply": true, "input_field_placeholder": "a short fact, e.g. the next pilot starts in March" })),
    }
}

// ---------- What you know about me ----------

/// A fact as he would read it: lessons lose their worked example, whitespace is tidied.
pub fn fact_display(f: &Fact) -> String {
    let t = if f.slug.starts_with("lesson-") { f.text.split(" | e.g.").next().unwrap_or(&f.text) } else { &f.text };
    t.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Facts in reading order, each with its group's title: one group per venture, then how I answer (lessons),
/// then everything else.
pub fn grouped<'a>(facts: &'a [Fact], v: &'a Ventures) -> Vec<(String, &'a Fact)> {
    let mut out: Vec<(String, &Fact)> = Vec::new();
    let mut used = std::collections::BTreeSet::new();
    for ven in &v.list {
        for f in facts.iter().filter(|f| !f.slug.starts_with("lesson-") && is_about(f, ven)) {
            if used.insert(f.slug.clone()) {
                out.push((ven.name.clone(), f));
            }
        }
    }
    for f in facts.iter().filter(|f| !f.slug.starts_with("lesson-")) {
        if used.insert(f.slug.clone()) {
            out.push(("Other notes".into(), f));
        }
    }
    for f in facts.iter().filter(|f| f.slug.starts_with("lesson-")) {
        out.push(("How I answer (lessons I passed)".into(), f));
    }
    out
}

/// Pages of `grouped` facts: each page at most PAGE_FACTS facts and about PAGE_CHARS characters.
pub fn pages(items: &[(String, &Fact)]) -> Vec<std::ops::Range<usize>> {
    let mut out = Vec::new();
    let (mut start, mut chars) = (0usize, 0usize);
    for (i, (_, f)) in items.iter().enumerate() {
        let c = fact_display(f).chars().count() + 8;
        if i > start && (i - start >= PAGE_FACTS || chars + c > PAGE_CHARS) {
            out.push(start..i);
            start = i;
            chars = 0;
        }
        chars += c;
    }
    if start < items.len() {
        out.push(start..items.len());
    }
    out
}

/// Two facts that disagree, from the same check the tidy uses: (older, newer, what they disagree on).
pub type Disagreement = (Fact, Fact, String);

/// /memory [page]: readable facts grouped by venture, numbered, with Forget buttons and Back / More.
/// Page 1 starts with any two notes that disagree, and a Tidy button.
pub fn memory_page(facts: &[Fact], v: &Ventures, page: usize, disagree: &[Disagreement]) -> Out {
    if facts.is_empty() {
        return Out { text: "I don't have any notes about you yet. Tap Remember this to add one.".into(), keyboard: keyboard(vec![vec![b("🧠 Remember this", "p:remember")]]) };
    }
    let items = grouped(facts, v);
    let ps = pages(&items);
    let p = page.clamp(1, ps.len());
    let range = ps[p - 1].clone();
    let mut s = format!("🧠 What I know about you ({} notes)", items.len());
    if ps.len() > 1 {
        s.push_str(&format!(", page {p} of {}", ps.len()));
    }
    s.push('\n');
    let mut rows: Vec<Vec<(String, String)>> = Vec::new();
    if p == 1 && !disagree.is_empty() {
        s.push_str("\n⚠️ These notes disagree:\n");
        for (old, new, _) in disagree.iter().take(3) {
            s.push_str(&format!("• Older: {}\n• Newer: {}\n", fact_display(old), fact_display(new)));
        }
        s.push_str("Tap Tidy my notes to keep the newer one.\n");
        rows.push(vec![b("🧹 Tidy my notes", "/tidy")]);
    }
    let mut group = String::new();
    let mut forget = Vec::new();
    for i in range {
        let (g, f) = &items[i];
        if *g != group {
            s.push_str(&format!("\n{g}\n"));
            group = g.clone();
        }
        s.push_str(&format!("{}. {}\n", i + 1, fact_display(f)));
        forget.push(b(format!("Forget {}", i + 1), format!("/forget {}", f.slug)));
    }
    s.push_str("\nTo forget a note, tap Forget and its number.");
    rows.extend(rows_of(forget, 5));
    let mut nav = Vec::new();
    if p > 1 {
        nav.push(b("‹ Back", format!("/memory {}", p - 1)));
    }
    if p < ps.len() {
        nav.push(b("More ›", format!("/memory {}", p + 1)));
    }
    rows.push(nav);
    Out { text: s.trim_end().to_string(), keyboard: keyboard(rows) }
}

/// The facts a typed /forget means: the exact name, the name the words make, or the facts whose name or text
/// has every word (best first).
pub fn forget_matches<'a>(facts: &'a [Fact], words: &str) -> Vec<&'a Fact> {
    let w = words.trim();
    if w.is_empty() {
        return vec![];
    }
    if let Some(f) = facts.iter().find(|f| f.slug == w || f.slug == crate::brain::store::slugify(w)) {
        return vec![f];
    }
    let low: Vec<String> = w.to_lowercase().split(|c: char| !c.is_alphanumeric()).filter(|x| x.len() >= 2).map(String::from).collect();
    if low.is_empty() {
        return vec![];
    }
    facts.iter().filter(|f| {
        let hay = format!("{} {}", f.slug.replace('-', " "), f.text).to_lowercase();
        low.iter().all(|x| hay.contains(x.as_str()))
    }).collect()
}

/// A typed /forget with words: which one he meant (never deleted without a tap).
pub fn forget_choice(found: &[&Fact]) -> Out {
    match found {
        [] => Out::text("I couldn't find a note like that. Memory > What you know about me shows them all, with a button to forget each one."),
        list => {
            let mut s = String::from(if list.len() == 1 { "Forget this note?\n" } else { "Which note should I forget?\n" });
            let mut btns = Vec::new();
            for (i, f) in list.iter().take(8).enumerate() {
                s.push_str(&format!("{}. {}\n", i + 1, fact_display(f)));
                btns.push(b(if list.len() == 1 { "Yes, forget it".to_string() } else { format!("Forget {}", i + 1) }, format!("/forget {}", f.slug)));
            }
            Out { text: s.trim_end().to_string(), keyboard: keyboard(rows_of(btns, 4)) }
        }
    }
}

// ---------- the daemon side ----------

impl Daemon {
    /// Send a reply with its buttons (secrets are taken out first, as for every reply).
    pub async fn send_out(&self, o: &Out) {
        let text = crate::config::redact(&o.text, &self.cfg.secrets());
        let r = match &o.keyboard {
            Some(k) => self.notifier.send_with_buttons(&text, k).await,
            None => self.notifier.send(&text).await,
        };
        if let Err(e) = r {
            eprintln!("notify failed: {}", crate::config::redact(&e.to_string(), &self.cfg.secrets()));
        }
    }

    fn tz_min(&self) -> i32 {
        self.cfg.tz_offset_minutes
    }

    /// /skills (with run buttons) or /jobs (what runs by itself, with Stop buttons for reminders).
    pub fn routines_out(&self, run_buttons: bool) -> Out {
        let skills = self.skills.lock().unwrap().skills.clone();
        let st = self.skill_state.lock().unwrap().clone();
        routines(&skills, &st, &self.scheduler.list(), Utc::now(), self.tz_min(), run_buttons)
    }

    /// /tasks text (also mirrored to the cloud).
    pub async fn tasks_out(&self) -> String {
        match crate::executor::load_retry(&*self.bridge).await {
            Ok(d) => {
                let mut v: Vec<&Task> = d.tasks().collect();
                v.reverse();
                tasks_text(&v, self.tz_min())
            }
            Err(e) => {
                eprintln!("tasks: could not read the memory file: {e}");
                "I couldn't read the task list just now. Try again in a minute.".into()
            }
        }
    }

    /// /venture <key> [note]: with a note, saves it; without, asks for it in one line.
    pub async fn venture_command(&self, arg: &str) {
        let v = crate::brain::ventures::get();
        let (key, note) = arg.split_once(char::is_whitespace).map(|(a, b)| (a, b.trim())).unwrap_or((arg, ""));
        let Some(ven) = v.find(key) else {
            let mut o = ventures(v, &self.store.list_facts());
            o.text = "Which venture? Tap one.".into();
            return self.send_out(&o).await;
        };
        if note.is_empty() {
            *self.pending_note.lock().unwrap() = Some((ven.key.clone(), Utc::now()));
            return self.send_out(&note_prompt(ven)).await;
        }
        self.save_venture_note(ven, note).await
    }

    async fn save_venture_note(&self, ven: &Venture, note: &str) {
        let name = format!("{} {}", ven.key, note.split_whitespace().take(5).collect::<Vec<_>>().join(" "));
        match self.store.remember(Some(&name), &[ven.key.clone(), "venture".into()], note) {
            Ok(slug) => {
                self.store.log("remembered", crate::brain::store::Origin::Owner, &format!("{slug}: {note}"), true);
                self.share_nudge_pub();
                self.send_out(&Out { text: format!("🧠 Got it, noted for {}.", ven.name), keyboard: keyboard(vec![vec![b("↩️ Undo", format!("/forget {slug}"))]]) }).await
            }
            Err(e) => self.send_out(&Out::text(format!("❌ I couldn't save that: {e}"))).await,
        }
    }

    /// The plain message right after a venture's "What should I note...?" is that venture's note.
    /// Returns true when it was taken as one.
    pub async fn take_pending_note(&self, text: &str) -> bool {
        let pending = self.pending_note.lock().unwrap().take();
        let Some((key, at)) = pending else { return false };
        if text.starts_with('/') || Utc::now() - at > Duration::minutes(NOTE_PROMPT_MINUTES) {
            return false;
        }
        let Some(ven) = crate::brain::ventures::get().find(&key) else { return false };
        self.save_venture_note(ven, text).await;
        true
    }

    /// /memory [page]
    pub fn memory_out(&self, arg: &str) -> Out {
        let page = arg.trim().parse::<usize>().unwrap_or(1).max(1);
        let facts = self.store.list_facts();
        let disagree = self.store.disagreements();
        memory_page(&facts, crate::brain::ventures::get(), page, &disagree)
    }

    /// /remember: saved, with an Undo button.
    pub async fn remember_command(&self, arg: &str) {
        if arg.trim().is_empty() {
            return self.send_out(&Out { text: "What should I remember? Reply here.".into(), keyboard: keyboard(vec![vec![b("🧠 Remember this", "p:remember")]]) }).await;
        }
        let r = crate::brain::store::parse_remember_args(arg).and_then(|(name, text)| self.store.remember(name.as_deref(), &[], &text).map(|slug| (slug, text)));
        match r {
            Ok((slug, text)) => {
                self.store.log("remembered", crate::brain::store::Origin::Owner, &format!("{slug}: {text}"), true);
                self.share_nudge_pub();
                self.send_out(&Out { text: format!("🧠 Got it. I'll remember: {}", text.split_whitespace().collect::<Vec<_>>().join(" ")), keyboard: keyboard(vec![vec![b("↩️ Undo", format!("/forget {slug}"))]]) }).await
            }
            Err(e) => self.send_out(&Out::text(format!("❌ I couldn't save that: {e}"))).await,
        }
    }

    /// /forget <name or words>: an exact name (from a button) is set aside at once, with Undo; words ask first.
    pub async fn forget_command(&self, arg: &str) {
        let arg = arg.trim();
        if arg.is_empty() {
            return self.send_out(&Out { text: "Which note should I forget? Memory > What you know about me shows them, with a button for each.".into(), keyboard: keyboard(vec![vec![b("🧠 What you know about me", "/memory")]]) }).await;
        }
        let facts = self.store.list_facts();
        if let Some(f) = facts.iter().find(|f| f.slug == arg) {
            return match self.store.put_aside(&f.slug) {
                Ok(()) => {
                    self.share_nudge_pub();
                    self.send_out(&Out { text: format!("🗑 Forgot: {}", fact_display(f)), keyboard: keyboard(vec![vec![b("↩️ Undo", format!("/tidy restore {}", f.slug))]]) }).await
                }
                Err(e) => self.send_out(&Out::text(format!("❌ I couldn't forget it: {e}"))).await,
            };
        }
        self.send_out(&forget_choice(&forget_matches(&facts, arg))).await
    }

    /// /tidy and /tidy restore <name>, in plain words.
    pub async fn tidy_command(&self, arg: &str) {
        let (sub, rest) = arg.split_once(' ').map(|(a, b)| (a, b.trim())).unwrap_or((arg.trim(), ""));
        match sub {
            "restore" => match self.store.restore(rest) {
                Ok(()) => {
                    self.share_nudge_pub();
                    let text = self.store.list_facts().into_iter().find(|f| f.slug == rest).map(|f| fact_display(&f)).unwrap_or_default();
                    self.send_out(&Out::text(format!("♻️ It's back in my notes: {text}"))).await
                }
                Err(e) if e.to_string().contains("already exists") => self.send_out(&Out::text("♻️ That note is already in my notes.")).await,
                Err(_) => self.send_out(&Out::text("I can't find that note any more.")).await,
            },
            "" => match self.store.tidy_at(Utc::now()) {
                Ok(r) if r.is_empty() => {
                    let aside = self.store.set_aside_facts();
                    if aside.is_empty() {
                        return self.send_out(&Out::text("🧹 My notes are already tidy.")).await;
                    }
                    self.send_out(&self.set_aside_out("🧹 My notes are already tidy.", &aside)).await
                }
                Ok(r) => {
                    self.share_nudge_pub();
                    let gone: Vec<String> = r.merged.iter().map(|(d, _)| d.clone()).chain(r.replaced.iter().map(|(o, _, _)| o.clone())).collect();
                    self.send_out(&self.set_aside_out(&tidy_summary(&r), &gone)).await
                }
                Err(e) => self.send_out(&Out::text(format!("❌ I couldn't tidy my notes: {e}"))).await,
            },
            _ => self.send_out(&Out::text("Tap Tidy my notes to merge repeated notes.")).await,
        }
    }

    /// A message listing notes that were set aside, each with a Bring back button.
    pub fn set_aside_out(&self, head: &str, slugs: &[String]) -> Out {
        let mut s = format!("{head}\n");
        let mut btns = Vec::new();
        let shown: Vec<(String, String)> = slugs.iter().filter_map(|sl| self.store.set_aside_text(sl).map(|t| (sl.clone(), t))).take(5).collect();
        if !shown.is_empty() {
            s.push_str("\nNotes I set aside:\n");
            for (i, (slug, t)) in shown.iter().enumerate() {
                s.push_str(&format!("{}. {}\n", i + 1, t.split(" | e.g.").next().unwrap_or(t).split_whitespace().collect::<Vec<_>>().join(" ")));
                btns.push(b(format!("↩️ Bring back {}", i + 1), format!("/tidy restore {slug}")));
            }
        }
        Out { text: s.trim_end().to_string(), keyboard: keyboard(rows_of(btns, 2)) }
    }

    /// The nightly tidy's message (sent only when something changed).
    pub fn tidy_out(&self, r: &crate::brain::store::TidyReport) -> Out {
        let gone: Vec<String> = r.merged.iter().map(|(d, _)| d.clone()).chain(r.replaced.iter().map(|(o, _, _)| o.clone())).collect();
        self.set_aside_out(&tidy_summary(r).replacen("Tidied my notes", "I tidied my notes overnight", 1), &gone)
    }

    /// Mirror helpers: the cloud keeps these texts while the laptop is off (buttons can't be mirrored).
    pub fn routines_text(&self, run_buttons: bool) -> String {
        self.routines_out(run_buttons).text.replace("\n\nTap one to run it now.", "")
    }
}

/// "🧹 Tidied my notes: 2 repeated notes merged, and 1 pair that disagreed settled (I kept the newer). Nothing is deleted."
pub fn tidy_summary(r: &crate::brain::store::TidyReport) -> String {
    let mut parts = Vec::new();
    match r.merged.len() {
        0 => {}
        1 => parts.push("1 repeated note merged".to_string()),
        n => parts.push(format!("{n} repeated notes merged")),
    }
    match r.replaced.len() {
        0 => {}
        1 => parts.push("1 pair that disagreed settled (I kept the newer one)".to_string()),
        n => parts.push(format!("{n} pairs that disagreed settled (I kept the newer ones)")),
    }
    format!("🧹 Tidied my notes: {}. Nothing is deleted.", parts.join(", and "))
}

/// The laptop's menu replies, for a test that taps through them: no internal names or typed syntax.
pub fn looks_plain(s: &str) -> Result<(), String> {
    for bad in [".env", "Usage:", "TASK-", "<", "UTC+", "native:", "PENDING_", "COMPLETED", "/venture ", "/tidy restore", "/meetings ", "/cancel ", "/skill "] {
        if s.contains(bad) {
            return Err(format!("{bad:?} in {s:?}"));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    fn fact(slug: &str, tags: &[&str], text: &str) -> Fact {
        Fact { slug: slug.into(), tags: tags.iter().map(|t| t.to_string()).collect(), text: text.into() }
    }

    fn spec(days: &str, time: &str) -> ScheduleSpec {
        serde_json::from_value(json!({"days": days, "time": time, "tz_offset_minutes": 360, "catchup_minutes": 30})).unwrap()
    }

    #[test]
    fn keyboard_drops_buttons_over_64_bytes_and_empty_rows() {
        let long = format!("/forget {}", "a".repeat(60));
        let k = keyboard(vec![vec![b("ok", "/memory 2"), b("too long", long)], vec![b("x", "y".repeat(65))]]).unwrap();
        let rows = k["inline_keyboard"].as_array().unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].as_array().unwrap().len(), 1);
        assert!(keyboard(vec![vec![b("x", "y".repeat(65))]]).is_none());
    }

    #[test]
    fn next_run_today_tomorrow_and_weekly() {
        let s = spec("daily", "15:00");
        // 10:00 Dhaka (04:00 UTC) on 29 Dec: today at 3 PM
        let now = Utc.with_ymd_and_hms(2026, 12, 29, 4, 0, 0).unwrap();
        let today = NaiveDate::from_ymd_opt(2026, 12, 29).unwrap();
        assert_eq!(when(next_run(&s, now, None).unwrap(), today), "today 3:00 PM");
        // already ran today: tomorrow
        assert_eq!(when(next_run(&s, now, Some(today)).unwrap(), today), "tomorrow 3:00 PM");
        // 4 PM Dhaka, the 30-minute window has passed: tomorrow
        let late = Utc.with_ymd_and_hms(2026, 12, 29, 10, 0, 0).unwrap();
        assert_eq!(when(next_run(&s, late, None).unwrap(), today), "tomorrow 3:00 PM");
        // 29 Dec 2026 is a Tuesday; Friday's review is on Fri
        assert_eq!(when(next_run(&spec("fri", "20:28"), now, None).unwrap(), today), "Fri 8:28 PM");
        // a window that crosses midnight: 11:50 PM local, due at 11:45 PM, still today
        let s2 = spec("daily", "23:45");
        let near = Utc.with_ymd_and_hms(2026, 12, 29, 17, 50, 0).unwrap();
        assert_eq!(when(next_run(&s2, near, None).unwrap(), today), "today 11:45 PM");
    }

    #[test]
    fn routine_names_and_task_titles_read_like_words() {
        assert_eq!(routine_name("mra-written-posts"), "Written posts");
        assert_eq!(routine_name("mra-chrome-helper"), "Chrome helper");
        assert_eq!(task_title("Read-only: list the folders in zerobrain/edge/sandbox and say what each is for"), "List the folders in zerobrain/edge/sandbox and say what each…");
        assert_eq!(task_title("fix the form. Then deploy"), "Fix the form");
        let t = first_sentence(&"word ".repeat(40), 30);
        assert!(t.ends_with('…') && t.chars().count() <= 31 && !t.contains("wor…"), "{t}");
    }

    #[test]
    fn tasks_text_has_date_outcome_and_title_and_no_ids() {
        let mut t = Task::new("TASK-20261224-140254".into(), Status::Completed, crate::memory::markdown::Author::TelegramUser, "/w", "Read-only: list the folders in zerobrain/edge/sandbox");
        t.result = "done".into();
        let f = Task::new("TASK-20261225-030000".into(), Status::Failed, crate::memory::markdown::Author::TelegramUser, "/w", "deploy the site");
        let s = tasks_text(&[&f, &t], 360);
        assert!(s.contains("• 25 Dec · ❌ Didn't work · Deploy the site"), "{s}");
        assert!(s.contains("• 24 Dec · ✅ Done · List the folders in zerobrain/edge/sandbox"), "{s}");
        looks_plain(&s).unwrap();
        assert!(tasks_text(&[], 360).starts_with("No tasks yet"));
    }

    #[test]
    fn ventures_count_mra_notes_by_name_and_offer_a_note_button_each() {
        let v = Ventures::bundled();
        let facts = vec![
            fact("mra-fees-registration", &["mra-notes", "fees"], "Stamp duty on flats 1.5%."),
            fact("mra-brand", &["mra-notes"], "Navy and gold."),
            fact("insectech-larvae", &["insectech", "venture"], "Harvest every 14 days."),
            fact("lesson-answer-first", &["lesson"], "Answer first."),
        ];
        let o = ventures(&v, &facts);
        assert!(o.text.contains("• MRA Real Estate: Dhaka property brokerage. 2 notes."), "{}", o.text);
        assert!(o.text.contains("• InsecTech: Black Soldier Fly (BSF) biotech. 1 note."), "{}", o.text);
        assert!(o.text.contains("• Aqualight: Saltwater battery cleantech. No notes yet."), "{}", o.text);
        assert!(!o.text.contains("Rule:") && !o.text.contains("Never guess"), "no prompt rules: {}", o.text);
        looks_plain(&o.text).unwrap();
        let k = o.keyboard.unwrap();
        assert_eq!(k["inline_keyboard"][0][0]["callback_data"], "/venture mra");
    }

    #[test]
    fn memory_shows_whole_facts_grouped_and_paged_with_forget_buttons() {
        let v = Ventures::bundled();
        let long = "Stamp duty 0.75% and registration fee 0.75% are only an October 2026 government panel proposal (former Land Secretary ASM Saleh Ahmed), not law. MRA uses stamp duty on flats 1.5% and a registration fee of 1%.";
        let mut facts = vec![fact("mra-fee-proposal", &["mra-notes", "fees"], long), fact("lesson-no-filler", &["lesson"], "Leave out filler. | e.g. Q: a → A: b"), fact("karim-budget", &["karim"], "Karim's budget is 1.2cr")];
        for i in 0..25 {
            facts.push(fact(&format!("mra-note-{i:02}"), &["mra-notes"], &format!("Note number {i} about MRA.")));
        }
        facts.sort_by(|a, b| a.slug.cmp(&b.slug));
        let o = memory_page(&facts, &v, 1, &[]);
        assert!(o.text.contains(long), "the whole fact, never cut: {}", o.text);
        assert!(o.text.contains("page 1 of 3") && o.text.contains("\nMRA Real Estate\n"), "{}", o.text);
        assert!(!o.text.contains("mra-fee-proposal"), "no slugs: {}", o.text);
        looks_plain(&o.text).unwrap();
        let k = o.keyboard.unwrap();
        let all: Vec<&str> = k["inline_keyboard"].as_array().unwrap().iter().flat_map(|r| r.as_array().unwrap().iter().map(|b| b["callback_data"].as_str().unwrap())).collect();
        assert!(all.contains(&"/forget mra-fee-proposal") && all.contains(&"/memory 2"), "{all:?}");
        let last = memory_page(&facts, &v, 3, &[]);
        assert!(last.text.contains("Leave out filler.") && !last.text.contains("e.g."), "{}", last.text);
        assert!(last.text.contains("Other notes") && last.text.contains("Karim's budget"), "{}", last.text);
        // page numbers out of range land on the nearest page
        assert_eq!(memory_page(&facts, &v, 99, &[]).text, last.text);
        // notes that disagree are flagged on page 1, with Tidy
        let d = vec![(fact("a", &[], "Karim's budget is 1 crore"), fact("b", &[], "Karim's budget is 2 crore"), "karim's budget".to_string())];
        let o = memory_page(&facts, &v, 1, &d);
        assert!(o.text.contains("⚠️ These notes disagree") && o.text.contains("Newer: Karim's budget is 2 crore"), "{}", o.text);
        assert_eq!(o.keyboard.unwrap()["inline_keyboard"][0][0]["callback_data"], "/tidy");
    }

    #[test]
    fn typed_forget_finds_by_words_and_never_deletes_without_a_tap() {
        let facts = vec![fact("karim-budget", &[], "Karim's budget is 1.2cr"), fact("karim-phone", &[], "Karim's phone is 017"), fact("sam", &[], "Sam likes tea")];
        assert_eq!(forget_matches(&facts, "karim budget").len(), 1, "the prompt's own example");
        assert_eq!(forget_matches(&facts, "karim").len(), 2);
        assert!(forget_matches(&facts, "zebra").is_empty());
        let o = forget_choice(&forget_matches(&facts, "karim"));
        assert!(o.text.starts_with("Which note should I forget?") && !o.text.contains("karim-"), "{}", o.text);
        let o = forget_choice(&forget_matches(&facts, "tea"));
        assert_eq!(o.keyboard.unwrap()["inline_keyboard"][0][0]["callback_data"], "/forget sam");
    }
}
