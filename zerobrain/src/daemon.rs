//! Wiring: owner messages in, memory-file events in, actions out.

use crate::agent::Agent;
use crate::brain::context::{assemble_at, Budgets};
use crate::brain::store::{parse_remember_args, MemoryStore, Origin as MemOrigin};
use crate::brain::tokens::{HeavyDecision, Ledger, Limits};
use crate::config::{redact, Config};
use crate::dispatch::{self, Action};
use crate::executor::{load_retry, update_retry, Executor};
use crate::llm::LlmProvider;
use crate::memory::markdown::{Author, Status, Task};
use crate::memory::MemoryBridge;
use crate::notify::Notifier;
use crate::scheduler::{JobKind, Scheduler};
use crate::state::State;
use crate::triage::{self, Route};
use anyhow::{anyhow, Result};
use chrono::{Duration, Utc};
use std::sync::{Arc, Mutex};

pub struct Daemon {
    pub cfg: Arc<Config>,
    pub bridge: Arc<dyn MemoryBridge>,
    pub llm: Arc<dyn LlmProvider>,
    pub agent: Arc<Agent>,
    pub notifier: Arc<dyn Notifier>,
    pub scheduler: Arc<Scheduler>,
    pub state: Arc<Mutex<State>>,
    pub executor: Arc<Executor>,
    pub store: Arc<MemoryStore>,
    pub ledger: Arc<Ledger>,
    pub skills: Mutex<crate::skills::Registry>,
    pub skill_state: Mutex<crate::skills::schedule::SkillState>,
    /// Skills with a run in flight (one at a time per skill) and the last Claude task queued per skill.
    pub skill_running: Mutex<std::collections::HashSet<String>>,
    pub skill_tasks: Mutex<std::collections::HashMap<String, String>>,
    /// Scheduled-run retries: skill -> (attempts, not before).
    pub skill_retry: Mutex<std::collections::HashMap<String, (u32, chrono::DateTime<Utc>)>>,
    /// Day (local) we last told the owner that the heavy budget deferred work.
    deferred_notice: Mutex<Option<chrono::NaiveDate>>,
    /// Message waiting for the owner's /here or /claude.
    pub pending_ask: Mutex<Option<String>>,
    /// Fired shortly after a pass was skipped because a block looked half-written.
    pub rearm: Arc<tokio::sync::Notify>,
    /// Local meaning search over the Data Center (None = word search only).
    pub retriever: std::sync::OnceLock<Arc<crate::brain::reference::Retriever>>,
    /// Shared memory client (set by main when the cloud Worker is in use).
    pub shared: std::sync::OnceLock<Arc<crate::brain::shared::SharedMemory>>,
    /// The laptop's mirror in the cloud (src/brain/mirror.rs): read-only replies and the posts kit.
    pub mirror: std::sync::OnceLock<Arc<crate::brain::mirror::Mirror>>,
    /// Claude Code as the bot's teacher (set by main when the Worker and headless Claude Code are both set up).
    pub teacher: std::sync::OnceLock<Arc<crate::teach::Teacher>>,
    indexing: Arc<std::sync::atomic::AtomicBool>,
    pub calllog: Arc<crate::brain::calllog::CallLog>,
    /// One row per engine call, judged later (docs/AUTONOMY.md section 3). /wrong, /good and /bad set verdicts here.
    pub engine_ledger: Arc<crate::engines::EngineLedger>,
    /// The routed Fast Brain provider, when more than one engine is set up (set by main). Without it there is no
    /// engine worker: handed-over requests go to Claude Code as before.
    pub router: std::sync::OnceLock<Arc<crate::engines::RoutedLlm>>,
    /// Web watches in flight (one pass at a time).
    watching: Arc<std::sync::atomic::AtomicBool>,
    /// Meeting notes in flight (one at a time; see src/meetings.rs).
    pub meetings: crate::meetings::Runtime,
}

pub const WARMING_UP: &str = "⏳ warming up…";
pub const STILL_LOADING: &str = "still loading, try again shortly";
/// Never wait longer than this for one cold start, whatever Retry-After says.
pub const MAX_WARMUP_WAIT_SECS: u64 = 120;

const HELP: &str ="Fast Brain commands:\n/remember [name:] <fact> | /forget <name> | /memory\n/tidy – merge repeated facts (also nightly); /tidy restore <name>\n/stop – stop everything now; /resume\n/syllabus – what every model is being taught, unit by unit\n/ventures – what I know about your four ventures | /venture <key> <note>\n/wrong <right answer> – correct my last answer\n/usage – tokens, budget, memory\n/engines – each free engine today: calls, tokens, failures, right and wrong\n/skills – list skills; /skill <name> [args]\n/notes – send a recording with the caption notes: summary, decisions, action items\n/meetings – recent meeting notes (recordings from the laptop recorder are picked up by themselves)\n/recording – the line to tell people you are recording, in English and Bangla\n/code <task> – send to Claude Code\n/status – machine + queue\n/tasks – recent tasks\n/jobs – schedules\n/cancel <job-id>\n/approve <task-id> | /deny <task-id>\n/here | /claude – resolve an \"unsure\" message\nAnything else: chat, or I'll route it.";

/// Commands the cloud Worker answers itself, even while the laptop is on (they never reach the laptop).
const CLOUD_HELP: &str = "\n\nAnswered in the cloud, laptop on or off:\n/remind in 30m | at 17:30 | tomorrow 9:00 | every day 8:00 <what> – reminders; /reminders, /unremind <n>\n/today, /tomorrow, /week – your calendar (needs CALENDAR_ICS_URL on the Worker)\n/brief on|off|now – 9 AM morning brief\n/alerts on|off – tell me when the laptop goes offline or comes back\n/find <words> – search notes and past chats\n/menu – buttons, so you can tap instead of typing\n/good, /bad, /fix <right answer> – rate or correct my last answer; I learn from it every night\n/good TASK-… or /bad TASK-… – rate a finished job (or tap 👍/👎 under it)\n/fairprice <area> <sqft> [asking price] – a fair price from past flats (when NVIDIA Kumo is on)\n/sold <area> <sqft> <price> – add a real price so the next fair price learns from it\n/learn – what I learned (/learn undo takes it back), /eval – your test questions\n/teach – Claude Code on this laptop teaches me now (it also does it every evening)\nVoice notes are typed out for me; photos and PDFs are read in the cloud (add a caption with your question).";

/// The one line the owner hears about which path a job took: only when the engines tried and Claude Code takes over.
pub const ENGINES_FELL_BACK: &str = "🔁 The free engines couldn't get this right, so Claude Code is taking it.";

/// What the engine worker did with a handed-over request.
enum Offload {
    Answered(String),
    /// tried, and the answer failed the check twice (or no engine answered)
    Failed,
    /// code or file work, or only one engine set up: Claude Code as before
    NotTried,
}

fn clip(s: &str, n: usize) -> String {
    s.chars().take(n).collect()
}

