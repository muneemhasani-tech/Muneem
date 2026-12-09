//! llm-router against mock HTTP servers: a llama-swap stand-in (status endpoint + canned chat) and an
//! OpenAI-shaped fallback (200 on /health, canned /v1/chat/completions). No real model is loaded.

use serde_json::{json, Value};
use std::sync::{Arc, Mutex};
use zerobrain::router::{
    decide, http, load_lock, parse_meminfo_available_mb, parse_running, ram_probe_from, Decision, FixedRam, HttpUpstream, ModelState, RamProbe, RamSource, Router, SwapLock, Upstream, COLD_START_RETRY_AFTER_SECS, LAPTOP_MIN_FREE_RAM_MB,
};

const KEY: &str = "test-router-key-0123456789";
const MODEL: &str = "qwen2.5-1.5b-instruct";

#[derive(Default)]
struct Laptop {
    state: Option<&'static str>,
    status_code: u16,
    chat_calls: Vec<Value>,
}

async fn start(handler: impl Fn(http::Request) -> http::Response + Send + Sync + 'static) -> String {
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = l.local_addr().unwrap();
    let h = Arc::new(handler);
    tokio::spawn(http::serve(l, Arc::new(move |req| {
        let h = h.clone();
        async move { h(req) }
    })));
    format!("http://{addr}")
}

async fn mock_laptop(status_path: &'static str, st: Arc<Mutex<Laptop>>) -> String {
    start(move |req| {
        let mut s = st.lock().unwrap();
        match (req.method.as_str(), req.path.as_str()) {
            ("GET", p) if p == status_path => {
                if s.status_code != 200 {
                    return http::Response::error(s.status_code, "down");
                }
                let running: Vec<Value> = s.state.iter().map(|st| json!({"model": MODEL, "state": st, "ttl": 300})).collect();
                http::Response::json(200, &json!({ "running": running }))
            }
            ("POST", "/v1/chat/completions") => {
                s.chat_calls.push(serde_json::from_slice(&req.body).unwrap());
                http::Response::json(200, &json!({"object": "chat.completion", "model": MODEL, "choices": [{"index": 0, "message": {"role": "assistant", "content": "from-laptop"}, "finish_reason": "stop"}]}))
            }
            _ => http::Response::error(404, "nope"),
        }
    })
    .await
}

async fn mock_fallback(seen: Arc<Mutex<Vec<Value>>>) -> String {
    start(move |req| match (req.method.as_str(), req.path.as_str()) {
        ("GET", "/health") => http::Response::json(200, &json!({"status": "ok"})),
        ("POST", "/v1/chat/completions") => {
            seen.lock().unwrap().push(serde_json::from_slice(&req.body).unwrap());
            http::Response::json(200, &json!({"object": "chat.completion", "model": "gemini-mock", "choices": [{"index": 0, "message": {"role": "assistant", "content": "from-fallback"}, "finish_reason": "stop"}]}))
        }
        _ => http::Response::error(404, "nope"),
    })
    .await
}

fn lock(status: &str) -> SwapLock {
    SwapLock { status_endpoint: status.into(), llama_swap_version: "v280".into(), written_at: "2026-12-09T21:30:00+06:00".into() }
}

struct Env {
    router: Router,
    laptop: Arc<Mutex<Laptop>>,
    fallback_seen: Arc<Mutex<Vec<Value>>>,
}

async fn env_with(state: Option<&'static str>, ram: Arc<dyn RamProbe>, status_path: &'static str) -> Env {
    let laptop = Arc::new(Mutex::new(Laptop { state, status_code: 200, ..Default::default() }));
    let fallback_seen = Arc::new(Mutex::new(Vec::new()));
    let lbase = mock_laptop(status_path, laptop.clone()).await;
    let fbase = mock_fallback(fallback_seen.clone()).await;
    let c = reqwest::Client::new();
    let up: Arc<dyn Upstream> = Arc::new(HttpUpstream::new(c.clone(), &lbase, None));
    let fb: Arc<dyn Upstream> = Arc::new(HttpUpstream::new(c, &format!("{fbase}/v1"), Some("fb-key".into())));
    let router = Router::new(KEY, MODEL, lock(status_path), up, Some((fb, "gemini-mock".into())), ram).unwrap();
    Env { router, laptop, fallback_seen }
}

async fn env(state: Option<&'static str>, ram_mb: u64) -> Env {
    env_with(state, Arc::new(FixedRam(ram_mb)), "/running").await
}

fn req(method: &str, path: &str, auth: Option<&str>, body: Option<Value>) -> http::Request {
    let mut headers = vec![];
    if let Some(a) = auth {
        headers.push(("Authorization".to_string(), a.to_string()));
    }
    http::Request { method: method.into(), path: path.into(), headers, body: body.map(|b| b.to_string().into_bytes()).unwrap_or_default() }
}

