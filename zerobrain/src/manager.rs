//! The daily manager's laptop side: its switches, the 18:45 "did it run?" check for the Claude desktop tasks,
//! and the Lead Desk land checks (16:30-21:00). Every automatic part has its own switch; counts only, no
//! customer text, and no owner names from land records are ever kept.

use chrono::{NaiveDate, NaiveTime};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

/// The two reminders that duplicate Claude desktop tasks: with the did-it-run check on they don't fire; the
/// check reports them instead.
pub const CHECKED_NOT_REMINDED: &[&str] = &["mra-chrome-helper", "mra-website-manager"];

#[derive(Clone, Debug)]
pub struct ManagerCfg {
    /// CLOUD_PAUSE (default on): /stop and /resume also pause and resume the cloud Worker.
    pub cloud_pause: bool,
    /// RUNS_PUSH (default on): runs-log rows go to the Worker's manager_runs.
    pub runs_push: bool,
    /// POSTS_CLOUD_CHECK (default on): written posts at/after 15:00 first ask the Worker whether it drafted them.
    pub posts_cloud_check: bool,
    /// POSTS_TO_PACK (default off): the laptop's checked written posts also go to the cloud's approve pack
    /// (/edge/manager/drafts, which marks the day done). Off because the laptop still sends its own approve
    /// messages: with the pack on too he would see each post twice.
    pub posts_to_pack: bool,
    /// HEALTH_PUSH (default on): the laptop's free memory goes to the cloud's 07:30 health check every 30 min.
    pub health_push: bool,
    /// LEAD_LAND_CHECKS (default off): the Lead Desk land checks every 30 min, 16:30-21:00.
    pub land_checks: bool,
    pub land_per_hour: usize,
    pub land_per_day: usize,
    /// DID_IT_RUN (default on): the 18:45 check, which replaces the two duplicate reminders.
    pub did_it_run: bool,
    pub did_it_run_at: NaiveTime,
    /// WEBSITE_DONE_LOG: the MRA TASK_LOG.md the website session writes to (unset = "can't tell").
    pub website_done_log: Option<PathBuf>,
    /// CHROME_DONE_DIR: a folder holding the chrome helper's laptop-YYYY-MM-DD-chrome.md notes (unset = "can't tell").
    pub chrome_done_dir: Option<PathBuf>,
    /// SITE_CMD / FILL_CMD: the satellite helpers (unset = the command says it isn't set up; nothing starts).
    pub site_cmd: Option<String>,
    pub fill_cmd: Option<String>,
    /// HEAVY_RESERVE_TOKENS (default 45000): what one running headless job is assumed to use until it reports.
    pub heavy_reserve_tokens: u64,
}

fn on(v: &HashMap<String, String>, k: &str, default: bool) -> bool {
    match v.get(k).map(|s| s.trim().to_lowercase()) {
        Some(s) if ["off", "false", "0", "no"].contains(&s.as_str()) => false,
        Some(s) if ["on", "true", "1", "yes"].contains(&s.as_str()) => true,
        _ => default,
    }
}

impl ManagerCfg {
    pub fn from_map(v: &HashMap<String, String>) -> ManagerCfg {
        let get = |k: &str| v.get(k).map(|s| s.trim().to_string()).filter(|s| !s.is_empty());
        ManagerCfg {
            cloud_pause: on(v, "CLOUD_PAUSE", true),
            runs_push: on(v, "RUNS_PUSH", true),
            posts_cloud_check: on(v, "POSTS_CLOUD_CHECK", true),
            posts_to_pack: on(v, "POSTS_TO_PACK", false),
            health_push: on(v, "HEALTH_PUSH", true),
            land_checks: on(v, "LEAD_LAND_CHECKS", false),
            land_per_hour: get("LEAD_LAND_PER_HOUR").and_then(|s| s.parse().ok()).unwrap_or(10).min(10),
            land_per_day: get("LEAD_LAND_PER_DAY").and_then(|s| s.parse().ok()).unwrap_or(15).min(15),
            did_it_run: on(v, "DID_IT_RUN", true),
            did_it_run_at: get("DID_IT_RUN_AT").and_then(|s| NaiveTime::parse_from_str(&s, "%H:%M").ok()).unwrap_or(NaiveTime::from_hms_opt(18, 45, 0).unwrap()),
            website_done_log: get("WEBSITE_DONE_LOG").map(PathBuf::from),
            chrome_done_dir: get("CHROME_DONE_DIR").map(PathBuf::from),
            site_cmd: get("SITE_CMD"),
            fill_cmd: get("FILL_CMD"),
            heavy_reserve_tokens: get("HEAVY_RESERVE_TOKENS").and_then(|s| s.parse().ok()).unwrap_or(45_000),
        }
    }
}

impl Default for ManagerCfg {
    fn default() -> ManagerCfg {
        ManagerCfg::from_map(&HashMap::new())
    }
}

// ---------- did it run? ----------

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Ran {
    Yes,
    No,
    CantTell,
}

