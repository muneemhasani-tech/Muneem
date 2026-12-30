//! The daily manager's laptop side against a stand-in Worker (a local HTTP server): /stop pauses the cloud (and
//! retries when it can't reach it), written posts skip a cloud-drafted day, the Lead Desk land checks post only
//! found / not_found / no_match within their limits and keep no owner names, the 18:45 did-it-run check replaces
//! the duplicate reminders, and /site and /fill start nothing when they aren't set up.

mod common;

use chrono::{Timelike, Utc};
use common::*;
use std::sync::{Arc, Mutex};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

const KEY: &str = "test-edge-key-0123456789";

#[derive(Clone, Debug)]
struct Hit {
    method: String,
    path: String,
    key: String,
    body: String,
}

/// A stand-in Worker: records every request and answers with `reply(path)`.
struct Worker {
    url: String,
    hits: Arc<Mutex<Vec<Hit>>>,
}

async fn worker(reply: impl Fn(&str, &str) -> (u16, String) + Send + Sync + 'static) -> Worker {
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://127.0.0.1:{}", l.local_addr().unwrap().port());
    let hits: Arc<Mutex<Vec<Hit>>> = Default::default();
    let (h, reply) = (hits.clone(), Arc::new(reply));
    tokio::spawn(async move {
        loop {
            let Ok((mut s, _)) = l.accept().await else { return };
            let (h, reply) = (h.clone(), reply.clone());
            tokio::spawn(async move {
                let mut buf = Vec::new();
                let mut tmp = [0u8; 4096];
                let (head, body) = loop {
                    let n = s.read(&mut tmp).await.unwrap_or(0);
                    if n == 0 {
                        return;
                    }
                    buf.extend_from_slice(&tmp[..n]);
                    if let Some(i) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                        let head = String::from_utf8_lossy(&buf[..i]).to_string();
                        let len: usize = head.lines().find_map(|l| l.to_lowercase().strip_prefix("content-length:").map(|v| v.trim().parse().unwrap_or(0))).unwrap_or(0);
                        let mut body = buf[i + 4..].to_vec();
                        while body.len() < len {
                            let n = s.read(&mut tmp).await.unwrap_or(0);
                            if n == 0 {
                                break;
                            }
                            body.extend_from_slice(&tmp[..n]);
                        }
                        break (head, String::from_utf8_lossy(&body).to_string());
                    }
                };
                let first = head.lines().next().unwrap_or("").to_string();
                let mut parts = first.split_whitespace();
                let method = parts.next().unwrap_or("").to_string();
                let path = parts.next().unwrap_or("").to_string();
                let key = head.lines().find_map(|l| l.to_lowercase().starts_with("x-edge-key:").then(|| l[11..].trim().to_string())).unwrap_or_default();
                h.lock().unwrap().push(Hit { method, path: path.clone(), key, body: body.clone() });
                let (code, text) = reply(&path, &body);
                let resp = format!("HTTP/1.1 {code} X\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{text}", text.len());
                let _ = s.write_all(resp.as_bytes()).await;
            });
        }
    });
    Worker { url, hits }
}

impl Worker {
    fn hits(&self, path_start: &str) -> Vec<Hit> {
        self.hits.lock().unwrap().iter().filter(|h| h.path.starts_with(path_start)).cloned().collect()
    }
}

