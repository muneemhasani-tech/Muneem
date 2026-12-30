//! Skill commands, phrase triggers and the schedule tick. Skills never get tools: native skills call the
//! model with no tools and code enforces the rules; `claude` skills become ordinary queued Claude Code tasks
//! (workspace allowlist and budgets still apply); `laptop` skills only remind the owner.

use crate::daemon::Daemon;
use crate::skills::lessons::Lessons;
use crate::skills::posts::{self, PostLog, Rules};
use crate::skills::{library, visual};
use crate::skills::Skill;
use anyhow::{anyhow, Result};
use chrono::{Duration, NaiveDate, Utc};
use std::path::PathBuf;
use std::sync::Arc;

/// Held while a skill runs; a second run of the same skill is refused until it drops.
struct RunGuard {
    d: Arc<Daemon>,
    name: String,
}
impl Drop for RunGuard {
    fn drop(&mut self) {
        self.d.skill_running.lock().unwrap().remove(&self.name);
    }
}


/// One message to send him, with optional inline buttons (the daily posts' tap-to-open links).
#[derive(Clone, Debug, PartialEq)]
pub struct Reply {
    pub text: String,
    pub keyboard: Option<serde_json::Value>,
}
impl From<String> for Reply {
    fn from(text: String) -> Reply {
        Reply { text, keyboard: None }
    }
}
/// `plain![a, b]` = a `Vec<Reply>` of messages without buttons.
macro_rules! plain {
    ($($e:expr),* $(,)?) => { vec![$(Reply::from($e)),*] };
}

impl Daemon {
    fn begin_run(self: &Arc<Self>, name: &str) -> Result<RunGuard> {
        if !self.skill_running.lock().unwrap().insert(name.to_string()) {
            return Err(anyhow!("{name} is already running; wait for it to finish"));
        }
        Ok(RunGuard { d: self.clone(), name: name.to_string() })
    }

    fn local_today(&self) -> NaiveDate {
        (Utc::now() + Duration::minutes(self.cfg.tz_offset_minutes as i64)).date_naive()
    }

    fn skill_named(&self, name: &str) -> Result<Skill> {
        self.skills.lock().unwrap().get(name).cloned().ok_or_else(|| anyhow!("no skill '{name}' (see /skills)"))
    }

    pub async fn skill_command(self: &Arc<Self>, arg: &str) {
        let (sub, rest) = match arg.split_once(char::is_whitespace) {
            Some((a, b)) => (a, b.trim()),
            None => (arg, ""),
        };
        match sub {
            "" | "list" => self.send_out(&self.routines_out(true)).await,
            "show" => {
                let msg = match self.skill_named(rest) {
                    Ok(s) => format!("{} (v{}, {})\n{}\n\n{}", s.meta.name, s.meta.version, s.meta.kind, s.meta.desc, s.body.chars().take(1800).collect::<String>()),
                    Err(e) => e.to_string(),
                };
                self.say(&msg).await
            }
            "enable" | "disable" => {
                let msg = match self.skill_named(rest) {
                    Ok(s) if s.meta.schedule.is_none() => format!("{} doesn't run on a schedule. It runs when you ask.", crate::menu::routine_name(&s.meta.name)),
                    Ok(s) => {
                        let on = sub == "enable";
                        let mut st = self.skill_state.lock().unwrap();
                        st.enabled.insert(s.meta.name.clone(), on);
                        st.save();
                        let sc = s.meta.schedule.as_ref().unwrap();
                        let name = crate::menu::routine_name(&s.meta.name);
                        if on {
                            let now = Utc::now();
                            let next = crate::menu::next_run(sc, now, st.last(&s.meta.name)).map(|t| format!(" Next: {}.", crate::menu::when(t, sc.local(now).date()))).unwrap_or_default();
                            format!("✅ {name} is scheduled again. It runs at most once a day.{next}")
                        } else {
                            format!("⏸ {name} is off. It won't run by itself until you turn it back on.")
                        }
                    }
                    Err(e) => e.to_string(),
                };
                self.say(&msg).await
            }
            "lessons" => {
                let msg = match self.skill_named(rest) {
                    Ok(s) => {
                        let all = Lessons::new(&s.dir).all();
                        if all.is_empty() { "no notes yet".to_string() } else { all.iter().rev().take(12).rev().map(|n| format!("#{} [{}]{} {}", n.n, n.kind, if n.dropped { " (dropped)" } else { "" }, n.text)).collect::<Vec<_>>().join("\n") }
                    }
                    Err(e) => e.to_string(),
                };
                self.say(&msg).await
            }
            "lesson" | "drop" => {
                let (name, tail) = rest.split_once(char::is_whitespace).map(|(a, b)| (a, b.trim())).unwrap_or((rest, ""));
                let msg = match self.skill_named(name) {
                    Ok(s) => {
                        let l = Lessons::new(&s.dir);
                        if sub == "lesson" {
                            l.append(Utc::now(), "owner", tail).map(|n| format!("🧠 lesson #{n} saved for {name}")).unwrap_or_else(|e| format!("❌ {e}"))
                        } else {
                            match tail.trim_start_matches('#').parse::<u32>() {
                                Ok(n) => match l.drop_note(n) { Ok(true) => format!("🗑 dropped #{n}"), Ok(false) => format!("no note #{n}"), Err(e) => format!("❌ {e}") },
                                Err(_) => "usage: /skill drop <skill> <number>".to_string(),
                            }
                        }
                    }
                    Err(e) => e.to_string(),
                };
                self.say(&msg).await
            }
            name => self.run_skill_and_reply(name, rest, false).await,
        }
    }

