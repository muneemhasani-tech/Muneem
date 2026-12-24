//! llm-router: see src/router/mod.rs and docs/DUAL_ENGINE.md.
//!
//! Env: ROUTER_KEY (required), ROUTER_LISTEN (127.0.0.1:8080), LLAMA_SWAP_LOCK (path, required),
//! LAPTOP_BASE_URL (http://127.0.0.1:8081), LAPTOP_TRANSPORT (http | wincurl), LAPTOP_DEFAULT_MODEL
//! (qwen2.5-1.5b-instruct), FALLBACK_BASE_URL / FALLBACK_API_KEY / FALLBACK_MODEL (optional),
//! ZEROBRAIN_FAKE_FREE_RAM_MB (optional override). ROUTER_ENV_FILE: optional env file read first.
//! FALLBACK_ENV_FILE: optional; LLM_BASE_URL / LLM_MODEL / LLM_API_KEY from it fill any unset FALLBACK_*.

use anyhow::{anyhow, Context, Result};
use std::sync::Arc;
use zerobrain::router::{http, load_lock, ram_probe_from, HttpUpstream, Router, Upstream, WinCurlUpstream, FAKE_RAM_ENV};

fn env(k: &str) -> Option<String> {
    std::env::var(k).ok().filter(|v| !v.trim().is_empty())
}

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<()> {
    if let Some(f) = env("ROUTER_ENV_FILE") {
        dotenvy::from_path(&f).with_context(|| format!("ROUTER_ENV_FILE {f}"))?;
    }
    let key = env("ROUTER_KEY").ok_or_else(|| anyhow!("ROUTER_KEY is not set: the router never runs without auth"))?;
    let lock_path = env("LLAMA_SWAP_LOCK").ok_or_else(|| anyhow!("LLAMA_SWAP_LOCK is not set"))?;
    let lock = load_lock(std::path::Path::new(&lock_path))?;
    let ram = ram_probe_from(env(FAKE_RAM_ENV))?;
    let http_client = reqwest::Client::new();
    let base = env("LAPTOP_BASE_URL").unwrap_or_else(|| "http://127.0.0.1:8081".into());
    let laptop: Arc<dyn Upstream> = match env("LAPTOP_TRANSPORT").as_deref().unwrap_or("http") {
        "http" => Arc::new(HttpUpstream::new(http_client.clone(), &base, None)),
        "wincurl" => Arc::new(WinCurlUpstream::new(&base)),
        other => return Err(anyhow!("LAPTOP_TRANSPORT must be http or wincurl, got {other:?}")),
    };
    // FALLBACK_ENV_FILE: zerobrain's .env; only LLM_BASE_URL / LLM_MODEL / LLM_API_KEY are read from it
    // (the Gemini settings), so the key lives in one file and nothing else from it reaches this process.
    let mut from_file = std::collections::HashMap::new();
    if let Some(f) = env("FALLBACK_ENV_FILE") {
        for item in dotenvy::from_path_iter(&f).with_context(|| format!("FALLBACK_ENV_FILE {f}"))? {
            let (k, v) = item?;
            if matches!(k.as_str(), "LLM_BASE_URL" | "LLM_MODEL" | "LLM_API_KEY") {
                from_file.insert(k, v);
            }
        }
    }
    let pick = |own: &str, llm: &str| env(own).or_else(|| from_file.get(llm).cloned().filter(|v| !v.trim().is_empty()));
    let fallback = match (pick("FALLBACK_BASE_URL", "LLM_BASE_URL"), pick("FALLBACK_MODEL", "LLM_MODEL")) {
        (Some(b), Some(m)) => Some((Arc::new(HttpUpstream::new(http_client, &b, pick("FALLBACK_API_KEY", "LLM_API_KEY"))) as Arc<dyn Upstream>, m)),
        (None, None) => None,
        _ => return Err(anyhow!("set both FALLBACK_BASE_URL and FALLBACK_MODEL, or neither")),
    };
    drop(from_file);
    std::env::remove_var("ROUTER_KEY");
    std::env::remove_var("FALLBACK_API_KEY");
    let model = env("LAPTOP_DEFAULT_MODEL").unwrap_or_else(|| "qwen2.5-1.5b-instruct".into());
    let router = Arc::new(Router::new(&key, &model, lock.clone(), laptop, fallback, ram)?);
    let listen = env("ROUTER_LISTEN").unwrap_or_else(|| "127.0.0.1:8080".into());
    let listener = tokio::net::TcpListener::bind(&listen).await.with_context(|| format!("bind {listen}"))?;
    eprintln!("llm-router on {listen}: llama-swap {} status {} via {base}", lock.llama_swap_version, lock.status_endpoint);
    http::serve(listener, Arc::new(move |req| {
        let r = router.clone();
        async move { r.handle(req).await }
    }))
    .await;
    Ok(())
}
