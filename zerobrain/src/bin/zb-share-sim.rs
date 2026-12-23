//! Zero-token check of the tap-to-open share links (docs/ACTING.md item 1) over the real daily drafts, plus a few
//! made-up hard cases (Bangla, the longest posts, symbols). Reads the posts log only: no Telegram, no model, no
//! browser, nothing written. Safe to run by hand.
//!
//! cargo run --release --bin zb-share-sim [path/to/posts_log.jsonl]

fn main() -> anyhow::Result<()> {
    let path = std::env::args().nth(1).unwrap_or_else(|| format!("{}/zb/data/skills/mra-written-posts/posts_log.jsonl", std::env::var("HOME").unwrap_or_default()));
    let raw = std::fs::read_to_string(&path).map_err(|e| anyhow::anyhow!("could not read {path}: {e}"))?;
    let real: Vec<(String, String, String)> = raw
        .lines()
        .filter_map(|l| serde_json::from_str::<serde_json::Value>(l).ok())
        .filter_map(|v| Some((v["id"].as_str()?.to_string(), v["platform"].as_str()?.to_string(), v["text"].as_str()?.to_string())))
        .collect();
    println!("Real drafts from the posts log ({}):\n", real.len());
    for line in zerobrain::outbox::scorecard(&real) {
        println!("{line}");
    }

    let bn = "ঢাকায় ফ্ল্যাট কেনার আগে রাজউক অনুমোদন দেখুন।";
    let made_up: Vec<(String, String, String)> = vec![
        ("made-up: Bangla X, short".into(), "x".into(), format!("{bn}\nmrarealestatebd.com")),
        ("made-up: Bangla X, 4 sentences".into(), "x".into(), format!("{} mrarealestatebd.com", [bn; 4].join(" "))),
        ("made-up: emoji-heavy X (X counts emoji double)".into(), "x".into(), format!("{} mrarealestatebd.com", "🏠".repeat(140))),
        ("made-up: Bangla Threads, 500 letters".into(), "threads".into(), bn.repeat(20).chars().take(500).collect()),
        ("made-up: Bangla LinkedIn, 150 letters".into(), "linkedin".into(), bn.repeat(5).chars().take(150).collect()),
        ("made-up: symbols & lines".into(), "threads".into(), "Price & size? 50% off #1 + more\n\nLine two: \"quotes\" 'apostrophes' / slash = sign 🏠\nmrarealestatebd.com".into()),
        ("made-up: X at 280".into(), "x".into(), format!("{} mrarealestatebd.com", "a".repeat(256))),
        ("made-up: LinkedIn 1500 letters".into(), "linkedin".into(), "Dhaka flats ".repeat(125).trim().to_string()),
        ("made-up: LinkedIn 3000 letters".into(), "linkedin".into(), "word ".repeat(600).trim().to_string()),
    ];
    println!("\nMade-up hard cases ({}):\n", made_up.len());
    for line in zerobrain::outbox::scorecard(&made_up) {
        println!("{line}");
    }
    Ok(())
}