    fn skill_list(&self) -> String {
        let reg = self.skills.lock().unwrap();
        if reg.skills.is_empty() {
            return "no skills installed".into();
        }
        let st = self.skill_state.lock().unwrap();
        let mut lines: Vec<String> = reg
            .skills
            .iter()
            .map(|s| {
                let sched = match &s.meta.schedule {
                    Some(sc) => format!(" · {} {} UTC{:+} {}", sc.days, sc.time, sc.tz_offset_minutes as f64 / 60.0, if st.is_enabled(&s.meta.name) { "ON" } else { "off" }),
                    None => String::new(),
                };
                format!("{} [{}]{sched}\n  {}", s.meta.name, s.meta.kind, s.meta.desc)
            })
            .collect();
        for w in &reg.warnings {
            lines.push(format!("⚠️ {w}"));
        }
        lines.join("\n")
    }

    /// The cloud's kit for the first written-posts skill, if one is installed (see posts::cloud_kit).
    pub fn posts_kit(&self) -> Option<serde_json::Value> {
        let skill = self.skills.lock().unwrap().skills.iter().find(|s| s.meta.kind == "native:posts").cloned()?;
        let mut rules = Rules::from_params(&skill.meta.params).ok()?;
        rules.skill = skill.meta.name.clone();
        if let Some(data) = skill.dir.parent().and_then(|p| p.parent()) {
            rules.facts = std::fs::read_to_string(data.join("reference").join(crate::brain::reference::FILE_NAME)).unwrap_or_default();
        }
        Some(posts::cloud_kit(&skill, &rules, &Lessons::new(&skill.dir), &PostLog::new(&skill.dir), self.local_today()))
    }

    pub fn skill_list_text(&self) -> String {
        self.skill_list()
    }

    async fn say(&self, text: &str) {
        self.reply_pub(text).await
    }

    async fn say_reply(&self, r: &Reply) {
        match &r.keyboard {
            Some(kb) => {
                let text = crate::config::redact(&r.text, &self.cfg.secrets());
                if let Err(e) = self.notifier.send_with_buttons(&text, kb).await {
                    eprintln!("notify failed: {}", crate::config::redact(&e.to_string(), &self.cfg.secrets()));
                }
            }
            None => self.say(&r.text).await,
        }
    }

    pub async fn run_skill_and_reply(self: &Arc<Self>, name: &str, args: &str, from_phrase: bool) {
        let msgs = match self.run_skill_replies(name, args, from_phrase).await {
            Ok(m) => m,
            Err(e) => plain![format!("❌ {} didn't work: {e}", crate::menu::routine_name(name))],
        };
        for m in &msgs {
            self.say_reply(m).await;
        }
    }

    /// Run one skill and return the Telegram messages to send (text only).
    pub async fn run_skill(self: &Arc<Self>, name: &str, args: &str, from_phrase: bool) -> Result<Vec<String>> {
        Ok(self.run_skill_replies(name, args, from_phrase).await?.into_iter().map(|r| r.text).collect())
    }

