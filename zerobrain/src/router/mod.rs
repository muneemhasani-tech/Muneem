//! `llm-router`: OpenAI-compatible endpoint that sends a request to the laptop's llama-swap only when
//! `reachable AND free_ram_mb >= LAPTOP_MIN_FREE_RAM_MB AND model_warm`, answers 503 + Retry-After while a
//! model loads, and otherwise forwards to a cloud fallback. Decision table: docs/DUAL_ENGINE.md.

pub mod http;

use anyhow::{anyhow, bail, Context, Result};
use async_trait::async_trait;
use http::{Request, Response};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashSet};
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

pub const LAPTOP_MIN_FREE_RAM_MB: u64 = 1024;
/// Loading a cold ~1.1 GB model needs room for the model plus the 1024 MB headroom.
pub const WARMUP_MIN_FREE_RAM_MB: u64 = 2500;
pub const COLD_START_RETRY_AFTER_SECS: u64 = 60;
pub const FAKE_RAM_ENV: &str = "ZEROBRAIN_FAKE_FREE_RAM_MB";
const STATUS_TIMEOUT: Duration = Duration::from_secs(3);
const CHAT_TIMEOUT: Duration = Duration::from_secs(180);
const RAM_CACHE: Duration = Duration::from_secs(5);

// ---------------- llama-swap.lock ----------------

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct SwapLock {
    pub status_endpoint: String,
    pub llama_swap_version: String,
    pub written_at: String,
}

/// Fails closed: any problem with the lock file is an explicit error and the router does not start.
pub fn load_lock(path: &Path) -> Result<SwapLock> {
    let text = std::fs::read_to_string(path).map_err(|e| anyhow!("llama-swap.lock unreadable at {}: {e}", path.display()))?;
    let text = text.trim_start_matches('\u{feff}');
    let lock: SwapLock = serde_json::from_str(text).map_err(|e| anyhow!("llama-swap.lock malformed at {}: {e}", path.display()))?;
    if !lock.status_endpoint.starts_with('/') || lock.status_endpoint.contains(char::is_whitespace) {
        bail!("llama-swap.lock: status_endpoint must be a path starting with '/', got {:?}", lock.status_endpoint);
    }
    if lock.llama_swap_version.trim().is_empty() {
        bail!("llama-swap.lock: llama_swap_version is empty");
    }
    chrono::DateTime::parse_from_rfc3339(&lock.written_at).map_err(|e| anyhow!("llama-swap.lock: written_at is not RFC3339 ({:?}): {e}", lock.written_at))?;
    Ok(lock)
}

// ---------------- RAM probe ----------------

#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum RamSource {
    EnvOverride,
    OsSysinfo,
}

