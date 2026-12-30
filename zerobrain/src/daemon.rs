//! Wiring: owner messages in, memory-file events in, actions out.

use crate::agent::Agent;
use crate::brain::context::{assemble_at, Budgets};
use crate::brain::store::{MemoryStore, Origin as MemOrigin};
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
    /// The runs log (src/runs.rs): started/done rows on disk, the retry count across restarts.
    pub runs: crate::runs::RunsLog,
    /// Claude Code tasks queued from the owner's own message. Every other task counts as scheduled: it waits
    /// when the day's Claude budget could run out (his own start with a warning).
    pub owner_tasks: Mutex<std::collections::HashSet<String>>,
    /// Wakes the loop that tells the cloud about /stop and /resume (src/cloud.rs).
    pub cloud_wake: Arc<tokio::sync::Notify>,
    /// Scheduled runs live in this process (a started row without one of these is a crashed run).
    pub live_runs: Mutex<std::collections::HashSet<String>>,
    /// The last written-posts run's checked posts (date, [{platform, topic, text}]) for the cloud's approve pack.
    /// When the laptop's health figures last went to the cloud (unix s).
    pub health_last: std::sync::atomic::AtomicI64,
    pub last_posts: Mutex<Option<(chrono::NaiveDate, Vec<serde_json::Value>)>>,
    /// A Lead Desk land-check pass is running.
    pub land_busy: Arc<std::sync::atomic::AtomicBool>,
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
    /// A venture button asked "What should I note for ...?": (venture key, when). His next plain message is the note.
    pub pending_note: Mutex<Option<(String, chrono::DateTime<Utc>)>>,
}

tokio::task_local! {
    /// Set while the owner's own message is handled: tasks queued inside it are his, not scheduled.
    static OWNER_TURN: bool;
}

pub const WARMING_UP: &str = "⏳ warming up…";
pub const STILL_LOADING: &str = "still loading, try again shortly";
/// Never wait longer than this for one cold start, whatever Retry-After says.
pub const MAX_WARMUP_WAIT_SECS: u64 = 120;

