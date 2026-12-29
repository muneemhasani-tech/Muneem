//! Per-skill schedule with its own UTC offset (the MRA jobs run on Dhaka time whatever TZ_OFFSET_MINUTES is).
//! A run fires at most once per local day, only at/after `time`, never before `not_before`, and only if the
//! daemon is at most `catchup_minutes` late (a restart at 11 PM does not fire the 4 PM job).

use anyhow::{anyhow, Result};
use chrono::{DateTime, Datelike, Duration, NaiveDate, NaiveTime, Utc, Weekday};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

#[derive(Deserialize, Clone, Debug)]
pub struct ScheduleSpec {
    /// "daily", "mon-fri", "fri", "mon,wed,fri"
    pub days: String,
    /// "HH:MM" local to `tz_offset_minutes`
    pub time: String,
    #[serde(default)]
    pub tz_offset_minutes: i32,
    /// Never fire earlier than this local time ("15:00").
    #[serde(default)]
    pub not_before: Option<String>,
    #[serde(default = "thirty")]
    pub catchup_minutes: i64,
}

fn thirty() -> i64 {
    30
}

fn parse_time(s: &str) -> Result<NaiveTime> {
    NaiveTime::parse_from_str(s, "%H:%M").map_err(|_| anyhow!("time '{s}' must be HH:MM"))
}

fn weekday(s: &str) -> Option<Weekday> {
    Some(match s.trim().to_lowercase().as_str() {
        "mon" => Weekday::Mon,
        "tue" => Weekday::Tue,
        "wed" => Weekday::Wed,
        "thu" => Weekday::Thu,
        "fri" => Weekday::Fri,
        "sat" => Weekday::Sat,
        "sun" => Weekday::Sun,
        _ => return None,
    })
}

impl ScheduleSpec {
    pub fn day_set(&self) -> Result<Vec<Weekday>> {
        let d = self.days.trim().to_lowercase();
        if d == "daily" {
            return Ok(vec![Weekday::Mon, Weekday::Tue, Weekday::Wed, Weekday::Thu, Weekday::Fri, Weekday::Sat, Weekday::Sun]);
        }
        if let Some((a, b)) = d.split_once('-') {
            let (a, b) = (weekday(a).ok_or_else(|| anyhow!("bad day '{a}'"))?, weekday(b).ok_or_else(|| anyhow!("bad day '{b}'"))?);
            let (mut out, mut c) = (vec![a], a);
            while c != b && out.len() < 7 {
                c = c.succ();
                out.push(c);
            }
            return Ok(out);
        }
        d.split(',').map(|x| weekday(x).ok_or_else(|| anyhow!("bad day '{x}'"))).collect()
    }

    pub fn validate(&self) -> Result<()> {
        parse_time(&self.time)?;
        if let Some(n) = &self.not_before {
            parse_time(n)?;
        }
        self.day_set()?;
        if self.tz_offset_minutes.abs() > 14 * 60 || !(1..=600).contains(&self.catchup_minutes) {
            return Err(anyhow!("tz_offset_minutes must be within ±840 and catchup_minutes 1-600"));
        }
        Ok(())
    }

    pub fn local(&self, now: DateTime<Utc>) -> chrono::NaiveDateTime {
        (now + Duration::minutes(self.tz_offset_minutes as i64)).naive_utc()
    }

    /// Should the scheduled run fire now?
    pub fn is_due(&self, now: DateTime<Utc>, last_run: Option<NaiveDate>) -> bool {
        if self.validate().is_err() {
            return false; // belt and braces: an invalid spec never fires, even if it bypassed the loader
        }
        let (Ok(at), Ok(days)) = (parse_time(&self.time), self.day_set()) else { return false };
        let l = self.local(now);
        if last_run == Some(l.date()) || !days.contains(&l.date().weekday()) {
            return false;
        }
        if let Some(nb) = self.not_before.as_deref().and_then(|s| parse_time(s).ok()) {
            if l.time() < nb {
                return false;
            }
        }
        let late = l.time().signed_duration_since(at);
        late >= Duration::zero() && late <= Duration::minutes(self.catchup_minutes)
    }
}

/// Owner switches and last-run dates, persisted in `<skills dir>/state.json`.
#[derive(Serialize, Deserialize, Default, Clone, Debug)]
pub struct SkillState {
    #[serde(default)]
    pub enabled: BTreeMap<String, bool>,
    #[serde(default)]
    pub last_run: BTreeMap<String, String>,
    #[serde(skip)]
    path: PathBuf,
}