impl Daemon {
    pub fn new(
        cfg: Arc<Config>,
        bridge: Arc<dyn MemoryBridge>,
        llm: Arc<dyn LlmProvider>,
        agent: Arc<Agent>,
        notifier: Arc<dyn Notifier>,
        scheduler: Arc<Scheduler>,
        state: Arc<Mutex<State>>,
    ) -> Arc<Daemon> {
        let ledger = Arc::new(Ledger::open(&cfg.data_dir, cfg.tz_offset_minutes));
        let store = Arc::new(MemoryStore::open(&cfg.data_dir, cfg.tz_offset_minutes, cfg.secrets()));
        let executor = Arc::new(Executor::new(cfg.clone(), bridge.clone(), state.clone(), ledger.clone()));
        if let Err(e) = crate::skills::install_bundled(&cfg.skills_dir) {
            eprintln!("skills: could not install bundled skills: {e}");
        }
        let skills = crate::skills::Registry::load(&cfg.skills_dir);
        for w in &skills.warnings {
            eprintln!("skills: {w}");
        }
        let skill_state = crate::skills::schedule::SkillState::load(&cfg.skills_dir);
        let calllog = Arc::new(crate::brain::calllog::CallLog::open(&cfg.data_dir, cfg.tz_offset_minutes, cfg.secrets()));
        let engine_ledger = Arc::new(crate::engines::EngineLedger::open(&cfg.data_dir, cfg.tz_offset_minutes));
        Arc::new(Daemon { cfg, bridge, llm, agent, notifier, scheduler, state, executor, store, ledger, skills: Mutex::new(skills), skill_state: Mutex::new(skill_state), skill_running: Default::default(), skill_tasks: Default::default(), skill_retry: Default::default(), deferred_notice: Mutex::new(None), pending_ask: Mutex::new(None), rearm: Arc::new(tokio::sync::Notify::new()), retriever: Default::default(), shared: Default::default(), mirror: Default::default(), teacher: Default::default(), indexing: Default::default(), calllog, engine_ledger, router: Default::default(), watching: Default::default(), meetings: Default::default() })
    }

    /// System-prompt context for this query: persistent context + retrieved facts + summaries + recent activity,
    /// each under its own token budget (see `brain::context`).
    pub fn context_for(&self, query: &str) -> String {
        self.context_with(query, &crate::brain::reference::grounding_for(&self.cfg.data_dir, query))
    }

    /// Owner turns: same context, but the Data Center notes come from word + meaning search when the local
    /// embedder answers (word search alone otherwise). Also returns which notes were used, for the call log.
    pub async fn owner_context(&self, query: &str) -> (String, Option<crate::brain::reference::Picked>) {
        let retr = self.retriever.get().cloned();
        if crate::brain::ventures::get().is_other_than_mra(query) {
            // the Data Center is MRA's: never mix its notes into an answer about another venture
            return (self.context_with(query, ""), None);
        }
        match crate::brain::reference::grounding_hybrid(&self.cfg.data_dir, query, retr.as_deref()).await {
            None => (self.context_with(query, ""), None),
            Some((g, p)) => {
                if p.method.contains("not ready") {
                    self.start_indexing();
                }
                (self.context_with(query, &g), Some(p))
            }
        }
    }

    /// Build the meaning index in the background (once at a time); word search covers the gap.
    pub fn start_indexing(&self) {
        let Some(r) = self.retriever.get().cloned() else { return };
        if self.indexing.swap(true, std::sync::atomic::Ordering::SeqCst) {
            return;
        }
        let flag = self.indexing.clone();
        let path = self.cfg.data_dir.join("reference").join(crate::brain::reference::FILE_NAME);
        tokio::spawn(async move {
            if let Ok(md) = std::fs::read_to_string(&path) {
                match r.warm(&md).await {
                    Ok(0) => {}
                    Ok(n) => eprintln!("meaning search: indexed {n} Data Center sections"),
                    Err(e) => eprintln!("meaning search: indexing failed, word search only for now: {e}"),
                }
            }
            flag.store(false, std::sync::atomic::Ordering::SeqCst);
        });
    }

    fn log_turn(&self, id: &str, q: &str, a: &str, outcome: &str, notes: Option<&crate::brain::reference::Picked>) {
        let (h, m) = notes.map(|p| (p.headings.clone(), p.method.clone())).unwrap_or_else(|| (vec![], "no reference file".into()));
        self.calllog.turn_with_id(id, Utc::now(), q, a, outcome, self.agent.last_model().as_deref(), &h, &m);
    }

    /// A new owner turn: its id (for the call log and the engine ledger) and the tag every model call in it carries.
    fn new_turn(&self, text: &str) -> (String, crate::engines::TurnTag) {
        let id = crate::brain::calllog::CallLog::new_id(Utc::now());
        let tag = crate::engines::TurnTag::new(crate::engines::kind_of(text, false), &id);
        (id, tag)
    }