#[derive(Debug, Clone, Serialize)]
pub struct RamReading {
    pub free_mb: Option<u64>,
    pub source: RamSource,
    pub detail: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

#[async_trait]
pub trait RamProbe: Send + Sync {
    async fn read(&self) -> RamReading;
}

/// `ZEROBRAIN_FAKE_FREE_RAM_MB` (or a fixed value in tests).
pub struct FixedRam(pub u64);

#[async_trait]
impl RamProbe for FixedRam {
    async fn read(&self) -> RamReading {
        RamReading { free_mb: Some(self.0), source: RamSource::EnvOverride, detail: FAKE_RAM_ENV.into(), error: None }
    }
}

/// The OS: Windows available memory via powershell.exe under WSL (the models load on Windows),
/// otherwise /proc/meminfo MemAvailable. Cached for a few seconds.
pub struct OsRam {
    cache: Mutex<Option<(Instant, RamReading)>>,
}

impl OsRam {
    pub fn new() -> OsRam {
        OsRam { cache: Mutex::new(None) }
    }
}

impl Default for OsRam {
    fn default() -> Self {
        Self::new()
    }
}

pub fn under_wsl() -> bool {
    Path::new("/proc/sys/fs/binfmt_misc/WSLInterop").exists() || std::fs::read_to_string("/proc/version").map(|v| v.to_lowercase().contains("microsoft")).unwrap_or(false)
}

pub fn parse_meminfo_available_mb(meminfo: &str) -> Option<u64> {
    meminfo.lines().find(|l| l.starts_with("MemAvailable:")).and_then(|l| l.split_whitespace().nth(1)).and_then(|kb| kb.parse::<u64>().ok()).map(|kb| kb / 1024)
}

async fn windows_available_mb() -> Result<u64> {
    let fut = tokio::process::Command::new("powershell.exe")
        .args(["-NoProfile", "-NonInteractive", "-Command", "Add-Type -AssemblyName Microsoft.VisualBasic; [Console]::Out.Write([int]((New-Object Microsoft.VisualBasic.Devices.ComputerInfo).AvailablePhysicalMemory/1MB))"])
        .kill_on_drop(true)
        .output();
    let out = tokio::time::timeout(Duration::from_secs(10), fut).await.context("powershell.exe timed out")??;
    let s = String::from_utf8_lossy(&out.stdout);
    s.trim().parse::<u64>().map_err(|_| anyhow!("unexpected powershell output {:?}", s.trim()))
}

#[async_trait]
impl RamProbe for OsRam {
    async fn read(&self) -> RamReading {
        if let Some((t, r)) = self.cache.lock().unwrap().as_ref() {
            if t.elapsed() < RAM_CACHE {
                return r.clone();
            }
        }
        let r = if under_wsl() {
            match windows_available_mb().await {
                Ok(mb) => RamReading { free_mb: Some(mb), source: RamSource::OsSysinfo, detail: "windows host (GlobalMemoryStatusEx available physical)".into(), error: None },
                Err(e) => RamReading { free_mb: None, source: RamSource::OsSysinfo, detail: "windows host".into(), error: Some(e.to_string()) },
            }
        } else {
            match std::fs::read_to_string("/proc/meminfo").ok().as_deref().and_then(parse_meminfo_available_mb) {
                Some(mb) => RamReading { free_mb: Some(mb), source: RamSource::OsSysinfo, detail: "/proc/meminfo MemAvailable".into(), error: None },
                None => RamReading { free_mb: None, source: RamSource::OsSysinfo, detail: "/proc/meminfo".into(), error: Some("MemAvailable not found".into()) },
            }
        };
        *self.cache.lock().unwrap() = Some((Instant::now(), r.clone()));
        r
    }
}

/// `ZEROBRAIN_FAKE_FREE_RAM_MB` set: env override (a value that is not a whole number stops the router);
/// unset: the OS probe.
pub fn ram_probe_from(env_value: Option<String>) -> Result<Arc<dyn RamProbe>> {
    match env_value {
        Some(v) => {
            let mb: u64 = v.trim().parse().map_err(|_| anyhow!("{FAKE_RAM_ENV} must be a whole number of MB, got {v:?}"))?;
            Ok(Arc::new(FixedRam(mb)))
        }
        None => Ok(Arc::new(OsRam::new())),
    }
}

// ---------------- model state + decision ----------------

#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum ModelState {
    Cold,
    Loading,
    Warm,
}

