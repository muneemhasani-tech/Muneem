//! Browser jobs (docs/BROWSER_LESSONS.md): the jobs Claude has done in the owner's Chrome, written down as recipes
//! that ZeroBrain runs in its own browser (src/tools/browser_act.rs). Never the owner's Chrome.
//!
//! A recipe is a JSON file in `recipes/browser/`: the site, what to ask for, and the steps in order. Opening and
//! reading pages runs straight away. Every click, typed word or save waits for the owner's `/approve BR-n`, with a
//! card that shows exactly what will happen; steps that follow each other are shown and done together, because a
//! typed description is lost if the browser closes before Save. A save button is pressed only when the recipe lists
//! its exact words; payment, purchase and delete buttons, and password, card and code fields, are refused by the
//! helper whatever a recipe says. Sign-in, CAPTCHA and payment pages stop the job.
//!
//! `confirmed: false` marks a recipe whose button words were written from Claude's notes and haven't been checked on
//! the real site yet; the first run is a watched run, and a word that doesn't match simply stops it.

use crate::tools::browser_act::{domain_allowed, Browser};
use anyhow::{anyhow, bail, Result};
use serde::Deserialize;
use serde_json::{json, Value};
use std::sync::{Arc, Mutex};

pub const MAX_STEPS: usize = 12;
/// Steps done together after one approval (the helper takes at most 5 per run).
pub const MAX_BATCH: usize = 5;