    /// Run one skill and return the Telegram messages to send, with their buttons.
    pub async fn run_skill_replies(self: &Arc<Self>, name: &str, args: &str, from_phrase: bool) -> Result<Vec<Reply>> {
        let skill = self.skill_named(name)?;
        let _guard = self.begin_run(name)?;
        let today = self.local_today();
        self.store.log("skill", crate::brain::store::Origin::Owner, &format!("{name} {}", if from_phrase { "(phrase)" } else { args }), true);
        match skill.meta.kind.as_str() {
            "native:posts" => {
                let mut rules = Rules::from_params(&skill.meta.params)?;
                rules.skill = name.to_string();
                // the Data Center backs every figure a post may state (skill folder: <data>/skills/<name>)
                if let Some(data) = skill.dir.parent().and_then(|p| p.parent()) {
                    rules.facts = std::fs::read_to_string(data.join("reference").join(crate::brain::reference::FILE_NAME)).unwrap_or_default();
                }
                let log = PostLog::new(&skill.dir);
                let a = if from_phrase { "" } else { args };
                let (sub, rest) = a.split_once(char::is_whitespace).map(|(x, y)| (x, y.trim())).unwrap_or((a, ""));
                match sub {
                    "" | "run" => {
                        let lessons = Lessons::new(&skill.dir);
                        let out = posts::run_daily(&*self.llm, &skill, &rules, &lessons, &log, today).await?;
                        let ids = out.persist(&log, &lessons, Utc::now())?;
                        *self.last_posts.lock().unwrap() = Some((today, out.accepted.iter().map(|p| serde_json::json!({"platform": p.platform, "topic": p.topic, "text": p.text})).collect()));
                        let mut msgs: Vec<Reply> = out.render_with_buttons(&rules, &ids).into_iter().map(|(text, keyboard)| Reply { text, keyboard }).collect();
                        // the cloud can hand this batch out again while the laptop is off
                        posts::save_batch(&skill.dir, today, &msgs.iter().map(|m| m.text.clone()).collect::<Vec<_>>());
                        self.nudge_mirror();
                        msgs.push(Reply::from(format!("📋 {}", out.finding())));
                        Ok(msgs)
                    }
                    "log" => {
                        let (id, kv) = rest.split_once(char::is_whitespace).unwrap_or((rest, ""));
                        log.set_metrics(id, kv)?;
                        Ok(plain![format!("📈 logged metrics for {id}")])
                    }
                    "more" => {
                        let mut it = rest.split_whitespace();
                        let key = match it.next().map(str::to_lowercase).as_deref() {
                            Some("x" | "twitter") => "x",
                            Some("threads") => "threads",
                            Some("linkedin" | "li") => "linkedin",
                            _ => return Ok(plain![format!("usage: /skill {name} more x|threads|linkedin [count]")]),
                        };
                        let n: usize = it.next().and_then(|v| v.parse().ok()).unwrap_or(3).clamp(1, 10);
                        let mut r = rules;
                        r.platforms.retain(|p| p.key == key);
                        let Some(p) = r.platforms.first_mut() else { return Ok(plain![format!("{name} has no '{key}' platform")]) };
                        p.count = n;
                        let lessons = Lessons::new(&skill.dir);
                        let out = posts::run_daily(&*self.llm, &skill, &r, &lessons, &log, today).await?;
                        let ids = out.persist(&log, &lessons, Utc::now())?;
                        let mut msgs: Vec<Reply> = out.render_with_buttons(&r, &ids).into_iter().map(|(text, keyboard)| Reply { text, keyboard }).collect();
                        msgs.push(Reply::from(format!("📋 {}", out.finding())));
                        Ok(msgs)
                    }
                    "weekly" => Ok(plain![posts::weekly_report(&rules, &log, today)]),
                    _ => Ok(plain![format!("{name}: run | more x|threads|linkedin [n] | log <id> likes=N replies=N reposts=N leads=N | weekly")]),
                }
            }
            "native:visual" => {
                let ctx = visual::Ctx { skill: &skill, llm: &*self.llm, today, roots: &self.cfg.workspace_allowlist };
                let a = if from_phrase { "help" } else { args };
                match visual::run(&ctx, a).await? {
                    visual::Out::Messages(m) => Ok(m.into_iter().map(Reply::from).collect()),
                    visual::Out::Review { directive, workspace } => {
                        let id = self.delegate_in(&directive, &workspace).await?;
                        Ok(plain![self.queued_msg_pub(&id).await])
                    }
                    visual::Out::Designs { files, text, keyboard } => {
                        let shown = if files.is_empty() { Ok(()) } else { self.notifier.send_photos(&files).await };
                        let text = match shown {
                            Ok(()) => text,
                            Err(e) => format!("{text}\n\n(I couldn't show the pictures here: {e}. They are on the laptop in {}.)", files.first().and_then(|f| f.parent()).map(|p| p.display().to_string()).unwrap_or_default()),
                        };
                        Ok(vec![Reply { text, keyboard: Some(keyboard) }])
                    }
                    visual::Out::Search { words } => self.library_search(&skill, &words).await,
                    visual::Out::Keep { n } => {
                        let (words, found) = library::load_found(&skill.dir)?;
                        let f = found.get(n.wrapping_sub(1)).ok_or_else(|| anyhow!("there is no picture {n} in the last search"))?;
                        let bytes = library::fetch(&reqwest::Client::new(), &f.url).await?;
                        let mut lib = library::Library::open(&skill.dir);
                        let p = lib.add(&bytes, library::Source::Stock, &f.licence, &f.credit, &f.page, library::tags_of(&format!("{words} {}", f.title)), &today.to_string())?;
                        let credit = if p.credit.is_empty() { "No credit is needed.".to_string() } else { format!("Its credit goes in the post text by itself: {}.", p.credit) };
                        Ok(plain![format!("📚 Kept as picture #{} ({}). {credit}\nWords: {}", p.id, p.licence, p.tags.join(", "))])
                    }
                    visual::Out::Upload { id, files, caption } => {
                        let edge = self.cfg.edge.clone().ok_or_else(|| anyhow!("the cloud Worker is not set on this laptop (EDGE_URL and EDGE_KEY), so designs can't go to the post buttons"))?;
                        let n = files.len();
                        hand_to_post_buttons(&edge.url, &edge.key, &files, &caption).await?;
                        let what = if n > 1 { format!("its {n} slides go as one carousel post") } else { "it goes as one picture post".to_string() };
                        Ok(plain![format!("📣 Design {id} is ready to post: {what}. Tap where it goes in the message above, then the words and the time. Each post waits for your ✅ Approve before anything goes out.")])
                    }
                }
            }
            "claude" => {
                let ws: PathBuf = skill
                    .meta
                    .workspace_env
                    .as_deref()
                    .and_then(|k| std::env::var(k).ok())
                    .filter(|v| !v.trim().is_empty())
                    .map(PathBuf::from)
                    .unwrap_or_else(|| self.cfg.default_workspace.clone());
                if !crate::config::workspace_allowed(&ws, &self.cfg.workspace_allowlist) {
                    return Err(anyhow!("workspace {} is not inside CLAUDE_WORKSPACE_ALLOWLIST", ws.display()));
                }
                let queued = self.skill_tasks.lock().unwrap().get(name).cloned();
                if let Some(id) = queued {
                    let live = crate::executor::load_retry(&*self.bridge).await.ok().and_then(|d| d.get(&id).map(|t| !matches!(t.status, crate::memory::markdown::Status::Completed | crate::memory::markdown::Status::Failed))).unwrap_or(false);
                    if live {
                        return Err(anyhow!("{name} is already queued or running as {id}; not queueing it twice"));
                    }
                }
                let base = skill.meta.directive.clone().unwrap_or_else(|| format!("Use the {} skill.", skill.meta.name));
                let extra = if from_phrase || args.is_empty() { String::new() } else { format!("\nOwner note: {args}") };
                let rules = self.skills.lock().unwrap().shared_rules.clone();
                let directive = if skill.meta.is_free() {
                    // OpenCode can't use Claude skills by name: it reads the private SKILL.md copy instead
                    let dir = crate::freeskill::dir_for(&self.cfg.skills_free_dir, name);
                    if !dir.join("SKILL.md").is_file() {
                        return Err(anyhow!("{name} runs on the free brains, but {} is missing on this laptop", dir.join("SKILL.md").display()));
                    }
                    if !crate::config::workspace_allowed(&dir, &self.cfg.workspace_allowlist) {
                        return Err(anyhow!("{} is not inside CLAUDE_WORKSPACE_ALLOWLIST", dir.display()));
                    }
                    crate::freeskill::directive(name, &dir, &extra, &rules)
                } else if rules.is_empty() {
                    format!("{base}{extra}")
                } else {
                    format!("{base}{extra}\n\nShared rules:\n{rules}")
                };
                let id = self.delegate_in(&directive, &ws).await?;
                self.skill_tasks.lock().unwrap().insert(name.to_string(), id.clone());
                Ok(plain![self.queued_msg_pub(&id).await])
            }
            "laptop" => Ok(plain![format!("💻 {}\n{}", skill.meta.name, skill.meta.directive.clone().unwrap_or_else(|| skill.meta.desc.clone()))]),
            k => Err(anyhow!("unknown kind '{k}'")),
        }
    }

