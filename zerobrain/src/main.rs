use anyhow::{anyhow, Context, Result};
use fs2::FileExt;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use zerobrain::agent::Agent;
use zerobrain::config::Config;
use zerobrain::daemon::Daemon;
use zerobrain::memory::fs_bridge::FsBridge;
use zerobrain::memory::MemoryBridge;
use zerobrain::notify::Notifier;
use zerobrain::scheduler::Scheduler;
use zerobrain::state::State;
use zerobrain::telegram::{extract, Telegram};
use zerobrain::tools::{path_policy::PathPolicy, read_file::ReadFileTool, schedule_job::ScheduleJobTool, shell::ShellTool, status::StatusTool, Tool};

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<()> {
    dotenvy::dotenv().ok();
    let cfg = Arc::new(Config::from_env().context("configuration (see .env.example)")?);
    // The secrets now live only in `cfg`; keep them out of the process environment (child
    // processes, /proc/<pid>/environ).
    for k in ["TELEGRAM_BOT_TOKEN", "LLM_API_KEY", "EDGE_KEY"] {
        std::env::remove_var(k);
    }
    for k in Config::engine_key_names() {
        std::env::remove_var(k);
    }

    // Single instance: a second daemon would double-send and double-spawn.
    std::fs::create_dir_all(&cfg.data_dir)?;
    let lock = std::fs::OpenOptions::new().create(true).truncate(false).write(true).open(cfg.data_dir.join(".zerobrain.lock"))?;
    lock.try_lock_exclusive().map_err(|_| anyhow!("another zerobrain is already running for {}", cfg.data_dir.display()))?;

    let bridge: Arc<dyn MemoryBridge> = Arc::new(FsBridge::new(&cfg.memory_path)?);
    let scheduler = Arc::new(Scheduler::load(&cfg.data_dir, cfg.tz_offset_minutes, cfg.catchup_minutes)?);
    let state = Arc::new(Mutex::new(State::load(&cfg.data_dir)));
    let http = reqwest::Client::new(); // one TLS config + pool shared by Telegram and the LLM
    let edge = cfg.edge.as_ref().map(|e| (e.url.as_str(), e.key.as_str()));
    let tg = Arc::new(Telegram::with_edge(http.clone(), &cfg.bot_token, cfg.user_id, edge)?);
    if tg.via_edge() {
        eprintln!("receiving messages through zerobrain-edge");
    }
    let ledger = Arc::new(zerobrain::brain::tokens::Ledger::open(&cfg.data_dir, cfg.tz_offset_minutes));
    // Model chains: the first model that answers wins; a model whose free daily quota is used up is skipped.
    // Heavy work (posts, visual briefs) uses LLM_MODEL; chat and tools use LLM_MODEL_LIGHT (default: the same).
    // Backup provider (e.g. Z.ai's free GLM-4.7-Flash) is tried after every main model.
    // every chain is a free engine: the privacy filter (src/privacy.rs) sits in front of it
    let build_chain = |list: &str| zerobrain::llm::chain::build(&http, &cfg.llm_base_url, &cfg.llm_api_key, list, cfg.backup_llm.as_ref()).map(zerobrain::engines::Private::new);
    let heavy_list = cfg.llm_model.clone();
    let light_list = if cfg.llm_model_light.trim().is_empty() { heavy_list.clone() } else { cfg.llm_model_light.clone() };
    eprintln!("models: chat = {light_list}; posts = {heavy_list}");
    if let Some(b) = &cfg.backup_llm {
        eprintln!("backup models after those: {} at {}", b.models, b.base_url);
    }
    let llm = Arc::new(zerobrain::brain::tokens::MeteredLlm::new(build_chain(&heavy_list)?, ledger.clone()));
    // The Fast Brain: with more than one engine set up (engines.json plus the keys in .env), the router picks the
    // engine for each kind of task and learns from the verdicts; with one, the model chain as before.
    let plan = zerobrain::engines::plan_from_config(&cfg);
    let mut router: Option<Arc<zerobrain::engines::RoutedLlm>> = None;
    let fast: Arc<dyn zerobrain::llm::LlmProvider> = if plan.usable.len() > 1 {
        let eng_ledger = Arc::new(zerobrain::engines::EngineLedger::open(&cfg.data_dir, cfg.tz_offset_minutes));
        let r = Arc::new(zerobrain::engines::RoutedLlm::from_plan(&http, &plan, eng_ledger)?);
        eprintln!("engines: {} (chat order: {})", plan.usable.len(), r.order_for("chat", true, &[]).join(", "));
        if !plan.missing.is_empty() {
            eprintln!("engines with no key here: {}", plan.missing.join(", "));
        }
        router = Some(r.clone());
        r
    } else {
        build_chain(&light_list)?
    };
    let llm_light = Arc::new(zerobrain::brain::tokens::MeteredLlm::new(fast, ledger));

    let mut roots = cfg.workspace_allowlist.clone();
    roots.push(cfg.default_workspace.clone());
    roots.push(cfg.data_dir.clone());
    let policy = PathPolicy::new(roots);
    let mut tools: Vec<Arc<dyn Tool>> = vec![
        Arc::new(ShellTool { policy: policy.clone(), cwd: cfg.default_workspace.clone(), secrets: cfg.secrets() }),
        Arc::new(ReadFileTool { policy }),
        Arc::new(StatusTool { bridge: bridge.clone(), scheduler: scheduler.clone() }),
        Arc::new(ScheduleJobTool { scheduler: scheduler.clone() }),
    ];
    let tool_store = Arc::new(zerobrain::brain::store::MemoryStore::open(&cfg.data_dir, cfg.tz_offset_minutes, cfg.secrets()));
    tools.push(Arc::new(zerobrain::tools::memory_write::MemoryWriteTool { store: tool_store.clone() }));
    if cfg.recall_on_demand {
        tools.push(Arc::new(zerobrain::tools::memory_recall::MemoryRecallTool { store: tool_store }));
    }
    tools.push(Arc::new(zerobrain::tools::email::EmailDraftTool { dir: cfg.data_dir.join("outbox").join("drafts") }));
    if let Some(e) = &cfg.email {
        let mailer = Arc::new(zerobrain::tools::email::SmtpMailer::new(e.clone()));
        tools.push(Arc::new(zerobrain::tools::email::EmailSendTool::new(mailer, e.from.clone(), e.daily_limit)));
    }
    if let Some(c) = &cfg.computer_run {
        let mut roots = cfg.workspace_allowlist.clone();
        roots.push(cfg.default_workspace.clone());
        tools.push(Arc::new(zerobrain::tools::computer::ComputerRunTool::new(
            roots, cfg.default_workspace.clone(), cfg.data_dir.clone(), cfg.secrets(), c.allow_shell, c.max_per_hour,
        ).only(c.only_dir.clone())));
        if let Some(d) = &c.only_dir {
            tools.push(Arc::new(zerobrain::tools::cli_help::CliHelpTool { dir: d.clone() }));
        }
    }
    if let Some(i) = &cfg.imap {
        let source = Arc::new(zerobrain::tools::email_read::ImapSource::new(i.clone()));
        tools.push(Arc::new(zerobrain::tools::email_read::EmailReadTool { source }));
    }
    if let Some(b) = &cfg.browser_act {
        let b = zerobrain::tools::browser_act::BrowserConfig { dir: cfg.data_dir.join("browser"), ..b.clone() };
        let browser = zerobrain::tools::browser_act::Browser::new(b, cfg.secrets());
        tools.push(Arc::new(zerobrain::tools::browser_act::BrowserOpenTool(browser.clone())));
        tools.push(Arc::new(zerobrain::tools::browser_act::BrowserActTool(browser)));
    }
    if !cfg.browser_domains.is_empty() {
        tools.push(Arc::new(zerobrain::tools::browser::BrowserReadTool::new(cfg.browser_domains.clone())));
    }
    if let Some(n) = &cfg.notebooklm {
        tools.push(Arc::new(zerobrain::tools::notebook::NotebookTool { cfg: n.clone() }));
    }
    let agent = Arc::new(Agent::with_approval_store(llm_light, tools, cfg.secrets(), cfg.data_dir.join("approvals.json")));
    let notifier: Arc<dyn Notifier> = tg.clone();
    let daemon = Daemon::new(cfg.clone(), bridge.clone(), llm, agent, notifier, scheduler, state.clone());
    if let Some(r) = router {
        let _ = daemon.router.set(r);
    }

    if cfg.headless && std::env::var("CLAUDE_RUNS_AS_OTHER_USER").map_or(true, |v| !v.eq_ignore_ascii_case("true")) {
        eprintln!("WARNING: headless Claude runs as the same user as this daemon and can read its secrets (acknowledged via CLAUDE_CAN_READ_DAEMON_SECRETS)");
    }
    if !cfg.embed_base.trim().is_empty() {
        let style = zerobrain::brain::embed::Style::parse(&cfg.embed_style)?;
        let emb = zerobrain::brain::embed::Embedder::new(reqwest::Client::new(), &cfg.embed_base, &cfg.embed_transport, &cfg.embed_model, style, Duration::from_secs(2))?;
        let _ = daemon.retriever.set(Arc::new(zerobrain::brain::reference::Retriever::new(emb, &cfg.data_dir, cfg.embed_floor).with_margin(cfg.embed_margin)));
        eprintln!("meaning search: {} via {} ({}), floor {}, margin {}", cfg.embed_model, cfg.embed_base, cfg.embed_transport, cfg.embed_floor, cfg.embed_margin);
        daemon.start_indexing();
    }
    if cfg.headless {
        eprintln!("swarm: {} (up to {} sub-agents at once); recall on demand: {}", cfg.swarm.label(), cfg.swarm_max_agents, cfg.recall_on_demand);
    }
    // a /stop (or /resume) he sent while the laptop was off holds before any reminder or skill can run
    daemon.load_stop();
    daemon.check_cloud_stop_at_boot().await;
    daemon.boot().await?;
    eprintln!("zerobrain up: memory={} headless={}", cfg.memory_path.display(), cfg.headless);

    // Memory-file wake-ups (+ 5s poll fallback inside the watcher).
    let (wake_tx, mut wake_rx) = tokio::sync::mpsc::unbounded_channel();
    let _guard = zerobrain::watcher::spawn(&cfg.memory_path, wake_tx)?;
    {
        let d = daemon.clone();
        tokio::spawn(async move {
            let mut retry = tokio::time::interval(Duration::from_secs(60)); // re-attempt failed notifications
            loop {
                let rearm = d.rearm.clone();
                tokio::select! { _ = wake_rx.recv() => {}, _ = retry.tick() => {}, _ = rearm.notified() => {} }
                if let Err(e) = d.process().await {
                    eprintln!("process: {e}");
                }
            }
        });
    }
    {
        let d = daemon.clone();
        tokio::spawn(async move {
            let mut t = tokio::time::interval(Duration::from_secs(15));
            let mut day = tokio::time::interval(Duration::from_secs(24 * 3600));
            loop {
                tokio::select! {
                    _ = t.tick() => { d.tick_scheduler().await; d.tick_watches(); d.tick_skills().await; d.tick_teach(); d.tick_kb(); d.tick_meetings(); d.tick_manager().await }
                    _ = day.tick() => { let _ = d.archive(); d.maintain(); d.nightly_tidy(); }
                }
            }
        });
    }

    // Shared memory: facts and chat turns in the cloud database, synced every 30 s and whenever a fact changes.
    if let (Some(e), true) = (&cfg.edge, cfg.shared_memory) {
        let sm = zerobrain::brain::shared::SharedMemory::new(http.clone(), &e.url, &e.key, daemon.store.clone(), daemon.agent.clone(), &cfg.data_dir, cfg.secrets());
        let _ = daemon.shared.set(sm.clone());
        tokio::spawn(sm.run());
    }
    // The laptop's mirror in the cloud: read-only replies and the posts kit, sent every 5 minutes when they change
    // and right after a posts run, so ZeroBrain can show and do these while the laptop is off.
    if let Some(e) = &cfg.edge {
        let m = std::sync::Arc::new(zerobrain::brain::mirror::Mirror::new(http.clone(), &e.url, &e.key));
        let _ = daemon.mirror.set(m.clone());
        let d = daemon.clone();
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_secs(20)).await;
            loop {
                let payload = d.mirror_payload().await;
                if let Err(err) = m.push(&payload).await {
                    eprintln!("{err}");
                }
                tokio::select! {
                    _ = tokio::time::sleep(Duration::from_secs(300)) => {}
                    _ = m.wake.notified() => { tokio::time::sleep(Duration::from_secs(2)).await }
                }
            }
        });
    }
    // Department chiefs (src/rnd.rs): send the nightly R&D summaries to the cloud and fetch the feed titles for the
    // next run. Off unless RND_SYNC=on.
    if let (Some(e), true) = (&cfg.edge, zerobrain::rnd::enabled()) {
        let (http, url, key, data_dir) = (http.clone(), e.url.clone(), e.key.clone(), cfg.data_dir.clone());
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_secs(45)).await;
            let mut pass: u64 = 0;
            loop {
                // summaries every 10 minutes; the radar on the first pass and then every 6 hours
                if let Err(err) = zerobrain::rnd::sync(&http, &url, &key, &data_dir, pass % 36 == 0).await {
                    eprintln!("{err}");
                }
                pass += 1;
                tokio::time::sleep(Duration::from_secs(600)).await;
            }
        });
        eprintln!("department chiefs: R&D summaries go to the cloud (RND_SYNC=on)");
    }
    // /stop and /resume reach the cloud too: the latest wish is retried every 30 s until the Worker hears it
    // (CLOUD_PAUSE=off turns this off).
    if let (Some(e), true) = (&cfg.edge, cfg.manager.cloud_pause) {
        tokio::spawn(daemon.clone().cloud_pause_loop(zerobrain::cloud::Cloud::new(&e.url, &e.key)));
    }
    // Claude Code teaches the bot every evening (and when he taps 🎓 Claude teach); see src/teach.rs.
    if let Some(t) = zerobrain::teach::Teacher::from_config(http.clone(), cfg.clone(), daemon.store.clone(), daemon.ledger.clone()) {
        eprintln!("teaching: Claude Code teaches the bot daily at {}", cfg.teach_at.map(|t| t.format("%H:%M").to_string()).unwrap_or_default());
        let _ = daemon.teacher.set(t);
    }

    // Brain heartbeat to the cloud Worker every 30 s. It stops while a message has been in progress for over
    // 5 minutes (a stuck brain), so the Worker answers instead of waiting. Each beat brings back the replies the
    // cloud gave while the laptop was away; they go into memory so the conversation has no gaps.
    let busy_since = Arc::new(std::sync::atomic::AtomicI64::new(0));
    if tg.via_edge() {
        let (tg, d, st, busy) = (tg.clone(), daemon.clone(), state.clone(), busy_since.clone());
        tokio::spawn(async move {
            let mut tick = tokio::time::interval(Duration::from_secs(30));
            loop {
                tick.tick().await;
                let b = busy.load(std::sync::atomic::Ordering::SeqCst);
                if b > 0 && chrono::Utc::now().timestamp() - b > 300 {
                    eprintln!("edge heartbeat paused: one message has been in progress for over 5 min");
                    continue;
                }
                let after = st.lock().unwrap().edge_log_after;
                match tg.heartbeat(after).await {
                    Ok((log, teach, stop)) => {
                        if teach {
                            d.teach(true);
                        }
                        // a /stop (or /resume) made in the cloud while it is newer than ours holds here too
                        if let Some((stopped, at)) = stop {
                            d.honour_cloud_stop(stopped, at).await;
                        }
                        // the Worker answered: a /stop or /resume it hasn't heard yet is tried again now
                        if zerobrain::cloud::pending_pause(&d.cfg.data_dir).is_some() {
                            d.cloud_wake.notify_one();
                        }
                        let mut last = after;
                        // when shared-memory sync is working it brings the cloud's turns itself: logging them here too would double them
                        let synced = d.shared.get().is_some_and(|s| s.active());
                        for e in log.iter().filter(|_| !synced) {
                            let q = e["question"].as_str().unwrap_or("");
                            let a = e["reply"].as_str().unwrap_or("");
                            d.store.log("cloud_question", zerobrain::brain::store::Origin::Owner, q, false);
                            d.store.log("cloud_reply", zerobrain::brain::store::Origin::System, a, false);
                            last = last.max(e["id"].as_i64().unwrap_or(last));
                        }
                        if synced {
                            last = last.max(log.iter().filter_map(|e| e["id"].as_i64()).max().unwrap_or(last));
                        }
                        if last > after {
                            let mut s = st.lock().unwrap();
                            s.edge_log_after = last;
                            s.save().ok();
                            eprintln!("edge: {} cloud repl(ies) added to memory", log.len());
                        }
                    }
                    Err(e) => eprintln!("{e}"),
                }
            }
        });
    }

    // Telegram long-poll loop (owner only).
    let user = cfg.user_id;
    let mut backoff = 1u64;
    let shutdown = tokio::signal::ctrl_c();
    tokio::pin!(shutdown);
    // One worker answers messages in order; the poll loop keeps reading meanwhile, so /stop works at once and
    // plain messages sent while an answer is being worked on join that answer (steering).
    let (work_tx, mut work_rx) = tokio::sync::mpsc::unbounded_channel::<zerobrain::telegram::Incoming>();
    {
        let (daemon, busy_since) = (daemon.clone(), busy_since.clone());
        tokio::spawn(async move {
            let mut later: std::collections::VecDeque<String> = std::collections::VecDeque::new();
            loop {
                let m = match later.pop_front() {
                    Some(t) => zerobrain::telegram::Incoming { text: t, forwarded: false, edited: false, media: None, callback: None, file: None, photo: None },
                    None => match work_rx.recv().await {
                        Some(m) => m,
                        None => return,
                    },
                };
                busy_since.store(chrono::Utc::now().timestamp(), std::sync::atomic::Ordering::SeqCst);
                if m.forwarded {
                    // someone else's words: refused, never acted on (the cloud Worker does the same)
                    daemon.handle_forwarded().await;
                } else if let (Some(p), true) = (m.photo.clone(), zerobrain::skills::library::is_library_caption(&m.text)) {
                    // a photo with the caption "library ...": kept in MRA's picture library for the designs
                    daemon.library_from_telegram(p, &m.text).await;
                } else if let (Some(f), true) = (m.file.clone(), zerobrain::meetings::is_notes_request(&m.text)) {
                    // a recording with the caption "notes" (or "/notes" in reply to one): meeting notes
                    daemon.notes_from_telegram(f, zerobrain::meetings::notes_title(&m.text)).await;
                } else if m.file.is_some() && m.text.trim().is_empty() {
                    daemon.reply_pub(&format!("I can't open a {} yet. For meeting notes, send it again with the caption notes.", zerobrain::telegram::media_name(m.media.as_deref().unwrap_or("audio")))).await;
                } else if let Some(kind) = m.media.as_deref().filter(|_| m.text.trim().is_empty()) {
                    daemon.reply_pub(&format!("I can't open a {} yet. Please type what you need.", zerobrain::telegram::media_name(kind))).await;
                } else {
                    if let Some(kind) = &m.media {
                        daemon.reply_pub(&format!("(I can't see the attached {}; answering your caption only.)", zerobrain::telegram::media_name(kind))).await;
                    }
                    daemon.handle_text(&m.text).await;
                }
                // messages that arrived after the answer's last step become their own turns
                later.extend(daemon.agent.take_late_steer());
                busy_since.store(0, std::sync::atomic::Ordering::SeqCst);
            }
        });
    }

    loop {
        let offset = state.lock().unwrap().update_offset;
        tokio::select! {
            _ = &mut shutdown => { eprintln!("shutting down"); return Ok(()); }
            res = tg.get_updates(offset) => match res {
                Ok(updates) => {
                    backoff = 1;
                    for u in updates {
                        let id = u["update_id"].as_i64().unwrap_or(0);
                        {
                            let mut s = state.lock().unwrap();
                            s.update_offset = s.update_offset.max(id + 1);
                            s.save().ok();
                        }
                        if let Some(m) = extract(&u, user) {
                            if let Some(id) = &m.callback {
                                tg.answer_callback(id).await;
                            }
                            let text = m.text.trim();
                            let plain = !m.forwarded && m.media.is_none() && m.callback.is_none() && !text.is_empty();
                            let first = text.split_whitespace().next().unwrap_or("").split('@').next().unwrap_or("").to_lowercase();
                            if plain && first == "/stop" {
                                let d = daemon.clone();
                                tokio::spawn(async move { d.stop_all().await });
                            } else if plain && !text.starts_with('/') && daemon.agent.try_steer(text) {
                                daemon.reply_pub("➕ Got it, I'm adding that to what I'm working on.").await;
                            } else {
                                let _ = work_tx.send(m);
                            }
                        }
                    }
                }
                Err(e) => {
                    eprintln!("{e}");
                    tokio::time::sleep(Duration::from_secs(backoff)).await;
                    backoff = (backoff * 2).min(60);
                }
            }
        }
    }
}