#[derive(Debug, Clone, Deserialize)]
pub struct Input {
    pub name: String,
    pub ask: String,
    /// id (letters, digits, - and _), handle (also .), path (also / . - and digits), digits, or text
    pub kind: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Step {
    #[serde(rename = "do")]
    pub op: String,
    #[serde(default)]
    pub url: Option<String>,
    #[serde(default)]
    pub expect: Option<String>,
    #[serde(default)]
    pub text: Option<String>,
    #[serde(default)]
    pub mode: Option<String>,
    #[serde(default)]
    pub enter: bool,
    #[serde(default)]
    pub look_for: Vec<String>,
    #[serde(default)]
    pub extract: Option<String>,
    #[serde(default)]
    pub say: Option<String>,
    #[serde(default)]
    pub optional: bool,
    #[serde(default)]
    pub why: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Recipe {
    pub id: String,
    pub title: String,
    #[serde(default)]
    pub from: String,
    pub site: String,
    /// read or change
    pub kind: String,
    /// browser (default) or command
    #[serde(default)]
    pub route: Option<String>,
    #[serde(default)]
    pub command: Option<String>,
    #[serde(default)]
    pub needs_signin: bool,
    #[serde(default)]
    pub needs_js: bool,
    #[serde(default)]
    pub confirmed: bool,
    #[serde(default)]
    pub inputs: Vec<Input>,
    #[serde(default)]
    pub steps: Vec<Step>,
    /// The exact words of the save buttons this job may press (change jobs only).
    #[serde(default)]
    pub saves: Vec<String>,
    #[serde(default)]
    pub stays_yours: Vec<String>,
}

pub const BUNDLED: &[(&str, &str)] = &[
    ("youtube-short-link", include_str!("../recipes/browser/youtube-short-link.json")),
    ("instagram-bio-check", include_str!("../recipes/browser/instagram-bio-check.json")),
    ("facebook-bio-check", include_str!("../recipes/browser/facebook-bio-check.json")),
    ("business-profile-check", include_str!("../recipes/browser/business-profile-check.json")),
    ("bing-places-signup", include_str!("../recipes/browser/bing-places-signup.json")),
    ("bikroy-phone-reveal", include_str!("../recipes/browser/bikroy-phone-reveal.json")),
    ("dlrms-khatian", include_str!("../recipes/browser/dlrms-khatian.json")),
    ("rajuk-owner", include_str!("../recipes/browser/rajuk-owner.json")),
];

fn is_act(op: &str) -> bool {
    matches!(op, "click" | "type" | "save")
}

fn placeholders(s: &str) -> Vec<String> {
    let mut out = vec![];
    let mut rest = s;
    while let Some(a) = rest.find('{') {
        let Some(b) = rest[a..].find('}') else { break };
        out.push(rest[a + 1..a + b].to_string());
        rest = &rest[a + b + 1..];
    }
    out
}

impl Recipe {
    pub fn parse(json: &str) -> Result<Recipe> {
        let r: Recipe = serde_json::from_str(json).map_err(|e| anyhow!("recipe is not valid: {e}"))?;
        r.validate()?;
        Ok(r)
    }

    pub fn is_command(&self) -> bool {
        self.route.as_deref() == Some("command")
    }

    /// Everything a recipe file could get wrong, checked before it is ever offered.
    pub fn validate(&self) -> Result<()> {
        let id_ok = !self.id.is_empty() && self.id.len() <= 40 && self.id.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-');
        if !id_ok {
            bail!("recipe id must be lowercase letters, digits and -");
        }
        let site_ok = self.site.contains('.') && self.site.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '.' || c == '-');
        if !site_ok {
            bail!("{}: site must be a host name like studio.youtube.com", self.id);
        }
        if !matches!(self.kind.as_str(), "read" | "change") {
            bail!("{}: kind is read or change", self.id);
        }
        let names: Vec<&str> = self.inputs.iter().map(|i| i.name.as_str()).collect();
        for i in &self.inputs {
            if !matches!(i.kind.as_str(), "id" | "handle" | "path" | "digits" | "text") {
                bail!("{}: input {} has an unknown kind {}", self.id, i.name, i.kind);
            }
        }
        let used = |s: &str| -> Result<()> {
            for p in placeholders(s) {
                if !names.contains(&p.as_str()) {
                    bail!("{}: {{{p}}} is not one of the inputs", self.id);
                }
            }
            Ok(())
        };
        if self.is_command() {
            let c = self.command.as_deref().unwrap_or("");
            if !c.starts_with('/') || !self.steps.is_empty() {
                bail!("{}: a command recipe names a /command and has no browser steps", self.id);
            }
            return used(c);
        }
        if self.route.as_deref().is_some_and(|r| r != "browser") {
            bail!("{}: route is browser or command", self.id);
        }
        if self.steps.is_empty() || self.steps.len() > MAX_STEPS {
            bail!("{}: 1 to {MAX_STEPS} steps", self.id);
        }
        if self.steps[0].op != "open" {
            bail!("{}: the first step opens a page", self.id);
        }
        if self.kind == "read" && !self.saves.is_empty() {
            bail!("{}: a read job presses no save buttons", self.id);
        }
        for s in &self.steps {
            match s.op.as_str() {
                "open" => {
                    let u = s.url.as_deref().unwrap_or("");
                    used(u)?;
                    // the address with every input filled by a harmless value must stay on the recipe's own site
                    let mut probe = u.to_string();
                    for n in &names {
                        probe = probe.replace(&format!("{{{n}}}"), "x");
                    }
                    if !domain_allowed(&probe, std::slice::from_ref(&self.site)) {
                        bail!("{}: every page must be https on {}", self.id, self.site);
                    }
                }
                "click" | "type" | "save" => {
                    let e = s.expect.as_deref().unwrap_or("").trim();
                    if e.is_empty() || e.len() > 80 {
                        bail!("{}: each click, type and save names the words on its element", self.id);
                    }
                    if s.op == "type" {
                        used(s.text.as_deref().ok_or_else(|| anyhow!("{}: type needs text", self.id))?)?;
                        if !matches!(s.mode.as_deref(), None | Some("replace") | Some("start")) {
                            bail!("{}: mode is replace or start", self.id);
                        }
                    }
                    if s.op == "save" && (self.kind != "change" || !self.saves.iter().any(|w| w.eq_ignore_ascii_case(e))) {
                        bail!("{}: a save must be a change job and listed in saves", self.id);
                    }
                }
                "read" => {
                    if s.look_for.is_empty() && s.extract.is_none() {
                        bail!("{}: a read step looks for words or takes out a phone number", self.id);
                    }
                    for w in &s.look_for {
                        used(w)?;
                    }
                    if s.extract.as_deref().is_some_and(|x| x != "phone") {
                        bail!("{}: extract is phone", self.id);
                    }
                }
                "stop" => {}
                other => bail!("{}: unknown step {other}", self.id),
            }
        }
        Ok(())
    }

    /// Fill the inputs from `key=value` words, or the whole text for a one-input job.
    pub fn values(&self, arg: &str) -> Result<Vec<(String, String)>, String> {
        let mut out: Vec<(String, String)> = vec![];
        let arg = arg.trim();
        if self.inputs.len() == 1 && !arg.contains('=') {
            if !arg.is_empty() {
                out.push((self.inputs[0].name.clone(), arg.to_string()));
            }
        } else {
            // key=value pairs; a value runs until the next key=
            let mut cur: Option<(String, String)> = None;
            for w in arg.split_whitespace() {
                match w.split_once('=') {
                    Some((k, v)) if self.inputs.iter().any(|i| i.name == k) => {
                        if let Some(c) = cur.take() {
                            out.push(c);
                        }
                        cur = Some((k.to_string(), v.to_string()));
                    }
                    _ => match cur.as_mut() {
                        Some((_, v)) => {
                            v.push(' ');
                            v.push_str(w);
                        }
                        None => return Err(format!("Write each value as name=value. This job needs: {}", self.usage())),
                    },
                }
            }
            if let Some(c) = cur {
                out.push(c);
            }
        }
        let missing: Vec<&Input> = self.inputs.iter().filter(|i| !out.iter().any(|(k, _)| *k == i.name)).collect();
        if !missing.is_empty() {
            let asks: Vec<String> = missing.iter().map(|i| format!("{}= {}", i.name, i.ask)).collect();
            return Err(format!("To run \"{}\" I still need:\n{}", self.title, asks.join("\n")));
        }
        for (k, v) in &out {
            let kind = self.inputs.iter().find(|i| i.name == *k).map(|i| i.kind.as_str()).unwrap_or("text");
            let ok = match kind {
                "id" => !v.is_empty() && v.len() <= 40 && v.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_'),
                "handle" => !v.is_empty() && v.len() <= 60 && v.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.')),
                "path" => !v.is_empty() && v.len() <= 200 && !v.contains("..") && !v.starts_with('/') && v.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.' | '/')),
                "digits" => !v.is_empty() && v.len() <= 20 && v.chars().all(|c| c.is_ascii_digit()),
                _ => !v.is_empty() && v.chars().count() <= 300 && !v.chars().any(|c| c.is_control()),
            };
            if !ok {
                return Err(format!("{k} doesn't look right ({}).", self.inputs.iter().find(|i| i.name == *k).map(|i| i.ask.as_str()).unwrap_or("")));
            }
        }
        Ok(out)
    }

    pub fn usage(&self) -> String {
        if self.inputs.is_empty() {
            return format!("/browser run {}", self.id);
        }
        if self.inputs.len() == 1 {
            return format!("/browser run {} <{}>", self.id, self.inputs[0].ask);
        }
        let parts: Vec<String> = self.inputs.iter().map(|i| format!("{}=<{}>", i.name, i.ask)).collect();
        format!("/browser run {} {}", self.id, parts.join(" "))
    }
}

pub fn fill(s: &str, values: &[(String, String)]) -> String {
    let mut out = s.to_string();
    for (k, v) in values {
        out = out.replace(&format!("{{{k}}}"), v);
    }
    out
}

/// Fill an address: values are URL-encoded except the / inside a path.
pub fn fill_url(s: &str, values: &[(String, String)]) -> String {
    let mut out = s.to_string();
    for (k, v) in values {
        let enc: String = url::form_urlencoded::byte_serialize(v.as_bytes()).collect::<String>().replace("%2F", "/").replace('+', "%20");
        out = out.replace(&format!("{{{k}}}"), &enc);
    }
    out
}

pub fn bundled() -> Vec<Recipe> {
    BUNDLED.iter().map(|(_, j)| Recipe::parse(j).expect("bundled recipes are checked by the tests")).collect()
}

/// Bangladesh mobile numbers in a page's text (01 then 9 digits, with or without +88 and spaces or dashes).
pub fn phones(text: &str) -> Vec<String> {
    let digits: Vec<(usize, char)> = text.char_indices().collect();
    let mut out: Vec<String> = vec![];
    let mut i = 0;
    while i < digits.len() {
        // collect a run of digits, spaces, dashes and a leading +
        let mut j = i;
        let mut run = String::new();
        while j < digits.len() && (digits[j].1.is_ascii_digit() || matches!(digits[j].1, ' ' | '-' | '+')) && run.len() < 20 {
            if digits[j].1.is_ascii_digit() {
                run.push(digits[j].1);
            }
            j += 1;
        }
        let n = run.strip_prefix("88").filter(|r| r.len() == 11).unwrap_or(&run);
        if n.len() == 11 && n.starts_with("01") && matches!(n.as_bytes()[2], b'3'..=b'9') && !out.contains(&n.to_string()) {
            out.push(n.to_string());
        }
        i = if j > i { j } else { i + 1 };
    }
    out
}

/// The page actions a job needs. The real one is ZeroBrain's own browser; tests use a stand-in.
#[async_trait::async_trait]
pub trait Pager: Send + Sync {
    async fn open(&self, url: &str, js: bool) -> Result<Value>;
    async fn act(&self, url: &str, steps: Vec<Value>, saves: &[String], js: bool) -> Result<Value>;
}

#[async_trait::async_trait]
impl Pager for Browser {
    async fn open(&self, url: &str, js: bool) -> Result<Value> {
        self.job_open(url, js).await
    }
    async fn act(&self, url: &str, steps: Vec<Value>, saves: &[String], js: bool) -> Result<Value> {
        // one helper run for the whole batch, so a typed description is still there when Save is pressed
        self.job_act(url, steps, saves, js).await
    }
}

/// Where a run stands.
#[derive(Debug, Clone, PartialEq)]
pub enum Outcome {
    /// These steps wait for the owner's approval; the card text.
    NeedsApproval(String),
    Done(String),
    Stopped(String),
}

pub struct Run {
    pub recipe: Recipe,
    pub values: Vec<(String, String)>,
    pub next: usize,
    pub url: String,
    pub js: bool,
    pub notes: Vec<String>,
    /// The steps the owner was shown and approved, waiting to be done.
    pub pending: Vec<usize>,
    /// The last page seen, for read steps.
    pub last: Option<Value>,
}

fn stop_flags(v: &Value) -> Vec<String> {
    v["stop"].as_array().into_iter().flatten().filter_map(|x| x.as_str().map(String::from)).collect()
}

impl Run {
    pub fn new(recipe: Recipe, values: Vec<(String, String)>, js: bool) -> Run {
        Run { recipe, values, next: 0, url: String::new(), js, notes: vec![], pending: vec![], last: None }
    }