/// The website session ran today if MRA's task log has an entry dated today from the daily session.
pub fn website_ran(log: Option<&Path>, day: NaiveDate) -> Ran {
    let Some(p) = log else { return Ran::CantTell };
    let Ok(t) = std::fs::read_to_string(p) else { return Ran::CantTell };
    let want = format!("| {day} | MRA Daily Session |");
    if t.lines().any(|l| l.starts_with("## T-") && l.contains(&want)) {
        Ran::Yes
    } else {
        Ran::No
    }
}

/// The chrome helper ran today if its ops-ledger note for today is in the folder.
pub fn chrome_ran(dir: Option<&Path>, day: NaiveDate) -> Ran {
    let Some(d) = dir else { return Ran::CantTell };
    if !d.is_dir() {
        return Ran::CantTell;
    }
    if d.join(format!("laptop-{day}-chrome.md")).exists() {
        Ran::Yes
    } else {
        Ran::No
    }
}

/// One short message, only when something did not run. None = nothing to tell him.
pub fn did_it_run_text(website: Ran, chrome: Ran) -> Option<String> {
    if website != Ran::No && chrome != Ran::No {
        return None;
    }
    let word = |r: Ran| match r {
        Ran::Yes => "ran ✅",
        Ran::No => "did not run today ⚠️",
        Ran::CantTell => "can't tell (no record I can read)",
    };
    Some(format!("🕡 Did it run?\n• Website session: {}\n• Chrome helper: {}\nIf one didn't run, open Claude on the laptop and start it there.", word(website), word(chrome)))
}

// ---------- Lead Desk land checks ----------

/// The window and the pace: every 30 minutes from 16:30 to 21:00 local.
pub fn in_land_window(t: NaiveTime) -> bool {
    t >= NaiveTime::from_hms_opt(16, 30, 0).unwrap() && t < NaiveTime::from_hms_opt(21, 0, 0).unwrap()
}
pub const LAND_EVERY_MIN: i64 = 30;

/// Counts kept on disk (`<data>/manager/landq/<day>.json`): when each lookup started, and how each ended. Lead ids
/// are hashes of a public link; no names, no record text.
#[derive(Debug, Default, Clone, Serialize, Deserialize, PartialEq)]
pub struct LandDay {
    pub lookups_at: Vec<i64>,
    pub found: u32,
    pub not_found: u32,
    pub no_match: u32,
    pub errors: u32,
    pub done_ids: Vec<String>,
    #[serde(default)]
    pub err_ids: Vec<String>,
    pub last_tick: i64,
}

impl LandDay {
    pub fn path(data_dir: &Path, day: NaiveDate) -> PathBuf {
        data_dir.join("manager").join("landq").join(format!("{day}.json"))
    }
    pub fn load(data_dir: &Path, day: NaiveDate) -> LandDay {
        std::fs::read_to_string(Self::path(data_dir, day)).ok().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default()
    }
    pub fn save(&self, data_dir: &Path, day: NaiveDate) {
        let p = Self::path(data_dir, day);
        if let Some(d) = p.parent() {
            let _ = std::fs::create_dir_all(d);
        }
        let _ = std::fs::write(p, serde_json::to_string(self).unwrap_or_default());
    }
    /// Room for one more lookup now (≤ per_hour in the last hour, ≤ per_day today)?
    pub fn room(&self, now_ms: i64, per_hour: usize, per_day: usize) -> bool {
        let hour = self.lookups_at.iter().filter(|t| now_ms - **t < 3_600_000).count();
        hour < per_hour && self.lookups_at.len() < per_day
    }
}

/// What one lead asks the land records: a RAJUK plot or a DLRMS dag. None = the lead can't be looked up.
#[derive(Debug, Clone, PartialEq)]
pub enum LandAsk {
    Rajuk(String),
    Dlrms(String),
}

pub fn land_ask(l: &crate::cloud::LandItem) -> Option<LandAsk> {
    let clean = |s: &Option<String>| s.as_deref().map(|x| x.trim().to_string()).filter(|x| !x.is_empty() && x.len() < 80 && !x.contains('\n'));
    let area = clean(&l.area)?;
    if let Some(plot) = clean(&l.plot_no) {
        let road = clean(&l.road).map(|r| r.to_lowercase().trim_start_matches("road").trim().to_string()).unwrap_or_default();
        let q = format!("{area} road {road} plot {plot}");
        if crate::rajuk::is_rajuk(&q) && !road.is_empty() && crate::rajuk::missing(&crate::rajuk::parse(&q)).is_empty() {
            return Some(LandAsk::Rajuk(q));
        }
    }
    let dag = clean(&l.dag)?;
    let mouza = clean(&l.mouza)?;
    let q = format!("{area} mutation mouza {mouza} dag {dag}");
    crate::landlook::parse(&q).ok().map(|_| LandAsk::Dlrms(q))
}

