//! zb-jobcheck: stress test of the scheduled jobs on real models, with nothing sent anywhere.
//!
//!   zb-jobcheck --env <file> --skills-dir <COPY of the skills folder> --models a,b [--runs 3] [--delay 20]
//!               [--visual-dates 2026-12-11,2026-12-12] [--visual-calendar "<calendar text as pasted>"]
//!
//! Runs every `native:posts` skill `--runs` times back to back (each run saved into the copy, so later runs
//! must avoid repeating earlier ones, as on real days) and a `native:visual` brief for each date given.
//! Reports model calls, time, first-try rule pass rate, accepted drafts and shortfall per run.
//! Never point --skills-dir at the live folder: runs write post logs and lessons into it.

use anyhow::{anyhow, Context, Result};
use async_trait::async_trait;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};
use zerobrain::llm::chain::{parse_models, ModelChain};
use zerobrain::llm::openai_compat::OpenAiCompat;
use zerobrain::llm::{ChatRequest, LlmProvider, Message};
use zerobrain::skills::lessons::Lessons;
use zerobrain::skills::posts::{self, PostLog, Rules};
use zerobrain::skills::{visual, Registry};

struct Counting {
    inner: Arc<dyn LlmProvider>,
    calls: AtomicUsize,
    errors: AtomicUsize,
}

#[async_trait]
impl LlmProvider for Counting {
    async fn chat(&self, req: ChatRequest) -> Result<Message> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        let r = self.inner.chat(req).await;
        if r.is_err() {
            self.errors.fetch_add(1, Ordering::SeqCst);
        }
        r
    }
}