/// llama-swap `/running`: `{"running":[{"model":..,"state":"starting|ready|stopping|..."}]}`.
pub fn parse_running(v: &Value, model: &str) -> ModelState {
    let state = v.get("running").and_then(Value::as_array).and_then(|a| a.iter().find(|e| e.get("model").and_then(Value::as_str) == Some(model))).and_then(|e| e.get("state")).and_then(Value::as_str);
    match state {
        Some("ready") => ModelState::Warm,
        Some("starting") => ModelState::Loading,
        _ => ModelState::Cold,
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Decision {
    Laptop,
    /// 503 + Retry-After; `start_loading` = also ask llama-swap to load the model.
    ColdStart { start_loading: bool },
    Fallback(&'static str),
}

pub fn decide(reachable: bool, state: ModelState, free_mb: Option<u64>) -> Decision {
    let ram = free_mb.unwrap_or(0);
    if !reachable {
        return Decision::Fallback("laptop unreachable");
    }
    if ram < LAPTOP_MIN_FREE_RAM_MB {
        return Decision::Fallback("free RAM below 1024 MB");
    }
    match state {
        ModelState::Warm => Decision::Laptop,
        ModelState::Loading => Decision::ColdStart { start_loading: false },
        ModelState::Cold if ram >= WARMUP_MIN_FREE_RAM_MB => Decision::ColdStart { start_loading: true },
        ModelState::Cold => Decision::Fallback("model cold and free RAM below 2500 MB to load it"),
    }
}

// ---------------- upstreams ----------------

#[async_trait]
pub trait Upstream: Send + Sync {
    async fn get(&self, path: &str, timeout: Duration) -> Result<(u16, Vec<u8>)>;
    async fn post_json(&self, path: &str, body: &[u8], timeout: Duration) -> Result<(u16, Vec<u8>)>;
}

pub struct HttpUpstream {
    http: reqwest::Client,
    base: String,
    key: Option<String>,
}

impl HttpUpstream {
    pub fn new(http: reqwest::Client, base: &str, key: Option<String>) -> HttpUpstream {
        HttpUpstream { http, base: base.trim_end_matches('/').into(), key: key.filter(|k| !k.is_empty()) }
    }
}

#[async_trait]
impl Upstream for HttpUpstream {
    async fn get(&self, path: &str, timeout: Duration) -> Result<(u16, Vec<u8>)> {
        let r = self.http.get(format!("{}{path}", self.base)).timeout(timeout).send().await?;
        Ok((r.status().as_u16(), r.bytes().await?.to_vec()))
    }
    async fn post_json(&self, path: &str, body: &[u8], timeout: Duration) -> Result<(u16, Vec<u8>)> {
        let mut rq = self.http.post(format!("{}{path}", self.base)).timeout(timeout).header("Content-Type", "application/json").body(body.to_vec());
        if let Some(k) = &self.key {
            rq = rq.bearer_auth(k);
        }
        let r = rq.send().await?;
        Ok((r.status().as_u16(), r.bytes().await?.to_vec()))
    }
}

/// Windows' curl.exe by full path: a systemd service has no Windows folders on its PATH, so a bare
/// "curl.exe" is not found there (checked 2026-12-10). Falls back to PATH lookup elsewhere.
pub fn curl_exe() -> &'static str {
    const FULL: &str = "/mnt/c/Windows/System32/curl.exe";
    if std::path::Path::new(FULL).exists() {
        FULL
    } else {
        "curl.exe"
    }
}

/// Windows' curl.exe through WSL interop: reaches 127.0.0.1 on the Windows side without opening a firewall port.
pub struct WinCurlUpstream {
    base: String,
}

impl WinCurlUpstream {
    pub fn new(base: &str) -> WinCurlUpstream {
        WinCurlUpstream { base: base.trim_end_matches('/').into() }
    }
    async fn run(&self, method: &str, path: &str, body: Option<&[u8]>, timeout: Duration) -> Result<(u16, Vec<u8>)> {
        use tokio::io::AsyncWriteExt;
        let secs = timeout.as_secs().max(1).to_string();
        let url = format!("{}{path}", self.base);
        let mut args = vec!["-s", "-S", "-m", secs.as_str(), "-X", method, "-w", "\n%{http_code}"];
        if body.is_some() {
            args.extend(["-H", "Content-Type: application/json", "--data-binary", "@-"]);
        }
        args.push(url.as_str());
        let mut child = tokio::process::Command::new(curl_exe()).args(&args).stdin(std::process::Stdio::piped()).stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::piped()).kill_on_drop(true).spawn().context("curl.exe (WSL interop)")?;
        let mut stdin = child.stdin.take().unwrap();
        if let Some(b) = body {
            stdin.write_all(b).await?;
        }
        drop(stdin);
        let out = tokio::time::timeout(timeout + Duration::from_secs(5), child.wait_with_output()).await.context("curl.exe timed out")??;
        let mut stdout = out.stdout;
        let nl = stdout.iter().rposition(|&b| b == b'\n').ok_or_else(|| anyhow!("curl.exe: {}", String::from_utf8_lossy(&out.stderr).trim()))?;
        let code: u16 = std::str::from_utf8(&stdout[nl + 1..]).ok().and_then(|s| s.trim().parse().ok()).unwrap_or(0);
        if code == 0 {
            bail!("curl.exe: {}", String::from_utf8_lossy(&out.stderr).trim());
        }
        stdout.truncate(nl);
        Ok((code, stdout))
    }
}

#[async_trait]
impl Upstream for WinCurlUpstream {
    async fn get(&self, path: &str, timeout: Duration) -> Result<(u16, Vec<u8>)> {
        self.run("GET", path, None, timeout).await
    }
    async fn post_json(&self, path: &str, body: &[u8], timeout: Duration) -> Result<(u16, Vec<u8>)> {
        self.run("POST", path, Some(body), timeout).await
    }
}

// ---------------- router ----------------

#[derive(Debug, Default, Serialize, Clone)]
pub struct Metrics {
    pub requests: u64,
    pub routed_laptop: u64,
    pub routed_fallback: u64,
    pub cold_start_503: u64,
    pub auth_rejected: u64,
    pub loads_started: u64,
    pub model_states: BTreeMap<String, ModelState>,
    pub last_error: Option<String>,
    pub last_successful_route: Option<Value>,
}

pub struct Router {
    key: String,
    default_model: String,
    lock: SwapLock,
    laptop: Arc<dyn Upstream>,
    fallback: Option<(Arc<dyn Upstream>, String)>,
    ram: Arc<dyn RamProbe>,
    metrics: Mutex<Metrics>,
    inflight: AtomicUsize,
    loading: Arc<Mutex<HashSet<String>>>,
}

struct Inflight<'a>(&'a AtomicUsize);
impl Drop for Inflight<'_> {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::SeqCst);
    }
}

