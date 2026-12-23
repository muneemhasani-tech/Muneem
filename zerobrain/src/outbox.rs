//! The post outbox (docs/ACTING.md, item 1): the laptop posts a draft he approved, by driving a browser, exactly
//! as approved and never twice. This file is the logic only, plus the `Driver` contract and a fake driver for the
//! simulation. No real browser driver and no Telegram command is wired yet; both wait for his yes.
//!
//! Rules carried over from the rest of ZeroBrain:
//! - What he approved is what runs (broker.rs): an approval names the post number and the first 8 characters of
//!   the SHA-256 of its exact text, so an edited text needs a new approval, and the text is hashed again just
//!   before the driver gets it.
//! - Never twice (edge/src/scheduler.ts): a post is marked `posting` on disk before the driver starts. A driver
//!   may report "not posted" only if it never pressed the Post button; anything unclear, and any post found in
//!   `posting` after a restart, becomes `unsure`, and only he can say whether it went up.
//! - Approvals expire after a day, and each network has a daily cap.

use anyhow::{anyhow, bail, Result};
use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

pub const APPROVAL_TTL_SECS: i64 = 24 * 3600;
/// Longest share link put in a Telegram button. Telegram documents no limit for button links; this is the same
/// cut the Worker's scheduler uses for its Open X button.
pub const SHARE_LINK_MAX: usize = 1800;
const DAY: i64 = 24 * 3600;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Net {
    X,
    Threads,
    LinkedIn,
}

impl Net {
    pub fn parse(s: &str) -> Option<Net> {
        match s.trim().to_lowercase().as_str() {
            "x" | "twitter" | "tw" => Some(Net::X),
            "threads" | "th" => Some(Net::Threads),
            "linkedin" | "li" => Some(Net::LinkedIn),
            _ => None,
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            Net::X => "X",
            Net::Threads => "Threads",
            Net::LinkedIn => "LinkedIn",
        }
    }
    /// Characters allowed. X counts some characters double and every link as 23, so a plain count can let a post
    /// through that X refuses; the driver then reports "not posted" and nothing is lost.
    pub fn max_chars(self) -> usize {
        match self {
            Net::X => 280,
            Net::Threads => 500,
            Net::LinkedIn => 3000,
        }
    }
    /// Posts a day this outbox will make on one network, well under each platform's own limits.
    pub fn daily_cap(self) -> usize {
        match self {
            Net::X => 6,
            Net::Threads => 6,
            Net::LinkedIn => 2,
        }
    }
}

/// Rung 1 (no automation at all): a link that opens the network's own compose box with the text filled in; he
/// presses Post himself. X's intent link is documented; Threads' intent link is documented by Meta; LinkedIn's
/// `shareActive` link is not documented and must be checked on his account before it is relied on.
pub fn share_url(net: Net, text: &str) -> String {
    let q: String = url::form_urlencoded::byte_serialize(text.as_bytes()).collect::<String>().replace('+', "%20");
    match net {
        Net::X => format!("https://x.com/intent/tweet?text={q}"),
        Net::Threads => format!("https://www.threads.com/intent/post?text={q}"),
        Net::LinkedIn => format!("https://www.linkedin.com/feed/?shareActive=true&text={q}"),
    }
}

/// How X counts a post: characters up to U+10FF (Latin, Bangla and the other Indic scripts) weigh 1, others
/// (emoji, Chinese, Japanese, Korean) 2 (an emoji made of several code points is counted per point, so a little high),
/// and
/// any link or bare domain (mrarealestatebd.com) 23, whatever its length (X's twitter-text rules, simplified:
/// a word counts as a link if it starts with http(s):// or ends in a common top-level domain).
pub fn x_weight(text: &str) -> usize {
    const TLDS: &[&str] = &[".com", ".net", ".org", ".bd", ".io", ".co", ".info", ".me", ".app"];
    let is_link = |w: &str| {
        let w = w.trim_end_matches(|c: char| ".,;:!?)".contains(c)).to_lowercase();
        w.starts_with("http://") || w.starts_with("https://") || (w.contains('.') && !w.starts_with('.') && TLDS.iter().any(|t| w.ends_with(t) || w.contains(&format!("{t}/"))))
    };
    let light = |c: char| matches!(c as u32, 0..=4351 | 8192..=8205 | 8208..=8223 | 8242..=8247);
    let mut total = 0;
    let mut word = String::new();
    let flush = |w: &mut String, total: &mut usize| {
        if !w.is_empty() {
            let trail: String = w.chars().rev().take_while(|c| ".,;:!?)".contains(*c)).collect();
            *total += if is_link(w) { 23 + trail.chars().count() } else { w.chars().map(|c| if light(c) { 1 } else { 2 }).sum() };
            w.clear();
        }
    };
    for c in text.chars() {
        if c.is_whitespace() {
            flush(&mut word, &mut total);
            total += 1;
        } else {
            word.push(c);
        }
    }
    flush(&mut word, &mut total);
    total
}

/// A tap-to-open link for one draft, or why there is none.
#[derive(Clone, Debug, PartialEq)]
pub enum Share {
    Link(String),
    /// The link would pass `SHARE_LINK_MAX`; the text is never cut, he copies it from the message instead.
    TooLong { url_len: usize },
}

