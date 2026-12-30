//! The manager's laptop ticks (every 15 s from main): the runs log copied to the cloud, the 18:45 "did it run?"
//! check, and the Lead Desk land checks. Each has its own switch (src/manager.rs) and does nothing while stopped.

use crate::daemon::Daemon;
use crate::manager::{self, LandAsk, LandDay, Ran};
use chrono::{Duration, NaiveDate, NaiveTime, Utc};
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::Arc;

static LAST_RUNS_PUSH: AtomicI64 = AtomicI64::new(0);

impl Daemon {
    pub fn mgr_local_now(&self) -> chrono::NaiveDateTime {
        (Utc::now() + Duration::minutes(self.cfg.tz_offset_minutes as i64)).naive_utc()
    }

    pub async fn tick_manager(self: &Arc<Self>) {
        if self.agent.is_stopped() {
            return;
        }
        self.push_runs_soon();
        self.push_health_soon();
        self.tick_did_it_run().await;
        self.tick_land_checks();
    }

    /// Copy new runs-log rows to the Worker, at most once a minute.
    fn push_runs_soon(self: &Arc<Self>) {
        if !self.cfg.manager.runs_push {
            return;
        }
        let Some(cloud) = crate::cloud::Cloud::from_cfg(&self.cfg) else { return };
        let now = Utc::now().timestamp();
        if now - LAST_RUNS_PUSH.load(Ordering::SeqCst) < 60 {
            return;
        }
        LAST_RUNS_PUSH.store(now, Ordering::SeqCst);
        let today = self.mgr_local_now().date();
        let log = self.runs.clone();
        tokio::spawn(async move {
            if let Err(e) = crate::runs::push_pending(&log, &cloud, &[today - Duration::days(1), today]).await {
                eprintln!("{e}");
            }
        });
    }

    /// The laptop's free memory for the cloud's 07:30 health check, every 30 minutes (counts only).
    fn push_health_soon(self: &Arc<Self>) {
        static LAST: AtomicI64 = AtomicI64::new(0);
        if !self.cfg.manager.runs_push {
            return;
        }
        let Some(cloud) = crate::cloud::Cloud::from_cfg(&self.cfg) else { return };
        let now = Utc::now().timestamp();
        if now - LAST.load(Ordering::SeqCst) < 1800 {
            return;
        }
        LAST.store(now, Ordering::SeqCst);
        let Some((mem, _)) = crate::browserlock::memory_mb(&self.cfg.browser_lock.meminfo) else { return };
        tokio::spawn(async move {
            if let Err(e) = cloud.push_health(mem).await {
                eprintln!("{e}");
            }
        });
    }

    fn did_it_run_marker(&self, day: NaiveDate) -> std::path::PathBuf {
        self.cfg.data_dir.join("manager").join("didrun").join(format!("{day}.json"))
    }

    /// Once a day at DID_IT_RUN_AT (18:45): did the Claude desktop tasks run? One message only if one didn't.
    pub async fn tick_did_it_run(self: &Arc<Self>) {
        let m = &self.cfg.manager;
        if !m.did_it_run {
            return;
        }
        let now = self.mgr_local_now();
        if now.time() < m.did_it_run_at || now.time() >= NaiveTime::from_hms_opt(23, 0, 0).unwrap() {
            return; // quiet after 23:00; a missed check is not sent late
        }
        let day = now.date();
        let marker = self.did_it_run_marker(day);
        if marker.exists() {
            return;
        }
        let website = manager::website_ran(m.website_done_log.as_deref(), day);
        let chrome = manager::chrome_ran(m.chrome_done_dir.as_deref(), day);
        if let Some(p) = marker.parent() {
            let _ = std::fs::create_dir_all(p);
        }
        let _ = std::fs::write(&marker, serde_json::json!({ "website": website, "chrome": chrome }).to_string());
        // one row each for the scorecard: ran, missed or cant_tell (a "can't tell" is never silent there)
        for (job, r) in [("mra-website-manager", website), ("mra-chrome-helper", chrome)] {
            let class = match r {
                Ran::Yes => "ran",
                Ran::No => "missed",
                Ran::CantTell => "cant_tell",
            };
            self.runs.skip(job, &day.to_string(), Utc::now(), class);
        }
        if let Some(text) = manager::did_it_run_text(website, chrome) {
            self.reply_pub(&text).await;
        }
    }