    /// Fire due, enabled schedules. Crash-safe (src/runs.rs): a started row is written before the run and a done or
    /// failed row after it; the day is marked only when the run is done (or given up), so a restart mid-run runs
    /// it again (once). Up to 3 attempts a day, counted on disk, retried silently 5 and 15 minutes after a
    /// failure; an error a retry can't fix stops at once. The owner hears one alert when it gives up for the day.
    pub async fn tick_skills(self: &Arc<Self>) {
        if self.agent.is_stopped() {
            return;
        }
        let now = Utc::now();
        let due: Vec<(String, String, String, chrono::NaiveTime)> = {
            let reg = self.skills.lock().unwrap();
            let st = self.skill_state.lock().unwrap();
            let running = self.skill_running.lock().unwrap();
            let live = self.live_runs.lock().unwrap();
            let mut v = Vec::new();
            for s in &reg.skills {
                let Some(sc) = &s.meta.schedule else { continue };
                if !st.is_enabled(&s.meta.name) || !sc.is_due(now, st.last(&s.meta.name)) || running.contains(&s.meta.name) || live.contains(&s.meta.name) {
                    continue;
                }
                // the chrome helper and website reminders duplicate the Claude desktop tasks: the 18:45 check covers them
                if self.cfg.manager.did_it_run && crate::manager::CHECKED_NOT_REMINDED.contains(&s.meta.name.as_str()) {
                    continue;
                }
                let local = sc.local(now);
                v.push((s.meta.name.clone(), local.date().to_string(), s.meta.kind.clone(), local.time()));
            }
            v
        };
        for (name, day, kind, local_time) in due {
            let mut j = self.runs.job_day(&name, &day);
            if let Some(open) = j.open.clone() {
                // started and never ended, and not running here: the process died mid-run
                self.runs.close_crashed(&open, now);
                j = self.runs.job_day(&name, &day);
            }
            if j.done {
                self.mark_ran(&name, &day);
                continue;
            }
            if j.crashes >= 2 || j.permanent || j.attempts >= crate::runs::MAX_ATTEMPTS {
                self.give_up(&name, &day, j.attempts, if j.crashes >= 2 { "it stopped halfway twice" } else { "it kept failing" }).await;
                continue;
            }
            if !crate::runs::retry_ready(&j, now) {
                continue;
            }
            // written posts after 15:00: the cloud may have drafted today's already (never redo a cloud-drafted day)
            if kind == "native:posts" && self.cfg.manager.posts_cloud_check && local_time >= chrono::NaiveTime::from_hms_opt(15, 0, 0).unwrap() {
                if let Some(cloud) = crate::cloud::Cloud::from_cfg(&self.cfg) {
                    match cloud.posts_done(&day).await {
                        Ok(true) => {
                            self.runs.skip(&name, &day, now, "cloud_did_it");
                            self.mark_ran(&name, &day);
                            continue;
                        }
                        Ok(false) => {}
                        Err(e) => eprintln!("{e} (running the posts here)"),
                    }
                }
            }
            self.live_runs.lock().unwrap().insert(name.clone());
            let (run_id, _attempt) = self.runs.start(&name, &day, now);
            let d = self.clone();
            tokio::spawn(async move {
                let r = d.run_skill_replies(&name, "", false).await;
                let end = Utc::now();
                match r {
                    Ok(msgs) => {
                        // written posts: check the day's marker again before sending, then hand them to the approve pack
                        let send = if kind == "native:posts" { d.posts_still_ours(&day).await } else { true };
                        d.runs.end(&run_id, &name, &day, end, true, if send { "" } else { "cloud_did_it" }, Some(msgs.len() as u64));
                        let msgs = if send { msgs } else { vec![] };
                        d.mark_ran(&name, &day);
                        d.live_runs.lock().unwrap().remove(&name);
                        for m in &msgs {
                            d.say_reply(m).await;
                        }
                    }
                    Err(e) => {
                        let msg = e.to_string();
                        let permanent = crate::runs::is_permanent(&msg);
                        d.runs.end(&run_id, &name, &day, end, false, if permanent { "permanent" } else { "transient" }, None);
                        d.live_runs.lock().unwrap().remove(&name);
                        let j = d.runs.job_day(&name, &day);
                        if permanent || j.attempts >= crate::runs::MAX_ATTEMPTS {
                            let why = if permanent { format!("{msg}\nTrying again won't fix this") } else { msg };
                            d.give_up(&name, &day, j.attempts, &why).await;
                        } else {
                            // silent: the next try comes by itself
                            eprintln!("skill {name}: attempt {} of {} failed; retrying later", j.attempts, crate::runs::MAX_ATTEMPTS);
                        }
                    }
                }
            });
        }
    }