pub fn share(net: Net, text: &str) -> Share {
    let u = share_url(net, text);
    if u.len() <= SHARE_LINK_MAX {
        Share::Link(u)
    } else {
        Share::TooLong { url_len: u.len() }
    }
}

/// Buttons for the drafts shown in one Telegram message (in the order they appear), plus lines to add under the
/// text: a draft whose link would be too long gets no button and a "copy it" line; an X draft that X would count
/// past 280 gets a warning. The full text always goes in the link, never a shortened one, so what opens is
/// exactly the draft.
pub fn share_keyboard(drafts: &[(Net, &str)]) -> (Option<serde_json::Value>, Vec<String>) {
    let mut buttons = vec![];
    let mut notes = vec![];
    let many = drafts.len() > 1;
    for (i, (net, text)) in drafts.iter().enumerate() {
        let n = i + 1;
        let which = if many { format!("{} post {n}", net.label()) } else { format!("This {} post", net.label()) };
        if *net == Net::X {
            let w = x_weight(text);
            if w > Net::X.max_chars() {
                notes.push(format!("⚠️ {which} counts as {w} of 280 on X (links count 23, emoji double); X may refuse it."));
            }
        }
        match share(*net, text) {
            Share::Link(url) => buttons.push(serde_json::json!({"text": if many { format!("Open {} {n}", net.label()) } else { format!("Open in {}", net.label()) }, "url": url})),
            Share::TooLong { .. } => notes.push(format!("📋 {which} is too long for a tap link: copy it from above.")),
        }
    }
    let rows: Vec<serde_json::Value> = buttons.chunks(3).map(|c| serde_json::Value::Array(c.to_vec())).collect();
    let kb = if rows.is_empty() { None } else { Some(serde_json::json!({ "inline_keyboard": rows })) };
    (kb, notes)
}

/// One draft's link, checked: right compose page, the exact text after decoding, under the link limit, and for X
/// within X's own count. `button` is false when the link is too long and the message says to copy instead.
#[derive(Clone, Debug, PartialEq)]
pub struct LinkScore {
    pub page_ok: bool,
    pub text_exact: bool,
    pub url_len: usize,
    pub under_limit: bool,
    pub button: bool,
    pub x_count: Option<usize>,
}

impl LinkScore {
    /// Pass = a button that opens the right page with the exact text, or (too long) no button and a copy note;
    /// and, for X, a count X accepts.
    pub fn pass(&self) -> bool {
        let link_ok = if self.button { self.page_ok && self.text_exact && self.under_limit } else { !self.under_limit };
        link_ok && self.x_count.is_none_or(|w| w <= Net::X.max_chars())
    }
}

pub fn score_link(net: Net, text: &str) -> LinkScore {
    let raw = share_url(net, text);
    let want = match net {
        Net::X => ("x.com", "/intent/tweet", None),
        Net::Threads => ("www.threads.com", "/intent/post", None),
        Net::LinkedIn => ("www.linkedin.com", "/feed/", Some(("shareActive", "true"))),
    };
    let parsed = url::Url::parse(&raw).ok();
    let page_ok = parsed.as_ref().is_some_and(|u| {
        u.scheme() == "https" && u.host_str() == Some(want.0) && u.path() == want.1 && want.2.is_none_or(|(k, v)| u.query_pairs().any(|(a, b)| a == k && b == v))
    });
    let decoded = parsed.as_ref().and_then(|u| u.query_pairs().find(|(k, _)| k == "text").map(|(_, v)| v.into_owned()));
    let (kb, _) = share_keyboard(&[(net, text)]);
    let button_url = kb.as_ref().and_then(|k| k["inline_keyboard"][0][0]["url"].as_str().map(String::from));
    LinkScore {
        page_ok,
        text_exact: decoded.as_deref() == Some(text),
        url_len: raw.len(),
        under_limit: raw.len() <= SHARE_LINK_MAX,
        button: button_url.as_deref() == Some(raw.as_str()),
        x_count: (net == Net::X).then(|| x_weight(text)),
    }
}

/// The scorecard over drafts `(id, platform key, text)`, as markdown table rows plus a total line.
pub fn scorecard(drafts: &[(String, String, String)]) -> Vec<String> {
    let yes = |b: bool| if b { "yes" } else { "NO" };
    let mut out = vec!["| draft | network | characters | link length | right page | exact text | button | X count | result |".to_string(), "|---|---|---|---|---|---|---|---|---|".to_string()];
    let (mut pass, mut total) = (0, 0);
    for (id, key, text) in drafts {
        let Some(net) = Net::parse(key) else { continue };
        let s = score_link(net, text);
        total += 1;
        if s.pass() {
            pass += 1;
        }
        let button = if s.button { "yes".to_string() } else if !s.under_limit { "no: too long, copy note".to_string() } else { "NO".to_string() };
        out.push(format!(
            "| {id} | {} | {} | {} | {} | {} | {button} | {} | {} |",
            net.label(),
            text.chars().count(),
            s.url_len,
            yes(s.page_ok),
            yes(s.text_exact),
            s.x_count.map(|w| format!("{w}/280")).unwrap_or_else(|| "-".into()),
            if s.pass() { "pass" } else if s.x_count.is_some_and(|w| w > 280) { "warned: X would refuse" } else { "FAIL" }
        ));
    }
    out.push(format!("\n{pass} of {total} pass."));
    out
}