    fn describe(&self, i: usize) -> String {
        let s = &self.recipe.steps[i];
        let e = s.expect.as_deref().unwrap_or("");
        match s.op.as_str() {
            "click" => format!("click \"{e}\""),
            "type" if s.mode.as_deref() == Some("start") => format!("type at the start of \"{e}\": {}", fill(s.text.as_deref().unwrap_or(""), &self.values)),
            "type" => format!("type into \"{e}\": {}", fill(s.text.as_deref().unwrap_or(""), &self.values)),
            "save" => format!("press \"{e}\" (this saves the change on the site)"),
            _ => s.op.clone(),
        }
    }

    fn step_json(&self, i: usize) -> Value {
        let s = &self.recipe.steps[i];
        let mut v = json!({"do": if s.op == "save" { "click" } else { s.op.as_str() }, "expect": s.expect});
        if s.op == "save" {
            v["write"] = json!(true);
        }
        if s.op == "type" {
            v["text"] = json!(fill(s.text.as_deref().unwrap_or(""), &self.values));
            if let Some(m) = &s.mode {
                v["mode"] = json!(m);
            }
            if s.enter {
                v["enter"] = json!(true);
            }
        }
        v
    }

    fn page_problem(&self, v: &Value) -> Option<String> {
        let flags = stop_flags(v);
        if flags.is_empty() {
            return None;
        }
        if flags.iter().any(|f| f == "login") {
            return Some(format!(
                "{} asks you to sign in, so I stopped. Send /browser signin {} and sign in yourself in the window that opens, then run the job again.",
                self.recipe.site, self.recipe.site
            ));
        }
        Some(format!("This is a {} page, so I stopped; that part is yours.", flags.join(" / ")))
    }