/// found / not_found from a lookup's JSON. Only this word leaves the laptop; the JSON (owner names) is dropped.
pub fn land_verdict(v: &serde_json::Value) -> Option<&'static str> {
    if v["ok"] != true || v["setup"] == true {
        return None; // the site failed or the helper isn't set up: try again another time
    }
    if let Some(dags) = v["dags"].as_array() {
        return Some(if dags.iter().any(|d| d["count"].as_u64().unwrap_or(0) > 0) { "found" } else { "not_found" });
    }
    if let Some(f) = v["found"].as_bool() {
        return Some(if f { "found" } else { "not_found" });
    }
    let has = |k: &str| v[k].as_array().is_some_and(|a| !a.is_empty());
    Some(if has("owners") || has("records") || has("rows") || has("results") { "found" } else { "not_found" })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn did_it_run_reads_the_ledgers_or_says_cant_tell() {
        let d = tempfile::tempdir().unwrap();
        let day: NaiveDate = "2026-12-30".parse().unwrap();
        let log = d.path().join("TASK_LOG.md");
        std::fs::write(&log, "## T-0124 | 2026-12-29 | MRA Daily Session | x\n").unwrap();
        assert_eq!(website_ran(Some(&log), day), Ran::No);
        std::fs::write(&log, "## T-0125 | 2026-12-30 | MRA Daily Session | x\n").unwrap();
        assert_eq!(website_ran(Some(&log), day), Ran::Yes);
        assert_eq!(website_ran(None, day), Ran::CantTell);
        assert_eq!(website_ran(Some(&d.path().join("missing")), day), Ran::CantTell);
        assert_eq!(chrome_ran(Some(d.path()), day), Ran::No);
        std::fs::write(d.path().join("laptop-2026-12-30-chrome.md"), "laptop: x").unwrap();
        assert_eq!(chrome_ran(Some(d.path()), day), Ran::Yes);
        assert_eq!(chrome_ran(None, day), Ran::CantTell);
        assert!(did_it_run_text(Ran::Yes, Ran::CantTell).is_none(), "nothing to tell: no message");
        let t = did_it_run_text(Ran::No, Ran::CantTell).unwrap();
        assert!(t.contains("did not run today") && t.contains("can't tell") && t.lines().count() <= 4);
    }

    #[test]
    fn land_window_limits_and_asks() {
        let t = |s: &str| NaiveTime::parse_from_str(s, "%H:%M").unwrap();
        assert!(!in_land_window(t("16:29")) && in_land_window(t("16:30")) && in_land_window(t("20:59")) && !in_land_window(t("21:00")));
        let mut d = LandDay::default();
        let now = 10_000_000_000i64;
        for i in 0..10 {
            d.lookups_at.push(now - i * 60_000);
        }
        assert!(!d.room(now, 10, 15), "10 an hour");
        assert!(d.room(now + 3_600_000, 10, 15));
        for i in 0..5 {
            d.lookups_at.push(now + 3_700_000 + i);
        }
        assert!(!d.room(now + 9_000_000, 10, 15), "15 a day");
        let item = |area: &str, road: Option<&str>, plot: Option<&str>, dag: Option<&str>, mouza: Option<&str>| crate::cloud::LandItem { id: 1, area: Some(area.into()), road: road.map(Into::into), plot_no: plot.map(Into::into), dag: dag.map(Into::into), mouza: mouza.map(Into::into), ..Default::default() };
        assert_eq!(land_ask(&item("Uttara sector 4", Some("Road 13"), Some("22"), None, None)), Some(LandAsk::Rajuk("Uttara sector 4 road 13 plot 22".into())));
        assert_eq!(land_ask(&item("United City", None, None, Some("19064"), Some("Boro Kathaldia"))), Some(LandAsk::Dlrms("United City mutation mouza Boro Kathaldia dag 19064".into())));
        assert_eq!(land_ask(&item("Bashundhara R/A", Some("Road 5"), None, None, None)), None);
        assert_eq!(land_verdict(&serde_json::json!({"ok": true, "found": true, "owners": ["x"]})), Some("found"));
        assert_eq!(land_verdict(&serde_json::json!({"ok": true, "found": false})), Some("not_found"));
        assert_eq!(land_verdict(&serde_json::json!({"ok": false, "error": "slow"})), None);
    }

    #[test]
    fn switches_and_defaults() {
        let c = ManagerCfg::default();
        assert!(c.cloud_pause && c.runs_push && c.posts_cloud_check && c.did_it_run && c.health_push && !c.land_checks && !c.posts_to_pack);
        assert!(c.site_cmd.is_none() && c.fill_cmd.is_none());
        let m: HashMap<String, String> = [("LEAD_LAND_CHECKS", "on"), ("LEAD_LAND_PER_HOUR", "50"), ("CLOUD_PAUSE", "off")].into_iter().map(|(a, b)| (a.to_string(), b.to_string())).collect();
        let c = ManagerCfg::from_map(&m);
        assert!(c.land_checks && !c.cloud_pause && c.land_per_hour == 10, "the hourly cap can't be raised past 10");
    }
}