const HELP: &str ="Fast Brain commands:\n/remember [name:] <fact> | /forget <name> | /memory\n/tidy – merge repeated facts (also nightly); /tidy restore <name>\n/stop – stop everything now; /resume\n/syllabus – what every model is being taught, unit by unit\n/ventures – what I know about your four ventures | /venture <key> <note>\n/wrong <right answer> – correct my last answer\n/usage – tokens, budget, memory\n/engines – each free engine today: calls, tokens, failures, right and wrong\n/skills – list skills; /skill <name> [args]\n/notes – send a recording with the caption notes: summary, decisions, action items\n/meetings – recent meeting notes (recordings from the laptop recorder are picked up by themselves)\n/recording – the line to tell people you are recording, in English and Bangla\n/site <area or pin> – water, land cover and building change from free satellite data | /fill <area or pin> – filled, cleared or being built\n/code <task> – send to Claude Code\n/status – machine + queue\n/tasks – recent tasks\n/jobs – schedules\n/cancel <job-id>\n/approve <task-id> | /deny <task-id>\n/here | /claude – resolve an \"unsure\" message\nAnything else: chat, or I'll route it.";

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
        let runs = crate::runs::RunsLog::new(&cfg.data_dir);
        crate::browserlock::configure(cfg.browser_lock.clone());
        Arc::new(Daemon { cfg, bridge, llm, agent, notifier, scheduler, state, executor, store, ledger, skills: Mutex::new(skills), skill_state: Mutex::new(skill_state), skill_running: Default::default(), skill_tasks: Default::default(), runs, owner_tasks: Default::default(), cloud_wake: Arc::new(tokio::sync::Notify::new()), land_busy: Default::default(), last_posts: Mutex::new(None), health_last: Default::default(), live_runs: Default::default(), deferred_notice: Mutex::new(None), pending_ask: Mutex::new(None), rearm: Arc::new(tokio::sync::Notify::new()), retriever: Default::default(), shared: Default::default(), mirror: Default::default(), teacher: Default::default(), indexing: Default::default(), calllog, engine_ledger, router: Default::default(), watching: Default::default(), meetings: Default::default(), pending_note: Mutex::new(None) })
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
        // MRA's real estate fact notes (kb/*.md plus what NotebookLM answered here), only the parts that fit
        let kb = crate::kb::block(query, &crate::kb::learned(&self.cfg.data_dir));
        if !kb.is_empty() {
            text.push_str("\n\n");
            text.push_str(&kb);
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
        if OWNER_TURN.try_with(|o| *o).unwrap_or(false) {
            self.owner_tasks.lock().unwrap().insert(new_id.clone());
        }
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

    async fn queued_msg(&self, _id: &str) -> String {
        if self.cfg.headless {
            "📝 I've queued this for Claude Code. I'll tell you when it's done.".to_string()
        } else {
            "📝 I've queued this for Claude Code. It starts when you open Claude Code on the laptop.".to_string()
        }
    }

    /// Entry point for an already-authenticated owner message.
    pub async fn handle_text(self: &Arc<Self>, text: &str) {
        OWNER_TURN.scope(true, self.handle_owner_text(text)).await
    }

    async fn handle_owner_text(self: &Arc<Self>, text: &str) {
        let text = text.trim();
        if text.is_empty() {
            return;
        }
        let (cmd, arg) = match text.split_once(char::is_whitespace) {
            Some((c, a)) => (c, a.trim()),
            None => (text, ""),
        };
        let cmd_l = cmd.split('@').next().unwrap_or(cmd).to_lowercase();
        // the answer to a venture button's "What should I note for ...?"
        if self.take_pending_note(text).await {
            return;
        }
        if self.agent.is_stopped()
            && !matches!(cmd_l.as_str(), "/resume" | "/stop" | "/status" | "/help" | "/start" | "/memory" | "/usage" | "/engines" | "/tasks" | "/jobs" | "/cancel" | "/deny" | "/forget" | "/remember" | "/syllabus")
        {
            return self.send_out(&crate::menu::Out { text: "⏹ I'm stopped, so I won't act on that. Tap Start again to carry on.".into(), keyboard: crate::menu::keyboard(vec![vec![("▶️ Start again".into(), "/resume".into())]]) }).await;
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
                let s = self.tasks_out().await;
                return self.reply(&s).await;
            }
            "/jobs" => return self.send_out(&self.routines_out(false)).await,
            "/cancel" => {
                let s = match self.scheduler.remove(arg) { Ok(true) => "✖ Stopped. That reminder won't come again.".to_string(), Ok(false) => "That reminder is already gone.".to_string(), Err(e) => format!("❌ {e}") };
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
            "/remember" => return self.remember_command(arg).await,
            "/forget" => return self.forget_command(arg).await,
            "/syllabus" => {
                let next = self.teacher.get().map_or(0, |t| t.state().syllabus_next);
                let in_use: std::collections::BTreeSet<String> =
                    self.store.list_facts().into_iter().filter_map(|f| f.slug.strip_prefix("lesson-").map(String::from)).collect();
                let mut s = crate::syllabus::get().progress_text(next, &in_use);
                if self.teacher.get().is_none() {
                    s.push_str("\nTeaching isn't switched on on this laptop yet.");
                }
                return self.reply(&s).await;
            }
            "/tidy" => return self.tidy_command(arg).await,
            "/memory" => return self.send_out(&self.memory_out(arg)).await,
            "/skills" | "/skill" => return self.skill_command(arg).await,
            "/ventures" => return self.send_out(&crate::menu::ventures(crate::brain::ventures::get(), &self.store.list_facts())).await,
            "/venture" => return self.venture_command(arg).await,
            "/usage" => return self.reply(&self.usage_report()).await,
            "/meetings" => return self.meetings_command(arg).await,
            "/notes" => return self.reply(crate::meetings::notes_text(&self.cfg.meetings)).await,
            "/landlook" => {
                if arg.trim().is_empty() {
                    return self.send_out(&crate::menu::Out { text: "Tap below, then send the place, the mouza and a khatian or dag number.".into(), keyboard: crate::menu::keyboard(vec![vec![("📜 Look up a khatian".into(), "p:landlook".into())]]) }).await;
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
                    return self.send_out(&crate::menu::Out { text: "Tap below, then send what you know about the plot in one message. I ask for anything missing.".into(), keyboard: crate::menu::keyboard(vec![vec![("🔎 Find a plot".into(), "p:plotfind".into())]]) }).await;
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
            "/site" | "/fill" => {
                // the satellite helpers: outside programs (SITE_CMD / FILL_CMD), 0 model tokens; unset = nothing starts
                let (w, cmd) = if cmd_l == "/site" { (crate::satellite::Which::Site, self.cfg.manager.site_cmd.clone()) } else { (crate::satellite::Which::Fill, self.cfg.manager.fill_cmd.clone()) };
                if cmd.is_some() && !arg.trim().is_empty() {
                    self.reply("🛰 Checking the free satellite and map data. This takes a few minutes.").await;
                }
                let a = crate::satellite::run(w, cmd.as_deref(), arg).await;
                if let Some(img) = &a.image {
                    let _ = self.notifier.send_photos(std::slice::from_ref(img)).await;
                }
                return self.reply(&a.text).await;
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
        // "post the video on all channels" (30 Dec 2026): the laptop never has the video; the cloud's post buttons
        // do. A fixed answer, before any Claude task or model call, and never "nothing is connected".
        if triage::post_reply_on() && triage::is_media_post_ask(text) {
            return self.reply(triage::POST_FROM_CLOUD).await;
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
                    return self.send_out(&crate::menu::Out { text: "What should Claude Code do? Tap below and reply.".into(), keyboard: crate::menu::keyboard(vec![vec![("💻 Ask Claude Code".into(), "p:code".into())]]) }).await;
                }
                *self.pending_ask.lock().unwrap() = Some(text.to_string());
                self.send_out(&crate::menu::Out { text: "🤔 Not sure who should take this. Tap one.".into(), keyboard: crate::menu::keyboard(vec![vec![("I answer it".into(), "/here".into()), ("💻 Send to Claude Code".into(), "/claude".into())]]) }).await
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
    pub fn share_nudge_pub(&self) {
        self.share_nudge()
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
        put("/tasks", self.tasks_out().await);
        put("/jobs", self.routines_text(false));
        let next = self.teacher.get().map_or(0, |t| t.state().syllabus_next);
        let in_use: std::collections::BTreeSet<String> = self.store.list_facts().into_iter().filter_map(|f| f.slug.strip_prefix("lesson-").map(String::from)).collect();
        put("/syllabus", crate::syllabus::get().progress_text(next, &in_use));
        put("/usage", self.usage_report());
        put("/skills", self.routines_text(true));
        put("/meetings", crate::meetings::meetings_list_text(&self.cfg.meetings));
        put("/recording", crate::meetings::recording_text());
        put("/notes", crate::meetings::notes_text(&self.cfg.meetings).to_string());
        // which laptop features work now, so the cloud can hide buttons that would only say "not set up"
        let features = serde_json::json!({ "meetings": crate::meetings::backend(&self.cfg.meetings) != crate::meetings::Backend::None });
        // the fact notes learned from NotebookLM answers, so the cloud answers from them too (edge/src/kb.ts)
        let kb = crate::kb::learned(&self.cfg.data_dir);
        serde_json::json!({ "at": Utc::now().timestamp_millis(), "texts": texts, "posts": self.posts_kit(), "features": features, "kb": kb })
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
                    // runs still in progress count against the budget too; a scheduled job waits, his own starts with a warning
                    let scheduled = !self.owner_tasks.lock().unwrap().contains(&id);
                    match self.ledger.decide_heavy_planned(&self.limits(), self.cfg.manager.heavy_reserve_tokens, scheduled) {
                        HeavyDecision::Defer(why) => {
                            self.unclaim(&key); // stays PENDING_CLAUDE; re-checked on every pass
                            self.tell_deferred(&id, &why).await;
                            continue;
                        }
                        HeavyDecision::Warn(why) => self.reply(&format!("⚠️ Heads up: {id} is starting because you asked, but {why}.")).await,
                        HeavyDecision::Run => {}
                    }
                    let allowed = self.state.lock().unwrap().allow_spawn(Utc::now().timestamp(), self.cfg.max_spawns_per_hour);
                    if !allowed {
                        let _ = self.finish(&id, Status::Failed, "headless spawn rate limit reached (MAX_SPAWNS_PER_HOUR); re-send later").await;
                        continue;
                    }
                    let me = self.clone();
                    let held = self.ledger.reserve(self.cfg.manager.heavy_reserve_tokens);
                    tokio::spawn(async move {
                        let _held = held; // released when the run has reported its real usage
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
                    // a free skill's result: checked in code, then one line in the morning brief, never a message
                    if let Some(name) = self.free_skill_task(&id).await {
                        self.free_skill_done(&id, &name).await;
                        continue;
                    }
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

    pub fn limits(&self) -> Limits {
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
        self.tell_cloud_paused(true);
        let text = format!(
            "⏹ Stopped everything{}. Reminders, page watches, skills and teaching are paused, and nothing new starts.\nTap Start again to carry on.",
            if claude { ", including the Claude Code job that was running" } else { "" }
        );
        self.send_out(&crate::menu::Out { text, keyboard: crate::menu::keyboard(vec![vec![("▶️ Start again".into(), "/resume".into())]]) }).await;
    }

    /// When the laptop's own /stop or /resume was set (ms), from the stop file / its absence marker.
    fn local_stop_at(&self) -> i64 {
        let read = |p: std::path::PathBuf| std::fs::read_to_string(p).ok().and_then(|t| chrono::DateTime::parse_from_rfc3339(t.trim()).ok()).map(|t| t.timestamp_millis());
        read(self.stop_flag()).or_else(|| read(self.cfg.data_dir.join("resumed"))).unwrap_or(0)
    }

    /// The cloud's heartbeat says stopped / not stopped as of `at` (ms). A newer cloud-side /stop stops the
    /// laptop too (quietly: the cloud already told him); a newer cloud-side /resume resumes it. Nothing is sent back.
    pub async fn honour_cloud_stop(self: &Arc<Self>, stopped: bool, at: i64) {
        if !self.cfg.manager.cloud_pause || at <= self.local_stop_at() || stopped == self.agent.is_stopped() {
            return;
        }
        let when = chrono::DateTime::<Utc>::from_timestamp_millis(at).unwrap_or_else(Utc::now).to_rfc3339();
        if stopped {
            self.agent.stop();
            let _ = std::fs::write(self.stop_flag(), &when);
            let _ = self.executor.stop_running();
            self.store.log("stopped", MemOrigin::Owner, "owner sent /stop in the cloud", true);
        } else {
            self.agent.resume();
            let _ = std::fs::remove_file(self.stop_flag());
            let _ = std::fs::write(self.cfg.data_dir.join("resumed"), &when);
            self.rearm.notify_one();
        }
    }

    /// /stop and /resume reach the cloud Worker too (POST <worker>/edge/ctl). The wish is saved first, so if the cloud
    /// can't be reached it is retried every 30 s (and after a restart) until it hears; the laptop is paused already.
    fn tell_cloud_paused(&self, paused: bool) {
        if !self.cfg.manager.cloud_pause {
            return;
        }
        let Some(cloud) = crate::cloud::Cloud::from_cfg(&self.cfg) else { return };
        crate::cloud::want_paused(&self.cfg.data_dir, paused);
        self.cloud_wake.notify_one();
        let dir = self.cfg.data_dir.clone();
        tokio::spawn(async move {
            if let Err(e) = crate::cloud::flush_pause(&cloud, &dir).await {
                eprintln!("{e} (will retry in 30 s)");
            }
        });
    }

    /// At start-up, before reminders and skills run: a /stop he sent while the laptop was off holds at once, not
    /// only from the first heartbeat (and a /resume sent then lifts an old stop). Fail-open: if the cloud can't
    /// answer within 5 s the laptop carries on as it was and the heartbeat checks again every 30 s.
    pub async fn check_cloud_stop_at_boot(self: &Arc<Self>) {
        if !self.cfg.manager.cloud_pause {
            return;
        }
        let Some(cloud) = crate::cloud::Cloud::from_cfg(&self.cfg) else { return };
        match tokio::time::timeout(std::time::Duration::from_secs(5), cloud.pause_state()).await {
            Ok(Ok((stopped, at))) => self.honour_cloud_stop(stopped, at).await,
            Ok(Err(e)) => eprintln!("{e} (the heartbeat will check the stop again)"),
            Err(_) => eprintln!("the cloud's stop check took over 5 s (the heartbeat will check it again)"),
        }
    }

    /// One try at telling the cloud the latest /stop or /resume it hasn't heard. If it stays out of reach he is
    /// told once, in one line; the laptop's own stop holds either way.
    pub async fn retry_cloud_pause(&self, cloud: &crate::cloud::Cloud, retry: &mut crate::cloud::PauseRetry) {
        if let Some(line) = retry.step(cloud, &self.cfg.data_dir).await {
            self.reply(&line).await;
        }
    }

    /// Retries every 30 s, at once after /stop or /resume, and after each heartbeat the Worker answered, until the
    /// cloud has heard the latest wish (it survives a restart in cloud_pause.pending).
    pub async fn cloud_pause_loop(self: Arc<Self>, cloud: crate::cloud::Cloud) {
        let mut retry = crate::cloud::PauseRetry::default();
        loop {
            self.retry_cloud_pause(&cloud, &mut retry).await;
            let wake = self.cloud_wake.clone();
            tokio::select! {
                _ = tokio::time::sleep(std::time::Duration::from_secs(30)) => {}
                _ = wake.notified() => {}
            }
        }
    }

    async fn resume_all(&self) {
        let was = self.agent.is_stopped();
        self.agent.resume();
        let _ = std::fs::remove_file(self.stop_flag());
        let _ = std::fs::write(self.cfg.data_dir.join("resumed"), Utc::now().to_rfc3339());
        self.tell_cloud_paused(false);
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
                    d.send_out(&d.tidy_out(&r)).await;
                }
                Ok(_) => {}
                Err(e) => eprintln!("memory tidy failed: {e}"),
            }
        });
    }

    /// Deliver due jobs.
    /// Every 15 s: start today's teaching run when it is due.
    /// Once a day after 3 AM: NotebookLM answers kept since yesterday become parts of the learned fact notes
    /// (src/kb.rs); the first time, past answers in the call log seed them. He hears one line when notes grew.
    pub fn tick_kb(self: &Arc<Self>) {
        if self.agent.is_stopped() {
            return;
        }
        let local = Utc::now() + chrono::Duration::minutes(self.cfg.tz_offset_minutes as i64);
        if chrono::Timelike::hour(&local) < crate::kb::FOLD_HOUR {
            return;
        }
        let day = local.format("%Y-%m-%d").to_string();
        let mark = crate::kb::kb_dir(&self.cfg.data_dir).join(".last_fold");
        if std::fs::read_to_string(&mark).map(|s| s.trim() == day).unwrap_or(false) {
            return;
        }
        let _ = std::fs::create_dir_all(crate::kb::kb_dir(&self.cfg.data_dir));
        let _ = std::fs::write(&mark, &day);
        let seeded = crate::kb::seed_from_calllog(&self.cfg.data_dir).unwrap_or_else(|e| {
            eprintln!("fact notes: seeding from the call log failed: {e}");
            0
        });
        match crate::kb::fold(&self.cfg.data_dir, &day) {
            Ok(f) if f.added + f.updated > 0 => {
                let most = f.top.first().map(|(n, c)| format!(" Most asked so far: {n} ({c} questions).")).unwrap_or_default();
                let from_log = if seeded > 0 { format!(" {seeded} came from past answers and are marked to check.") } else { String::new() };
                let msg = format!("📚 Fact notes: {} new and {} updated from NotebookLM answers.{from_log}{most}", f.added, f.updated);
                let d = self.clone();
                tokio::spawn(async move { d.reply(&msg).await });
                if let Some(m) = self.mirror.get() {
                    m.wake.notify_one();
                }
            }
            Ok(_) => {}
            Err(e) => eprintln!("fact notes: fold failed: {e}"),
        }
    }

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
