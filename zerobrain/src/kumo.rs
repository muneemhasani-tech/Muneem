//! /fairprice and /sold (SANDBOX, off unless KUMO_PYTHON is set): a fair asking price per sqft for a flat, from
//! the flats MRA has seen, with NVIDIA's Kumo Tabular model on the laptop's CPU (edge/sandbox/kumo/fair_price.py).
//!
//! The learning loop: Kumo learns from the rows it is handed each time it is asked, so every /sold adds a real
//! price to the private flats file and the next answer is better. Each estimate is logged; when a /sold matches an
//! earlier estimate (same area, size within 5%), the miss is recorded, and /fairprice shows the typical miss of the
//! last checks, so it is plain whether Kumo is earning its place. The flats file holds MRA prices: it stays in the
//! daemon's data folder and never goes to the repo or any model API.

use anyhow::{anyhow, Context, Result};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

pub struct Kumo {
    pub python: String,
    pub script: PathBuf,
    pub dir: PathBuf,
}

/// Area names he uses, to the codes the flats file uses.
pub const AREAS: &[(&str, &[&str])] = &[
    ("GU", &["gulshan", "gu"]),
    ("BN", &["banani", "bn"]),
    ("BD", &["baridhara", "bd", "diplomatic"]),
    ("BS", &["bashundhara", "bs"]),
    ("DH", &["dhanmondi", "dh"]),
    ("UT", &["uttara", "ut"]),
    ("PU", &["purbachal", "pu"]),
];

pub fn area_code(word: &str) -> Option<&'static str> {
    let w = word.trim().trim_matches(|c: char| !c.is_alphanumeric()).to_lowercase();
    AREAS.iter().find(|(_, names)| names.iter().any(|n| *n == w)).map(|(c, _)| *c)
}

pub fn area_name(code: &str) -> String {
    let n = AREAS.iter().find(|(c, _)| *c == code).map(|(_, n)| n[0]).unwrap_or(code);
    let mut c = n.chars();
    c.next().map(|f| f.to_uppercase().collect::<String>() + c.as_str()).unwrap_or_default()
}

/// "gulshan 2500 3.5cr", "GU 2500 sqft 3.5 crore", "banani 1800 95 lakh" -> (area code, sqft, price in taka).
pub fn parse_args(arg: &str) -> Result<(String, f64, Option<f64>)> {
    let words: Vec<String> = arg.split_whitespace().map(|w| w.to_lowercase().replace(',', "")).collect();
    let area = words.iter().find_map(|w| area_code(w)).ok_or_else(|| {
        anyhow!("which area? I know {}", AREAS.iter().map(|(c, _)| area_name(c)).collect::<Vec<_>>().join(", "))
    })?;
    let mut nums: Vec<(f64, Option<String>)> = Vec::new();
    for (i, w) in words.iter().enumerate() {
        let digits: String = w.chars().take_while(|c| c.is_ascii_digit() || *c == '.').collect();
        let Ok(n) = digits.parse::<f64>() else { continue };
        let rest = &w[digits.len()..];
        let unit = if !rest.is_empty() { Some(rest.to_string()) } else { words.get(i + 1).cloned() };
        nums.push((n, unit));
    }
    let is_sqft = |u: &Option<String>| u.as_deref().is_some_and(|u| u.starts_with("sq") || u == "sft");
    let money = |n: f64, u: &Option<String>| match u.as_deref() {
        Some(u) if u.starts_with("cr") => Some(n * 10_000_000.0),
        Some(u) if u.starts_with("lak") || u.starts_with("lac") || u == "l" => Some(n * 100_000.0),
        _ if n >= 100_000.0 => Some(n),
        _ => None,
    };
    let sqft_i = nums.iter().position(|(n, u)| is_sqft(u) && *n >= 200.0).or_else(|| nums.iter().position(|(n, u)| (200.0..=20_000.0).contains(n) && money(*n, u).is_none()));
    let sqft = sqft_i.map(|i| nums[i].0).ok_or_else(|| anyhow!("how many sqft? e.g. /fairprice gulshan 2500"))?;
    let price = nums.iter().enumerate().filter(|(i, _)| Some(*i) != sqft_i).find_map(|(_, (n, u))| money(*n, u));
    Ok((area.to_string(), sqft, price))
}

