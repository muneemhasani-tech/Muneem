//! One browser at a time (research-safe-dayplan.md section 1e). Every job that starts Chromium (landlook,
//! plotfind, RAJUK, the Lead Desk land checks) and the design drawing take `<data>/manager/browser.lock` first.
//! Taking it is atomic (create-new); a lock whose process is gone, or that is older than 15 minutes (no job runs
//! that long), is cleared. Before a browser job the laptop also needs MemAvailable >= 1,200 MB and SwapFree >=
//! 1,000 MB. The owner goes first: his lookups wait up to 2 minutes for the lock, and scheduled jobs give way
//! while he waits. Switch: BROWSER_LOCK=off (default on) skips the lock and the memory check.

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;
use std::time::Duration;

pub const STALE_AFTER_SECS: i64 = 15 * 60;
pub const OWNER_WAIT_SECS: u64 = 120;

#[derive(Clone, Debug)]
pub struct Settings {
    pub on: bool,
    pub dir: PathBuf,
    pub meminfo: PathBuf,
    pub min_mem_mb: u64,
    pub min_swap_mb: u64,
}

impl Default for Settings {
    fn default() -> Settings {
        // unconfigured (no daemon, e.g. a unit test): off; the daemon configures it from its settings
        Settings { on: false, dir: std::env::temp_dir().join("zerobrain-manager"), meminfo: PathBuf::from("/proc/meminfo"), min_mem_mb: 1200, min_swap_mb: 1000 }
    }
}

impl Settings {
    pub fn from_map(v: &std::collections::HashMap<String, String>, data_dir: &Path) -> Settings {
        let get = |k: &str| v.get(k).map(|s| s.trim().to_string()).filter(|s| !s.is_empty());
        Settings {
            on: !matches!(get("BROWSER_LOCK").unwrap_or_default().to_lowercase().as_str(), "off" | "false" | "0" | "no"),
            dir: data_dir.join("manager"),
            meminfo: get("ZB_MEMINFO").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("/proc/meminfo")),
            min_mem_mb: get("BROWSER_MIN_MEM_MB").and_then(|s| s.parse().ok()).unwrap_or(1200),
            min_swap_mb: get("BROWSER_MIN_SWAP_MB").and_then(|s| s.parse().ok()).unwrap_or(1000),
        }
    }
}

static SETTINGS: Mutex<Option<Settings>> = Mutex::new(None);
static OWNER_WAITING: AtomicUsize = AtomicUsize::new(0);

/// Set once by the daemon (tests may set it again).
pub fn configure(s: Settings) {
    *SETTINGS.lock().unwrap() = Some(s);
}
pub fn settings() -> Settings {
    SETTINGS.lock().unwrap().clone().unwrap_or_default()
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Holder {
    job: String,
    pid: u32,
    started: i64,
    #[serde(default)]
    owner: bool,
}

/// Why a browser job may not start now (plain words for the owner).
#[derive(Debug, Clone, PartialEq)]
pub enum Refused {
    Busy(String),
    LowMemory { mem_mb: u64, swap_mb: u64 },
    OwnerFirst,
}
impl std::fmt::Display for Refused {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Refused::Busy(job) => write!(f, "another browser job ({job}) is still running"),
            Refused::LowMemory { mem_mb, swap_mb } => write!(f, "the laptop is short of memory right now ({mem_mb} MB free, {swap_mb} MB swap free)"),
            Refused::OwnerFirst => write!(f, "the owner's own lookup goes first"),
        }
    }
}

/// Held while a browser job runs; the lock file goes when it drops.
pub struct Guard {
    path: Option<PathBuf>,
}
impl Drop for Guard {
    fn drop(&mut self) {
        if let Some(p) = &self.path {
            let _ = std::fs::remove_file(p);
        }
    }
}

fn lock_path(s: &Settings) -> PathBuf {
    s.dir.join("browser.lock")
}

fn pid_alive(pid: u32) -> bool {
    if pid == std::process::id() {
        return true;
    }
    Path::new(&format!("/proc/{pid}")).exists() || !Path::new("/proc/self").exists()
}