fn chat() -> http::Request {
    req("POST", "/v1/chat/completions", Some(&format!("Bearer {KEY}")), Some(json!({"model": MODEL, "messages": [{"role": "user", "content": "hello"}]})))
}

fn body(r: &http::Response) -> Value {
    serde_json::from_slice(&r.body).unwrap()
}

fn content(r: &http::Response) -> String {
    body(r)["choices"][0]["message"]["content"].as_str().unwrap_or("").to_string()
}

#[test]
fn decision_table() {
    use ModelState::*;
    assert_eq!(decide(false, Warm, Some(8000)), Decision::Fallback("laptop unreachable"));
    assert_eq!(decide(true, Warm, Some(1023)), Decision::Fallback("free RAM below 1024 MB"));
    assert_eq!(decide(true, Warm, Some(1024)), Decision::Laptop);
    assert_eq!(decide(true, Warm, None), Decision::Fallback("free RAM below 1024 MB"), "a failed probe counts as 0 MB");
    assert_eq!(decide(true, Loading, Some(1024)), Decision::ColdStart { start_loading: false });
    assert_eq!(decide(true, Cold, Some(2500)), Decision::ColdStart { start_loading: true });
    assert!(matches!(decide(true, Cold, Some(2499)), Decision::Fallback(_)));
    assert_eq!(LAPTOP_MIN_FREE_RAM_MB, 1024);
    assert_eq!(COLD_START_RETRY_AFTER_SECS, 60);
}

#[test]
fn running_states_map_to_cold_loading_warm() {
    let v = |st: &str| json!({"running": [{"model": MODEL, "state": st}, {"model": "other", "state": "ready"}]});
    assert_eq!(parse_running(&v("ready"), MODEL), ModelState::Warm);
    assert_eq!(parse_running(&v("starting"), MODEL), ModelState::Loading);
    for st in ["stopping", "shutdown", "stopped", "weird"] {
        assert_eq!(parse_running(&v(st), MODEL), ModelState::Cold, "{st}");
    }
    assert_eq!(parse_running(&json!({"running": []}), MODEL), ModelState::Cold);
    assert_eq!(parse_running(&json!({"running": [{"model": "other", "state": "ready"}]}), MODEL), ModelState::Cold, "another model warm != ours warm");
}

#[tokio::test]
async fn bearer_auth_is_enforced_on_every_route() {
    let e = env(Some("ready"), 4000).await;
    for (m, p) in [("GET", "/health"), ("GET", "/metrics"), ("POST", "/v1/chat/completions"), ("GET", "/nope")] {
        for a in [None, Some("Bearer wrong-key-wrong-key-xx"), Some(KEY), Some("Basic abc")] {
            let r = e.router.handle(req(m, p, a, Some(json!({})))).await;
            assert_eq!(r.status, 401, "{m} {p} with {a:?}");
            assert_eq!(r.header("WWW-Authenticate"), Some("Bearer"));
        }
    }
    assert!(e.laptop.lock().unwrap().chat_calls.is_empty());
    assert_eq!(e.router.metrics().auth_rejected, 16);
}

#[tokio::test]
async fn warm_model_routes_to_the_laptop() {
    let e = env(Some("ready"), 4000).await;
    let r = e.router.handle(chat()).await;
    assert_eq!(r.status, 200);
    assert_eq!(r.header("X-Router-Route"), Some("laptop"));
    assert_eq!(content(&r), "from-laptop");
    assert_eq!(e.laptop.lock().unwrap().chat_calls.len(), 1);
    assert!(e.fallback_seen.lock().unwrap().is_empty());
}