pub fn taka(v: f64) -> String {
    if v >= 10_000_000.0 {
        format!("৳{:.2} crore", v / 10_000_000.0)
    } else if v >= 100_000.0 {
        format!("৳{:.1} lakh", v / 100_000.0)
    } else {
        let s = format!("{:.0}", v);
        let mut out = String::new();
        for (i, c) in s.chars().rev().enumerate() {
            if i > 0 && i % 3 == 0 {
                out.push(',');
            }
            out.push(c);
        }
        format!("৳{}", out.chars().rev().collect::<String>())
    }
}

#[derive(Debug, Clone, Default, Deserialize, PartialEq)]
pub struct Estimate {
    pub n: u32,
    pub area_n: u32,
    pub model: String,
    pub rate_mid: Option<f64>,
    pub rate_low: Option<f64>,
    pub rate_high: Option<f64>,
    #[serde(default)]
    pub kumo_error: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
struct LogLine {
    at: i64,
    kind: String,
    area: String,
    sqft: f64,
    rate: f64,
    #[serde(default)]
    miss: Option<f64>,
}

impl Kumo {
    pub fn from_config(cfg: &crate::config::Config) -> Option<Kumo> {
        let python = cfg.kumo_python.clone()?;
        Some(Kumo { python, script: cfg.kumo_script.clone(), dir: cfg.data_dir.join("kumo") })
    }

    pub fn flats(&self) -> PathBuf {
        self.dir.join("flats.txt")
    }

    fn log(&self) -> PathBuf {
        self.dir.join("checks.jsonl")
    }

    pub async fn estimate(&self, area: &str, sqft: f64) -> Result<Estimate> {
        if !self.flats().exists() {
            return Err(anyhow!("no flats to learn from yet: add some with /sold <area> <sqft> <price>"));
        }
        let out = tokio::time::timeout(
            std::time::Duration::from_secs(300),
            tokio::process::Command::new(&self.python)
                .arg(&self.script)
                .arg(self.flats())
                .arg(area)
                .arg(format!("{sqft}"))
                .env_remove("TELEGRAM_BOT_TOKEN")
                .env_remove("LLM_API_KEY")
                .env_remove("EDGE_KEY")
                .kill_on_drop(true)
                .output(),
        )
        .await
        .map_err(|_| anyhow!("Kumo took over 5 minutes"))?
        .with_context(|| format!("could not start {}", self.python))?;
        if !out.status.success() {
            return Err(anyhow!("the price script failed: {}", String::from_utf8_lossy(&out.stderr).chars().rev().take(200).collect::<String>().chars().rev().collect::<String>()));
        }
        let e: Estimate = serde_json::from_slice(&out.stdout).context("the price script printed no answer")?;
        if let Some(rate) = e.rate_mid {
            self.append_log(&LogLine { at: chrono::Utc::now().timestamp_millis(), kind: "estimate".into(), area: area.into(), sqft, rate, miss: None });
        }
        Ok(e)
    }

    fn append_log(&self, l: &LogLine) {
        use std::io::Write;
        let _ = std::fs::create_dir_all(&self.dir);
        if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(self.log()) {
            let _ = writeln!(f, "{}", serde_json::to_string(l).unwrap_or_default());
        }
    }

    fn read_log(&self) -> Vec<LogLine> {
        std::fs::read_to_string(self.log()).unwrap_or_default().lines().filter_map(|l| serde_json::from_str(l).ok()).collect()
    }

    /// A real price: added to the flats file (so the next estimate learns from it), and checked against the
    /// last estimate for the same area and a size within 5%. Returns how far that estimate was off (share).
    pub fn sold(&self, area: &str, sqft: f64, price: f64) -> Result<Option<f64>> {
        use std::io::Write;
        std::fs::create_dir_all(&self.dir)?;
        let mut f = std::fs::OpenOptions::new().create(true).append(true).open(self.flats())?;
        writeln!(f, "{area},{sqft:.0},{:.0},1", price / 1000.0)?;
        let rate = price / sqft;
        let last = self.read_log().into_iter().rev().find(|l| l.kind == "estimate" && l.area == area && (l.sqft - sqft).abs() <= sqft * 0.05);
        let miss = last.map(|l| (l.rate - rate).abs() / rate);
        self.append_log(&LogLine { at: chrono::Utc::now().timestamp_millis(), kind: "sold".into(), area: area.into(), sqft, rate, miss });
        Ok(miss)
    }