    fn summary(&self, end: &str) -> String {
        let mut s = format!("{}\n", self.recipe.title);
        for n in &self.notes {
            s.push_str(&format!("- {n}\n"));
        }
        s.push_str(end);
        s
    }

    /// Carry the run on: do the approved steps if any, then open and read until the next steps that need approval.
    pub async fn advance(&mut self, pager: &dyn Pager) -> Outcome {
        if !self.pending.is_empty() {
            let steps: Vec<Value> = self.pending.iter().map(|&i| self.step_json(i)).collect();
            let done: Vec<String> = self.pending.iter().map(|&i| self.describe(i)).collect();
            match pager.act(&self.url, steps, &self.recipe.saves, self.js).await {
                Ok(v) => {
                    self.next = self.pending.last().unwrap() + 1;
                    self.pending.clear();
                    self.url = v["url"].as_str().unwrap_or(&self.url).to_string();
                    self.notes.push(format!("Done: {}", done.join(", then ")));
                    if let Some(p) = self.page_problem(&v) {
                        return Outcome::Stopped(self.summary(&p));
                    }
                    self.last = Some(v);
                }
                Err(e) => {
                    self.pending.clear();
                    return Outcome::Stopped(self.summary(&format!("I stopped before finishing: {e}. Nothing else was done.")));
                }
            }
        }
        while self.next < self.recipe.steps.len() {
            let i = self.next;
            let s = self.recipe.steps[i].clone();
            match s.op.as_str() {
                "open" => {
                    let url = fill_url(s.url.as_deref().unwrap_or(""), &self.values);
                    match pager.open(&url, self.js).await {
                        Ok(v) => {
                            self.url = v["url"].as_str().unwrap_or(&url).to_string();
                            if let Some(p) = self.page_problem(&v) {
                                return Outcome::Stopped(self.summary(&p));
                            }
                            self.last = Some(v);
                        }
                        Err(e) => return Outcome::Stopped(self.summary(&format!("I couldn't open the page: {e}"))),
                    }
                    self.next += 1;
                }
                "read" => {
                    let text = self.last.as_ref().and_then(|v| v["text"].as_str()).unwrap_or("").to_lowercase();
                    if s.extract.as_deref() == Some("phone") {
                        let p = phones(&text);
                        if p.is_empty() {
                            return Outcome::Stopped(self.summary("I didn't see a phone number on the page, so I stopped."));
                        }
                        self.notes.push(format!("Number shown: {}", p.join(", ")));
                    } else {
                        let words: Vec<String> = s.look_for.iter().map(|w| fill(w, &self.values)).collect();
                        let missing: Vec<&String> = words.iter().filter(|w| !text.contains(&w.to_lowercase())).collect();
                        if missing.is_empty() {
                            if let Some(say) = &s.say {
                                self.notes.push(say.clone());
                            }
                        } else if s.optional {
                            // an optional check that isn't there is news too
                        } else {
                            return Outcome::Stopped(self.summary(&format!("The page doesn't show \"{}\", so I stopped. The site may look different from the recipe.", missing[0])));
                        }
                    }
                    self.next += 1;
                }
                "stop" => {
                    self.next = self.recipe.steps.len();
                    return Outcome::Done(self.summary(s.why.as_deref().unwrap_or("The rest is yours.")));
                }
                _ if is_act(&s.op) => {
                    // the steps that follow each other go on one card and are done in one browser run
                    let mut batch = vec![];
                    let mut j = i;
                    while j < self.recipe.steps.len() && is_act(&self.recipe.steps[j].op) && batch.len() < MAX_BATCH {
                        batch.push(j);
                        j += 1;
                    }
                    let lines: Vec<String> = batch.iter().enumerate().map(|(n, &k)| format!("{}. {}", n + 1, self.describe(k))).collect();
                    let watched = if self.recipe.confirmed { "" } else { "\n(First run of this job: if a button's words differ, I stop and change nothing.)" };
                    self.pending = batch;
                    return Outcome::NeedsApproval(format!("On {}:\n{}{watched}", self.url, lines.join("\n")));
                }
                _ => self.next += 1,
            }
        }
        Outcome::Done(self.summary("Done."))
    }
}

/// The daemon's browser jobs: the recipes, ZeroBrain's own browser if it is set up, and the one run in progress.
#[derive(Default)]
pub struct BrowserJobs {
    pub browser: std::sync::OnceLock<Arc<Browser>>,
    pub run: Mutex<Option<(String, Run)>>,
    counter: std::sync::atomic::AtomicU64,
}

pub const USAGE: &str = "Browser jobs (ZeroBrain's own browser, never your Chrome):\n/browser jobs – the jobs I know\n/browser show <job> – its steps and what stays yours\n/browser run <job> <details> – run it; every click, typed word or save waits for /approve\n/browser stop – stop the job in progress\n/browser signin <site> – a window opens on your laptop for you to sign in yourself\n/browser signout <site> – forget that site's sign-in";

impl BrowserJobs {
    pub fn find(&self, id: &str) -> Option<Recipe> {
        bundled().into_iter().find(|r| r.id == id.trim().to_lowercase())
    }