    /// After a laptop posts run: false when the cloud made today's posts meanwhile (then nothing is sent);
    /// otherwise the checked posts go to the cloud's approve pack, which also sets the day's marker.
    async fn posts_still_ours(&self, day: &str) -> bool {
        if !self.cfg.manager.posts_cloud_check {
            return true;
        }
        let Some(cloud) = crate::cloud::Cloud::from_cfg(&self.cfg) else { return true };
        if let Ok(true) = cloud.posts_done(day).await {
            return false;
        }
        if !self.cfg.manager.posts_to_pack {
            return true;
        }
        let posts = self.last_posts.lock().unwrap().take().map(|(_, p)| p).unwrap_or_default();
        if posts.is_empty() {
            return true;
        }
        match cloud.post_drafts(day, &posts).await {
            Ok(false) => false, // 409: the day was done already
            Ok(true) => true,
            Err(e) => {
                eprintln!("{e} (the posts are still sent here)");
                true
            }
        }
    }

    fn mark_ran(&self, name: &str, day: &str) {
        let mut st = self.skill_state.lock().unwrap();
        if st.last(name).map(|d| d.to_string()).as_deref() != Some(day) {
            st.last_run.insert(name.to_string(), day.to_string());
            st.save();
        }
    }

    /// Stop for today, with one alert (the only message a failing schedule sends).
    async fn give_up(self: &Arc<Self>, name: &str, day: &str, attempts: u32, why: &str) {
        self.mark_ran(name, day);
        let already = self.runs.job_day(name, day).gave_up;
        if already {
            return;
        }
        self.runs.skip(name, day, Utc::now(), "gave_up");
        let tries = if attempts == 1 { "once".to_string() } else { format!("{attempts} times") };
        self.say(&format!("❌ {} didn't work {tries} today: {why}\nI'm stopping for today. Jobs > Skills runs it by hand.", crate::menu::routine_name(name))).await;
    }
}

