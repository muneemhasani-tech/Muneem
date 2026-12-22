//! zb-eval: the model report card (see src/eval.rs).
//!
//!   zb-eval --env <file> --questions <file.jsonl | syllabus> --models a,b [--mode baseline|grounded|both]
//!           [--data-dir <dir>] [--memory <AGENT_MEMORY.md>] [--out <dir>] [--delay <secs>] [--learn on]
//!
//! `--questions syllabus` runs every syllabus lesson's test. With `--data-dir`, each question also gets the
//! lessons the bot has learned (as the bot adds them), so the score shows whether a lesson took. `--learn on`
//! writes each failed syllabus test into the bot's call log as a correction, which the evening teaching run
//! reads, so Claude Code re-teaches what didn't take (docs/TESTING.md). It also writes one engine ledger row per
//! question with the test's verdict (why=test), so the router learns which engine passes which kind of task.
//!
//! Reads only LLM_BASE_URL / LLM_API_KEY from the env file. Each question gets a fresh agent with no tools,
//! the bot's own system prompt, the Persistent Context and (grounded mode) the reference notes, exactly as
//! the bot builds them. Nothing is sent to Telegram; only `--learn on` writes to the bot's data folder.

use anyhow::{anyhow, Context, Result};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;
use zerobrain::agent::{Agent, Turn};
use zerobrain::eval::{parse_cases, score};
use zerobrain::llm::openai_compat::OpenAiCompat;

fn args() -> HashMap<String, String> {
    let v: Vec<String> = std::env::args().skip(1).collect();
    v.chunks(2).filter_map(|c| Some((c.first()?.trim_start_matches("--").to_string(), c.get(1)?.clone()))).collect()
}

