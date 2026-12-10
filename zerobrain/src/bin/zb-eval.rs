//! zb-eval: the model report card (see src/eval.rs).
//!
//!   zb-eval --env <file> --questions <file.jsonl> --models a,b [--mode baseline|grounded|both]
//!           [--data-dir <dir>] [--memory <AGENT_MEMORY.md>] [--out <dir>] [--delay <secs>]
//!
//! Reads only LLM_BASE_URL / LLM_API_KEY from the env file. Each question gets a fresh agent with no tools,
//! the bot's own system prompt, the Persistent Context and (grounded mode) the reference notes, exactly as
//! the bot builds them. Nothing is sent to Telegram and nothing is written to the bot's ledger.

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
    let get = |k: &str| a.get(k).cloned().ok_or_else(|| anyhow!("--{k} is required"));
    let env = dotenvy::from_path_iter(get("env")?)?.collect::<Result<HashMap<_, _>, _>>()?;
    let base = env.get("LLM_BASE_URL").ok_or_else(|| anyhow!("LLM_BASE_URL missing in env file"))?;
    let key = env.get("LLM_API_KEY").ok_or_else(|| anyhow!("LLM_API_KEY missing in env file"))?;
    let cases = parse_cases(&std::fs::read_to_string(get("questions")?).context("questions file")?)?;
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
    let delay = Duration::from_secs(a.get("delay").and_then(|d| d.parse().ok()).unwrap_or(5));
    let out = a.get("out").map(PathBuf::from);
    if let Some(o) = &out {
        std::fs::create_dir_all(o)?;
    }
    let calls = cases.len() * models.len() * modes.len();
    eprintln!("{} questions x {} models x {} modes = {calls} model calls, {}s apart", cases.len(), models.len(), modes.len(), delay.as_secs());

    let http = reqwest::Client::new();
    let base_ctx = persistent(&memory);
    let mut summary: Vec<String> = Vec::new();
    let mut rows: Vec<String> = Vec::new();
    for model in &models {
        let llm = Arc::new(OpenAiCompat::new(http.clone(), base, key, model)?.with_attempts(3));
        for mode in &modes {
            let (mut pass, mut errors) = (0usize, 0usize);
            let mut by_kind: std::collections::BTreeMap<String, (usize, usize)> = Default::default();
            for c in &cases {
                let mut ctx = base_ctx.clone();
                if *mode == "grounded" {
                    let g = zerobrain::brain::reference::grounding_for(data_dir.as_ref().unwrap(), &c.q);
                    if !g.is_empty() {
                        ctx.push_str("\n\n");
                        ctx.push_str(&g);
                    }
                }
                let agent = Agent::new(llm.clone(), vec![], vec![key.clone()]);
                let r = agent.respond_or_delegate(&c.q, &ctx).await;
                let (verdict, answer) = match &r {
                    // the same code-enforced wording rule the bot applies before replying
                    Ok(Turn::Answer(s)) => {
                        let s = zerobrain::brain::reference::with_rate_disclaimer(s);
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
    if let Some(o) = out {
        let f = o.join(format!("eval-{}.jsonl", chrono::Utc::now().format("%Y%m%d-%H%M%S")));
        std::fs::write(&f, rows.join("\n") + "\n")?;
        println!("answers: {}", f.display());
    }
    Ok(())
}