    /// (checks, typical miss) over the last 10 sold flats that had an estimate.
    pub fn accuracy(&self) -> Option<(usize, f64)> {
        let mut m: Vec<f64> = self.read_log().into_iter().filter_map(|l| l.miss).collect();
        let m: Vec<f64> = m.split_off(m.len().saturating_sub(10));
        if m.is_empty() {
            return None;
        }
        let mut s = m.clone();
        s.sort_by(|a, b| a.partial_cmp(b).unwrap());
        Some((m.len(), s[s.len() / 2]))
    }
}

/// The reply to /fairprice, in plain words.
pub fn reply(area: &str, sqft: f64, asking: Option<f64>, e: &Estimate, acc: Option<(usize, f64)>) -> String {
    let Some(mid) = e.rate_mid else { return "I couldn't work out a price: there are no flats to compare with yet.".into() };
    let mut s = format!("🏷 Fair price for {:.0} sqft in {}: about {} ({} a sqft).", sqft, area_name(area), taka(mid * sqft), taka(mid));
    if let (Some(lo), Some(hi)) = (e.rate_low, e.rate_high) {
        s.push_str(&format!("\nLikely range: {} to {}.", taka(lo * sqft), taka(hi * sqft)));
    }
    if let Some(a) = asking {
        let diff = (a - mid * sqft) / (mid * sqft) * 100.0;
        let word = if diff.abs() < 5.0 { "about right".to_string() } else if diff > 0.0 { format!("{diff:.0}% above") } else { format!("{:.0}% below", -diff) };
        s.push_str(&format!("\nAsking {} is {}.", taka(a), word));
    }
    let how = if e.model == "kumo" { format!("NVIDIA Kumo, from {} flats", e.n) } else { format!("the area average of {} flats (Kumo isn't working yet)", e.area_n) };
    s.push_str(&format!("\nWorked out with {how}."));
    if let Some((n, miss)) = acc {
        s.push_str(&format!(" Its last {n} checks against real prices missed by {:.0}% on average.", miss * 100.0));
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_way_he_writes_it() {
        assert_eq!(parse_args("gulshan 2500 3.5cr").unwrap(), ("GU".into(), 2500.0, Some(35_000_000.0)));
        assert_eq!(parse_args("Banani 1,800 sqft 95 lakh").unwrap(), ("BN".into(), 1800.0, Some(9_500_000.0)));
        assert_eq!(parse_args("DH 1500").unwrap(), ("DH".into(), 1500.0, None));
        assert_eq!(parse_args("uttara 2160 14000000").unwrap(), ("UT".into(), 2160.0, Some(14_000_000.0)));
        assert!(parse_args("mirpur 1500").is_err());
        assert!(parse_args("gulshan").is_err());
    }

    #[test]
    fn money_in_lakh_and_crore() {
        assert_eq!(taka(35_000_000.0), "৳3.50 crore");
        assert_eq!(taka(9_500_000.0), "৳95.0 lakh");
        assert_eq!(taka(11875.0), "৳11,875");
    }

    #[test]
    fn the_reply_says_whether_the_asking_price_is_fair() {
        let e = Estimate { n: 49, area_n: 7, model: "kumo".into(), rate_mid: Some(12_000.0), rate_low: Some(10_000.0), rate_high: Some(14_000.0), kumo_error: None };
        let r = reply("GU", 2500.0, Some(36_000_000.0), &e, Some((4, 0.11)));
        assert!(r.contains("about ৳3.00 crore"), "{r}");
        assert!(r.contains("Asking ৳3.60 crore is 20% above."), "{r}");
        assert!(r.contains("NVIDIA Kumo, from 49 flats"));
        assert!(r.contains("missed by 11%"));
        let m = Estimate { model: "median".into(), ..e };
        assert!(reply("GU", 2500.0, None, &m, None).contains("Kumo isn't working yet"));
    }

    #[test]
    fn a_sold_flat_teaches_the_next_estimate_and_checks_the_last_one() {
        let d = tempfile::tempdir().unwrap();
        let k = Kumo { python: "python3".into(), script: "x".into(), dir: d.path().join("kumo") };
        k.append_log(&LogLine { at: 1, kind: "estimate".into(), area: "GU".into(), sqft: 2500.0, rate: 12_000.0, miss: None });
        let miss = k.sold("GU", 2450.0, 2450.0 * 10_000.0).unwrap().unwrap();
        assert!((miss - 0.2).abs() < 1e-9);
        assert!(std::fs::read_to_string(k.flats()).unwrap().contains("GU,2450,24500,1"));
        assert_eq!(k.accuracy(), Some((1, miss)));
        // a flat of another size is not a check of that estimate
        assert_eq!(k.sold("GU", 4000.0, 40_000_000.0).unwrap(), None);
    }
}