    pub fn list(&self) -> String {
        let mut s = String::from("Browser jobs I know:\n");
        for r in bundled() {
            let tag = if r.is_command() {
                format!("uses {}", r.command.as_deref().unwrap_or("").split_whitespace().next().unwrap_or(""))
            } else if r.confirmed {
                r.kind.clone()
            } else {
                format!("{}, first run watched", r.kind)
            };
            s.push_str(&format!("- {}: {} ({tag})\n", r.id, r.title));
        }
        s.push_str("\n/browser show <job> for the steps.");
        s
    }

    pub fn show(&self, id: &str) -> String {
        let Some(r) = self.find(id) else { return format!("I don't know a job called {id}. /browser jobs lists them.") };
        let mut s = format!("{}\nSite: {}\nFrom: {}\n", r.title, r.site, r.from);
        if r.is_command() {
            s.push_str(&format!("This one has its own command: {}\n", r.command.as_deref().unwrap_or("")));
        } else {
            s.push_str("Steps:\n");
            for (n, st) in r.steps.iter().enumerate() {
                let line = match st.op.as_str() {
                    "open" => format!("open {}", st.url.as_deref().unwrap_or("")),
                    "read" if st.extract.is_some() => "read the number on the page".to_string(),
                    "read" => format!("check the page shows \"{}\"", st.look_for.join("\", \"")),
                    "stop" => format!("stop: {}", st.why.as_deref().unwrap_or("")),
                    "save" => format!("press \"{}\" (waits for /approve)", st.expect.as_deref().unwrap_or("")),
                    op => format!("{op} \"{}\" (waits for /approve)", st.expect.as_deref().unwrap_or("")),
                };
                s.push_str(&format!("{}. {line}\n", n + 1));
            }
        }
        if !r.stays_yours.is_empty() {
            s.push_str(&format!("Stays yours: {}\n", r.stays_yours.join("; ")));
        }
        s.push_str(&format!("Run it: {}", r.usage()));
        s
    }

    pub fn next_id(&self) -> String {
        format!("BR-{}", self.counter.fetch_add(1, std::sync::atomic::Ordering::SeqCst) + 1)
    }

    /// Start a job. Returns the text for the owner, and whether a run now waits for approval.
    pub async fn start(&self, id: &str, arg: &str, pager: Option<&dyn Pager>) -> String {
        let Some(r) = self.find(id) else { return format!("I don't know a job called {id}. /browser jobs lists them.") };
        let values = match r.values(arg) {
            Ok(v) => v,
            Err(e) => return e,
        };
        if r.is_command() {
            return format!("This job has its own command. Send:\n{}", fill(r.command.as_deref().unwrap_or(""), &values));
        }
        let Some(pager) = pager else {
            return "ZeroBrain's own browser isn't switched on yet (BROWSER_ACT_DOMAINS is empty).".into();
        };
        if self.run.lock().unwrap().is_some() {
            return "Another browser job is waiting for you. /browser stop ends it first.".into();
        }
        let js = r.needs_js;
        let mut run = Run::new(r, values, js);
        let out = run.advance(pager).await;
        self.after(run, out)
    }

    fn after(&self, run: Run, out: Outcome) -> String {
        match out {
            Outcome::NeedsApproval(card) => {
                let id = self.next_id();
                let text = format!("⏳ {}\n{card}\n/approve {id} | /deny {id}", run.recipe.title);
                *self.run.lock().unwrap() = Some((id, run));
                text
            }
            Outcome::Done(s) => format!("✅ {s}"),
            Outcome::Stopped(s) => format!("⏹ {s}"),
        }
    }

    pub fn is_ours(id: &str) -> bool {
        id.starts_with("BR-") && id[3..].chars().all(|c| c.is_ascii_digit()) && id.len() > 3
    }

    pub async fn approve(&self, id: &str, pager: Option<&dyn Pager>) -> String {
        let taken = {
            let mut g = self.run.lock().unwrap();
            match g.as_ref() {
                Some((have, _)) if have == id => g.take(),
                _ => None,
            }
        };
        let Some((_, mut run)) = taken else { return format!("{id} is not waiting for approval.") };
        let Some(pager) = pager else { return "ZeroBrain's own browser isn't switched on.".into() };
        let out = run.advance(pager).await;
        self.after(run, out)
    }