    fn context_with(&self, query: &str, grounding: &str) -> String {
        let v = crate::brain::ventures::get();
        let mut text = v.profile_for(query);
        let notes = self.venture_notes(query);
        if !notes.is_empty() {
            text.push_str("\n\n");
            text.push_str(&notes);
        }
        let budgets = if self.cfg.recall_on_demand { Budgets::lean() } else { Budgets::default() };
        let rest = assemble_at(&self.store, Utc::now(), &self.persistent_context(), query, &budgets).text;
        if !rest.is_empty() {
            text.push_str("\n\n");
            text.push_str(&rest);
        }
        let lessons = crate::syllabus::lessons_block(&self.store, query);
        if !lessons.is_empty() {
            text.push_str("\n\n");
            text.push_str(&lessons);
        }
        // background on fast-moving AI fields, only when the message is about one (knowledge.json)
        let known = crate::knowledge::block(query);
        if !known.is_empty() {
            text.push_str("\n\n");
            text.push_str(&known);
        }
        if !grounding.is_empty() {
            text.push_str("

");
            text.push_str(grounding);
        }
        let idx = self.skills.lock().unwrap().index_text(250);
        if !idx.is_empty() {
            text.push_str("\n\n## Skills you can point the owner to\n");
            text.push_str(&idx);
        }
        text
    }

    /// Owner notes (shared facts tagged with a venture) for the ventures this message names, at most 5 each.
    fn venture_notes(&self, query: &str) -> String {
        let v = crate::brain::ventures::get();
        let named = v.detect(query);
        if named.is_empty() {
            return String::new();
        }
        let facts = self.store.list_facts();
        let mut out = String::new();
        for ven in named {
            let mine: Vec<_> = facts.iter().filter(|f| f.tags.contains(&ven.key)).take(5).collect();
            if mine.is_empty() {
                continue;
            }
            out.push_str(&format!("## Your notes on {} (from the owner)\n", ven.name));
            for f in mine {
                out.push_str(&format!("- {}\n", clip(&f.text, 300)));
            }
        }
        out
    }

    fn persistent_context(&self) -> String {
        std::fs::read_to_string(&self.cfg.memory_path)
            .ok()
            .and_then(|t| crate::brain::context::persistent_section(&t).map(|p| clip(p, 4000)))
            .unwrap_or_default()
    }

    /// Queue a PENDING_CLAUDE order with the owner's verbatim text.
    pub async fn delegate(&self, directive: &str) -> Result<String> {
        let ws = self.cfg.default_workspace.clone();
        self.delegate_in(directive, &ws).await
    }

    /// Same, in a specific workspace (the executor still enforces the allowlist before running anything).
    pub async fn delegate_in(&self, directive: &str, workspace: &std::path::Path) -> Result<String> {
        let ws = workspace.display().to_string();
        let mut new_id = String::new();
        update_retry(&*self.bridge, &mut |d| {
            new_id = d.new_id(Utc::now());
            d.append_task(Task::new(new_id.clone(), Status::PendingClaude, Author::TelegramUser, &ws, directive));
            Ok(())
        })
        .await?;
        // Only ids we created from the owner's own message are auto-spawned, and only while their
        // content still matches this fingerprint (recorded after the write succeeded, from what is
        // actually stored in the file).
        let stored = load_retry(&*self.bridge).await?;
        let fp = stored.get(&new_id).map(dispatch::task_fp).ok_or_else(|| anyhow!("task vanished after append"))?;
        {
            let mut st = self.state.lock().unwrap();
            st.created.insert(new_id.clone(), fp);
            st.save().ok();
        }
        self.store.log("delegated", MemOrigin::Owner, &format!("{new_id}: {directive}"), true);
        Ok(new_id)
    }

    pub async fn reply_pub(&self, text: &str) {
        self.reply(text).await
    }

    pub async fn queued_msg_pub(&self, id: &str) -> String {
        self.queued_msg(id).await
    }

    async fn reply(&self, text: &str) {
        let text = redact(text, &self.cfg.secrets());
        if let Err(e) = self.notifier.send(&text).await {
            eprintln!("notify failed: {}", redact(&e.to_string(), &self.cfg.secrets()));
        }
    }

    async fn queued_msg(&self, id: &str) -> String {
        if self.cfg.headless {
            format!("📝 {id} queued — running Claude Code headless.")
        } else {
            format!("📝 {id} queued for Claude Code (waiting for your interactive session).")
        }
    }

    /// Entry point for an already-authenticated owner message.
    pub async fn handle_text(self: &Arc<Self>, text: &str) {
        let text = text.trim();
        if text.is_empty() {
            return;
        }
        let (cmd, arg) = match text.split_once(char::is_whitespace) {
            Some((c, a)) => (c, a.trim()),
            None => (text, ""),
        };
        let cmd_l = cmd.split('@').next().unwrap_or(cmd).to_lowercase();
        if self.agent.is_stopped()
            && !matches!(cmd_l.as_str(), "/resume" | "/stop" | "/status" | "/help" | "/start" | "/memory" | "/usage" | "/engines" | "/tasks" | "/jobs" | "/cancel" | "/deny" | "/forget" | "/remember" | "/syllabus")
        {
            return self.reply("⏹ I'm stopped, so I won't act on that. /resume to carry on.").await;
        }
        match cmd_l.as_str() {
            "/stop" => return self.stop_all().await,
            "/resume" => return self.resume_all().await,
            "/start" | "/help" => return self.reply(&format!("{HELP}{CLOUD_HELP}")).await,
            "/status" => {
                let t = crate::tools::status::StatusTool { bridge: self.bridge.clone(), scheduler: self.scheduler.clone() };
                let s = crate::tools::Tool::call(&t, serde_json::json!({})).await.unwrap_or_else(|e| e.to_string());
                return self.reply(&s).await;
            }
            "/tasks" => {
                let s = match load_retry(&*self.bridge).await {
                    Ok(d) => {
                        let mut v: Vec<_> = d.tasks().collect();
                        v.reverse();
                        let lines: Vec<String> = v.iter().take(8).map(|t| format!("{} {} – {}", t.id, t.status.as_str(), clip(&t.directive.replace('\n', " "), 50))).collect();
                        if lines.is_empty() { "no tasks".into() } else { lines.join("\n") }
                    }
                    Err(e) => format!("could not read memory: {e}"),
                };
                return self.reply(&s).await;
            }
            "/jobs" => {
                let jobs = self.scheduler.list();
                let s = if jobs.is_empty() { "no jobs".to_string() } else {
                    jobs.iter().map(|j| format!("{} {:?} {} {}", j.id, j.kind, j.schedule.clone().unwrap_or_default(), clip(&j.message, 60))).collect::<Vec<_>>().join("\n")
                };
                return self.reply(&s).await;
            }
            "/cancel" => {
                let s = match self.scheduler.remove(arg) { Ok(true) => format!("cancelled {arg}"), Ok(false) => format!("no job '{arg}'"), Err(e) => e.to_string() };
                return self.reply(&s).await;
            }
            // /fix, /good and /bad are the cloud's names; they reach the laptop only when it reads Telegram itself
            "/wrong" | "/fix" => {
                if arg.is_empty() {
                    return self.reply(&format!("Usage: {cmd_l} <what the right answer is>  (attaches to my last answer)")).await;
                }
                return match self.calllog.wrong(arg) {
                    Ok(of) => {
                        // the engine that wrote that answer was wrong for its kind of task: the router learns from it
                        self.engine_ledger.set_verdict(&of, None, false, "fix");
                        self.reply("📝 noted against my last answer. It goes into the report card and future training notes; it does not change today's answers.").await
                    }
                    Err(e) => self.reply(&format!("❌ {e}")).await,
                };
            }
            "/good" | "/bad" if arg.starts_with("TASK-") && !arg.contains(char::is_whitespace) => {
                // a person's verdict on a headless job: the brain that ran it learns from it (overrides the machine's)
                let good = cmd_l == "/good";
                self.engine_ledger.set_verdict(arg, None, good, "thumb");
                return self.reply(if good { "👍 noted for that job." } else { "👎 noted for that job. The engine that ran it moves down for coding work, and tonight's lesson looks at it." }).await;
            }
            "/good" | "/bad" => {
                let Some(of) = self.calllog.last_turn() else { return self.reply("❌ no answer to rate yet (since the last restart)").await };
                let good = cmd_l == "/good";
                self.engine_ledger.set_verdict(&of, None, good, "thumb");
                return self.reply(if good { "👍 noted." } else { "👎 noted. /wrong <the right answer> tells me what it should have been." }).await;
            }
            "/fairprice" | "/sold" => {
                let Some(k) = crate::kumo::Kumo::from_config(&self.cfg) else {
                    return self.reply("The fair-price check isn't switched on yet (it needs NVIDIA Kumo on this laptop).").await;
                };
                let (area, sqft, price) = match crate::kumo::parse_args(arg) {
                    Ok(x) => x,
                    Err(e) => return self.reply(&format!("❌ {e}")).await,
                };
                if cmd_l == "/sold" {
                    let Some(price) = price else { return self.reply("❌ what price? e.g. /sold gulshan 2500 3.2 crore").await };
                    return match k.sold(&area, sqft, price) {
                        Ok(miss) => {
                            let check = miss.map(|m| format!(" My last estimate for it was {:.0}% off.", m * 100.0)).unwrap_or_default();
                            self.reply(&format!("📌 Added {} for {:.0} sqft in {}. The next fair price learns from it.{check}", crate::kumo::taka(price), sqft, crate::kumo::area_name(&area))).await
                        }
                        Err(e) => self.reply(&format!("❌ {e}")).await,
                    };
                }
                let _ = self.reply("🏷 Working out a fair price, this takes about a minute…").await;
                return match k.estimate(&area, sqft).await {
                    Ok(e) => self.reply(&crate::kumo::reply(&area, sqft, price, &e, k.accuracy())).await,
                    Err(e) => self.reply(&format!("❌ {e}")).await,
                };
            }
            "/engines" => {
                let p = crate::engines::plan_from_config(&self.cfg);
                return self.reply(&crate::engines::engines_report(&p, &self.engine_ledger.today_at(Utc::now()))).await;
            }
            "/remember" => {
                let r = parse_remember_args(arg).and_then(|(name, text)| self.store.remember(name.as_deref(), &[], &text).map(|slug| (slug, text)));
                return match r {
                    Ok((slug, text)) => {
                        self.store.log("remembered", MemOrigin::Owner, &format!("{slug}: {text}"), true);
                        self.share_nudge();
                        self.reply(&format!("🧠 remembered as '{slug}'")).await
                    }
                    Err(e) => self.reply(&format!("❌ {e}")).await,
                };
            }
            "/forget" => {
                let s = match self.store.forget(arg) {
                    Ok(true) => {
                        self.share_nudge();
                        format!("🗑 forgot '{arg}'")
                    }
                    Ok(false) => format!("no fact named '{arg}' (see /memory)"),
                    Err(e) => format!("❌ {e}"),
                };
                return self.reply(&s).await;
            }
            "/syllabus" => {
                let next = self.teacher.get().map_or(0, |t| t.state().syllabus_next);
                let in_use: std::collections::BTreeSet<String> =
                    self.store.list_facts().into_iter().filter_map(|f| f.slug.strip_prefix("lesson-").map(String::from)).collect();
                let mut s = crate::syllabus::get().progress_text(next, &in_use);
                if self.teacher.get().is_none() {
                    s.push_str("\nTeaching starts once Claude Code and the cloud Worker are both set up (see docs/GO_LIVE.md).");
                }
                return self.reply(&s).await;
            }
            "/tidy" => {
                let (sub, rest) = arg.split_once(' ').unwrap_or((arg, ""));
                let s = match sub {
                    "restore" => match self.store.restore(rest) {
                        Ok(()) => {
                            self.share_nudge();
                            format!("♻️ '{}' is back in my memory", rest.trim())
                        }
                        Err(e) => format!("❌ {e}"),
                    },
                    "" => match self.store.tidy_at(Utc::now()) {
                        Ok(r) if r.is_empty() => {
                            let aside = self.store.set_aside_facts();
                            if aside.is_empty() { "🧹 my memory is already tidy".to_string() } else {
                                format!("🧹 my memory is already tidy. Set aside earlier: {}\n/tidy restore <name> brings one back.", aside.iter().take(10).cloned().collect::<Vec<_>>().join(", "))
                            }
                        }
                        Ok(r) => {
                            self.share_nudge();
                            r.message().replacen(" overnight", "", 1)
                        }
                        Err(e) => format!("❌ {e}"),
                    },
                    _ => "Usage: /tidy (merge repeated facts, keep the newer of two that disagree) | /tidy restore <name>".to_string(),
                };
                return self.reply(&s).await;
            }
            "/memory" => {
                let f = self.store.list_facts();
                let s = if f.is_empty() { "no remembered facts yet. /remember [name:] <fact>".to_string() } else {
                    f.iter().take(25).map(|x| format!("{}: {}", x.slug, clip(&x.text, 80))).collect::<Vec<_>>().join("\n")
                };
                return self.reply(&s).await;
            }
            "/skills" | "/skill" => return self.skill_command(arg).await,
            "/ventures" => {
                let v = crate::brain::ventures::get();
                let mut s = v.profile();
                for ven in &v.list {
                    let n = self.store.list_facts().iter().filter(|f| f.tags.contains(&ven.key)).count();
                    s.push_str(&format!("\n{}: {n} note(s). Add one: /venture {} <note>", ven.name, ven.key));
                }
                return self.reply(&s).await;
            }
            "/venture" => {
                let v = crate::brain::ventures::get();
                let (key, note) = arg.split_once(char::is_whitespace).map(|(a, b)| (a, b.trim())).unwrap_or((arg, ""));
                let s = match v.find(key) {
                    None => format!("Which venture? {}.\nUsage: /venture <key> <note>", v.list.iter().map(|x| x.key.as_str()).collect::<Vec<_>>().join(", ")),
                    Some(ven) if note.is_empty() => format!("Usage: /venture {} <a short fact about {}>", ven.key, ven.name),
                    Some(ven) => {
                        let name = format!("{} {}", ven.key, note.split_whitespace().take(5).collect::<Vec<_>>().join(" "));
                        match self.store.remember(Some(&name), &[ven.key.clone(), "venture".into()], note) {
                            Ok(slug) => {
                                self.store.log("remembered", MemOrigin::Owner, &format!("{slug}: {note}"), true);
                                self.share_nudge();
                                format!("🧠 noted for {} as '{slug}'", ven.name)
                            }
                            Err(e) => format!("❌ {e}"),
                        }
                    }
                };
                return self.reply(&s).await;
            }
            "/usage" => return self.reply(&self.usage_report()).await,
            "/meetings" => return self.meetings_command(arg).await,
            "/notes" => return self.reply(crate::meetings::NOTES_USAGE).await,
            "/landlook" => {
                if arg.trim().is_empty() {
                    return self.reply(crate::landlook::USAGE).await;
                }
                // RAJUK areas (Nikunja, Uttara, Purbachal...) first: the owner there is RAJUK's lessee
                if crate::rajuk::is_rajuk(arg) {
                    self.reply("🔎 Looking it up on RAJUK's free owner search. This takes up to a minute.").await;
                    let t = crate::rajuk::run(arg).await;
                    return self.reply(&t).await;
                }
                self.reply("🔎 Looking it up on DLRMS's free search. This takes up to a minute.").await;
                let t = crate::landlook::run(arg).await;
                return self.reply(&t).await;
            }
            "/plotfind" => {
                if arg.trim().is_empty() {
                    return self.reply(crate::plotfind::USAGE).await;
                }
                if crate::rajuk::is_rajuk(arg) {
                    self.reply("🔎 That's a RAJUK area, so I'm checking RAJUK's free owner search first.").await;
                    let t = crate::rajuk::run(arg).await;
                    return self.reply(&t).await;
                }
                if crate::plotfind::missing(&crate::plotfind::parse(arg)).is_empty() {
                    self.reply("🔎 Searching the free DLRMS records around your dag. This takes a few minutes.").await;
                }
                let t = crate::plotfind::run(arg).await;
                return self.reply(&t).await;
            }
            "/recording" => return self.reply(&crate::meetings::recording_text()).await,
            "/approve" => return self.approve(arg).await,
            "/deny" => return self.deny(arg).await,
            "/here" | "/claude" => {
                let pending = self.pending_ask.lock().unwrap().take();
                let Some(orig) = pending else { return self.reply("Nothing pending.").await };
                return if cmd_l == "/claude" { self.do_delegate(&orig).await } else { self.do_self(&orig).await };
            }
            _ => {}
        }
        self.store.log("owner_msg", MemOrigin::Owner, text, false);
        // "Make a carousel on ..." in plain words draws the design, the same as the Make a picture post button
        // (live test 7, 29 Dec 2026: it went to the chat, which wrote a slide outline and no pictures)
        if let Some(args) = crate::skills::visual::plain_request(text) {
            let skill = self.skills.lock().unwrap().skills.iter().find(|s| s.meta.kind == "native:visual").map(|s| s.meta.name.clone());
            if let Some(name) = skill {
                return self.run_skill_and_reply(&name, &format!("make {args}"), false).await;
            }
        }
        let hit = self.skills.lock().unwrap().match_phrase(text).map(|s| s.meta.name.clone());
        if let Some(name) = hit {
            return self.run_skill_and_reply(&name, text, true).await;
        }
        // Free rules first (commands, /code, small talk, obvious code work). Everything else goes straight to the
        // agent, which answers or hands over in the same model call: no separate triage call.
        match triage::rules(text) {
            Some(Route::Delegate(d)) => self.do_delegate(&d).await,
            Some(Route::SelfHandle) => self.do_self(text).await,
            None => self.do_self_or_delegate(text).await,
            Some(Route::Ask) => {
                let target = triage::strip_code_prefix(text).filter(|s| !s.is_empty());
                if text.trim() == "/code" || text.starts_with("/code ") && target.is_none() {
                    return self.reply("Usage: /code <what you want Claude Code to do>").await;
                }
                *self.pending_ask.lock().unwrap() = Some(text.to_string());
                self.reply("🤔 Not sure who should take this. /here = I answer, /claude = send to Claude Code.").await
            }
        }
    }

    /// A forwarded message is someone else's text: chat about it, never delegate or run commands.
    /// Forwarded messages carry someone else's words: refused, never acted on (same rule as the cloud Worker).
    /// Only the fact is logged, never the forwarded content.
    pub async fn handle_forwarded(&self) {
        self.store.log("forwarded_refused", MemOrigin::System, "a forwarded message was refused", false);
        self.reply(crate::telegram::FORWARD_REFUSAL).await;
    }

    async fn do_delegate(&self, directive: &str) {
        match self.delegate(directive).await {
            Ok(id) => {
                let m = self.queued_msg(&id).await;
                self.reply(&m).await
            }
            Err(e) => self.reply(&format!("❌ could not queue: {e}")).await,
        }
    }

    /// The code-enforced rules on a chat answer before the owner sees it: the rate disclaimer always; unchecked
    /// prices and made-up listing details on anything that is not clearly about another venture.
    fn checked_answer(&self, text: &str, ctx: &str, a: &str) -> String {
        if crate::brain::ventures::get().is_other_than_mra(text) {
            return crate::brain::reference::with_rate_disclaimer(a);
        }
        // the turn just answered is already in the history: its own message is passed separately
        let mut earlier = self.agent.owner_turns();
        if earlier.last().is_some_and(|m| m.starts_with(text)) {
            earlier.pop();
        }
        // what the tools returned this turn counts too: a price read from a file or a page is not invented
        let tools = self.agent.turn_tool_text();
        let ctx = if tools.is_empty() { ctx.to_string() } else { format!("{ctx}\n{tools}") };
        crate::brain::figures::check_answer(a, text, &earlier, &ctx)
    }

    /// One model call: the agent answers, or replies with the hand-over marker and the owner's verbatim text
    /// becomes a Claude Code task (never an LLM rewrite).
    async fn do_self_or_delegate(&self, text: &str) {
        let (ctx, notes) = self.owner_context(text).await;
        let (tid, tag) = self.new_turn(text);
        let r = self.with_warmup(|| crate::engines::with_turn(tag.clone(), self.agent.respond_or_delegate(text, &ctx))).await;
        match r {
            Ok(crate::agent::Turn::Delegate) => match self.engine_work(text, &ctx, &tid).await {
                Offload::Answered(a) => {
                    let a = self.checked_answer(text, &ctx, &a);
                    self.agent.settle_handover(&a);
                    self.log_turn(&tid, text, &a, "answered by the engines", notes.as_ref());
                    self.share_turn(text, &a);
                    self.reply(&a).await
                }
                Offload::Failed => {
                    self.log_turn(&tid, text, "", "handed to Claude Code after the engines failed", notes.as_ref());
                    self.reply(ENGINES_FELL_BACK).await;
                    self.do_delegate(text.trim()).await
                }
                Offload::NotTried => {
                    self.log_turn(&tid, text, "", "handed to Claude Code", notes.as_ref());
                    self.do_delegate(text.trim()).await
                }
            },
            Ok(crate::agent::Turn::Answer(a)) if !a.is_empty() => {
                let a = self.checked_answer(text, &ctx, &a);
                self.log_turn(&tid, text, &a, "answered", notes.as_ref());
                self.share_turn(text, &a);
                self.reply(&a).await
            }
            Ok(_) => self.reply("(no answer)").await,
            Err(e) if crate::llm::cold_start_of(&e).is_some() => self.reply(STILL_LOADING).await,
            Err(e) => self.fast_brain_failed(&e).await,
        }
    }

    /// Shared memory: tell the cloud about a facts change, or hand it one finished owner chat exchange.
    /// Only Fast Brain chat with the owner reaches here (never commands, forwarded or fetched text, or skill output).
    fn share_nudge(&self) {
        if let Some(s) = self.shared.get() {
            s.nudge();
        }
    }
    fn share_turn(&self, q: &str, a: &str) {
        if let Some(s) = self.shared.get() {
            s.push_turn(q, a);
        }
    }

    /// Ask the mirror loop to send now (a posts batch was just made).
    pub fn nudge_mirror(&self) {
        if let Some(m) = self.mirror.get() {
            m.wake.notify_one();
        }
    }

    /// What the cloud shows and does while the laptop is off (src/brain/mirror.rs): the replies to the read-only
    /// commands as they are now, redacted, and the posts kit.
    pub async fn mirror_payload(self: &Arc<Self>) -> serde_json::Value {
        let sec = self.cfg.secrets();
        let mut texts = serde_json::Map::new();
        let mut put = |k: &str, v: String| {
            texts.insert(k.to_string(), serde_json::Value::String(redact(&v, &sec).chars().take(3500).collect()));
        };
        let tasks = match load_retry(&*self.bridge).await {
            Ok(d) => {
                let mut v: Vec<_> = d.tasks().collect();
                v.reverse();
                let lines: Vec<String> = v.iter().take(8).map(|t| format!("{} {} – {}", t.id, t.status.as_str(), clip(&t.directive.replace('\n', " "), 50))).collect();
                if lines.is_empty() { "no tasks".into() } else { lines.join("\n") }
            }
            Err(e) => format!("could not read memory: {e}"),
        };
        put("/tasks", tasks);
        let jobs = self.scheduler.list();
        put("/jobs", if jobs.is_empty() { "no jobs".to_string() } else { jobs.iter().map(|j| format!("{} {:?} {} {}", j.id, j.kind, j.schedule.clone().unwrap_or_default(), clip(&j.message, 60))).collect::<Vec<_>>().join("\n") });
        let next = self.teacher.get().map_or(0, |t| t.state().syllabus_next);
        let in_use: std::collections::BTreeSet<String> = self.store.list_facts().into_iter().filter_map(|f| f.slug.strip_prefix("lesson-").map(String::from)).collect();
        put("/syllabus", crate::syllabus::get().progress_text(next, &in_use));
        put("/usage", self.usage_report());
        put("/skills", self.skill_list_text());
        put("/meetings", crate::meetings::meetings_list_text(&self.cfg.meetings));
        put("/recording", crate::meetings::recording_text());
        put("/notes", crate::meetings::NOTES_USAGE.to_string());
        serde_json::json!({ "at": Utc::now().timestamp_millis(), "texts": texts, "posts": self.posts_kit() })
    }

    /// The owner gets one plain sentence; the raw error (with the provider's reply in it) goes to the log.
    async fn fast_brain_failed(&self, e: &anyhow::Error) {
        eprintln!("fast brain: {}", redact(&format!("{e:#}"), &self.cfg.secrets()));
        self.reply(&format!("⚠️ {}\nTry /code to use Claude instead.", crate::llm::plain_error(e))).await
    }

    /// Engines before Claude Code (docs/AUTONOMY.md section 7). A request the Fast Brain handed over, that does not
    /// change code or files, is first done by the engine worker (the same agent loop, tools and approvals) and
    /// checked by a second engine with another model. A FAIL gets one retry on the next engine with the reason.
    async fn engine_work(&self, text: &str, ctx: &str, turn: &str) -> Offload {
        let Some(router) = self.router.get().cloned() else { return Offload::NotTried };
        if crate::triage::is_code_change(text) {
            return Offload::NotTried;
        }
        let kind = crate::engines::kind_of(text, false);
        let mut exclude: Vec<String> = Vec::new();
        let mut note: Option<String> = None;
        for _attempt in 0..2 {
            let tag = crate::engines::TurnTag { exclude: exclude.clone(), ..crate::engines::TurnTag::new(kind, turn) };
            let r = self.with_warmup(|| crate::engines::with_turn(tag.clone(), self.agent.work(text, ctx, note.as_deref()))).await;
            let answer = match r {
                Ok(a) if !a.trim().is_empty() => a,
                Ok(_) => return Offload::Failed,
                Err(e) => {
                    eprintln!("engine worker: {}", redact(&format!("{e:#}"), &self.cfg.secrets()));
                    return Offload::Failed;
                }
            };
            // a /stop while it worked: say so, never hand the job on
            if self.agent.is_stopped() {
                return Offload::Answered(answer);
            }
            let Some(by) = tag.answered_by() else { return Offload::Answered(answer) };
            match router.verify(text, &answer, &by, turn).await {
                // no checker could answer: an unchecked answer beats spending Claude Code on a checker outage
                crate::engines::Check::Pass | crate::engines::Check::Unchecked => return Offload::Answered(answer),
                crate::engines::Check::Fail(why) => {
                    eprintln!("engine worker: {by}'s answer failed the check: {why}");
                    exclude.push(by);
                    note = Some(why);
                }
            }
        }
        Offload::Failed
    }

    async fn do_self(&self, text: &str) {
        let (ctx, notes) = self.owner_context(text).await;
        let (tid, tag) = self.new_turn(text);
        let r = self.with_warmup(|| crate::engines::with_turn(tag.clone(), self.agent.respond(text, &ctx))).await;
        match r {
            Ok(a) if !a.is_empty() => {
                let a = self.checked_answer(text, &ctx, &a);
                self.log_turn(&tid, text, &a, "answered", notes.as_ref());
                self.share_turn(text, &a);
                self.reply(&a).await
            }
            Ok(_) => self.reply("(no answer)").await,
            Err(e) if crate::llm::cold_start_of(&e).is_some() => self.reply(STILL_LOADING).await,
            Err(e) => self.fast_brain_failed(&e).await,
        }
    }

    /// Cold start (503 + Retry-After): tell the owner, wait Retry-After seconds (capped), try exactly once more.
    /// A second cold start goes back to the caller, which says "still loading".
    async fn with_warmup<T, F, Fut>(&self, f: F) -> Result<T>
    where
        F: Fn() -> Fut,
        Fut: std::future::Future<Output = Result<T>>,
    {
        match f().await {
            Err(e) => match crate::llm::cold_start_of(&e) {
                Some(secs) => {
                    self.reply(WARMING_UP).await;
                    tokio::time::sleep(std::time::Duration::from_secs(secs.min(MAX_WARMUP_WAIT_SECS))).await;
                    f().await
                }
                None => Err(e),
            },
            ok => ok,
        }
    }

    // ---------- memory-file events ----------

    /// Idempotent: safe to call on every wake-up, poll tick and own-write echo.
    pub async fn process(self: &Arc<Self>) -> Result<()> {
        let doc = load_retry(&*self.bridge).await?;
        // Half-written blocks (no Result yet) in a file modified moments ago: skip this pass;
        // the next wake-up / poll / 60s tick will see the finished write.
        let fresh = std::fs::metadata(&self.cfg.memory_path)
            .and_then(|m| m.modified())
            .ok()
            .and_then(|t| t.elapsed().ok())
            .is_some_and(|e| e < std::time::Duration::from_secs(2));
        if fresh && doc.tasks().any(|t| t.missing_result) {
            // The watcher already consumed this wake-up: look again once the write has settled.
            let n = self.rearm.clone();
            tokio::spawn(async move {
                tokio::time::sleep(std::time::Duration::from_millis(2100)).await;
                n.notify_one();
            });
            return Ok(());
        }
        let actions = {
            let mut st = self.state.lock().unwrap();
            dispatch::baseline(&doc, &mut st);
            dispatch::dispatch(&doc, &mut st, self.cfg.headless, Duration::minutes(self.cfg.passive_stale_minutes), Utc::now())
        };
        for a in actions {
            match a {
                Action::HoldForApproval { id, fp, approvable, text, key } => {
                    if approvable {
                        self.state.lock().unwrap().awaiting_approval.insert(id.clone(), fp);
                    }
                    if self.notifier.send(&redact(&text, &self.cfg.secrets())).await.is_err() {
                        let mut st = self.state.lock().unwrap();
                        st.awaiting_approval.remove(&id);
                        st.unclaim(&key);
                    }
                }
                Action::RejectTask { id, reason, key } => {
                    let _ = self.finish(&id, Status::Failed, &reason).await;
                    self.state.lock().unwrap().unclaim(&key);
                    self.state.lock().unwrap().handled.insert(key);
                }
                Action::Warn { text, key } => {
                    if self.notifier.send(&redact(&text, &self.cfg.secrets())).await.is_err() {
                        self.state.lock().unwrap().unclaim(&key);
                    }
                }
                Action::SpawnClaude { id, key } => {
                    if self.agent.is_stopped() {
                        self.unclaim(&key); // stays PENDING_CLAUDE until /resume
                        continue;
                    }
                    if let HeavyDecision::Defer(why) = self.ledger.decide_heavy(&self.limits()) {
                        self.unclaim(&key); // stays PENDING_CLAUDE; re-checked on every pass
                        self.tell_deferred(&id, &why).await;
                        continue;
                    }
                    let allowed = self.state.lock().unwrap().allow_spawn(Utc::now().timestamp(), self.cfg.max_spawns_per_hour);
                    if !allowed {
                        let _ = self.finish(&id, Status::Failed, "headless spawn rate limit reached (MAX_SPAWNS_PER_HOUR); re-send later").await;
                        continue;
                    }
                    let me = self.clone();
                    tokio::spawn(async move {
                        if let Err(e) = me.executor.run_claude(&id).await {
                            eprintln!("run_claude {id}: {e}");
                            me.unclaim(&key);
                        }
                    });
                }
                Action::RunDaemonTask { id, key } => {
                    if let Err(e) = self.run_daemon_task(&id).await {
                        eprintln!("daemon task {id}: {e}");
                        self.unclaim(&key);
                    }
                }
                Action::Notify { id, text, key } => {
                    if self.notifier.send(&redact(&text, &self.cfg.secrets())).await.is_err() {
                        self.unclaim(&key);
                    } else {
                        self.store.log("task_notified", MemOrigin::System, &id, true); // id only: result text is not attacker-free
                    }
                }
                Action::StalePing { text, key, .. } => {
                    if self.notifier.send(&redact(&text, &self.cfg.secrets())).await.is_err() {
                        self.unclaim(&key); // retried on the next poll tick
                    }
                }
            }
        }
        // Saved only after the actions ran: a crash mid-send re-sends on boot (at-least-once).
        self.state.lock().unwrap().save().ok();
        Ok(())
    }

    fn limits(&self) -> Limits {
        Limits { heavy_tokens: self.cfg.heavy_daily_token_budget, heavy_usd: self.cfg.heavy_daily_usd_budget }
    }

    /// Tell the owner once per local day that the heavy budget is holding work back.
    async fn tell_deferred(&self, id: &str, why: &str) {
        let today = self.store.local_date(Utc::now());
        {
            let mut g = self.deferred_notice.lock().unwrap();
            if *g == Some(today) {
                return;
            }
            *g = Some(today);
        }
        self.store.log("deferred", MemOrigin::System, &format!("{id}: {why}"), true);
        self.reply(&format!("⏳ {id} is waiting: {why}. It will start automatically after the budget resets (local midnight). See /usage.")).await;
    }

    fn unclaim(&self, key: &str) {
        let mut s = self.state.lock().unwrap();
        s.unclaim(key);
        s.save().ok();
    }

    async fn finish(&self, id: &str, to: Status, result: &str) -> Result<()> {
        let result = clip(&redact(result, &self.cfg.secrets()), 1500);
        update_retry(&*self.bridge, &mut |d| {
            if d.get(id).is_some_and(|t| t.status.can_transition_to(to)) {
                d.transition(id, to, Author::ZeroclawDaemon, Some(&result))?;
            }
            Ok(())
        })
        .await?;
        Ok(())
    }

    /// PENDING_DAEMON: the closed action set. Anything else waits for /approve.
    pub async fn run_daemon_task(&self, id: &str) -> Result<()> {
        let doc = load_retry(&*self.bridge).await?;
        let t = doc.get(id).cloned().ok_or_else(|| anyhow!("task {id} not found"))?;
        if t.status != Status::PendingDaemon {
            return Ok(());
        }
        let args = t.args.clone().unwrap_or_default();
        let split = |a: &str| -> Result<(String, String)> {
            let (l, r) = a.split_once('|').ok_or_else(|| anyhow!("Args must be '<x> | <message>'"))?;
            Ok((l.trim().to_string(), r.trim().to_string()))
        };
        let now = Utc::now();
        let outcome: Result<Option<String>> = match t.action.as_deref().map(str::trim) {
            Some("notify") => {
                let msg = if args.trim().is_empty() { t.directive.clone() } else { args.clone() };
                self.reply(&format!("🔔 {}", clip(&msg, 1000))).await;
                Ok(Some("notification sent".into()))
            }
            Some("schedule") => split(&args).and_then(|(spec, msg)| {
                // Claude-originated schedules may not machine-gun the owner's phone.
                if crate::scheduler::min_gap(&spec, self.cfg.tz_offset_minutes, now)? < Duration::minutes(5) {
                    return Err(anyhow!("schedules requested via PENDING_DAEMON must be at least 5 minutes apart"));
                }
                self.scheduler.add(JobKind::Reminder, Some(&spec), &msg, None, now).map(|j| Some(format!("scheduled {j} ({spec})")))
            }),
            Some("watch_file") => split(&args).and_then(|(path, msg)| {
                self.scheduler.add(JobKind::WatchFile, None, &msg, Some(&path), now).map(|j| Some(format!("watching {path} as {j}")))
            }),
            Some("watch_cmd_exit") => split(&args).and_then(|(pid, msg)| {
                self.scheduler.add(JobKind::WatchCmdExit, None, &msg, Some(&pid), now).map(|j| Some(format!("watching pid {pid} as {j}")))
            }),
            _ => Ok(None), // outside the closed set
        };
        match outcome {
            Ok(Some(r)) => self.finish(id, Status::Completed, &r).await,
            Ok(None) => {
                let (text, approvable) = dispatch::review_text(&t, "Claude asked the daemon for something outside its closed action set");
                if approvable {
                    let mut s = self.state.lock().unwrap();
                    s.awaiting_approval.insert(id.to_string(), dispatch::task_fp(&t));
                    s.save().ok();
                }
                self.reply(&text).await;
                Ok(())
            }
            Err(e) => self.finish(id, Status::Failed, &format!("action failed: {e}")).await,
        }
    }

    async fn take_awaiting(&self, id: &str) -> bool {
        let mut s = self.state.lock().unwrap();
        let had = s.awaiting_approval.remove(id).is_some();
        s.save().ok();
        had
    }

    pub async fn approve(self: &Arc<Self>, id: &str) {
        if crate::broker::is_cap_id(id) {
            let shown = self.agent.broker().summary(id).unwrap_or_default();
            self.store.log("approved", MemOrigin::Owner, &format!("{id}: {shown}"), true);
            return match self.agent.run_approved(id).await {
                Ok(out) => self.reply(&format!("✅ ran {id} ({})\n{}", clip(&shown, 120), clip(&out, 800))).await,
                Err(e) => self.reply(&format!("❌ {id}: {}", clip(&e, 300))).await,
            };
        }
        let Some(shown_fp) = self.state.lock().unwrap().awaiting_approval.get(id).cloned() else {
            return self.reply(&format!("{id} is not awaiting approval.")).await;
        };
        let task = load_retry(&*self.bridge).await.ok().and_then(|d| d.get(id).cloned());
        let Some(task) = task else { return self.reply("task not found").await };
        // Approval is bound to exactly what the owner was shown. If the block changed since, re-ask.
        if dispatch::task_fp(&task) != shown_fp {
            {
                let mut s = self.state.lock().unwrap();
                s.awaiting_approval.remove(id);
                s.unclaim_task_gates(id);
                s.save().ok();
            }
            self.reply(&format!("⚠️ {id} changed since I showed it to you. Nothing was run; it will be shown again for approval.")).await;
            if let Err(e) = self.process().await {
                eprintln!("process after changed block: {e}");
            }
            return;
        }
        self.take_awaiting(id).await;
        // A foreign PENDING_CLAUDE block: the owner vouches for exactly this content.
        if task.status == Status::PendingClaude {
            {
                let mut s = self.state.lock().unwrap();
                s.created.insert(id.to_string(), shown_fp);
                s.save().ok();
            }
            self.reply(&format!("✅ approved {id}")).await;
            if let Err(e) = self.process().await {
                eprintln!("process after approve: {e}");
            }
            return;
        }
        let directive = task.directive.clone(); // from the snapshot whose fingerprint was just verified
        let ctx = self.context_for(&directive);
        let (st, text) = match self.agent.respond_once(&directive, &ctx).await {
            Ok(a) => (Status::Completed, a),
            Err(e) => {
                eprintln!("fast brain: {}", redact(&format!("{e:#}"), &self.cfg.secrets()));
                (Status::Failed, format!("Fast Brain failed: {}", crate::llm::plain_error(&e)))
            }
        };
        if let Err(e) = self.finish(id, st, &text).await {
            eprintln!("finish {id}: {e}");
        }
        self.reply(&format!("{} {id}: {}", if st == Status::Completed { "✅" } else { "❌" }, clip(&text, 800))).await;
    }

    pub async fn deny(&self, id: &str) {
        if crate::broker::is_cap_id(id) {
            self.store.log("denied", MemOrigin::Owner, id, true);
            let msg = if self.agent.broker().deny(id) { format!("🚫 denied {id}") } else { format!("{id} is not awaiting approval.") };
            return self.reply(&msg).await;
        }
        if !self.take_awaiting(id).await {
            return self.reply(&format!("{id} is not awaiting approval.")).await;
        }
        let _ = self.finish(id, Status::Failed, "denied by owner").await; // FAILED also covers PENDING_CLAUDE
        self.reply(&format!("🚫 denied {id}")).await;
    }

    pub fn usage_report(&self) -> String {
        let t = self.ledger.today();
        let st = self.store.stats_at(Utc::now());
        let budget = match self.cfg.heavy_daily_token_budget {
            0 => "unlimited".to_string(),
            b => format!("{b} tokens, {}% used", (t.heavy_tokens * 100 / b).min(999)),
        };
        let usd = self.cfg.heavy_daily_usd_budget.map(|u| format!(", ${u:.2} spend limit")).unwrap_or_default();
        format!(
            "📊 Today\nFast brain: ~{} tokens (estimated) over {} calls, $0\nHeavy brain: {} tokens, ${:.2} over {} runs (budget: {budget}{usd})\n\n🧠 Memory\n{} facts · {} daily + {} weekly summaries · {} events today · {} days archived",
            t.fast_tokens, t.fast_calls, t.heavy_tokens, t.heavy_usd, t.heavy_runs, st.facts, st.daily, st.weekly, st.today_events, st.archived_days
        )
    }

    /// Compact past days/weeks into summaries (idempotent; no LLM involved).
    pub fn maintain(&self) {
        match self.store.maintenance_at(Utc::now()) {
            Ok((d, w)) if d + w > 0 => eprintln!("memory maintenance: compacted {d} day(s), {w} week(s)"),
            Ok(_) => {}
            Err(e) => eprintln!("memory maintenance failed: {e}"),
        }
    }

    fn stop_flag(&self) -> std::path::PathBuf {
        self.cfg.data_dir.join("stopped")
    }

    /// Restore a /stop that was in force before a restart.
    pub fn load_stop(&self) {
        if self.stop_flag().exists() {
            self.agent.stop();
        }
    }

    /// /stop: code, not a model call. Ends the chat turn and the Claude Code run in progress at their next step,
    /// and pauses reminders, watches, skills, teaching and the tidy until /resume (also across restarts).
    pub async fn stop_all(self: &Arc<Self>) {
        self.agent.stop();
        let _ = std::fs::write(self.stop_flag(), Utc::now().to_rfc3339());
        let claude = self.executor.stop_running();
        self.store.log("stopped", MemOrigin::Owner, "owner sent /stop", true);
        self.reply(&format!(
            "⏹ Stopped everything{}. Reminders, page watches, skills and teaching are paused, and nothing new starts.\n/resume to carry on.",
            if claude { ", including the Claude Code job that was running" } else { "" }
        ))
        .await;
    }

    async fn resume_all(&self) {
        let was = self.agent.is_stopped();
        self.agent.resume();
        let _ = std::fs::remove_file(self.stop_flag());
        self.rearm.notify_one();
        self.reply(if was { "▶️ Back on. Reminders and watches that came due while I was stopped will run once now." } else { "I wasn't stopped." }).await;
    }

    /// Merge repeated facts and settle contradictions (newer wins). Tells the owner only when something changed.
    pub fn nightly_tidy(self: &Arc<Self>) {
        if self.agent.is_stopped() {
            return; // /stop pauses schedules, watches, teaching and the tidy until /resume
        }
        let d = self.clone();
        tokio::spawn(async move {
            match d.store.tidy_at(Utc::now()) {
                Ok(r) if !r.is_empty() => {
                    d.share_nudge();
                    d.reply(&r.message()).await;
                }
                Ok(_) => {}
                Err(e) => eprintln!("memory tidy failed: {e}"),
            }
        });
    }

    /// Deliver due jobs.
    /// Every 15 s: start today's teaching run when it is due.
    pub fn tick_teach(self: &Arc<Self>) {
        if self.agent.is_stopped() {
            return; // /stop pauses schedules, watches, teaching and the tidy until /resume
        }
        if let Some(t) = self.teacher.get() {
            if t.take_due(Utc::now()) {
                self.teach(false);
            }
        }
    }

    /// Claude Code teaches the bot now, in the background; the owner hears the outcome (or why not).
    pub fn teach(self: &Arc<Self>, manual: bool) {
        let d = self.clone();
        tokio::spawn(async move {
            let Some(t) = d.teacher.get().cloned() else {
                if manual {
                    d.reply("🎓 Claude Code teaching is off on this laptop (it needs headless Claude Code and the cloud Worker; TEACH_AT sets the time).").await;
                }
                return;
            };
            match t.run(manual, &d.limits()).await {
                Ok(Some(m)) => d.reply(&m).await,
                Ok(None) => {}
                Err(e) => {
                    eprintln!("teach: {}", redact(&e.to_string(), &d.cfg.secrets()));
                    if manual {
                        d.reply(&format!("🎓 Claude Code couldn't teach this time: {e}. Nothing changed; it tries again at the next run.")).await;
                    }
                }
            }
        });
    }

    /// Every 15 s: check the web watches that are due, in the background. No model is called; the owner hears
    /// only when a page's text changed (or once, when a page keeps failing).
    pub fn tick_watches(self: &Arc<Self>) {
        if self.agent.is_stopped() {
            return; // /stop pauses schedules, watches, teaching and the tidy until /resume
        }
        use std::sync::atomic::Ordering;
        let due = self.scheduler.due_watches(Utc::now());
        if due.is_empty() || self.watching.swap(true, Ordering::SeqCst) {
            return;
        }
        let d = self.clone();
        tokio::spawn(async move {
            for j in due {
                let url = j.target.clone().unwrap_or_default();
                match fetch_page(&url).await {
                    Ok(text) => match d.scheduler.record_watch(&j.id, Utc::now(), &text) {
                        Ok(Some(change)) => {
                            d.reply(&format!("👀 {} changed ({}, {}):\n{change}\n\n/cancel {} to stop watching.", url, j.message, j.id, j.id)).await
                        }
                        Ok(None) => {}
                        Err(e) => eprintln!("watch {}: {e}", j.id),
                    },
                    Err(e) => {
                        eprintln!("watch {} ({url}): {e}", j.id);
                        if d.scheduler.watch_failed(&j.id, Utc::now()).unwrap_or(false) {
                            d.reply(&format!("👀 I couldn't read {url} three times in a row ({e}). I'll keep trying; /cancel {} to stop.", j.id)).await;
                        }
                    }
                }
            }
            d.watching.store(false, Ordering::SeqCst);
        });
    }

    pub async fn tick_scheduler(&self) {
        if self.agent.is_stopped() {
            return; // /stop pauses schedules, watches, teaching and the tidy until /resume
        }
        match self.scheduler.tick(Utc::now()) {
            Ok(fired) => {
                for (_, msg) in fired {
                    self.reply(&msg).await;
                }
            }
            Err(e) => eprintln!("scheduler: {e}"),
        }
    }

    /// Archive old finished tasks, but never one whose notification is still owed.
    pub fn archive(&self) -> Result<usize> {
        let state = self.state.clone();
        let ids = self.bridge.archive(self.cfg.archive_after_days, &move |t| {
            let st = state.lock().unwrap();
            !dispatch::would_notify(t, &st.created) || st.handled.contains(&dispatch::key(t, "notify"))
        })?;
        let mut st = self.state.lock().unwrap();
        st.prune(&ids);
        st.save().ok();
        Ok(ids.len())
    }

    pub async fn boot(self: &Arc<Self>) -> Result<()> {
        self.load_stop();
        if let Ok(doc) = load_retry(&*self.bridge).await {
            let mut st = self.state.lock().unwrap();
            st.release_stale(&doc);
        }
        for id in self.executor.recover().await? {
            self.reply(&format!("⚠️ {id} was interrupted by a daemon restart and marked FAILED.")).await;
        }
        self.maintain();
        let n = self.archive().unwrap_or(0);
        if n > 0 {
            eprintln!("archived {n} old tasks");
        }
        self.process().await
    }
}

/// Fetch a public web page for a watch: GET only, 20 s, at most 1 MB, redirects only to other public addresses.
pub async fn fetch_page(url: &str) -> Result<String> {
    crate::scheduler::check_watch_url(url)?;
    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(20))
        .user_agent("Mozilla/5.0 (zerobrain page watch)")
        .redirect(reqwest::redirect::Policy::custom(|a| {
            if a.previous().len() >= 4 || crate::scheduler::check_watch_url(a.url().as_str()).is_err() {
                a.stop()
            } else {
                a.follow()
            }
        }))
        .build()?;
    let mut resp = client.get(url.trim()).send().await.map_err(|e| anyhow::anyhow!("{}", e.without_url()))?;
    if !resp.status().is_success() {
        anyhow::bail!("the site answered {}", resp.status());
    }
    let mut body: Vec<u8> = Vec::new();
    while let Some(chunk) = resp.chunk().await.map_err(|e| anyhow::anyhow!("{}", e.without_url()))? {
        body.extend_from_slice(&chunk);
        if body.len() > 1_000_000 {
            break;
        }
    }
    Ok(crate::scheduler::page_text(&String::from_utf8_lossy(&body)))
}