async fn until(mut f: impl FnMut() -> bool) {
    for _ in 0..400 {
        if f() {
            return;
        }
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
}

/// A tz offset (minutes) that makes the local time now about `hh:mm`, and that local "HH:MM".
fn tz_for(hh: u32, mm: u32) -> (i32, String) {
    let now = Utc::now();
    let utc_min = (now.hour() * 60 + now.minute()) as i32;
    let mut off = (hh * 60 + mm) as i32 - utc_min;
    while off > 840 {
        off -= 1440;
    }
    while off <= -720 {
        off += 1440;
    }
    let local = now + chrono::Duration::minutes(off as i64);
    (off, local.format("%H:%M").to_string())
}

fn meminfo(dir: &std::path::Path) -> String {
    let p = dir.join("fake-meminfo");
    std::fs::write(&p, "MemAvailable: 2048000 kB\nSwapFree: 2048000 kB\n").unwrap();
    p.display().to_string()
}

// ================= /stop reaches the cloud =================

#[tokio::test]
async fn stop_and_resume_pause_the_cloud_with_the_laptop_key() {
    let w = worker(|_, _| (200, "{\"ok\":true}".into())).await;
    let mem = tempfile::tempdir().unwrap();
    let e = env_full(|_| {}, &[("EDGE_URL", &w.url), ("EDGE_KEY", KEY), ("ZB_MEMINFO", &meminfo(mem.path()))], Scripted::new(vec![], "hi"));
    e.daemon.handle_text("/stop").await;
    until(|| !w.hits("/edge/ctl").is_empty()).await;
    let p = w.hits("/edge/ctl");
    assert_eq!((p[0].method.as_str(), p[0].key.as_str()), ("POST", KEY));
    let b: serde_json::Value = serde_json::from_str(&p[0].body).unwrap();
    assert!(b["op"] == "stop" && b["at"].as_i64().unwrap() > 0, "{b}");
    assert!(e.daemon.agent.is_stopped());
    until(|| zerobrain::cloud::pending_pause(&e.daemon.cfg.data_dir).is_none()).await;
    assert!(zerobrain::cloud::pending_pause(&e.daemon.cfg.data_dir).is_none(), "heard: nothing left to retry");
    e.daemon.handle_text("/resume").await;
    until(|| w.hits("/edge/ctl").len() >= 2).await;
    let b: serde_json::Value = serde_json::from_str(&w.hits("/edge/ctl")[1].body).unwrap();
    assert_eq!(b["op"], "resume");
}

#[tokio::test]
async fn an_unreachable_cloud_still_stops_the_laptop_and_the_pause_is_retried() {
    // a port nobody listens on
    let dead = { let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap(); format!("http://127.0.0.1:{}", l.local_addr().unwrap().port()) };
    let mem = tempfile::tempdir().unwrap();
    let e = env_full(|_| {}, &[("EDGE_URL", &dead), ("EDGE_KEY", KEY), ("ZB_MEMINFO", &meminfo(mem.path()))], Scripted::new(vec![], "hi"));
    e.daemon.handle_text("/stop").await;
    assert!(e.daemon.agent.is_stopped() && e.last().contains("Stopped everything"));
    tokio::time::sleep(std::time::Duration::from_millis(300)).await;
    assert_eq!(zerobrain::cloud::pending_pause(&e.daemon.cfg.data_dir), Some(true), "kept for the 30 s retry");
    // the cloud comes back: the retry gets through and clears the wish
    let w = worker(|_, _| (200, "{\"ok\":true}".into())).await;
    let ok = zerobrain::cloud::flush_pause(&zerobrain::cloud::Cloud::new(&w.url, KEY), &e.daemon.cfg.data_dir).await.unwrap();
    assert!(ok && zerobrain::cloud::pending_pause(&e.daemon.cfg.data_dir).is_none());
    assert_eq!(w.hits("/edge/ctl").len(), 1);
}

#[tokio::test]
async fn cloud_pause_off_sends_nothing() {
    let w = worker(|_, _| (200, "{}".into())).await;
    let mem = tempfile::tempdir().unwrap();
    let e = env_full(|_| {}, &[("EDGE_URL", &w.url), ("EDGE_KEY", KEY), ("CLOUD_PAUSE", "off"), ("ZB_MEMINFO", &meminfo(mem.path()))], Scripted::new(vec![], "hi"));
    e.daemon.handle_text("/stop").await;
    tokio::time::sleep(std::time::Duration::from_millis(200)).await;
    assert!(w.hits("/edge/ctl").is_empty() && e.daemon.agent.is_stopped());
}

#[tokio::test]
async fn a_cloud_that_stays_out_of_reach_is_told_once_and_the_retry_clears_it() {
    let up = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let u = up.clone();
    let w = worker(move |p, _| if p.starts_with("/edge/ctl") && !u.load(std::sync::atomic::Ordering::SeqCst) { (500, "{\"ok\":false}".into()) } else { (200, "{\"ok\":true}".into()) }).await;
    let mem = tempfile::tempdir().unwrap();
    let e = env_full(|_| {}, &[("EDGE_URL", &w.url), ("EDGE_KEY", KEY), ("ZB_MEMINFO", &meminfo(mem.path()))], Scripted::new(vec![], "hi"));
    e.daemon.handle_text("/stop").await;
    until(|| !w.hits("/edge/ctl").is_empty()).await;
    tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    assert!(e.daemon.agent.is_stopped(), "the laptop's own stop holds");
    let cloud = zerobrain::cloud::Cloud::new(&w.url, KEY);
    let mut retry = zerobrain::cloud::PauseRetry::default();
    let n = e.said().len();
    for _ in 0..zerobrain::cloud::TELL_AFTER_FAILS + 3 {
        e.daemon.retry_cloud_pause(&cloud, &mut retry).await;
    }
    let told: Vec<String> = e.said()[n..].to_vec();
    assert_eq!(told.len(), 1, "one line, not one every 30 s: {told:?}");
    assert_eq!(told[0], zerobrain::cloud::unreachable_line(true));
    assert!(!told[0].contains(KEY) && !told[0].contains(&w.url), "no key or address in his message");
    assert_eq!(zerobrain::cloud::pending_pause(&e.daemon.cfg.data_dir), Some(true), "still kept for the next try");
    // the cloud answers again: the next try clears the wish and says nothing more
    up.store(true, std::sync::atomic::Ordering::SeqCst);
    e.daemon.retry_cloud_pause(&cloud, &mut retry).await;
    assert!(zerobrain::cloud::pending_pause(&e.daemon.cfg.data_dir).is_none());
    assert_eq!(e.said().len(), n + 1);
    let last: serde_json::Value = serde_json::from_str(&w.hits("/edge/ctl").last().unwrap().body).unwrap();
    assert_eq!(last["op"], "stop");
    // nothing pending: a try sends nothing at all
    let before = w.hits("/edge/ctl").len();
    e.daemon.retry_cloud_pause(&cloud, &mut retry).await;
    assert_eq!(w.hits("/edge/ctl").len(), before);
    // a new wish (/resume) that can't get through is told once more, in its own words
    up.store(false, std::sync::atomic::Ordering::SeqCst);
    e.daemon.handle_text("/resume").await;
    assert!(!e.daemon.agent.is_stopped());
    tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    let m = e.said().len();
    for _ in 0..zerobrain::cloud::TELL_AFTER_FAILS {
        e.daemon.retry_cloud_pause(&cloud, &mut retry).await;
    }
    assert_eq!(e.said()[m..].to_vec(), vec![zerobrain::cloud::unreachable_line(false).to_string()]);
    assert_eq!(zerobrain::cloud::pending_pause(&e.daemon.cfg.data_dir), Some(false));
}

#[tokio::test]
async fn a_stop_sent_while_the_laptop_was_off_holds_from_the_heartbeat_and_at_start_up() {
    let at = Utc::now().timestamp_millis();
    let w = worker(move |p, _| {
        if p.starts_with("/edge/heartbeat") {
            (200, format!("{{\"ok\":true,\"log\":[],\"teach\":false,\"stopped\":true,\"stop_at\":{at}}}"))
        } else if p.starts_with("/edge/ctl") {
            (200, format!("{{\"ok\":true,\"stopped\":true,\"at\":{at},\"by\":\"telegram\",\"jobs_off\":[]}}"))
        } else {
            (200, "{\"ok\":true}".into())
        }
    })
    .await;
    // the heartbeat's answer, read by the laptop's own Telegram client, stops the laptop
    let e = env_full(|_| {}, &[("EDGE_URL", &w.url), ("EDGE_KEY", KEY)], Scripted::new(vec![], "hi"));
    let tg = zerobrain::telegram::Telegram::with_edge(reqwest::Client::new(), "1234567890:TOKEN-SECRET", 42, Some((w.url.as_str(), KEY))).unwrap();
    let (_, _, stop) = tg.heartbeat(0).await.unwrap();
    assert_eq!(stop, Some((true, at)));
    let hb = w.hits("/edge/heartbeat");
    assert_eq!((hb[0].method.as_str(), hb[0].key.as_str()), ("POST", KEY));
    let (stopped, when) = stop.unwrap();
    let n = e.said().len();
    e.daemon.honour_cloud_stop(stopped, when).await;
    assert!(e.daemon.agent.is_stopped() && e.daemon.cfg.data_dir.join("stopped").exists(), "stopped, and it holds across a restart");
    assert_eq!(e.said().len(), n, "quietly: the cloud already answered his /stop");
    assert!(w.hits("/edge/ctl").is_empty(), "nothing is sent back for the cloud's own stop");
    // at start-up the laptop asks the cloud once, before any reminder can run
    let f = env_full(|_| {}, &[("EDGE_URL", &w.url), ("EDGE_KEY", KEY)], Scripted::new(vec![], "hi"));
    f.daemon.check_cloud_stop_at_boot().await;
    assert!(f.daemon.agent.is_stopped());
    let c = w.hits("/edge/ctl");
    assert_eq!((c[0].method.as_str(), c[0].key.as_str()), ("GET", KEY));
    // a cloud that can't be reached at start-up changes nothing (fail-open) and does not hang
    let dead = { let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap(); format!("http://127.0.0.1:{}", l.local_addr().unwrap().port()) };
    let g = env_full(|_| {}, &[("EDGE_URL", &dead), ("EDGE_KEY", KEY)], Scripted::new(vec![], "hi"));
    let t0 = std::time::Instant::now();
    g.daemon.check_cloud_stop_at_boot().await;
    assert!(!g.daemon.agent.is_stopped() && t0.elapsed() < std::time::Duration::from_secs(6));
}

// ================= written posts never redo a cloud-drafted day =================

#[tokio::test]
async fn posts_after_3_pm_skip_a_day_the_cloud_already_drafted() {
    let w = worker(|p, _| if p.starts_with("/edge/manager/day") { (200, "{\"ok\":true,\"posts\":{\"by\":\"cloud\",\"at\":1,\"ids\":[]},\"waiting\":[]}".into()) } else { (200, "{}".into()) }).await;
    let (tz, hhmm) = tz_for(16, 0);
    let llm = Scripted::new(vec![], &good_json());
    let mem = tempfile::tempdir().unwrap();
    let e = env_full(
        |d| write_skill(d, "t-posts", serde_json::json!({"name":"t-posts","desc":"d","kind":"native:posts","schedule":{"days":"daily","time":hhmm,"tz_offset_minutes":tz,"catchup_minutes":30}})),
        &[("EDGE_URL", &w.url), ("EDGE_KEY", KEY), ("ZB_MEMINFO", &meminfo(mem.path()))],
        llm.clone(),
    );
    e.daemon.handle_text("/skill enable t-posts").await;
    let n = e.said().len();
    e.daemon.tick_skills().await;
    tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    let day = (Utc::now() + chrono::Duration::minutes(tz as i64)).date_naive().to_string();
    let hit = w.hits("/edge/manager/day");
    assert_eq!(hit.len(), 1);
    assert_eq!((hit[0].path.clone(), hit[0].key.as_str()), (format!("/edge/manager/day?date={day}"), KEY));
    assert_eq!(llm.calls(), 0, "no model call: the cloud did today's posts");
    assert_eq!(e.said().len(), n, "and no message");
    let j = e.daemon.runs.job_day("t-posts", &day);
    assert!(j.done && j.attempts == 0, "{j:?}");
    e.daemon.tick_skills().await;
    tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    assert_eq!(w.hits("/edge/manager/day").len(), 1, "the day is marked: not asked again");
}

#[tokio::test]
async fn posts_run_here_when_the_cloud_did_not_draft_them() {
    let w = worker(|p, _| if p.starts_with("/edge/manager/day") { (200, "{\"ok\":true,\"posts\":null,\"waiting\":[]}".into()) } else { (200, "{}".into()) }).await;
    let (tz, hhmm) = tz_for(16, 0);
    let llm = Scripted::new(vec![], &good_json());
    let mem = tempfile::tempdir().unwrap();
    let e = env_full(
        |d| write_skill(d, "t-posts", serde_json::json!({"name":"t-posts","desc":"d","kind":"native:posts","schedule":{"days":"daily","time":hhmm,"tz_offset_minutes":tz,"catchup_minutes":30}})),
        &[("EDGE_URL", &w.url), ("EDGE_KEY", KEY), ("ZB_MEMINFO", &meminfo(mem.path()))],
        llm.clone(),
    );
    e.daemon.handle_text("/skill enable t-posts").await;
    e.daemon.tick_skills().await;
    let day = (Utc::now() + chrono::Duration::minutes(tz as i64)).date_naive().to_string();
    until(|| e.daemon.runs.job_day("t-posts", &day).done).await;
    assert!(e.daemon.runs.job_day("t-posts", &day).done && llm.calls() > 0);
    // checked again before sending; the approve pack hand-off is off by default (POSTS_TO_PACK)
    until(|| w.hits("/edge/manager/day").len() >= 2).await;
    assert_eq!(w.hits("/edge/manager/day").len(), 2);
    tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    assert!(w.hits("/edge/manager/drafts").is_empty());
}

#[tokio::test]
async fn with_posts_to_pack_on_the_laptop_posts_go_to_the_approve_pack() {
    let w = worker(|p, _| if p.starts_with("/edge/manager/day") { (200, "{\"ok\":true,\"posts\":null,\"waiting\":[]}".into()) } else { (200, "{\"ok\":true}".into()) }).await;
    let (tz, hhmm) = tz_for(16, 0);
    let llm = Scripted::new(vec![], &good_json());
    let mem = tempfile::tempdir().unwrap();
    let e = env_full(
        |d| write_skill(d, "t-posts", serde_json::json!({"name":"t-posts","desc":"d","kind":"native:posts","schedule":{"days":"daily","time":hhmm,"tz_offset_minutes":tz,"catchup_minutes":30}})),
        &[("EDGE_URL", &w.url), ("EDGE_KEY", KEY), ("POSTS_TO_PACK", "on"), ("ZB_MEMINFO", &meminfo(mem.path()))],
        llm.clone(),
    );
    e.daemon.handle_text("/skill enable t-posts").await;
    e.daemon.tick_skills().await;
    let day = (Utc::now() + chrono::Duration::minutes(tz as i64)).date_naive().to_string();
    until(|| !w.hits("/edge/manager/drafts").is_empty()).await;
    let h = &w.hits("/edge/manager/drafts")[0];
    assert_eq!((h.method.as_str(), h.key.as_str()), ("POST", KEY));
    let d: serde_json::Value = serde_json::from_str(&h.body).unwrap();
    assert_eq!(d["date"], day.as_str());
    assert!(d["posts"].as_array().is_some_and(|p| !p.is_empty() && p.iter().all(|x| x.as_object().unwrap().len() == 3 && x["platform"].is_string() && x["text"].is_string())));
}

#[tokio::test]
async fn posts_made_here_are_not_sent_when_the_cloud_finished_them_meanwhile() {
    // the first look says "not done"; by the time the posts are made, the cloud has done them
    let looks = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let l2 = looks.clone();
    let w = worker(move |p, _| {
        if p.starts_with("/edge/manager/day") {
            let n = l2.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            (200, if n == 0 { "{\"ok\":true,\"posts\":null,\"waiting\":[]}" } else { "{\"ok\":true,\"posts\":{\"by\":\"cloud\",\"at\":1,\"ids\":[]},\"waiting\":[]}" }.into())
        } else {
            (200, "{}".into())
        }
    })
    .await;
    let (tz, hhmm) = tz_for(16, 0);
    let llm = Scripted::new(vec![], &good_json());
    let mem = tempfile::tempdir().unwrap();
    let e = env_full(
        |d| write_skill(d, "t-posts", serde_json::json!({"name":"t-posts","desc":"d","kind":"native:posts","schedule":{"days":"daily","time":hhmm,"tz_offset_minutes":tz,"catchup_minutes":30}})),
        &[("EDGE_URL", &w.url), ("EDGE_KEY", KEY), ("ZB_MEMINFO", &meminfo(mem.path()))],
        llm.clone(),
    );
    e.daemon.handle_text("/skill enable t-posts").await;
    let n = e.said().len();
    e.daemon.tick_skills().await;
    let day = (Utc::now() + chrono::Duration::minutes(tz as i64)).date_naive().to_string();
    until(|| e.daemon.runs.job_day("t-posts", &day).done).await;
    tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    assert!(llm.calls() > 0 && looks.load(std::sync::atomic::Ordering::SeqCst) == 2);
    assert_eq!(e.said().len(), n, "made, but not sent: the cloud's posts stand");
}

// ================= a /stop made in the cloud =================

#[tokio::test]
async fn a_newer_cloud_stop_stops_the_laptop_and_a_newer_cloud_resume_resumes_it() {
    let e = env_full(|_| {}, &[], Scripted::new(vec![], "hi"));
    let now = Utc::now().timestamp_millis();
    e.daemon.honour_cloud_stop(true, now).await;
    assert!(e.daemon.agent.is_stopped(), "the cloud's /stop holds here too");
    e.daemon.honour_cloud_stop(false, now - 60_000).await;
    assert!(e.daemon.agent.is_stopped(), "an older cloud state changes nothing");
    e.daemon.honour_cloud_stop(false, now + 1_000).await;
    assert!(!e.daemon.agent.is_stopped(), "a newer cloud /resume resumes");
}

#[tokio::test]
async fn an_older_cloud_not_stopped_never_undoes_a_local_stop_still_on_its_way() {
    let dead = { let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap(); format!("http://127.0.0.1:{}", l.local_addr().unwrap().port()) };
    let e = env_full(|_| {}, &[("EDGE_URL", &dead), ("EDGE_KEY", KEY)], Scripted::new(vec![], "hi"));
    let before = Utc::now().timestamp_millis() - 5_000;
    e.daemon.handle_text("/stop").await;
    assert_eq!(zerobrain::cloud::pending_pause(&e.daemon.cfg.data_dir), Some(true), "the cloud hasn't heard yet");
    // the heartbeat still reports the cloud's older "running" state
    e.daemon.honour_cloud_stop(false, before).await;
    assert!(e.daemon.agent.is_stopped());
    // CLOUD_PAUSE=off: the cloud's state is ignored too
    let f = env_full(|_| {}, &[("CLOUD_PAUSE", "off")], Scripted::new(vec![], "hi"));
    f.daemon.honour_cloud_stop(true, Utc::now().timestamp_millis()).await;
    assert!(!f.daemon.agent.is_stopped());
}

// ================= health figures =================

#[tokio::test]
async fn health_figures_go_to_the_cloud_every_half_hour_and_have_their_own_switch() {
    let w = worker(|_, _| (200, "{\"ok\":true}".into())).await;
    let mem = tempfile::tempdir().unwrap();
    let e = env_full(|_| {}, &[("EDGE_URL", &w.url), ("EDGE_KEY", KEY), ("ZB_MEMINFO", &meminfo(mem.path()))], Scripted::new(vec![], "hi"));
    e.daemon.tick_manager().await;
    until(|| !w.hits("/edge/manager/health").is_empty()).await;
    let h = &w.hits("/edge/manager/health")[0];
    assert_eq!(h.key, KEY);
    assert_eq!(serde_json::from_str::<serde_json::Value>(&h.body).unwrap(), serde_json::json!({"mem_avail_mb": 2000}));
    e.daemon.tick_manager().await;
    tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    assert_eq!(w.hits("/edge/manager/health").len(), 1, "not again within 30 minutes");
    let w2 = worker(|_, _| (200, "{\"ok\":true}".into())).await;
    let f = env_full(|_| {}, &[("EDGE_URL", &w2.url), ("EDGE_KEY", KEY), ("HEALTH_PUSH", "off"), ("ZB_MEMINFO", &meminfo(mem.path()))], Scripted::new(vec![], "hi"));
    f.daemon.tick_manager().await;
    tokio::time::sleep(std::time::Duration::from_millis(150)).await;
    assert!(w2.hits("/edge/manager/health").is_empty());
}

// ================= Lead Desk land checks =================

#[tokio::test]
async fn land_checks_post_only_the_verdict_within_the_limits_and_keep_no_names() {
    let mut leads: Vec<serde_json::Value> = (0..12).map(|i| serde_json::json!({"ref": 100 + i, "area": "United City", "type": "plot", "dag": format!("1906{}", i % 10), "mouza": "Boro Kathaldia"})).collect();
    leads.insert(0, serde_json::json!({"ref": 7, "area": "Bashundhara R/A", "road": "Road 5", "type": "flat", "size_katha": 5}));
    let list = serde_json::json!({ "checks": leads }).to_string();
    let w = worker(move |p, b| if p == "/edge/leads/land" && b.is_empty() { (200, list.clone()) } else { (200, "{\"ok\":true}".into()) }).await;
    let dir = tempfile::tempdir().unwrap();
    let fake = dir.path().join("fake-land.sh");
    std::fs::write(&fake, "#!/bin/sh\necho '{\"ok\":true,\"mode\":\"dag\",\"record\":\"mutation\",\"dags\":[{\"dag\":\"19064\",\"count\":1,\"khatians\":[{\"owner\":\"Fakeowner Testname\"}]}]}'\n").unwrap();
    std::env::set_var("LAND_LOOKUP_CMD", format!("sh {}", fake.display()));
    let (tz, _) = tz_for(17, 0);
    let tzs = tz.to_string();
    let e = env_full(|_| {}, &[("EDGE_URL", &w.url), ("EDGE_KEY", KEY), ("LEAD_LAND_CHECKS", "on"), ("TZ_OFFSET_MINUTES", &tzs), ("ZB_MEMINFO", &meminfo(dir.path()))], Scripted::new(vec![], "hi"));
    e.daemon.tick_land_checks();
    tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    until(|| !e.daemon.land_busy.load(std::sync::atomic::Ordering::SeqCst)).await;
    let posts: Vec<Hit> = w.hits("/edge/leads/land").into_iter().filter(|h| h.method == "POST").collect();
    let res: Vec<serde_json::Value> = posts.iter().map(|h| serde_json::from_str::<serde_json::Value>(&h.body).unwrap()["results"][0].clone()).collect();
    let words: Vec<String> = res.iter().map(|r| r["result"].as_str().unwrap().to_string()).collect();
    assert_eq!(words.iter().filter(|w| *w == "found").count(), 10, "at most 10 lookups an hour: {words:?}");
    assert!(res.iter().any(|r| r["ref"] == 7 && r["result"] == "no_match"));
    assert!(res.iter().all(|r| r.as_object().unwrap().len() == 2), "only ref and result: {res:?}");
    assert!(posts.iter().all(|h| h.method == "POST" && h.key == KEY && !h.body.contains("Fakeowner")));
    // nothing on disk holds the owner name from the record
    fn grep(d: &std::path::Path, needle: &str) -> bool {
        std::fs::read_dir(d).into_iter().flatten().flatten().any(|e| if e.path().is_dir() { grep(&e.path(), needle) } else { std::fs::read(e.path()).map(|b| String::from_utf8_lossy(&b).contains(needle)).unwrap_or(false) })
    }
    assert!(!grep(&e.daemon.cfg.data_dir, "Fakeowner"));
    // a second tick inside 30 minutes does nothing
    let n = w.hits("/edge/leads/land").len();
    e.daemon.tick_land_checks();
    tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    assert_eq!(w.hits("/edge/leads/land").len(), n);
    std::env::remove_var("LAND_LOOKUP_CMD");
}

#[tokio::test]
async fn land_checks_are_off_by_default_and_outside_the_window() {
    let w = worker(|_, _| (200, "{\"checks\":[]}".into())).await;
    let mem = tempfile::tempdir().unwrap();
    let (tz, _) = tz_for(17, 0);
    let tzs = tz.to_string();
    let e = env_full(|_| {}, &[("EDGE_URL", &w.url), ("EDGE_KEY", KEY), ("TZ_OFFSET_MINUTES", &tzs), ("ZB_MEMINFO", &meminfo(mem.path()))], Scripted::new(vec![], "hi"));
    e.daemon.tick_land_checks();
    let (tz, _) = tz_for(12, 0);
    let tzs = tz.to_string();
    let e2 = env_full(|_| {}, &[("EDGE_URL", &w.url), ("EDGE_KEY", KEY), ("LEAD_LAND_CHECKS", "on"), ("TZ_OFFSET_MINUTES", &tzs), ("ZB_MEMINFO", &meminfo(mem.path()))], Scripted::new(vec![], "hi"));
    e2.daemon.tick_land_checks();
    tokio::time::sleep(std::time::Duration::from_millis(150)).await;
    assert!(w.hits("/edge/leads").is_empty(), "off by default; 12:00 is outside 16:30-21:00");
    drop((e, e2));
}

// ================= did it run? =================

#[tokio::test]
async fn did_it_run_reports_once_and_the_duplicate_reminder_no_longer_fires() {
    let (tz, hhmm) = tz_for(19, 0);
    let tzs = tz.to_string();
    let dir = tempfile::tempdir().unwrap();
    let log = dir.path().join("TASK_LOG.md");
    std::fs::write(&log, "## T-0001 | 2000-01-01 | MRA Daily Session | old\n").unwrap();
    let logs = log.display().to_string();
    let e = env_full(
        |d| write_skill(d, "mra-chrome-helper", serde_json::json!({"name":"mra-chrome-helper","desc":"d","kind":"laptop","directive":"Time for the Chrome helper.","schedule":{"days":"daily","time":hhmm,"tz_offset_minutes":tz,"catchup_minutes":30}})),
        &[("TZ_OFFSET_MINUTES", &tzs), ("WEBSITE_DONE_LOG", &logs), ("ZB_MEMINFO", &meminfo(dir.path()))],
        Scripted::new(vec![], "hi"),
    );
    e.daemon.handle_text("/skill enable mra-chrome-helper").await;
    let n = e.said().len();
    e.daemon.tick_skills().await;
    tokio::time::sleep(std::time::Duration::from_millis(80)).await;
    assert_eq!(e.said().len(), n, "no chrome-helper reminder: {:?}", e.said());
    e.daemon.tick_did_it_run().await;
    let said: Vec<String> = e.said().into_iter().skip(n).collect();
    assert_eq!(said.len(), 1, "{said:?}");
    assert!(said[0].contains("Website session: did not run today") && said[0].contains("Chrome helper: can't tell"), "{}", said[0]);
    e.daemon.tick_did_it_run().await;
    assert_eq!(e.said().len(), n + 1, "once a day");
}

#[tokio::test]
async fn did_it_run_is_silent_when_nothing_is_known_to_be_missed() {
    let (tz, _) = tz_for(19, 0);
    let tzs = tz.to_string();
    let mem = tempfile::tempdir().unwrap();
    let e = env_full(|_| {}, &[("TZ_OFFSET_MINUTES", &tzs), ("ZB_MEMINFO", &meminfo(mem.path()))], Scripted::new(vec![], "hi"));
    let n = e.said().len();
    e.daemon.tick_did_it_run().await;
    assert_eq!(e.said().len(), n, "both can't tell: no message");
}

// ================= /site and /fill =================

#[tokio::test]
async fn site_and_fill_start_nothing_when_unset_and_run_the_helper_when_set() {
    let mem = tempfile::tempdir().unwrap();
    let e = env_full(|_| {}, &[("ZB_MEMINFO", &meminfo(mem.path()))], Scripted::new(vec![], "hi"));
    e.daemon.handle_text("/site Bashundhara block D").await;
    assert!(e.last().contains("SITE_CMD is not set") && e.last().contains("Nothing was started"), "{}", e.last());
    e.daemon.handle_text("/fill Purbachal sector 3").await;
    assert!(e.last().contains("FILL_CMD is not set"));
    let fake = mem.path().join("site.sh");
    std::fs::write(&fake, "#!/bin/sh\necho '{\"ok\":true,\"text\":\"Water 1984-2021: never under water\"}'\n").unwrap();
    let cmd = format!("sh {}", fake.display());
    let llm = Scripted::new(vec![], "hi");
    let e = env_full(|_| {}, &[("SITE_CMD", &cmd), ("ZB_MEMINFO", &meminfo(mem.path()))], llm.clone());
    e.daemon.handle_text("/site Bashundhara block D").await;
    assert_eq!(e.last(), "Water 1984-2021: never under water");
    assert_eq!(llm.calls(), 0, "0 model tokens");
}

// ================= the privacy filter on real prompts =================

#[tokio::test]
async fn real_posts_and_chat_prompts_pass_the_privacy_filter_with_figures_intact() {
    let inner = Scripted::new(vec![], &good_json());
    let llm = zerobrain::engines::Private::new(inner.clone());
    let e = env_full(|_| {}, &[], llm);
    let r = e.daemon.run_skill("mra-written-posts", "", false).await;
    assert!(r.is_ok(), "the posts prompt is not refused: {:?}", r.err());
    assert!(inner.calls() > 0);
    e.daemon.handle_text("what is 1450 sqft at BDT 12000000 per katha?").await;
    assert!(e.said().iter().all(|s| !s.contains("privacy_block")), "{:?}", e.said());
    let prompts = inner.prompts().join("\n");
    assert!(prompts.contains("1450 sqft") && prompts.contains("12000000"), "figures stay");
}