    pub fn deny(&self, id: &str) -> String {
        let mut g = self.run.lock().unwrap();
        match g.as_ref() {
            Some((have, _)) if have == id => {
                let (_, run) = g.take().unwrap();
                format!("Stopped \"{}\". Nothing more was done.", run.recipe.title)
            }
            _ => format!("{id} is not waiting for approval."),
        }
    }

    pub fn stop(&self) -> String {
        match self.run.lock().unwrap().take() {
            Some((_, run)) => format!("Stopped \"{}\". Nothing more was done.", run.recipe.title),
            None => "No browser job is running.".into(),
        }
    }
}

impl crate::daemon::Daemon {
    /// /browser jobs | show <job> | run <job> <details> | stop | signin <site> | signout <site>
    pub async fn browser_command(self: &Arc<Self>, arg: &str) {
        let (sub, rest) = arg.trim().split_once(char::is_whitespace).map(|(a, b)| (a, b.trim())).unwrap_or((arg.trim(), ""));
        let browser = self.browser_jobs.browser.get().cloned();
        let pager = browser.as_deref().map(|b| b as &dyn Pager);
        let out = match sub.to_lowercase().as_str() {
            "" | "help" => USAGE.to_string(),
            "jobs" | "list" => self.browser_jobs.list(),
            "show" => self.browser_jobs.show(rest),
            "stop" => self.browser_jobs.stop(),
            "run" => {
                let (id, details) = rest.split_once(char::is_whitespace).map(|(a, b)| (a, b.trim())).unwrap_or((rest, ""));
                if id.is_empty() {
                    "Which job? /browser jobs lists them.".to_string()
                } else {
                    self.reply(&format!("🌐 Starting {id} in ZeroBrain's own browser…")).await;
                    self.browser_jobs.start(id, details, pager).await
                }
            }
            "signin" | "signout" => {
                let site = rest.trim().trim_start_matches("https://").trim_end_matches('/').to_lowercase();
                match browser {
                    None => "ZeroBrain's own browser isn't switched on yet (BROWSER_ACT_DOMAINS is empty).".to_string(),
                    Some(b) if !b.domains().contains(&site) => format!("I can only use these sites: {}. Add {site} to BROWSER_ACT_DOMAINS first.", b.domains().join(", ")),
                    Some(b) if sub.eq_ignore_ascii_case("signout") => match b.signout(&site).await {
                        Ok(_) => format!("Signed out of {site} in ZeroBrain's browser."),
                        Err(e) => format!("❌ {e}"),
                    },
                    Some(b) => {
                        self.reply(&format!("🪟 A window for {site} is opening on your laptop. Sign in there yourself, then close the window. I don't click or type anything in it, and it closes by itself after 5 minutes.")).await;
                        self.store.log("browser_signin", crate::brain::store::Origin::Owner, &site, true);
                        match b.signin(&site, None).await {
                            Ok(v) if v["window_closed"] == json!(true) => format!("Thanks. Your {site} sign-in is kept in ZeroBrain's own browser. /browser signout {site} forgets it."),
                            Ok(_) => format!("The {site} window closed after 5 minutes. If you signed in, it is kept; if not, send /browser signin {site} again."),
                            Err(e) => format!("❌ {e}"),
                        }
                    }
                }
            }
            other => format!("I don't know /browser {other}.\n{USAGE}"),
        };
        self.reply(&out).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex as StdMutex;

    type Acted = StdMutex<Vec<(String, Vec<Value>, Vec<String>)>>;

    /// A stand-in browser: pages by address, records every action.
    struct FakePager {
        pages: Vec<(String, Value)>,
        acted: Acted,
        after_act: Value,
    }

    fn page(url: &str, text: &str, stop: &[&str]) -> Value {
        json!({"ok": true, "url": url, "title": "t", "text": text, "stop": stop, "elements": []})
    }

    #[async_trait::async_trait]
    impl Pager for FakePager {
        async fn open(&self, url: &str, _js: bool) -> Result<Value> {
            self.pages.iter().find(|(u, _)| u == url).map(|(_, v)| v.clone()).ok_or_else(|| anyhow!("no such page in the test: {url}"))
        }
        async fn act(&self, url: &str, steps: Vec<Value>, saves: &[String], _js: bool) -> Result<Value> {
            self.acted.lock().unwrap().push((url.to_string(), steps, saves.to_vec()));
            Ok(self.after_act.clone())
        }
    }

    #[test]
    fn every_bundled_recipe_is_valid_and_ids_are_unique() {
        let all = bundled();
        assert_eq!(all.len(), BUNDLED.len());
        let mut ids: Vec<&str> = all.iter().map(|r| r.id.as_str()).collect();
        ids.sort();
        ids.dedup();
        assert_eq!(ids.len(), all.len());
        for (name, _) in BUNDLED {
            assert!(all.iter().any(|r| r.id == *name), "file name and id match: {name}");
        }
    }

    #[test]
    fn bad_recipes_are_refused() {
        let base = |extra: &str| format!(r#"{{"id":"t","title":"T","site":"example.com","kind":"read","inputs":[{{"name":"q","ask":"q","kind":"id"}}],"steps":[{extra}]}}"#);
        assert!(Recipe::parse(&base(r#"{"do":"open","url":"https://example.com/{q}"}"#)).is_ok());
        for bad in [
            r#"{"do":"open","url":"https://evil.net/{q}"}"#,                                  // off its own site
            r#"{"do":"open","url":"http://example.com/"}"#,                                    // not https
            r#"{"do":"open","url":"https://example.com/{nope}"}"#,                             // unknown input
            r#"{"do":"read","look_for":["x"]}"#,                                               // doesn't start by opening
            r#"{"do":"open","url":"https://example.com/"},{"do":"save","expect":"Save"}"#,     // a save in a read job
            r#"{"do":"open","url":"https://example.com/"},{"do":"click"}"#,                    // a click with no words
            r#"{"do":"open","url":"https://example.com/"},{"do":"eval","expect":"x"}"#,        // unknown step
            r#"{"do":"open","url":"https://example.com/"},{"do":"read","extract":"email"}"#,   // only phone numbers
        ] {
            assert!(Recipe::parse(&base(bad)).is_err(), "{bad}");
        }
        // a change job may press only the saves it lists
        let change = r#"{"id":"c","title":"C","site":"example.com","kind":"change","saves":["Save"],"steps":[{"do":"open","url":"https://example.com/"},{"do":"save","expect":"Publish"}]}"#;
        assert!(Recipe::parse(change).is_err());
        assert!(Recipe::parse(&change.replace("Publish", "Save")).is_ok());
        // an address can't be steered off the site by what is typed in
        let r = Recipe::parse(&base(r#"{"do":"open","url":"https://example.com/{q}"}"#)).unwrap();
        assert!(r.values("evil.net/x").is_err() && r.values("../x").is_err() && r.values("abc_123").is_ok());
    }

    #[test]
    fn values_come_as_name_equals_value_and_missing_ones_are_asked_for() {
        let r = bundled().into_iter().find(|r| r.id == "youtube-short-link").unwrap();
        let v = r.values("video=abcDEF12345 line=Read the full guide: https://mrarealestatebd.com/rajuk").unwrap();
        assert_eq!(v, vec![("video".into(), "abcDEF12345".into()), ("line".into(), "Read the full guide: https://mrarealestatebd.com/rajuk".into())]);
        let e = r.values("video=abcDEF12345").unwrap_err();
        assert!(e.contains("line="), "{e}");
        assert!(r.values("video=abc/../x line=hi").is_err());
        let one = bundled().into_iter().find(|r| r.id == "instagram-bio-check").unwrap();
        assert_eq!(one.values("mra.realestate").unwrap(), vec![("handle".into(), "mra.realestate".into())]);
    }

    #[test]
    fn phone_numbers_are_found_in_page_text() {
        assert_eq!(phones("Call 01712-345678 or +880 1812 345 678"), vec!["01712345678", "01812345678"]);
        assert!(phones("Price 1,25,00,000 taka; ad id 0123456789012").is_empty());
        assert!(phones("01212345678").is_empty(), "01 then 3 to 9");
    }

    #[test]
    fn urls_are_filled_safely() {
        let v = vec![("ad".to_string(), "en/ad/3 bed?x=1".to_string())];
        assert_eq!(fill_url("https://bikroy.com/{ad}", &v), "https://bikroy.com/en/ad/3%20bed%3Fx%3D1");
    }

    #[tokio::test]
    async fn a_change_job_reads_freely_but_types_and_saves_only_after_approval_in_one_batch() {
        let jobs = BrowserJobs::default();
        let r = jobs.find("youtube-short-link").unwrap();
        let line = "Read the full guide: https://mrarealestatebd.com/rajuk";
        let pager = FakePager {
            pages: vec![("https://studio.youtube.com/video/abcDEF12345/edit".into(), page("https://studio.youtube.com/video/abcDEF12345/edit", "Video details Description Tell viewers about your video", &[]))],
            acted: StdMutex::new(vec![]),
            after_act: page("https://studio.youtube.com/video/abcDEF12345/edit", &format!("Video details Description {line} Old text"), &[]),
        };
        let out = jobs.start(&r.id, &format!("video=abcDEF12345 line={line}"), Some(&pager)).await;
        assert!(out.contains("/approve BR-1") && out.contains(line) && out.contains("press \"Save\""), "{out}");
        assert!(pager.acted.lock().unwrap().is_empty(), "nothing typed or saved before approval");
        assert!(jobs.approve("BR-9", Some(&pager)).await.contains("not waiting"));
        let done = jobs.approve("BR-1", Some(&pager)).await;
        assert!(done.starts_with('✅') && done.contains("The new line is in the description"), "{done}");
        let acted = pager.acted.lock().unwrap().clone();
        assert_eq!(acted.len(), 1, "typing and Save happen in one browser run");
        let (_, steps, saves) = &acted[0];
        assert_eq!(steps.len(), 2);
        assert_eq!(steps[0]["mode"], "start");
        assert_eq!(steps[1]["write"], true);
        assert_eq!(saves, &vec!["Save".to_string()]);
        assert!(jobs.approve("BR-1", Some(&pager)).await.contains("not waiting"), "an approval runs once");
    }

    #[tokio::test]
    async fn a_sign_in_page_stops_the_job_and_says_how_to_sign_in() {
        let jobs = BrowserJobs::default();
        let pager = FakePager {
            pages: vec![("https://www.instagram.com/mra.realestate/".into(), page("https://www.instagram.com/accounts/login/", "Log in", &["login"]))],
            acted: StdMutex::new(vec![]),
            after_act: Value::Null,
        };
        let out = jobs.start("instagram-bio-check", "mra.realestate", Some(&pager)).await;
        assert!(out.starts_with('⏹') && out.contains("/browser signin instagram.com"), "{out}");
        assert!(jobs.run.lock().unwrap().is_none());
    }

    #[tokio::test]
    async fn a_read_job_reports_what_it_found_or_stops_when_the_words_are_missing() {
        let jobs = BrowserJobs::default();
        let ok = FakePager {
            pages: vec![("https://www.facebook.com/mrarealestatebd".into(), page("https://www.facebook.com/mrarealestatebd", "MRA Real Estate mrarealestatebd.com", &[]))],
            acted: StdMutex::new(vec![]),
            after_act: Value::Null,
        };
        let out = jobs.start("facebook-bio-check", "mrarealestatebd", Some(&ok)).await;
        assert!(out.starts_with('✅') && out.contains("links to mrarealestatebd.com"), "{out}");
        let missing = FakePager {
            pages: vec![("https://www.facebook.com/mrarealestatebd".into(), page("https://www.facebook.com/mrarealestatebd", "MRA Real Estate", &[]))],
            acted: StdMutex::new(vec![]),
            after_act: Value::Null,
        };
        let out = jobs.start("facebook-bio-check", "mrarealestatebd", Some(&missing)).await;
        assert!(out.starts_with('⏹') && out.contains("mrarealestatebd.com"), "{out}");
    }

    #[tokio::test]
    async fn the_planned_stop_hands_the_step_to_the_owner() {
        let jobs = BrowserJobs::default();
        let pager = FakePager {
            pages: vec![("https://www.bingplaces.com/".into(), page("https://www.bingplaces.com/", "Sign in to Bing Places", &[]))],
            acted: StdMutex::new(vec![]),
            after_act: Value::Null,
        };
        let out = jobs.start("bing-places-signup", "", Some(&pager)).await;
        assert!(out.contains("Opening a Bing Places account is yours"), "{out}");
        assert!(pager.acted.lock().unwrap().is_empty());
    }

    #[tokio::test]
    async fn a_reveal_shows_the_number_after_the_approved_click_and_deny_or_stop_end_it() {
        let jobs = BrowserJobs::default();
        let pager = FakePager {
            pages: vec![("https://bikroy.com/en/ad/flat-1".into(), page("https://bikroy.com/en/ad/flat-1", "3 bed flat Show phone number", &[]))],
            acted: StdMutex::new(vec![]),
            after_act: page("https://bikroy.com/en/ad/flat-1", "3 bed flat 01712-345678", &[]),
        };
        let out = jobs.start("bikroy-phone-reveal", "en/ad/flat-1", Some(&pager)).await;
        assert!(out.contains("click \"Show phone number\""), "{out}");
        assert!(jobs.start("bikroy-phone-reveal", "en/ad/flat-1", Some(&pager)).await.contains("waiting for you"), "one job at a time");
        let done = jobs.approve("BR-1", Some(&pager)).await;
        assert!(done.contains("01712345678"), "{done}");
        assert!(pager.acted.lock().unwrap()[0].2.is_empty(), "a read job never passes saves");
        jobs.start("bikroy-phone-reveal", "en/ad/flat-1", Some(&pager)).await;
        assert!(jobs.deny("BR-2").contains("Nothing more"));
        assert!(jobs.run.lock().unwrap().is_none());
        jobs.start("bikroy-phone-reveal", "en/ad/flat-1", Some(&pager)).await;
        assert!(jobs.stop().contains("Stopped"));
    }

    #[tokio::test]
    async fn command_jobs_point_to_their_own_command_and_need_no_browser() {
        let jobs = BrowserJobs::default();
        let out = jobs.start("rajuk-owner", "Nikunja 1 road 7 plot 15", None).await;
        assert_eq!(out, "This job has its own command. Send:\n/landlook Nikunja 1 road 7 plot 15");
        assert!(jobs.start("youtube-short-link", "video=abcDEF12345 line=x", None).await.contains("isn't switched on"));
    }

    #[test]
    fn ids_and_texts() {
        assert!(BrowserJobs::is_ours("BR-12") && !BrowserJobs::is_ours("CAP-1") && !BrowserJobs::is_ours("BR-") && !BrowserJobs::is_ours("BR-1x"));
        let j = BrowserJobs::default();
        assert!(j.list().contains("youtube-short-link") && j.list().contains("first run watched"));
        let s = j.show("youtube-short-link");
        assert!(s.contains("Stays yours") && s.contains("waits for /approve") && s.contains("/browser run youtube-short-link video="), "{s}");
    }
}