fn args() -> HashMap<String, String> {
    let v: Vec<String> = std::env::args().skip(1).collect();
    v.chunks(2).filter_map(|c| Some((c.first()?.trim_start_matches("--").to_string(), c.get(1)?.clone()))).collect()
}

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<()> {
    let a = args();
    let get = |k: &str| a.get(k).cloned().ok_or_else(|| anyhow!("--{k} is required"));
    let env = dotenvy::from_path_iter(get("env")?)?.collect::<Result<HashMap<_, _>, _>>()?;
    let base = env.get("LLM_BASE_URL").ok_or_else(|| anyhow!("LLM_BASE_URL missing"))?;
    let key = env.get("LLM_API_KEY").ok_or_else(|| anyhow!("LLM_API_KEY missing"))?;
    let dir = PathBuf::from(get("skills-dir")?);
    // refuse anything that looks like a live skills folder (it has the running bot's post log next to it)
    if dir.starts_with("/home/muneem/zb/") || dir.parent().is_some_and(|p| p.join("state.json").exists()) {
        return Err(anyhow!("refusing the live skills folder: copy it first"));
    }
    let runs: usize = a.get("runs").and_then(|r| r.parse().ok()).unwrap_or(3);
    let delay = Duration::from_secs(a.get("delay").and_then(|d| d.parse().ok()).unwrap_or(20));
    let http = reqwest::Client::new();
    let names = parse_models(&get("models")?);
    let mut links: Vec<(String, Arc<dyn LlmProvider>)> = Vec::new();
    for n in &names {
        links.push((n.clone(), Arc::new(OpenAiCompat::new(http.clone(), base, key, n)?.with_attempts(2))));
    }
    let llm = Arc::new(Counting { inner: Arc::new(ModelChain::new(links)), calls: AtomicUsize::new(0), errors: AtomicUsize::new(0) });
    let reg = Registry::load(&dir);
    for w in &reg.warnings {
        println!("warning: {w}");
    }
    let today = chrono::Local::now().date_naive();
    println!("models: {}  runs per posts skill: {runs}", names.join(" > "));

    for skill in reg.skills.iter().filter(|s| s.meta.kind == "native:posts") {
        let mut rules = Rules::from_params(&skill.meta.params).with_context(|| skill.meta.name.clone())?;
        rules.skill = skill.meta.name.clone();
        let want: usize = rules.platforms.iter().map(|p| p.count).sum();
        let log = PostLog::new(&skill.dir);
        let lessons = Lessons::new(&skill.dir);
        for run in 1..=runs {
            let c0 = llm.calls.load(Ordering::SeqCst);
            let t = Instant::now();
            // a later "day" each run, so the repeat filter and lessons behave like consecutive days
            let day = today + chrono::Duration::days(run as i64 - 1);
            match posts::run_daily(&*llm, skill, &rules, &lessons, &log, day).await {
                Ok(out) => {
                    let calls = llm.calls.load(Ordering::SeqCst) - c0;
                    let issues: Vec<String> = out.issue_counts.iter().map(|(k, v)| format!("{k}={v}")).collect();
                    let short: Vec<String> = out.shortfall.iter().map(|(k, v)| format!("{k} -{v}")).collect();
                    println!(
                        "{} run {run} ({day}): {}/{want} drafts accepted, first try {}/{} passed the rules, {calls} model calls, {:.0}s{}{}",
                        skill.meta.name,
                        out.accepted.len(),
                        out.first_valid,
                        out.first_total,
                        t.elapsed().as_secs_f64(),
                        if issues.is_empty() { String::new() } else { format!(", rule slips: {}", issues.join(" ")) },
                        if short.is_empty() { String::new() } else { format!(", SHORT: {}", short.join(" ")) },
                    );
                    if run == 1 {
                        for p in out.accepted.iter().take(3) {
                            println!("  sample [{}] {}", p.platform, p.text.replace('\n', " / ").chars().take(220).collect::<String>());
                        }
                    }
                    out.persist(&log, &lessons, chrono::Utc::now())?;
                }
                Err(e) => println!("{} run {run}: FAILED after {:.0}s: {e}", skill.meta.name, t.elapsed().as_secs_f64()),
            }
            tokio::time::sleep(delay).await;
        }
    }

    let dates: Vec<String> = a.get("visual-dates").map(|d| d.split(',').map(|s| s.trim().to_string()).collect()).unwrap_or_default();
    for skill in reg.skills.iter().filter(|s| s.meta.kind == "native:visual") {
        let roots: Vec<PathBuf> = vec![];
        let ctx = visual::Ctx { skill, llm: &*llm, today, roots: &roots };
        for d in &dates {
            for kind in ["static", "carousel"] {
                let c0 = llm.calls.load(Ordering::SeqCst);
                let t = Instant::now();
                // the owner pastes the calendar entry after the date; --visual-calendar stands in for that text
                let pasted = a.get("visual-calendar").map(|t| format!(" {t}")).unwrap_or_default();
                let r = visual::run(&ctx, &format!("brief {kind} {d}{pasted}")).await;
                let calls = llm.calls.load(Ordering::SeqCst) - c0;
                let line = match r {
                    Ok(visual::Out::Messages(m)) => {
                        let m = m.join(" | ");
                        let verdict = if m.starts_with("⛔") { "BLOCKED" } else if m.contains("⚠️") { "OK with warnings" } else { "OK" };
                        format!("{verdict}: {}", m.replace('\n', " / ").chars().take(260).collect::<String>())
                    }
                    Ok(visual::Out::Review { .. }) => "review handed to Claude Code".to_string(),
                    Ok(visual::Out::Designs { files, .. }) => format!("OK: {} pictures drawn", files.len()),
                    Ok(visual::Out::Upload { files, .. }) => format!("OK: {} designs ready to hand over", files.len()),
                    Ok(visual::Out::Search { .. } | visual::Out::Keep { .. }) => "OK: picture library step".to_string(),
                    Err(e) => format!("FAILED: {e}"),
                };
                println!("{} brief {kind} {d}: {calls} model calls, {:.0}s, {line}", skill.meta.name, t.elapsed().as_secs_f64());
                tokio::time::sleep(delay).await;
            }
        }
    }
    println!(
        "\ntotal model calls: {} ({} failed)",
        llm.calls.load(Ordering::SeqCst),
        llm.errors.load(Ordering::SeqCst)
    );
    Ok(())
}