fn keys_match(a: &str, b: &str) -> bool {
    a.len() == b.len() && a.bytes().zip(b.bytes()).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

impl Router {
    pub fn new(key: &str, default_model: &str, lock: SwapLock, laptop: Arc<dyn Upstream>, fallback: Option<(Arc<dyn Upstream>, String)>, ram: Arc<dyn RamProbe>) -> Result<Router> {
        if key.trim().len() < 16 {
            bail!("ROUTER_KEY must be set (at least 16 characters)");
        }
        Ok(Router { key: key.into(), default_model: default_model.into(), lock, laptop, fallback, ram, metrics: Mutex::new(Metrics::default()), inflight: AtomicUsize::new(0), loading: Arc::new(Mutex::new(HashSet::new())) })
    }

    pub fn metrics(&self) -> Metrics {
        self.metrics.lock().unwrap().clone()
    }

    fn authorized(&self, req: &Request) -> bool {
        req.header("Authorization").and_then(|v| v.strip_prefix("Bearer ")).is_some_and(|k| keys_match(k.trim(), &self.key))
    }

    fn note_error(&self, e: String) {
        self.metrics.lock().unwrap().last_error = Some(e);
    }

    /// (reachable, state) from the lock's status endpoint.
    async fn laptop_state(&self, model: &str) -> (bool, ModelState, Option<String>) {
        match self.laptop.get(&self.lock.status_endpoint, STATUS_TIMEOUT).await {
            Ok((200, body)) => match serde_json::from_slice::<Value>(&body) {
                Ok(v) => {
                    let st = parse_running(&v, model);
                    self.metrics.lock().unwrap().model_states.insert(model.into(), st);
                    (true, st, None)
                }
                Err(e) => (false, ModelState::Cold, Some(format!("status endpoint returned invalid JSON: {e}"))),
            },
            Ok((code, _)) => (false, ModelState::Cold, Some(format!("status endpoint {} returned {code}", self.lock.status_endpoint))),
            Err(e) => (false, ModelState::Cold, Some(format!("laptop unreachable: {e}"))),
        }
    }

    pub async fn handle(&self, req: Request) -> Response {
        self.metrics.lock().unwrap().requests += 1;
        if !self.authorized(&req) {
            self.metrics.lock().unwrap().auth_rejected += 1;
            return Response::error(401, "missing or wrong bearer token").with_header("WWW-Authenticate", "Bearer");
        }
        let path = req.path.split('?').next().unwrap_or("");
        match (req.method.as_str(), path) {
            ("GET", "/health") => self.health().await,
            ("GET", "/metrics") => self.metrics_response().await,
            ("POST", "/v1/chat/completions") => self.chat(req).await,
            (_, "/health" | "/metrics" | "/v1/chat/completions") => Response::error(405, "method not allowed"),
            _ => Response::error(404, "not found"),
        }
    }

    async fn health(&self) -> Response {
        let ram = self.ram.read().await;
        let (reachable, state, err) = self.laptop_state(&self.default_model).await;
        Response::json(
            200,
            &json!({
                "status": "ok",
                "ram": ram,
                "gate": {"laptop_min_free_ram_mb": LAPTOP_MIN_FREE_RAM_MB, "warmup_min_free_ram_mb": WARMUP_MIN_FREE_RAM_MB, "cold_start_retry_after_secs": COLD_START_RETRY_AFTER_SECS},
                "laptop": {"reachable": reachable, "model": self.default_model, "state": state, "error": err},
                "lock": self.lock,
                "fallback_configured": self.fallback.is_some(),
            }),
        )
    }

    async fn metrics_response(&self) -> Response {
        let ram = self.ram.read().await;
        let m = self.metrics();
        Response::json(
            200,
            &json!({
                "model_states": m.model_states,
                "queue_depth": self.inflight.load(Ordering::SeqCst),
                "last_error": m.last_error,
                "last_successful_route": m.last_successful_route,
                "ram_probe_source": ram.source,
                "counters": {"requests": m.requests, "routed_laptop": m.routed_laptop, "routed_fallback": m.routed_fallback, "cold_start_503": m.cold_start_503, "auth_rejected": m.auth_rejected, "loads_started": m.loads_started},
            }),
        )
    }

    fn start_loading(&self, model: &str) {
        if !self.loading.lock().unwrap().insert(model.to_string()) {
            return;
        }
        self.metrics.lock().unwrap().loads_started += 1;
        let (laptop, loading, model) = (self.laptop.clone(), self.loading.clone(), model.to_string());
        tokio::spawn(async move {
            let body = json!({"model": model, "messages": [{"role": "user", "content": "hi"}], "max_tokens": 1}).to_string();
            let _ = laptop.post_json("/v1/chat/completions", body.as_bytes(), CHAT_TIMEOUT).await;
            loading.lock().unwrap().remove(&model);
        });
    }

    async fn chat(&self, req: Request) -> Response {
        let mut body: Value = match serde_json::from_slice(&req.body) {
            Ok(v @ Value::Object(_)) => v,
            _ => return Response::error(400, "body must be a JSON object"),
        };
        if body.get("stream").and_then(Value::as_bool) == Some(true) {
            return Response::error(400, "streaming is not supported by this router");
        }
        let model = body.get("model").and_then(Value::as_str).unwrap_or(&self.default_model).to_string();
        body["model"] = json!(model);
        self.inflight.fetch_add(1, Ordering::SeqCst);
        let _guard = Inflight(&self.inflight);

        let ram = self.ram.read().await;
        let (reachable, state, err) = self.laptop_state(&model).await;
        if let Some(e) = err {
            self.note_error(e);
        }
        let decision = decide(reachable, state, ram.free_mb);
        let reason = match decision {
            Decision::Laptop => {
                let bytes = body.to_string();
                match self.laptop.post_json("/v1/chat/completions", bytes.as_bytes(), CHAT_TIMEOUT).await {
                    Ok((code, out)) if code < 500 => {
                        let mut m = self.metrics.lock().unwrap();
                        m.routed_laptop += 1;
                        if code == 200 {
                            m.last_successful_route = Some(json!({"route": "laptop", "model": model, "at": chrono::Utc::now().to_rfc3339()}));
                        }
                        return Response::raw_json(code, out).with_header("X-Router-Route", "laptop");
                    }
                    Ok((code, _)) => {
                        self.note_error(format!("laptop returned {code}"));
                        "laptop error"
                    }
                    Err(e) => {
                        self.note_error(format!("laptop request failed: {e}"));
                        "laptop error"
                    }
                }
            }
            Decision::ColdStart { start_loading } => {
                if start_loading {
                    self.start_loading(&model);
                }
                self.metrics.lock().unwrap().cold_start_503 += 1;
                let secs = COLD_START_RETRY_AFTER_SECS.to_string();
                return Response::json(503, &json!({"error": {"message": format!("model {model} is loading on the laptop; retry after {secs} s"), "code": 503, "state": state}})).with_header("Retry-After", &secs);
            }
            Decision::Fallback(r) => r,
        };
        self.forward_fallback(body, &model, reason).await
    }

    async fn forward_fallback(&self, mut body: Value, model: &str, reason: &str) -> Response {
        let Some((up, fb_model)) = &self.fallback else {
            return Response::error(502, &format!("no route for {model}: {reason}; no fallback configured"));
        };
        body["model"] = json!(fb_model);
        match up.post_json("/chat/completions", body.to_string().as_bytes(), CHAT_TIMEOUT).await {
            Ok((code, out)) => {
                let mut m = self.metrics.lock().unwrap();
                m.routed_fallback += 1;
                if code == 200 {
                    m.last_successful_route = Some(json!({"route": "fallback", "model": fb_model, "reason": reason, "at": chrono::Utc::now().to_rfc3339()}));
                } else {
                    m.last_error = Some(format!("fallback returned {code}"));
                }
                Response::raw_json(if code >= 500 { 502 } else { code }, out).with_header("X-Router-Route", "fallback").with_header("X-Router-Reason", reason)
            }
            Err(e) => {
                self.note_error(format!("fallback request failed: {e}"));
                Response::error(502, &format!("fallback failed after: {reason}")).with_header("X-Router-Route", "fallback")
            }
        }
    }
}