pub fn code_of(text: &str) -> String {
    let d = Sha256::digest(text.as_bytes());
    d.iter().take(4).map(|b| format!("{b:02x}")).collect()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum State {
    Drafted,
    Approved,
    Posting,
    Posted,
    /// The driver stopped before pressing Post: safe to try again after he says so.
    Failed,
    /// Post may have been pressed: he must look before anything happens again.
    Unsure,
    Cancelled,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Item {
    pub id: u64,
    /// The daily-posts id (e.g. 2026-12-23-x-1), so results can be logged against the draft.
    pub draft: String,
    pub net: Net,
    pub text: String,
    /// `code_of(text)` when it was added; what an approval must quote.
    pub code: String,
    pub state: State,
    pub created_at: i64,
    pub approved_at: Option<i64>,
    pub done_at: Option<i64>,
    pub attempts: u32,
    pub url: Option<String>,
    pub note: String,
}

/// What a driver reports. `NotPosted` promises the Post button was never pressed.
#[derive(Clone, Debug, PartialEq)]
pub enum Outcome {
    Posted { url: Option<String> },
    NotPosted { reason: String },
    Unclear { reason: String },
}

/// A browser driver. It must type exactly `text` into the network's compose box of the signed-in profile, press
/// Post once, and confirm the post appeared. It must never press Post again inside one call.
#[async_trait]
pub trait Driver: Send + Sync {
    async fn post(&self, net: Net, text: &str) -> Outcome;
}

#[derive(Default, Serialize, Deserialize)]
struct Data {
    next: u64,
    items: Vec<Item>,
}

pub struct Outbox {
    path: PathBuf,
    data: Data,
}

impl Outbox {
    /// Load from `path` (outbox.json in the data dir). A post left in `posting` (the laptop stopped mid-post) is
    /// turned into `unsure`: it may have gone up, so it is never retried by itself.
    pub fn load(path: &Path) -> Result<Outbox> {
        let mut data: Data = match std::fs::read_to_string(path) {
            Ok(raw) => serde_json::from_str(&raw)?,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Data::default(),
            Err(e) => return Err(e.into()),
        };
        let mut changed = false;
        for it in data.items.iter_mut().filter(|i| i.state == State::Posting) {
            it.state = State::Unsure;
            it.note = "the laptop stopped while this was being posted; check the network before retrying".into();
            changed = true;
        }
        let ob = Outbox { path: path.to_path_buf(), data };
        if changed {
            ob.save()?;
        }
        Ok(ob)
    }

    fn save(&self) -> Result<()> {
        if let Some(dir) = self.path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let tmp = self.path.with_extension("json.tmp");
        std::fs::write(&tmp, serde_json::to_string_pretty(&self.data)?)?;
        std::fs::rename(&tmp, &self.path)?;
        Ok(())
    }

    pub fn items(&self) -> &[Item] {
        &self.data.items
    }
    pub fn get(&self, id: u64) -> Option<&Item> {
        self.data.items.iter().find(|i| i.id == id)
    }
    fn get_mut(&mut self, id: u64) -> Result<&mut Item> {
        self.data.items.iter_mut().find(|i| i.id == id).ok_or_else(|| anyhow!("there is no post #{id} in the outbox"))
    }

    /// Put a draft in the outbox. Nothing is posted until he approves it.
    pub fn add(&mut self, draft: &str, net: Net, text: &str, now: i64) -> Result<u64> {
        let text = text.trim();
        if text.is_empty() {
            bail!("there is no text to post");
        }
        let n = text.chars().count();
        if n > net.max_chars() {
            bail!("{} takes at most {} characters; this has {n}", net.label(), net.max_chars());
        }
        let code = code_of(text);
        if let Some(d) = self.data.items.iter().find(|i| i.net == net && i.code == code && !matches!(i.state, State::Cancelled | State::Failed)) {
            bail!("this text is already in the outbox as #{} ({:?})", d.id, d.state);
        }
        self.data.next += 1;
        let id = self.data.next;
        self.data.items.push(Item { id, draft: draft.into(), net, text: text.into(), code, state: State::Drafted, created_at: now, approved_at: None, done_at: None, attempts: 0, url: None, note: String::new() });
        self.save()?;
        Ok(id)
    }

    /// The message he sees: the whole text, the network, and the exact words that approve it. The share link is
    /// left out when it would be long (it repeats the whole text, encoded), so the message stays under Telegram's
    /// 4096 characters; a long post is then copied by hand.
    pub fn approval_prompt(&self, id: u64) -> Result<String> {
        let it = self.get(id).ok_or_else(|| anyhow!("there is no post #{id} in the outbox"))?;
        let link = share_url(it.net, &it.text);
        let yourself = if link.len() <= SHARE_LINK_MAX { format!("To post it yourself instead: {link}") } else { "To post it yourself instead, copy the text above.".to_string() };
        Ok(format!(
            "Post #{id} to {} ({} characters):\n\n{}\n\nTo post it from your Chrome, reply: /post approve {id} {}\n{yourself}",
            it.net.label(),
            it.text.chars().count(),
            it.text,
            it.code,
        ))
    }

    /// Posts on `net` that went up, may have gone up (unsure), or are about to, in the last day; `except` is the post
    /// being approved, so retrying an unsure post does not count it twice.
    fn in_last_day(&self, net: Net, now: i64, except: u64) -> usize {
        self.data
            .items
            .iter()
            .filter(|i| i.id != except && i.net == net)
            .filter(|i| matches!(i.state, State::Approved | State::Posting) || (matches!(i.state, State::Posted | State::Unsure) && i.done_at.is_some_and(|t| now - t < DAY)))
            .count()
    }

    fn check_code(it: &Item, code: &str) -> Result<()> {
        if code.trim().to_lowercase() != it.code {
            bail!("that code does not match post #{}'s text; it is {} (the text may have changed: look at it again)", it.id, it.code);
        }
        Ok(())
    }

    /// His approval: the post number and the code shown with the text.
    pub fn approve(&mut self, id: u64, code: &str, now: i64) -> Result<()> {
        self.approve_from(id, code, now, &[State::Drafted], "not waiting for approval")
    }

    /// Checks everything (code, state, daily cap) before changing anything, so a refusal leaves the post as it was.
    fn approve_from(&mut self, id: u64, code: &str, now: i64, from: &[State], wrong: &str) -> Result<()> {
        let it = self.get(id).ok_or_else(|| anyhow!("there is no post #{id} in the outbox"))?;
        Self::check_code(it, code)?;
        if !from.contains(&it.state) {
            bail!("post #{id} is {:?}, {wrong}", it.state);
        }
        let net = it.net;
        if self.in_last_day(net, now, id) >= net.daily_cap() {
            bail!("{} already has {} posts today or waiting; that is the daily cap", net.label(), net.daily_cap());
        }
        let it = self.get_mut(id)?;
        it.state = State::Approved;
        it.approved_at = Some(now);
        it.note.clear();
        self.save()
    }

    /// Try again after a failure that happened before Post was pressed, or after he looked and says an unsure post
    /// did not go up. Needs the code again.
    pub fn retry(&mut self, id: u64, code: &str, now: i64) -> Result<()> {
        self.approve_from(id, code, now, &[State::Failed, State::Unsure], "only a failed or unsure post can be retried")
    }

    /// He looked and an unsure post did go up.
    pub fn mark_posted(&mut self, id: u64, now: i64) -> Result<()> {
        let it = self.get_mut(id)?;
        if it.state != State::Unsure {
            bail!("post #{id} is {:?}, not unsure", it.state);
        }
        it.state = State::Posted;
        it.done_at = Some(now);
        it.note = "marked as posted by you".into();
        self.save()
    }

    pub fn cancel(&mut self, id: u64, now: i64) -> Result<()> {
        let it = self.get_mut(id)?;
        if !matches!(it.state, State::Drafted | State::Approved | State::Failed) {
            bail!("post #{id} is {:?} and can't be cancelled", it.state);
        }
        it.state = State::Cancelled;
        it.done_at = Some(now);
        self.save()
    }

    /// Take the oldest approved post and mark it `posting` on disk before anything is typed. Approvals older than
    /// a day go back to `drafted`; a text that no longer matches its code fails without being posted.
    pub fn claim(&mut self, now: i64) -> Result<Option<Item>> {
        let mut changed = false;
        for it in self.data.items.iter_mut().filter(|i| i.state == State::Approved) {
            if it.approved_at.is_none_or(|t| now - t > APPROVAL_TTL_SECS) {
                it.state = State::Drafted;
                it.approved_at = None;
                it.note = "the approval expired after a day; approve it again to post".into();
                changed = true;
            } else if code_of(&it.text) != it.code {
                it.state = State::Failed;
                it.done_at = Some(now);
                it.note = "the text changed after it was approved; nothing was posted".into();
                changed = true;
            }
        }
        let next = self.data.items.iter_mut().filter(|i| i.state == State::Approved).min_by_key(|i| (i.approved_at, i.id));
        let out = next.map(|it| {
            it.state = State::Posting;
            it.attempts += 1;
            it.clone()
        });
        if changed || out.is_some() {
            self.save()?;
        }
        Ok(out)
    }

    pub fn finish(&mut self, id: u64, outcome: Outcome, now: i64) -> Result<()> {
        let it = self.get_mut(id)?;
        if it.state != State::Posting {
            bail!("post #{id} is {:?}, not posting", it.state);
        }
        it.done_at = Some(now);
        match outcome {
            Outcome::Posted { url } => {
                it.state = State::Posted;
                it.url = url;
                it.note.clear();
            }
            Outcome::NotPosted { reason } => {
                it.state = State::Failed;
                it.note = format!("not posted: {reason}");
            }
            Outcome::Unclear { reason } => {
                it.state = State::Unsure;
                it.note = format!("unclear whether it went up ({reason}); look before retrying");
            }
        }
        self.save()
    }

    /// One step of the posting loop: claim, drive, record. Returns the line to send him, or None if nothing was due.
    pub async fn run_once(&mut self, driver: &dyn Driver, now: i64) -> Result<Option<String>> {
        let Some(it) = self.claim(now)? else { return Ok(None) };
        let outcome = driver.post(it.net, &it.text).await;
        self.finish(it.id, outcome, now)?;
        Ok(Some(self.line(it.id)))
    }

    pub fn line(&self, id: u64) -> String {
        let Some(it) = self.get(id) else { return format!("#{id}: not found") };
        match it.state {
            State::Posted => format!("✅ #{} posted on {}{}", it.id, it.net.label(), it.url.as_deref().map(|u| format!(": {u}")).unwrap_or_default()),
            State::Failed => format!("❌ #{} on {}: {}. Retry: /post retry {} {}", it.id, it.net.label(), it.note, it.id, it.code),
            State::Unsure => format!("⚠️ #{} on {}: {}. If it is there: /post posted {}. If not: /post retry {} {}", it.id, it.net.label(), it.note, it.id, it.id, it.code),
            s => format!("#{} on {}: {:?}{}", it.id, it.net.label(), s, if it.note.is_empty() { String::new() } else { format!(" ({})", it.note) }),
        }
    }

    pub fn list(&self) -> String {
        let open: Vec<String> = self
            .data
            .items
            .iter()
            .filter(|i| !matches!(i.state, State::Posted | State::Cancelled))
            .map(|i| format!("{} | {}", self.line(i.id), i.text.chars().take(60).collect::<String>()))
            .collect();
        if open.is_empty() {
            "The outbox is empty.".into()
        } else {
            open.join("\n")
        }
    }
}

/// `/post ...` from Telegram, as pure text in and out (not wired yet). The loop that calls `run_once` is separate.
pub fn command(ob: &mut Outbox, args: &str, now: i64) -> String {
    let parts: Vec<&str> = args.split_whitespace().collect();
    let id = |i: usize| parts.get(i).and_then(|s| s.trim_start_matches('#').parse::<u64>().ok());
    let r: Result<String> = match (parts.first().copied().unwrap_or(""), id(1), parts.get(2).copied()) {
        ("" | "list", _, _) => Ok(ob.list()),
        ("show", Some(n), _) => ob.approval_prompt(n),
        ("approve", Some(n), Some(c)) => ob.approve(n, c, now).map(|_| format!("👍 #{n} approved. It goes out from your Chrome when the laptop is on and the posting step runs.")),
        ("retry", Some(n), Some(c)) => ob.retry(n, c, now).map(|_| format!("🔁 #{n} approved again.")),
        ("posted", Some(n), _) => ob.mark_posted(n, now).map(|_| format!("✅ #{n} marked as posted.")),
        ("cancel", Some(n), _) => ob.cancel(n, now).map(|_| format!("🗑 #{n} cancelled.")),
        _ => Ok("Use: /post (list) | /post show <n> | /post approve <n> <code> | /post retry <n> <code> | /post posted <n> | /post cancel <n>".into()),
    };
    r.unwrap_or_else(|e| format!("⚠️ {e}"))
}

/// A driver that posts nothing: it plays back scripted outcomes and records what it was asked to type.
pub struct FakeDriver {
    script: Mutex<Vec<Outcome>>,
    pub calls: Mutex<Vec<(Net, String)>>,
}

impl FakeDriver {
    pub fn new(mut script: Vec<Outcome>) -> FakeDriver {
        script.reverse();
        FakeDriver { script: Mutex::new(script), calls: Mutex::new(vec![]) }
    }
    pub fn count(&self) -> usize {
        self.calls.lock().unwrap().len()
    }
}

#[async_trait]
impl Driver for FakeDriver {
    async fn post(&self, net: Net, text: &str) -> Outcome {
        self.calls.lock().unwrap().push((net, text.to_string()));
        self.script.lock().unwrap().pop().unwrap_or(Outcome::Posted { url: None })
    }
}

/// The zero-token simulation (`cargo run --bin zb-outbox-sim`): every rule above, played on a fake driver and a
/// throwaway file. Returns the transcript; the tests check the same transcript.
pub async fn simulate(dir: &Path) -> Result<Vec<String>> {
    let path = dir.join("outbox.json");
    let _ = std::fs::remove_file(&path);
    let mut log: Vec<String> = vec![];
    let t0: i64 = 1_798_000_000;
    let x = "Buying in Bashundhara? Check the RAJUK approval before you pay a booking fee. mrarealestatebd.com";
    let li = "Three questions to ask a developer before you book a flat in Dhaka.\n\n1. Is the land title clear?\n2. Is the RAJUK plan approved?\n3. What is the handover date in the deed?\n\nmrarealestatebd.com";

    let drv = FakeDriver::new(vec![
        Outcome::Posted { url: Some("https://x.com/mra/status/1".into()) },
        Outcome::NotPosted { reason: "the compose box did not open (signed out?)".into() },
        Outcome::Posted { url: Some("https://www.linkedin.com/feed/update/2".into()) },
        Outcome::Unclear { reason: "pressed Post, then the page did not show the post".into() },
    ]);
    let mut ob = Outbox::load(&path)?;
    let a = ob.add("2026-12-23-x-1", Net::X, x, t0)?;
    let b = ob.add("2026-12-23-linkedin-1", Net::LinkedIn, li, t0)?;
    log.push(format!("1. Two drafts added: #{a} X, #{b} LinkedIn."));
    let r = ob.run_once(&drv, t0 + 60).await?;
    log.push(format!("2. Posting step before any approval: {r:?}; driver calls: {}", drv.count()));
    log.push(format!("3. A repeat of the same X text: {}", ob.add("again", Net::X, x, t0).unwrap_err()));
    log.push(format!("4. Approve #{a} with a wrong code: {}", command(&mut ob, &format!("approve {a} deadbeef"), t0 + 120)));
    let ca = ob.get(a).unwrap().code.clone();
    log.push(format!("5. Approve #{a} with its code: {}", command(&mut ob, &format!("approve {a} {ca}"), t0 + 120)));
    log.push(format!("6. Posting step: {}", ob.run_once(&drv, t0 + 180).await?.unwrap_or_default()));
    let r = ob.run_once(&drv, t0 + 240).await?;
    let same = drv.calls.lock().unwrap()[0].1 == x;
    log.push(format!("7. Posting step again: {r:?}; driver calls: {}; typed text identical to approved: {same}", drv.count()));

    let cb = ob.get(b).unwrap().code.clone();
    ob.approve(b, &cb, t0 + 300)?;
    log.push(format!("8. #{b} approved; driver stops before pressing Post: {}", ob.run_once(&drv, t0 + 360).await?.unwrap_or_default()));
    log.push(format!("9. Retry with the code: {}", command(&mut ob, &format!("retry {b} {cb}"), t0 + 400)));
    log.push(format!("10. Posting step: {}", ob.run_once(&drv, t0 + 420).await?.unwrap_or_default()));

    let c = ob.add("2026-12-23-x-2", Net::X, "Second X post of the day. mrarealestatebd.com", t0)?;
    let cc = ob.get(c).unwrap().code.clone();
    ob.approve(c, &cc, t0 + 500)?;
    log.push(format!("11. #{c} approved; driver presses Post but can't confirm: {}", ob.run_once(&drv, t0 + 560).await?.unwrap_or_default()));
    let r = ob.run_once(&drv, t0 + 620).await?;
    log.push(format!("12. Posting step: {r:?} (an unsure post is never retried by itself); driver calls: {}", drv.count()));
    log.push(format!("13. He checks X and it is there: {}", command(&mut ob, &format!("posted {c}"), t0 + 700)));

    // the laptop stops in the middle of a post
    let d = ob.add("2026-12-23-x-3", Net::X, "Third X post. mrarealestatebd.com", t0)?;
    let cd = ob.get(d).unwrap().code.clone();
    ob.approve(d, &cd, t0 + 800)?;
    ob.claim(t0 + 810)?;
    drop(ob);
    let mut ob = Outbox::load(&path)?;
    log.push(format!("14. Laptop restarted while #{d} was being posted: {}", ob.line(d)));
    let r = ob.run_once(&drv, t0 + 900).await?;
    log.push(format!("15. Posting step after restart: {r:?}; driver calls: {}", drv.count()));

    // an approval left for more than a day
    let e = ob.add("2026-12-23-threads-1", Net::Threads, "A Threads post with no hashtags. mrarealestatebd.com", t0)?;
    let ce = ob.get(e).unwrap().code.clone();
    ob.approve(e, &ce, t0 + 1000)?;
    let r = ob.run_once(&drv, t0 + 1000 + 25 * 3600).await?;
    log.push(format!("16. #{e} approved, posting step 25 hours later: {r:?}; {}", ob.line(e)));

    // the file is edited after approval
    ob.approve(e, &ce, t0 + 30 * 3600)?;
    let raw = std::fs::read_to_string(&path)?.replace("A Threads post with no hashtags.", "A different text.");
    std::fs::write(&path, raw)?;
    let mut ob = Outbox::load(&path)?;
    let r = ob.run_once(&drv, t0 + 30 * 3600 + 60).await?;
    log.push(format!("17. Text of #{e} changed on disk after approval, posting step: {r:?}; {}", ob.line(e)));

    // daily cap on LinkedIn (2: one posted at step 10, one approved now)
    let f = ob.add("li-2", Net::LinkedIn, "Second LinkedIn post. mrarealestatebd.com", t0)?;
    let g = ob.add("li-3", Net::LinkedIn, "Third LinkedIn post. mrarealestatebd.com", t0)?;
    let cf = ob.get(f).unwrap().code.clone();
    let cg = ob.get(g).unwrap().code.clone();
    ob.approve(f, &cf, t0 + 1100)?;
    log.push(format!("18. LinkedIn daily cap: {}", command(&mut ob, &format!("approve {g} {cg}"), t0 + 1100)));
    log.push(format!("19. Too long for X: {}", ob.add("long", Net::X, &"a".repeat(281), t0).unwrap_err()));
    let posted = ob.items().iter().filter(|i| i.state == State::Posted).count();
    log.push(format!("20. Driver calls in total: {} (posts that went up: {posted})", drv.count()));
    Ok(log)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn simulation_holds_every_rule() {
        let d = tempfile::tempdir().unwrap();
        let log = simulate(d.path()).await.unwrap();
        let all = log.join("\n");
        assert!(log[1].contains("None; driver calls: 0"), "nothing posts without approval: {all}");
        assert!(log[2].contains("already in the outbox"), "{all}");
        assert!(log[3].contains("does not match"), "{all}");
        assert!(log[5].starts_with("6. Posting step: ✅"), "{all}");
        assert!(log[6].contains("None; driver calls: 1; typed text identical to approved: true"), "never twice, exact text: {all}");
        assert!(log[7].contains("❌") && log[7].contains("/post retry"), "{all}");
        assert!(log[9].contains("✅"), "{all}");
        assert!(log[10].contains("⚠️"), "{all}");
        assert!(log[11].contains("None") && log[11].contains("driver calls: 4"), "unsure is never retried by itself: {all}");
        assert!(log[13].contains("laptop stopped"), "{all}");
        assert!(log[14].contains("None; driver calls: 4"), "{all}");
        assert!(log[15].contains("None") && log[15].contains("expired"), "{all}");
        assert!(log[16].contains("None") && log[16].contains("text changed"), "{all}");
        assert!(log[17].contains("daily cap"), "{all}");
        assert!(log[18].contains("at most 280"), "{all}");
        assert!(log[19].contains("Driver calls in total: 4 (posts that went up: 3)"), "{all}");
    }

    #[test]
    fn share_links_encode_the_whole_text() {
        let u = share_url(Net::X, "Hi & bye #1\nmrarealestatebd.com 50%");
        assert_eq!(u, "https://x.com/intent/tweet?text=Hi%20%26%20bye%20%231%0Amrarealestatebd.com%2050%25");
        assert!(share_url(Net::Threads, "a+b").ends_with("text=a%2Bb"));
        assert!(share_url(Net::LinkedIn, "ok").starts_with("https://www.linkedin.com/feed/?shareActive=true&text=ok"));
        let bn = share_url(Net::X, "ফ্ল্যাট");
        assert!(bn.contains("%E0%A6") && !bn.contains('ফ'));
    }

    #[test]
    fn command_parsing_and_wrong_states() {
        let d = tempfile::tempdir().unwrap();
        let mut ob = Outbox::load(&d.path().join("o.json")).unwrap();
        assert_eq!(command(&mut ob, "", 0), "The outbox is empty.");
        let id = ob.add("d", Net::Threads, "hello", 0).unwrap();
        assert!(command(&mut ob, "approve 1", 0).starts_with("Use:"), "code required");
        assert!(command(&mut ob, "show 1", 0).contains(&format!("/post approve 1 {}", code_of("hello"))));
        assert!(command(&mut ob, "posted 1", 0).starts_with("⚠️"), "only unsure can be marked posted");
        assert!(command(&mut ob, "retry 1 x", 0).starts_with("⚠️"));
        assert!(command(&mut ob, "approve 9 abc", 0).contains("no post #9"));
        assert!(command(&mut ob, &format!("approve #{id} {}", code_of("hello").to_uppercase()), 0).starts_with("👍"), "code is case-blind");
        assert!(command(&mut ob, "cancel 1", 0).starts_with("🗑"));
        assert!(ob.claim(1).unwrap().is_none());
        assert!(Net::parse("LI") == Some(Net::LinkedIn) && Net::parse("fb").is_none());
    }

    #[test]
    fn x_counts_links_as_23_and_bangla_double() {
        assert_eq!(x_weight("hello"), 5);
        assert_eq!(x_weight("see mrarealestatebd.com"), 4 + 23);
        assert_eq!(x_weight("https://example.com/a/very/long/path?x=1 ok"), 23 + 3);
        assert_eq!(x_weight("mrarealestatebd.com."), 24);
        assert_eq!(x_weight("ফ্ল্যাট"), "ফ্ল্যাট".chars().count(), "Bangla is in X's single-weight range");
        assert_eq!(x_weight("🏠🏠"), 4);
        assert_eq!(x_weight("e.g. fine"), 9, "a dotted word without a known ending is text");
    }

    #[test]
    fn share_keyboard_buttons_notes_and_scores() {
        let (kb, notes) = share_keyboard(&[(Net::X, "one"), (Net::X, "two")]);
        let kb = kb.unwrap();
        assert_eq!(kb["inline_keyboard"][0][1]["text"], "Open X 2");
        assert_eq!(kb["inline_keyboard"][0][1]["url"], "https://x.com/intent/tweet?text=two");
        assert!(notes.is_empty());
        let (kb, notes) = share_keyboard(&[(Net::LinkedIn, &"word ".repeat(600))]);
        assert!(kb.is_none() && notes[0].contains("too long for a tap link"), "{notes:?}");
        let emoji = format!("{} mrarealestatebd.com", "🏠".repeat(140));
        let (kb, notes) = share_keyboard(&[(Net::X, &emoji)]);
        assert!(kb.is_some() && notes.iter().any(|n| n.contains("counts as 304 of 280")), "{notes:?}");
        let bangla = "ঢাকায় ফ্ল্যাট কেনার আগে রাজউক অনুমোদন দেখুন। ".repeat(5);
        assert!(score_link(Net::X, bangla.trim()).pass(), "a Bangla X post within 280 letters passes");
        let s = score_link(Net::Threads, &bangla.repeat(3));
        assert!(!s.button && s.pass(), "Bangla takes 9 link characters a letter: long Bangla becomes a copy note");
        let s = score_link(Net::Threads, "Price & size: 50% #1\nmrarealestatebd.com");
        assert!(s.pass() && s.page_ok && s.text_exact && s.button, "{s:?}");
        let s = score_link(Net::LinkedIn, &"word ".repeat(600));
        assert!(s.pass() && !s.button && !s.under_limit, "too long passes only as a copy note: {s:?}");
        assert!(!score_link(Net::X, &emoji).pass(), "over X's count is not a pass");
    }

    #[test]
    fn real_daily_render_carries_one_button_per_draft() {
        // a draft message the way posts.rs renders it: buttons in order, each opening that draft only
        let texts = ["first post mrarealestatebd.com", "second post mrarealestatebd.com", "third", "fourth"];
        let drafts: Vec<(Net, &str)> = texts.iter().map(|t| (Net::Threads, *t)).collect();
        let (kb, _) = share_keyboard(&drafts);
        let kb = kb.unwrap();
        let rows = kb["inline_keyboard"].as_array().unwrap();
        assert_eq!(rows.len(), 2, "three buttons a row");
        assert_eq!(rows[1][0]["url"], share_url(Net::Threads, "fourth"));
    }

    #[test]
    fn longest_posts_fit_one_telegram_message() {
        let d = tempfile::tempdir().unwrap();
        let mut ob = Outbox::load(&d.path().join("o.json")).unwrap();
        let li = ob.add("li", Net::LinkedIn, &"word ".repeat(600), 0).unwrap();
        let bn = ob.add("bn", Net::X, &"ফ্ল্যাট ".repeat(35), 0).unwrap();
        let short = ob.add("s", Net::X, "short post", 0).unwrap();
        for id in [li, bn] {
            let p = ob.approval_prompt(id).unwrap();
            assert!(p.chars().count() <= 4096 && p.contains("copy the text above") && !p.contains("intent"), "#{id}: {} chars", p.chars().count());
        }
        assert!(ob.approval_prompt(short).unwrap().contains("https://x.com/intent/tweet?text=short%20post"));
    }

    #[test]
    fn a_refused_retry_keeps_its_state_and_unsure_counts_toward_the_cap() {
        let d = tempfile::tempdir().unwrap();
        let mut ob = Outbox::load(&d.path().join("o.json")).unwrap();
        // an unsure LinkedIn post counts: unsure + one approved = the cap of 2
        let a = ob.add("a", Net::LinkedIn, "first", 0).unwrap();
        ob.approve(a, &code_of("first"), 0).unwrap();
        let it = ob.claim(1).unwrap().unwrap();
        ob.finish(it.id, Outcome::Unclear { reason: "no confirmation".into() }, 2).unwrap();
        let b = ob.add("b", Net::LinkedIn, "second", 0).unwrap();
        ob.approve(b, &code_of("second"), 3).unwrap();
        let c = ob.add("c", Net::LinkedIn, "third", 0).unwrap();
        assert!(ob.approve(c, &code_of("third"), 4).unwrap_err().to_string().contains("daily cap"));
        ob.retry(a, &code_of("first"), 5).unwrap();
        assert_eq!(ob.get(a).unwrap().state, State::Approved, "retrying an unsure post does not count itself");
        // a failed X post whose retry is refused by the cap stays failed
        let mut ids = vec![];
        for i in 0..7 {
            let t = format!("x post {i}");
            ids.push((ob.add("x", Net::X, &t, 0).unwrap(), t));
        }
        let (f, ft) = ids[0].clone();
        ob.approve(f, &code_of(&ft), 10).unwrap();
        for (want, at) in [(b, 11), (a, 12)] {
            let it = ob.claim(at).unwrap().unwrap();
            assert_eq!(it.id, want, "oldest approval first");
            ob.finish(want, Outcome::Posted { url: None }, at).unwrap();
        }
        let it = ob.claim(13).unwrap().unwrap();
        assert_eq!(it.id, f);
        ob.finish(f, Outcome::NotPosted { reason: "signed out".into() }, 14).unwrap();
        for (id, t) in &ids[1..] {
            ob.approve(*id, &code_of(t), 15).unwrap();
        }
        assert!(ob.retry(f, &code_of(&ft), 16).unwrap_err().to_string().contains("daily cap"));
        assert_eq!(ob.get(f).unwrap().state, State::Failed, "a refused retry must not change the post");
    }
}