    /// Every 30 minutes from 16:30 to 21:00 when the browser lock is free: land checks for shortlisted leads.
    pub fn tick_land_checks(self: &Arc<Self>) {
        let m = &self.cfg.manager;
        if !m.land_checks || self.land_busy.load(Ordering::SeqCst) {
            return;
        }
        let now = self.mgr_local_now();
        if !manager::in_land_window(now.time()) || crate::browserlock::holder().is_some() || crate::browserlock::owner_waiting() {
            return;
        }
        let Some(cloud) = crate::cloud::Cloud::from_cfg(&self.cfg) else { return };
        let day = now.date();
        let mut ld = LandDay::load(&self.cfg.data_dir, day);
        let ms = Utc::now().timestamp_millis();
        if ms - ld.last_tick < manager::LAND_EVERY_MIN * 60_000 || !ld.room(ms, m.land_per_hour, m.land_per_day) {
            return;
        }
        ld.last_tick = ms;
        ld.save(&self.cfg.data_dir, day);
        self.land_busy.store(true, Ordering::SeqCst);
        let d = self.clone();
        tokio::spawn(async move {
            let n = d.land_pass(&cloud, day).await;
            d.runs.skip("lead-desk-land", &day.to_string(), Utc::now(), &format!("looked_up_{n}"));
            d.land_busy.store(false, Ordering::SeqCst);
        });
    }

    /// One pass: returns how many lookups ran. Stops at the limits, on /stop, or when the owner wants the browser.
    pub async fn land_pass(self: &Arc<Self>, cloud: &crate::cloud::Cloud, day: NaiveDate) -> usize {
        let m = self.cfg.manager.clone();
        let queue = match cloud.land_queue().await {
            Ok(q) => q,
            Err(e) => {
                eprintln!("{e}");
                return 0;
            }
        };
        let mut ran = 0;
        for item in queue {
            let mut ld = LandDay::load(&self.cfg.data_dir, day);
            let rid = item.id.to_string();
            // done today, or failed twice today: not again (the daily 15 are not spent on one bad lead)
            if ld.done_ids.contains(&rid) || ld.err_ids.iter().filter(|x| **x == rid).count() >= 2 {
                continue;
            }
            if self.agent.is_stopped() || crate::browserlock::owner_waiting() || !ld.room(Utc::now().timestamp_millis(), m.land_per_hour, m.land_per_day) {
                break;
            }
            let Some(ask) = manager::land_ask(&item) else {
                if cloud.land_result(item.id, "no_match").await.is_ok() {
                    ld.no_match += 1;
                    ld.done_ids.push(rid.clone());
                    ld.save(&self.cfg.data_dir, day);
                }
                continue;
            };
            let Ok(_browser) = crate::browserlock::acquire_scheduled("lead-desk") else { break };
            let Ok(_turn) = crate::landlook::ONE_AT_A_TIME.try_lock() else { break };
            if !crate::landlook::take_slot(std::time::Instant::now(), &mut crate::landlook::RECENT.lock().unwrap()) {
                break;
            }
            ld.lookups_at.push(Utc::now().timestamp_millis());
            ld.save(&self.cfg.data_dir, day);
            ran += 1;
            // the record (with any owner name) stays in this function; only the verdict word leaves it
            let v = match &ask {
                LandAsk::Rajuk(q) => crate::rajuk::lookup_value(&crate::rajuk::parse(q)).await,
                LandAsk::Dlrms(q) => match crate::landlook::parse(q) {
                    Ok(a) => crate::landlook::lookup_value(&a).await,
                    Err(e) => Err(e),
                },
            };
            let verdict = v.ok().as_ref().and_then(manager::land_verdict);
            let mut ld = LandDay::load(&self.cfg.data_dir, day);
            match verdict {
                Some(word) if cloud.land_result(item.id, word).await.is_ok() => {
                    if word == "found" {
                        ld.found += 1;
                    } else {
                        ld.not_found += 1;
                    }
                    ld.done_ids.push(rid.clone());
                }
                _ => {
                    // tried again on a later pass (it counts against the limits), at most twice a day
                    ld.errors += 1;
                    ld.err_ids.push(rid.clone());
                }
            }
            ld.save(&self.cfg.data_dir, day);
        }
        ran
    }
}