#[tokio::test]
async fn cold_model_with_room_returns_503_retry_after_60_and_starts_one_load() {
    let e = env(None, 4000).await;
    let r = e.router.handle(chat()).await;
    assert_eq!(r.status, 503);
    assert_eq!(r.header("Retry-After"), Some("60"));
    assert_eq!(body(&r)["error"]["state"], "cold");
    // the load request reaches llama-swap (max_tokens 1); a second request while it loads starts no second load
    for _ in 0..50 {
        if !e.laptop.lock().unwrap().chat_calls.is_empty() {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
    let calls = e.laptop.lock().unwrap().chat_calls.clone();
    assert_eq!(calls.len(), 1);
    assert_eq!(calls[0]["max_tokens"], 1);
    e.laptop.lock().unwrap().state = Some("starting");
    let r2 = e.router.handle(chat()).await;
    assert_eq!((r2.status, r2.header("Retry-After")), (503, Some("60")));
    assert_eq!(body(&r2)["error"]["state"], "loading");
    assert_eq!(e.router.metrics().loads_started, 1);
    assert!(e.fallback_seen.lock().unwrap().is_empty(), "cold start never silently falls back");
    e.laptop.lock().unwrap().state = Some("ready");
    let r3 = e.router.handle(chat()).await;
    assert_eq!((r3.status, r3.header("X-Router-Route")), (200, Some("laptop")));
}

/// Stress Test 2 (RAM gate boundary), with the owner's 1024 MB rule.
#[tokio::test]
async fn stress2_ram_gate_boundary_1023_falls_back_1024_routes_to_laptop() {
    for (mb, route, text) in [(1023u64, "fallback", "from-fallback"), (1024, "laptop", "from-laptop")] {
        let probe = ram_probe_from(Some(mb.to_string())).unwrap();
        let e = env_with(Some("ready"), probe, "/running").await;
        let h = e.router.handle(req("GET", "/health", Some(&format!("Bearer {KEY}")), None)).await;
        assert_eq!(body(&h)["ram"]["source"], "env_override");
        assert_eq!(body(&h)["ram"]["free_mb"], mb);
        for _ in 0..3 {
            let r = e.router.handle(chat()).await;
            assert_eq!(r.status, 200, "{mb} MB");
            assert_eq!(r.header("X-Router-Route"), Some(route), "{mb} MB");
            assert_eq!(content(&r), text);
        }
        if route == "fallback" {
            assert_eq!(e.fallback_seen.lock().unwrap()[0]["model"], "gemini-mock", "fallback gets its own model name");
            assert!(e.laptop.lock().unwrap().chat_calls.is_empty());
        }
    }
}

#[tokio::test]
async fn cold_model_without_room_to_load_falls_back_instead_of_503() {
    let e = env(None, 2499).await;
    let r = e.router.handle(chat()).await;
    assert_eq!((r.status, r.header("X-Router-Route")), (200, Some("fallback")));
    assert_eq!(e.router.metrics().loads_started, 0);
}

#[tokio::test]
async fn unreachable_laptop_falls_back_and_records_the_error() {
    let e = env(Some("ready"), 8000).await;
    e.laptop.lock().unwrap().status_code = 500;
    let r = e.router.handle(chat()).await;
    assert_eq!((r.status, r.header("X-Router-Route")), (200, Some("fallback")));
    assert_eq!(r.header("X-Router-Reason"), Some("laptop unreachable"));
    let m = e.router.metrics();
    assert!(m.last_error.unwrap().contains("returned 500"));
    assert_eq!(m.last_successful_route.unwrap()["route"], "fallback");
}

#[tokio::test]
async fn no_fallback_configured_gives_502_with_the_reason() {
    let c = reqwest::Client::new();
    let dead: Arc<dyn Upstream> = Arc::new(HttpUpstream::new(c, "http://127.0.0.1:9", None));
    let r = Router::new(KEY, MODEL, lock("/running"), dead, None, Arc::new(FixedRam(4000))).unwrap();
    let resp = r.handle(chat()).await;
    assert_eq!(resp.status, 502);
    assert!(body(&resp)["error"]["message"].as_str().unwrap().contains("laptop unreachable"));
}

/// Stress Test 3 (lock fail-closed) + the status endpoint really comes from the lock.
#[tokio::test]
async fn stress3_status_endpoint_comes_from_llama_swap_lock() {
    let e = env_with(Some("ready"), Arc::new(FixedRam(4000)), "/custom-status").await;
    let r = e.router.handle(chat()).await;
    assert_eq!(r.header("X-Router-Route"), Some("laptop"), "router polled /custom-status from the lock, not a hardcoded /running");
}

#[test]
fn stress3_lock_missing_or_malformed_fails_closed() {
    let d = tempfile::tempdir().unwrap();
    let p = d.path().join("llama-swap.lock");
    let e = load_lock(&p).unwrap_err().to_string();
    assert!(e.contains("llama-swap.lock unreadable"), "{e}");
    let bad = [
        ("not json", "malformed"),
        (r#"{"status_endpoint":"/running","llama_swap_version":"v280"}"#, "malformed"),
        (r#"{"status_endpoint":"/running","llama_swap_version":"v280","written_at":"2026-12-09T21:30:00Z","extra":1}"#, "malformed"),
        (r#"{"status_endpoint":"running","llama_swap_version":"v280","written_at":"2026-12-09T21:30:00Z"}"#, "status_endpoint"),
        (r#"{"status_endpoint":"/running","llama_swap_version":"","written_at":"2026-12-09T21:30:00Z"}"#, "llama_swap_version"),
        (r#"{"status_endpoint":"/running","llama_swap_version":"v280","written_at":"yesterday"}"#, "RFC3339"),
    ];
    for (text, want) in bad {
        std::fs::write(&p, text).unwrap();
        let e = load_lock(&p).unwrap_err().to_string();
        assert!(e.contains(want), "{text} -> {e}");
    }
    std::fs::write(&p, "\u{feff}{\"status_endpoint\":\"/running\",\"llama_swap_version\":\"v280\",\"written_at\":\"2026-12-09T21:30:00+06:00\"}").unwrap();
    assert_eq!(load_lock(&p).unwrap(), lock("/running"));
}

#[tokio::test]
async fn health_and_metrics_report_what_the_spec_asks_for() {
    let e = env(Some("ready"), 4000).await;
    let _ = e.router.handle(chat()).await;
    let auth = format!("Bearer {KEY}");
    let h = body(&e.router.handle(req("GET", "/health", Some(&auth), None)).await);
    assert_eq!(h["status"], "ok");
    assert_eq!(h["ram"]["source"], "env_override");
    assert_eq!(h["laptop"]["state"], "warm");
    assert_eq!(h["lock"]["status_endpoint"], "/running");
    assert_eq!(h["gate"]["laptop_min_free_ram_mb"], 1024);
    let m = body(&e.router.handle(req("GET", "/metrics", Some(&auth), None)).await);
    assert_eq!(m["model_states"][MODEL], "warm");
    assert_eq!(m["queue_depth"], 0);
    assert_eq!(m["ram_probe_source"], "env_override");
    assert_eq!(m["last_successful_route"]["route"], "laptop");
    assert!(m.get("last_error").is_some());
    assert_eq!(m["counters"]["routed_laptop"], 1);
}

#[tokio::test]
async fn bad_requests_are_rejected_before_routing() {
    let e = env(Some("ready"), 4000).await;
    let auth = format!("Bearer {KEY}");
    let mut r = req("POST", "/v1/chat/completions", Some(&auth), None);
    r.body = b"[1,2]".to_vec();
    assert_eq!(e.router.handle(r).await.status, 400);
    let r = req("POST", "/v1/chat/completions", Some(&auth), Some(json!({"model": MODEL, "stream": true, "messages": []})));
    assert_eq!(e.router.handle(r).await.status, 400);
    assert_eq!(e.router.handle(req("GET", "/v1/chat/completions", Some(&auth), None)).await.status, 405);
    assert!(e.laptop.lock().unwrap().chat_calls.is_empty());
}

#[test]
fn ram_probe_env_override_and_meminfo_parsing() {
    assert!(ram_probe_from(Some("lots".into())).is_err(), "a bad override stops the router");
    assert!(ram_probe_from(Some("-1".into())).is_err());
    assert_eq!(parse_meminfo_available_mb("MemTotal: 8000000 kB\nMemAvailable:    3492648 kB\n"), Some(3410));
    assert_eq!(parse_meminfo_available_mb("MemTotal: 1 kB\n"), None);
    let rt = tokio::runtime::Builder::new_current_thread().build().unwrap();
    let r = rt.block_on(ram_probe_from(Some("1024".into())).unwrap().read());
    assert_eq!((r.free_mb, r.source), (Some(1024), RamSource::EnvOverride));
}

#[test]
fn router_refuses_a_missing_or_short_key() {
    let c = reqwest::Client::new();
    let up: Arc<dyn Upstream> = Arc::new(HttpUpstream::new(c, "http://127.0.0.1:9", None));
    assert!(Router::new("", MODEL, lock("/running"), up.clone(), None, Arc::new(FixedRam(1))).is_err());
    assert!(Router::new("short", MODEL, lock("/running"), up, None, Arc::new(FixedRam(1))).is_err());
}

/// Over real TCP through the HTTP layer, as curl would see it.
#[tokio::test]
async fn end_to_end_over_tcp() {
    let e = env(None, 4000).await;
    let router = Arc::new(e.router);
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = l.local_addr().unwrap();
    let r2 = router.clone();
    tokio::spawn(http::serve(l, Arc::new(move |req| {
        let r = r2.clone();
        async move { r.handle(req).await }
    })));
    let c = reqwest::Client::new();
    let url = format!("http://{addr}");
    assert_eq!(c.get(format!("{url}/health")).send().await.unwrap().status(), 401);
    let resp = c.post(format!("{url}/v1/chat/completions")).bearer_auth(KEY).json(&json!({"messages": [{"role": "user", "content": "hi"}]})).send().await.unwrap();
    assert_eq!(resp.status(), 503);
    assert_eq!(resp.headers().get("retry-after").unwrap(), "60");
    let big = "x".repeat(http::MAX_BODY_BYTES + 10);
    let resp = c.post(format!("{url}/v1/chat/completions")).bearer_auth(KEY).body(big).send().await;
    assert!(resp.map(|r| r.status() == 413).unwrap_or(true), "oversized body is refused");
}