/// Sends each design to the Worker (it keeps them 14 days at most), then opens the post buttons with their keys.
/// The Worker's key goes in a header, never in the address.
async fn hand_to_post_buttons(url: &str, key: &str, files: &[PathBuf], caption: &str) -> Result<()> {
    let http = reqwest::Client::new();
    let mut keys = Vec::new();
    for f in files {
        let bytes = tokio::fs::read(f).await.map_err(|e| anyhow!("could not read {}: {e}", f.display()))?;
        let r: serde_json::Value = http
            .post(format!("{url}/edge/post/media"))
            .header("x-edge-key", key)
            .header("content-type", "image/jpeg")
            .timeout(std::time::Duration::from_secs(60))
            .body(bytes)
            .send()
            .await
            .map_err(|e| anyhow!("sending a design to the cloud failed: {}", e.without_url()))?
            .json()
            .await
            .map_err(|_| anyhow!("the cloud gave no answer for a design (is the Worker up to date?)"))?;
        let k = r["key"].as_str().filter(|_| r["ok"] == true).ok_or_else(|| anyhow!("the cloud would not keep a design: {}", r["description"].as_str().unwrap_or("no reason given")))?;
        keys.push(k.to_string());
    }
    let r: serde_json::Value = http
        .post(format!("{url}/edge/post/start"))
        .header("x-edge-key", key)
        .timeout(std::time::Duration::from_secs(30))
        .json(&serde_json::json!({ "keys": keys, "text": caption }))
        .send()
        .await
        .map_err(|e| anyhow!("opening the post buttons failed: {}", e.without_url()))?
        .json()
        .await
        .map_err(|_| anyhow!("the cloud gave no answer when opening the post buttons"))?;
    if r["ok"] != true {
        return Err(anyhow!("the cloud could not open the post buttons: {}", r["description"].as_str().unwrap_or("no reason given")));
    }
    Ok(())
}