/// Memory now, in MB: (MemAvailable, SwapFree). None when /proc/meminfo (or ZB_MEMINFO) can't be read.
pub fn memory_mb(meminfo: &Path) -> Option<(u64, u64)> {
    let t = std::fs::read_to_string(meminfo).ok()?;
    let kb = |k: &str| t.lines().find(|l| l.starts_with(k)).and_then(|l| l.split_whitespace().nth(1)).and_then(|n| n.parse::<u64>().ok());
    Some((kb("MemAvailable:")? / 1024, kb("SwapFree:").unwrap_or(0) / 1024))
}

pub fn memory_ok(s: &Settings) -> Result<(), Refused> {
    match memory_mb(&s.meminfo) {
        Some((m, sw)) if m < s.min_mem_mb || sw < s.min_swap_mb => Err(Refused::LowMemory { mem_mb: m, swap_mb: sw }),
        // unreadable: not a Linux box (a test machine); nothing to measure
        _ => Ok(()),
    }
}

/// Is the lock held by a live job right now? Clears a stale one.
pub fn holder() -> Option<String> {
    let s = settings();
    if !s.on {
        return None;
    }
    current(&s).map(|h| h.job)
}

fn current(s: &Settings) -> Option<Holder> {
    let p = lock_path(s);
    let raw = std::fs::read_to_string(&p).ok()?;
    let h: Holder = match serde_json::from_str(&raw) {
        Ok(h) => h,
        Err(_) => {
            // half-written or junk: only trust it for a few seconds
            let young = std::fs::metadata(&p).ok().and_then(|m| m.modified().ok()).and_then(|m| m.elapsed().ok()).is_some_and(|e| e.as_secs() < 5);
            if young {
                return Some(Holder { job: "starting".into(), pid: 0, started: 0, owner: false });
            }
            let _ = std::fs::remove_file(&p);
            return None;
        }
    };
    let age = chrono::Utc::now().timestamp() - h.started;
    if !pid_alive(h.pid) || age > STALE_AFTER_SECS {
        let _ = std::fs::remove_file(&p);
        return None;
    }
    Some(h)
}

fn try_take(s: &Settings, job: &str, owner: bool) -> Result<Guard, Refused> {
    let p = lock_path(s);
    let _ = std::fs::create_dir_all(&s.dir);
    if let Some(h) = current(s) {
        return Err(Refused::Busy(h.job));
    }
    match std::fs::OpenOptions::new().write(true).create_new(true).open(&p) {
        Ok(mut f) => {
            use std::io::Write;
            let h = Holder { job: job.chars().take(40).collect(), pid: std::process::id(), started: chrono::Utc::now().timestamp(), owner };
            let _ = f.write_all(serde_json::to_string(&h).unwrap_or_default().as_bytes());
            Ok(Guard { path: Some(p) })
        }
        Err(_) => Err(Refused::Busy(current(s).map(|h| h.job).unwrap_or_else(|| "another job".into()))),
    }
}

/// Does the owner have a lookup waiting? Scheduled jobs check this between items and give way.
pub fn owner_waiting() -> bool {
    OWNER_WAITING.load(Ordering::SeqCst) > 0
}

struct Waiting;
impl Drop for Waiting {
    fn drop(&mut self) {
        OWNER_WAITING.fetch_sub(1, Ordering::SeqCst);
    }
}

/// The owner's own browser job: waits its turn (up to `wait`), then the memory check.
pub async fn acquire_owner(job: &str, wait: Duration) -> Result<Guard, Refused> {
    acquire_owner_inner(job, wait, true).await
}

/// The same turn-taking for work that needs no Chromium (the design drawing is pure Rust): no memory check.
pub async fn acquire_owner_lock_only(job: &str, wait: Duration) -> Result<Guard, Refused> {
    acquire_owner_inner(job, wait, false).await
}

async fn acquire_owner_inner(job: &str, wait: Duration, check_mem: bool) -> Result<Guard, Refused> {
    let s = settings();
    if !s.on {
        return Ok(Guard { path: None });
    }
    OWNER_WAITING.fetch_add(1, Ordering::SeqCst);
    let _w = Waiting;
    let until = std::time::Instant::now() + wait;
    loop {
        match try_take(&s, job, true) {
            Ok(g) => {
                if check_mem {
                    memory_ok(&s)?;
                }
                return Ok(g);
            }
            Err(e) if std::time::Instant::now() >= until => return Err(e),
            Err(_) => tokio::time::sleep(Duration::from_millis(500)).await,
        }
    }
}

