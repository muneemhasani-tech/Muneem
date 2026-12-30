//! Department chiefs' R&D sync (edge/src/chief.ts, CONTRACT 1 and 2). The nightly `mra-rnd-<dept>` skill runs in
//! Claude Code, which has no EDGE_KEY (it is removed from its environment), so the daemon carries the files:
//!   - sends each new summary `DATA_DIR/rnd/<dept>/<YYYY-MM-DD>.json` to POST /edge/rnd, then writes a
//!     `<YYYY-MM-DD>.sent` marker next to it ("ok", or "refused: <why>" so a bad file is never retried forever);
//!   - every few hours fetches GET /edge/rnd/radar?dept=<dept> into `DATA_DIR/rnd/<dept>/radar.json`, which the
//!     next run reads as data.
//! Off unless RND_SYNC=on. NOTE (30 Dec 2026): written on the chiefs branch without compiling (only the laptop
//! agent runs cargo); compile and run its tests before merging.

use anyhow::{anyhow, Result};
use std::path::{Path, PathBuf};
use std::time::Duration;

pub const DEPTS: &[&str] = &["leads", "content", "seo", "ads", "land", "ops"];
/// The cloud refuses bigger bodies (chief.ts onRnd).
pub const MAX_SUMMARY_BYTES: u64 = 12_000;

pub fn enabled() -> bool {
    std::env::var("RND_SYNC").map(|v| v.trim().eq_ignore_ascii_case("on")).unwrap_or(false)
}

fn is_day(s: &str) -> bool {
    s.len() == 10 && s.chars().enumerate().all(|(i, c)| if i == 4 || i == 7 { c == '-' } else { c.is_ascii_digit() })
}

/// Summaries Claude Code wrote that have no `.sent` marker yet, oldest first.
pub fn unsent(data_dir: &Path) -> Vec<PathBuf> {
    let mut v = Vec::new();
    for d in DEPTS {
        let Ok(rd) = std::fs::read_dir(data_dir.join("rnd").join(d)) else { continue };
        for e in rd.flatten() {
            let p = e.path();
            let stem_ok = p.file_stem().and_then(|s| s.to_str()).is_some_and(is_day);
            let json = p.extension().and_then(|x| x.to_str()) == Some("json");
            if stem_ok && json && !p.with_extension("sent").exists() {
                v.push(p);
            }
        }
    }
    v.sort_by(|a, b| a.file_name().cmp(&b.file_name()));
    v
}

fn mark(p: &Path, what: &str) -> Result<()> {
    std::fs::write(p.with_extension("sent"), what)?;
    Ok(())
}

/// Send the new summaries; with `pull_radar`, also refresh each department's radar file. Ok(n) = summaries sent.
pub async fn sync(http: &reqwest::Client, edge_url: &str, key: &str, data_dir: &Path, pull_radar: bool) -> Result<usize> {
    let base = edge_url.trim_end_matches('/');
    let mut sent = 0;
    for p in unsent(data_dir) {
        if std::fs::metadata(&p)?.len() > MAX_SUMMARY_BYTES {
            mark(&p, "refused: too large")?;
            continue;
        }
        let body: serde_json::Value = match serde_json::from_str(&std::fs::read_to_string(&p)?) {
            Ok(v) => v,
            Err(_) => {
                mark(&p, "refused: not JSON")?;
                continue;
            }
        };
        let r = http
            .post(format!("{base}/edge/rnd"))
            .header("x-edge-key", key)
            .timeout(Duration::from_secs(30))
            .json(&body)
            .send()
            .await
            .map_err(|e| anyhow!("rnd sync failed: {}", e.without_url()))?;
        let code = r.status().as_u16();
        if r.status().is_success() {
            mark(&p, "ok")?;
            sent += 1;
        } else if code == 400 || code == 413 {
            let why: String = r.text().await.unwrap_or_default().chars().take(300).collect();
            eprintln!("rnd summary {} refused by the cloud: {why}", p.display());
            mark(&p, &format!("refused: {why}"))?;
        } else {
            return Err(anyhow!("rnd sync refused: HTTP {code}")); // retried on the next pass
        }
    }
    if pull_radar {
        for d in DEPTS {
            let r = http
                .get(format!("{base}/edge/rnd/radar?dept={d}"))
                .header("x-edge-key", key)
                .timeout(Duration::from_secs(30))
                .send()
                .await
                .map_err(|e| anyhow!("radar pull failed: {}", e.without_url()))?;
            if !r.status().is_success() {
                continue;
            }
            let v: serde_json::Value = r.json().await.map_err(|_| anyhow!("radar pull: the cloud gave no JSON"))?;
            let dir = data_dir.join("rnd").join(d);
            std::fs::create_dir_all(&dir)?;
            let tmp = dir.join("radar.json.tmp");
            std::fs::write(&tmp, serde_json::to_string_pretty(&v["items"])?)?;
            std::fs::rename(&tmp, dir.join("radar.json"))?;
        }
    }
    Ok(sent)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_dated_unsent_summaries_are_picked() {
        let d = tempfile::tempdir().unwrap();
        let seo = d.path().join("rnd").join("seo");
        std::fs::create_dir_all(&seo).unwrap();
        std::fs::write(seo.join("2026-12-29.json"), "{}").unwrap();
        std::fs::write(seo.join("2026-12-22.json"), "{}").unwrap();
        std::fs::write(seo.join("2026-12-22.sent"), "ok").unwrap();
        std::fs::write(seo.join("2026-12-29.md"), "note").unwrap();
        std::fs::write(seo.join("radar.json"), "[]").unwrap();
        std::fs::create_dir_all(d.path().join("rnd").join("finance")).unwrap();
        std::fs::write(d.path().join("rnd").join("finance").join("2026-12-29.json"), "{}").unwrap();
        let v = unsent(d.path());
        assert_eq!(v, vec![seo.join("2026-12-29.json")]);
    }

    #[test]
    fn day_names_and_switch() {
        assert!(is_day("2026-12-30"));
        for bad in ["2026-12-3", "radar", "2026_12_30", "20261230xx"] {
            assert!(!is_day(bad), "{bad}");
        }
        std::env::remove_var("RND_SYNC");
        assert!(!enabled(), "off by default");
    }
}