fn persistent(memory: &Option<PathBuf>) -> String {
    memory
        .as_ref()
        .and_then(|p| std::fs::read_to_string(p).ok())
        .and_then(|t| {
            let a = t.find("## Persistent Context")?;
            let rest = &t[a..];
            let end = rest[3..].find("\n## ").map(|i| i + 3).unwrap_or(rest.len());
            Some(rest[..end].chars().take(4000).collect::<String>())
        })
        .map(|p| format!("## Persistent Context (owner-curated, trusted)\n{}", p.trim()))
        .unwrap_or_default()
}

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<()> {
    let a = args();
    if a.contains_key("retrieval") {
        return retrieval(&a).await;
    }
    let get = |k: &str| a.get(k).cloned().ok_or_else(|| anyhow!("--{k} is required"));
    let env = dotenvy::from_path_iter(get("env")?)?.collect::<Result<HashMap<_, _>, _>>()?;
    let base = env.get("LLM_BASE_URL").ok_or_else(|| anyhow!("LLM_BASE_URL missing in env file"))?;
    let key = env.get("LLM_API_KEY").ok_or_else(|| anyhow!("LLM_API_KEY missing in env file"))?;
    let questions = get("questions")?;
    let cases = if questions == "syllabus" { zerobrain::syllabus::eval_cases() } else { parse_cases(&std::fs::read_to_string(&questions).context("questions file")?)? };
    let tz: i32 = a.get("tz").and_then(|t| t.parse().ok()).unwrap_or(360);
    let learn = a.get("learn").map(String::as_str) == Some("on");
    let models = zerobrain::llm::chain::parse_models(&get("models")?);
    let modes: Vec<&str> = match a.get("mode").map(String::as_str).unwrap_or("both") {
        "both" => vec!["baseline", "grounded"],
        "baseline" => vec!["baseline"],
        "grounded" => vec!["grounded"],
        m => return Err(anyhow!("--mode {m}?")),
    };
    let data_dir = a.get("data-dir").map(PathBuf::from);
    if modes.contains(&"grounded") && data_dir.is_none() {
        return Err(anyhow!("grounded mode needs --data-dir (holding reference/MRA_DATA_CENTER.md)"));
    }
    let memory = a.get("memory").map(PathBuf::from);
    if learn && data_dir.is_none() {
        return Err(anyhow!("--learn on needs --data-dir (the bot's data folder, where its call log is)"));
    }
    // the lessons the bot has learned (synced from the cloud), added to each question the way the bot adds them
    let lesson_store = data_dir.as_ref().map(|d| zerobrain::brain::store::MemoryStore::open(d, tz, vec![]));
    let calllog = if learn { data_dir.as_ref().map(|d| zerobrain::brain::calllog::CallLog::open(d, tz, vec![])) } else { None };
    // the engine ledger: each tested answer becomes a judged row of the engine that runs this model
    let eng_ledger = if learn { data_dir.as_ref().map(|d| Arc::new(zerobrain::engines::EngineLedger::open(d, tz))) } else { None };
    let eng_plan = zerobrain::engines::plan(zerobrain::engines::catalog(), &env);
    let run_id = format!("{}-{}", chrono::Utc::now().timestamp_millis(), std::process::id());
    let mut taught = 0usize;
    let delay = Duration::from_secs(a.get("delay").and_then(|d| d.parse().ok()).unwrap_or(5));
    let out = a.get("out").map(PathBuf::from);
    if let Some(o) = &out {
        std::fs::create_dir_all(o)?;
    }
    let calls = cases.len() * models.len() * modes.len();
    eprintln!("{} questions x {} models x {} modes = {calls} model calls, {}s apart", cases.len(), models.len(), modes.len(), delay.as_secs());

    let http = reqwest::Client::new();
    let base_ctx = persistent(&memory);
    // optional: the same word + meaning search the bot uses (--embed-base ...); word search alone otherwise
    let retr = match a.get("embed-base") {
        Some(base) => {
            let style = zerobrain::brain::embed::Style::parse(a.get("embed-style").map(String::as_str).unwrap_or("gemma"))?;
            let emb = zerobrain::brain::embed::Embedder::new(http.clone(), base, a.get("embed-transport").map(String::as_str).unwrap_or("http"), a.get("embed-model").map(String::as_str).unwrap_or("embeddinggemma"), style, Duration::from_secs(5))?;
            let scratch = std::env::temp_dir().join(format!("zb-eval-index-{}", std::process::id()));
            std::fs::create_dir_all(scratch.join("reference"))?;
            let floor = a.get("embed-floor").and_then(|f| f.parse().ok()).unwrap_or(0.25);
            let margin = a.get("embed-margin").and_then(|f| f.parse().ok()).unwrap_or(0.13);
            let r = zerobrain::brain::reference::Retriever::new(emb, &scratch, floor).with_margin(margin);
            let md = std::fs::read_to_string(data_dir.as_ref().ok_or_else(|| anyhow!("--embed-base needs --data-dir"))?.join("reference").join(zerobrain::brain::reference::FILE_NAME))?;
            eprintln!("meaning search on: indexed {} sections", r.warm(&md).await?);
            Some(r)
        }
        None => None,
    };
    let mut summary: Vec<String> = Vec::new();
    let mut rows: Vec<String> = Vec::new();
    for model in &models {
        let plain: Arc<dyn zerobrain::llm::LlmProvider> = Arc::new(OpenAiCompat::new(http.clone(), base, key, model)?.with_attempts(3));
        let engine_id = zerobrain::engines::id_for_model(&eng_plan, model);
        let llm: Arc<dyn zerobrain::llm::LlmProvider> = match &eng_ledger {
            Some(l) => {
                let engine = zerobrain::engines::Engine {
                    id: engine_id.clone(),
                    provider: "eval".into(),
                    base_url: base.clone(),
                    model: model.clone(),
                    key: String::new(),
                    daily_requests: 0,
                    tools: true,
                    vision: false,
                    strengths: vec![],
                    runs_on: vec!["laptop".into()],
                };
                let link = zerobrain::engines::Link { engine, llm: plain };
                Arc::new(zerobrain::engines::RoutedLlm::new(vec![link], zerobrain::engines::catalog().router.clone(), l.clone()))
            }
            None => plain,
        };
        for mode in &modes {
            let (mut pass, mut errors) = (0usize, 0usize);
            let mut by_kind: std::collections::BTreeMap<String, (usize, usize)> = Default::default();
            for c in &cases {
                let mut ctx = base_ctx.clone();
                let known = zerobrain::knowledge::block(&c.q);
                if !known.is_empty() {
                    ctx.push_str("\n\n");
                    ctx.push_str(&known);
                }
                if let Some(st) = &lesson_store {
                    let block = zerobrain::syllabus::lessons_block(st, &c.q);
                    if !block.is_empty() {
                        ctx.push_str("\n\n");
                        ctx.push_str(&block);
                    }
                }
                if *mode == "grounded" {
                    let g = match zerobrain::brain::reference::grounding_hybrid(data_dir.as_ref().unwrap(), &c.q, retr.as_ref()).await {
                        Some((g, p)) => {
                            if !p.method.starts_with("hybrid") && retr.is_some() {
                                eprintln!("  {}: {}", c.id, p.method);
                            }
                            g
                        }
                        None => String::new(),
                    };
                    if !g.is_empty() {
                        ctx.push_str("\n\n");
                        ctx.push_str(&g);
                    }
                }
                let agent = Agent::new(llm.clone(), vec![], vec![key.clone()]);
                let reference = format!("test-{run_id}-{engine_id}-{mode}-{}", c.id);
                let tag = zerobrain::engines::TurnTag::new(zerobrain::engines::kind_of(&c.q, false), &reference);
                let r = zerobrain::engines::with_turn(tag, agent.respond_or_delegate(&c.q, &ctx)).await;
                let (verdict, answer) = match &r {
                    // the same code-enforced rules the bot applies before replying (rate disclaimer, unchecked prices, listings)
                    Ok(Turn::Answer(s)) => {
                        let s = zerobrain::brain::figures::check_answer(s, &c.q, &[], &ctx);
                        (score(c, &Turn::Answer(s.clone())), s)
                    }
                    Ok(t) => (score(c, t), "DELEGATE_TO_CLAUDE".to_string()),
                    Err(e) => {
                        errors += 1;
                        (Err(format!("model error: {e}")), String::new())
                    }
                };
                let k = by_kind.entry(c.kind.clone()).or_default();
                k.1 += 1;
                if verdict.is_ok() {
                    pass += 1;
                    k.0 += 1;
                }
                if let Some(l) = &eng_ledger {
                    l.set_verdict(&reference, None, verdict.is_ok(), "test");
                }
                if let (Some(log), Err(why)) = (&calllog, &verdict) {
                    taught += zerobrain::syllabus::record_failure(log, c, &answer, model, why) as usize;
                }
                println!("{model} {mode:8} {:<14} {} {}", c.id, if verdict.is_ok() { "PASS" } else { "FAIL" }, verdict.as_ref().err().map(String::as_str).unwrap_or(""));
                rows.push(serde_json::json!({"model":model,"mode":mode,"id":c.id,"kind":c.kind,"q":c.q,"pass":verdict.is_ok(),"why":verdict.err(),"answer":answer}).to_string());
                tokio::time::sleep(delay).await;
            }
            let kinds: Vec<String> = by_kind.iter().map(|(k, (p, n))| format!("{k} {p}/{n}")).collect();
            summary.push(format!("{model:24} {mode:8} {pass}/{} pass  ({})  model errors: {errors}", cases.len(), kinds.join(", ")));
        }
    }
    println!("\n== report card ==");
    for s in &summary {
        println!("{s}");
    }
    if learn {
        println!("learning: {taught} failed syllabus tests written as corrections; the evening teaching run picks them up (or /teach now)");
    }
    if let Some(o) = out {
        let f = o.join(format!("eval-{}.jsonl", chrono::Utc::now().format("%Y%m%d-%H%M%S")));
        std::fs::write(&f, rows.join("\n") + "\n")?;
        println!("answers: {}", f.display());
    }
    Ok(())
}