/// A scheduled job: never waits. Refused while the lock is held, while the owner waits, or on low memory.
pub fn acquire_scheduled(job: &str) -> Result<Guard, Refused> {
    let s = settings();
    if !s.on {
        return Ok(Guard { path: None });
    }
    if owner_waiting() {
        return Err(Refused::OwnerFirst);
    }
    memory_ok(&s)?;
    try_take(&s, job, false)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn meminfo(dir: &Path, mem_kb: u64, swap_kb: u64) -> PathBuf {
        let p = dir.join("meminfo");
        std::fs::write(&p, format!("MemTotal: 2463000 kB\nMemFree: 100 kB\nMemAvailable: {mem_kb} kB\nSwapTotal: 2097148 kB\nSwapFree: {swap_kb} kB\n")).unwrap();
        p
    }

    /// leave the global settings off for the other tests
    struct Reset;
    impl Drop for Reset {
        fn drop(&mut self) {
            configure(Settings::default());
        }
    }

    fn set(dir: &Path, mem_mb: u64, swap_mb: u64) {
        configure(Settings { on: true, dir: dir.join("manager"), meminfo: meminfo(dir, mem_mb * 1024, swap_mb * 1024), min_mem_mb: 1200, min_swap_mb: 1000 });
    }

    #[tokio::test]
    async fn one_browser_at_a_time_and_the_lock_goes_when_the_job_ends() {
        let _t = crate::landlook::TEST_TURN.lock().await;
        let _r = Reset;
        let d = tempfile::tempdir().unwrap();
        set(d.path(), 2000, 1900);
        let g = acquire_scheduled("landq").unwrap();
        assert_eq!(holder().as_deref(), Some("landq"));
        assert!(matches!(acquire_scheduled("design"), Err(Refused::Busy(j)) if j == "landq"));
        assert!(acquire_owner("landlook", Duration::from_millis(600)).await.is_err(), "the owner waits, then hears it is busy");
        drop(g);
        assert!(holder().is_none());
        assert!(acquire_scheduled("design").is_ok());
    }

    #[tokio::test]
    async fn low_memory_refuses_a_browser_job() {
        let _t = crate::landlook::TEST_TURN.lock().await;
        let _r = Reset;
        let d = tempfile::tempdir().unwrap();
        set(d.path(), 1100, 1900);
        assert!(matches!(acquire_scheduled("landq"), Err(Refused::LowMemory { mem_mb: 1100, .. })));
        set(d.path(), 2000, 900);
        assert!(matches!(acquire_owner("landlook", Duration::from_millis(10)).await, Err(Refused::LowMemory { swap_mb: 900, .. })));
        assert!(holder().is_none(), "a refused job leaves no lock behind");
    }

    #[tokio::test]
    async fn a_stale_lock_is_cleared_and_the_owner_goes_first() {
        let _t = crate::landlook::TEST_TURN.lock().await;
        let _r = Reset;
        let d = tempfile::tempdir().unwrap();
        set(d.path(), 2000, 1900);
        let s = settings();
        std::fs::create_dir_all(&s.dir).unwrap();
        std::fs::write(lock_path(&s), serde_json::json!({"job":"old","pid":std::process::id(),"started": chrono::Utc::now().timestamp() - 16 * 60}).to_string()).unwrap();
        assert!(holder().is_none(), "older than 15 minutes");
        // the owner waits for a scheduled job, which gives way to him between items
        let g = acquire_scheduled("landq").unwrap();
        let owner = tokio::spawn(acquire_owner("landlook", Duration::from_secs(5)));
        tokio::time::sleep(Duration::from_millis(100)).await;
        assert!(owner_waiting());
        assert_eq!(acquire_scheduled("landq-next").err(), Some(Refused::OwnerFirst));
        drop(g);
        let og = owner.await.unwrap();
        assert!(og.is_ok());
        assert!(!owner_waiting());
    }

    #[test]
    fn switched_off_means_no_lock_and_no_memory_check() {
        let d = tempfile::tempdir().unwrap();
        let s = Settings { on: false, dir: d.path().join("m"), meminfo: meminfo(d.path(), 10, 10), min_mem_mb: 1200, min_swap_mb: 1000 };
        let m: std::collections::HashMap<String, String> = [("BROWSER_LOCK".to_string(), "off".to_string())].into();
        assert!(!Settings::from_map(&m, d.path()).on);
        assert_eq!(memory_mb(&s.meminfo), Some((0, 0)));
    }
}