impl Daemon {
    /// Search free-licence stock and show up to 6 pictures with Keep buttons; nothing is kept until he taps one.
    async fn library_search(self: &Arc<Self>, skill: &Skill, words: &str) -> Result<Vec<Reply>> {
        let http = reqwest::Client::new();
        let key = std::env::var("PEXELS_API_KEY").ok();
        let found = library::search(&http, words, key.as_deref()).await?;
        let dir = skill.dir.join("library").join("found");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir)?;
        let (mut shown, mut files) = (Vec::new(), Vec::new());
        for f in found {
            if shown.len() == 6 {
                break;
            }
            let Ok(bytes) = library::fetch(&http, &f.thumb).await else { continue };
            let Ok(img) = library::decode(&bytes) else { continue };
            let path = dir.join(format!("{}.jpg", shown.len() + 1));
            if std::fs::write(&path, img.fit(800).jpeg(82)?).is_err() {
                continue;
            }
            files.push(path);
            shown.push(f);
        }
        if shown.is_empty() {
            return Ok(plain![format!("I found no free photos for \"{words}\" that MRA may post. Try other words, like dhaka apartment or house keys.")]);
        }
        library::save_found(&skill.dir, words, &shown)?;
        let _ = self.notifier.send_photos(&files).await;
        let mut text = format!("🔎 {} free photos for \"{words}\", in order. Tap Keep under the ones you want in MRA's library.", shown.len());
        for (i, f) in shown.iter().enumerate() {
            text.push_str(&format!("\n{}. {} ({}{})", i + 1, if f.title.is_empty() { "untitled" } else { &f.title }, f.licence, if f.credit.is_empty() { "" } else { ", credit goes in the post text" }));
        }
        let name = &skill.meta.name;
        let btns: Vec<serde_json::Value> = (1..=shown.len()).map(|i| serde_json::json!({"text": format!("Keep {i}"), "callback_data": format!("/skill {name} library keep {i}")})).collect();
        let mut rows: Vec<serde_json::Value> = btns.chunks(3).map(|c| serde_json::Value::Array(c.to_vec())).collect();
        rows.push(serde_json::json!([{"text": "🔎 Search again", "callback_data": "p:libfind"}]));
        Ok(vec![Reply { text, keyboard: Some(serde_json::json!({ "inline_keyboard": rows })) }])
    }

    /// A photo he sent with the caption "library ...": his own, kept with the caption's words as its tags.
    pub async fn library_from_telegram(self: &Arc<Self>, f: crate::telegram::FileRef, caption: &str) {
        let msg = match self.keep_sent_photo(f, caption).await {
            Ok(m) => m,
            Err(e) => format!("❌ The photo was not kept: {e}"),
        };
        self.say(&msg).await;
    }

    async fn keep_sent_photo(self: &Arc<Self>, f: crate::telegram::FileRef, caption: &str) -> Result<String> {
        let skill = self.skills.lock().unwrap().skills.iter().find(|s| s.meta.kind == "native:visual").cloned().ok_or_else(|| anyhow!("the visual posts skill is not installed"))?;
        let tmp = skill.dir.join("library").join("incoming.tmp");
        std::fs::create_dir_all(tmp.parent().unwrap())?;
        self.notifier.download(&f.id, &tmp).await?;
        let bytes = std::fs::read(&tmp)?;
        let _ = std::fs::remove_file(&tmp);
        let words = caption.trim().trim_start_matches('/');
        let words = words.get(7..).unwrap_or("").trim();
        let mut lib = library::Library::open(&skill.dir);
        let p = lib.add(&bytes, library::Source::Own, "own", "", "", library::tags_of(words), &self.local_today().to_string())?;
        let tags = if p.tags.is_empty() { "no words yet: add some with /skill mra-visual-posts library tags {id} <words>, so designs can find it".replace("{id}", &p.id.to_string()) } else { p.tags.join(", ") };
        Ok(format!("📚 Kept your photo as picture #{} ({} x {}). Words: {tags}\nDesigns about these words can use it now.", p.id, p.w, p.h))
    }
}