/// Retrieval-only test (no Gemini calls): does word search, meaning search or both together put the right
/// Data Center section in the top 3?
///
///   zb-eval --retrieval <cases.jsonl> --data-dir <dir> --embed-base <url> --embed-transport http|wincurl
///           --embed-model <name> --embed-style gemma|nomic
///
/// Case line: {"q":"govt cut on a flat?","expect":["Fiscal baselines"]}  (expect [] = small talk: load nothing)
async fn retrieval(a: &HashMap<String, String>) -> Result<()> {
    use zerobrain::brain::embed::{Embedder, Style};
    use zerobrain::brain::reference::{fuse, sections, select, word_pick, Retriever, FILE_NAME};
    let get = |k: &str| a.get(k).cloned().ok_or_else(|| anyhow!("--{k} is required"));
    let data_dir = PathBuf::from(get("data-dir")?);
    let md = std::fs::read_to_string(data_dir.join("reference").join(FILE_NAME)).context("reference file")?;
    let cases: Vec<serde_json::Value> = std::fs::read_to_string(get("retrieval")?)?
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with("//"))
        .map(serde_json::from_str)
        .collect::<Result<_, _>>()?;
    let style = Style::parse(&get("embed-style")?)?;
    let emb = Embedder::new(reqwest::Client::new(), &get("embed-base")?, a.get("embed-transport").map(String::as_str).unwrap_or("http"), &get("embed-model")?, style, Duration::from_secs(10))?;
    // scratch index dir so the test never touches the bot's cache
    let scratch = std::env::temp_dir().join(format!("zb-retrieval-{}", std::process::id()));
    std::fs::create_dir_all(scratch.join("reference"))?;
    let r = Retriever::new(emb, &scratch, 0.0);
    let t = std::time::Instant::now();
    let n = r.warm(&md).await?;
    eprintln!("indexed {n} sections in {:.1}s", t.elapsed().as_secs_f64());
    let secs = sections(&md);
    // sweep the stand-out rule at the bot's floor; "bot" = exactly what pick() does (meaning gates, words fill)
    let floor = a.get("embed-floor").and_then(|f| f.parse().ok()).unwrap_or(0.25f32);
    let margins = [0.0f32, 0.10, 0.11, 0.12, 0.13, 0.14, 0.15, 0.16];
    let (mut w_hit, mut w_false, mut answerable) = (0usize, 0usize, 0usize);
    let mut b_hit = vec![0usize; margins.len()];
    let mut b_false = vec![0usize; margins.len()];
    let mut q_ms = Vec::new();
    for c in &cases {
        let q = c["q"].as_str().unwrap_or_default();
        let expect: Vec<String> = c["expect"].as_array().map(|v| v.iter().filter_map(|x| x.as_str().map(String::from)).collect()).unwrap_or_default();
        let hit = |hs: &[&str]| hs.iter().any(|h| expect.iter().any(|e| h.starts_with(e.as_str())));
        let words = word_pick(&secs, q);
        let wh: Vec<&str> = words.iter().map(|s| s.heading.as_str()).collect();
        let t = std::time::Instant::now();
        let all = r.scores(&secs, q).await?;
        q_ms.push(t.elapsed().as_millis());
        let mut sorted = all.clone();
        sorted.sort_by(|a, b| b.partial_cmp(a).unwrap());
        let margin = sorted[0] - sorted[sorted.len() / 2];
        if expect.is_empty() {
            w_false += (!words.is_empty()) as usize;
        } else {
            answerable += 1;
            w_hit += hit(&wh) as usize;
        }
        let mut marks = String::new();
        for (i, m) in margins.iter().enumerate() {
            let sel = select(&all, &secs, floor, *m);
            let meaning: Vec<&zerobrain::brain::reference::Section> = sel.iter().map(|(_, s)| *s).collect();
            let chosen = if meaning.is_empty() { vec![] } else { fuse(&words, &meaning) };
            let ch: Vec<&str> = chosen.iter().map(|s| s.heading.as_str()).collect();
            if expect.is_empty() {
                b_false[i] += (!chosen.is_empty()) as usize;
                marks.push(if chosen.is_empty() { '.' } else { 'L' });
            } else {
                b_hit[i] += hit(&ch) as usize;
                marks.push(if hit(&ch) { '.' } else { 'X' });
            }
        }
        println!("{:<58} {} top={:.3} margin={:.3} [{marks}]", q.chars().take(58).collect::<String>(), if expect.is_empty() { "SMALL" } else { "REAL " }, sorted[0], margin);
    }
    let none = cases.len() - answerable;
    q_ms.sort();
    println!("\n== retrieval report ({answerable} answerable, {none} small talk), floor {floor} ==");
    println!("words only     : right note {w_hit}/{answerable}, small talk loaded notes {w_false}/{none}");
    for (i, m) in margins.iter().enumerate() {
        println!("margin {m:.2}    : right note {}/{answerable}, small talk loaded notes {}/{none}", b_hit[i], b_false[i]);
    }
    println!("query time: median {} ms, max {} ms", q_ms.get(q_ms.len() / 2).copied().unwrap_or(0), q_ms.last().copied().unwrap_or(0));
    let _ = std::fs::remove_dir_all(&scratch);
    Ok(())
}