impl SkillState {
    pub fn load(dir: &Path) -> SkillState {
        let path = dir.join("state.json");
        let mut s: SkillState = std::fs::read_to_string(&path).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default();
        s.path = path;
        s
    }
    pub fn save(&self) {
        if let Some(p) = self.path.parent() {
            let _ = std::fs::create_dir_all(p);
        }
        let tmp = self.path.with_extension("tmp");
        if let Ok(t) = serde_json::to_string_pretty(self) {
            if std::fs::write(&tmp, t).is_ok() {
                let _ = std::fs::rename(&tmp, &self.path);
            }
        }
    }
    pub fn is_enabled(&self, name: &str) -> bool {
        self.enabled.get(name).copied().unwrap_or(false) // schedules are opt-in
    }
    pub fn last(&self, name: &str) -> Option<NaiveDate> {
        self.last_run.get(name).and_then(|d| d.parse().ok())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    fn spec(days: &str, time: &str, nb: Option<&str>) -> ScheduleSpec {
        ScheduleSpec { days: days.into(), time: time.into(), tz_offset_minutes: 360, not_before: nb.map(String::from), catchup_minutes: 30 }
    }
    // Dhaka = UTC+6. 2026-12-07 is a Monday.
    fn dhaka(d: u32, h: u32, m: u32) -> DateTime<Utc> {
        Utc.with_ymd_and_hms(2026, 12, d, h, m, 0).unwrap() - Duration::hours(6)
    }

    #[test]
    fn fires_once_at_the_time_in_its_own_timezone() {
        let s = spec("daily", "16:04", Some("15:00"));
        assert!(!s.is_due(dhaka(7, 16, 3), None));
        assert!(s.is_due(dhaka(7, 16, 4), None));
        assert!(s.is_due(dhaka(7, 16, 30), None));
        assert!(!s.is_due(dhaka(7, 16, 40), None), "past the catch-up window");
        assert!(!s.is_due(dhaka(7, 16, 10), Some(NaiveDate::from_ymd_opt(2026, 12, 7).unwrap())), "already ran today");
        assert!(s.is_due(dhaka(8, 16, 10), Some(NaiveDate::from_ymd_opt(2026, 12, 7).unwrap())));
    }

    #[test]
    fn never_before_the_not_before_time_and_respects_weekdays() {
        let early = spec("daily", "09:00", Some("15:00"));
        assert!(!early.is_due(dhaka(7, 9, 5), None), "nothing before 3 PM");
        let fri = spec("fri", "20:28", None);
        assert!(!fri.is_due(dhaka(7, 20, 30), None), "Monday");
        assert!(fri.is_due(dhaka(11, 20, 30), None), "Friday 2026-12-11");
        let wk = spec("mon-fri", "10:00", None);
        assert!(wk.is_due(dhaka(7, 10, 0), None) && !wk.is_due(dhaka(12, 10, 0), None), "Saturday");
        assert_eq!(spec("mon,wed", "1:00", None).day_set().unwrap().len(), 2);
    }

    #[test]
    fn invalid_specs_are_rejected() {
        for bad in [spec("someday", "10:00", None), spec("daily", "25:00", None), spec("daily", "10:00", Some("x")), spec("mon-xyz", "10:00", None)] {
            assert!(bad.validate().is_err());
        }
        assert!(spec("mon-fri", "10:00", None).validate().is_ok());
    }

    #[test]
    fn state_round_trips_and_schedules_are_opt_in() {
        let d = tempfile::tempdir().unwrap();
        let mut s = SkillState::load(d.path());
        assert!(!s.is_enabled("x"));
        s.enabled.insert("x".into(), true);
        s.last_run.insert("x".into(), "2026-12-07".into());
        s.save();
        let s2 = SkillState::load(d.path());
        assert!(s2.is_enabled("x") && s2.last("x") == NaiveDate::from_ymd_opt(2026, 12, 7));
    }
    #[test]
    fn written_posts_still_run_when_the_laptop_wakes_late_but_not_at_night() {
        // the laptop was asleep at 3 PM on 25-29 Dec and woke later: the posts must still come that day, before 10 PM
        let j: serde_json::Value = serde_json::from_str(include_str!("../../skills/mra-written-posts/skill.json")).unwrap();
        let s: ScheduleSpec = serde_json::from_value(j["schedule"].clone()).unwrap();
        s.validate().unwrap();
        assert!(!s.is_due(dhaka(7, 14, 59), None));
        assert!(s.is_due(dhaka(7, 15, 40), None), "woke at 3:40 PM");
        assert!(s.is_due(dhaka(7, 21, 55), None), "woke at 9:55 PM");
        assert!(!s.is_due(dhaka(7, 22, 5), None), "nothing after 10 PM");
        assert!(!s.is_due(dhaka(7, 18, 0), Some(NaiveDate::from_ymd_opt(2026, 12, 7).unwrap())), "once a day");
    }
}
