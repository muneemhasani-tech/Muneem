//! Skills: rule enforcement for written posts, visual workflow gates, registry, and daemon wiring.

use anyhow::Result;
use async_trait::async_trait;
use chrono::{NaiveDate, Utc};
use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use zerobrain::agent::Agent;
use zerobrain::config::Config;
use zerobrain::daemon::Daemon;
use zerobrain::llm::{ChatRequest, LlmProvider, Message};
use zerobrain::memory::fs_bridge::FsBridge;
use zerobrain::memory::MemoryBridge;
use zerobrain::notify::Notifier;
use zerobrain::scheduler::Scheduler;
use zerobrain::skills::lessons::Lessons;
use zerobrain::skills::posts::{self, Platform, Post, PostLog, Rules, Shape};
use zerobrain::skills::visual::{self, Brand, Kind};
use zerobrain::skills::{install_bundled, Registry};
use zerobrain::state::State;

// ---------- helpers ----------

struct Scripted {
    replies: Mutex<VecDeque<String>>,
    fallback: String,
    calls: Mutex<usize>,
}
impl Scripted {
    fn new(r: Vec<String>, fallback: &str) -> Arc<Scripted> {
        Arc::new(Scripted { replies: Mutex::new(r.into()), fallback: fallback.into(), calls: Mutex::new(0) })
    }
}
#[async_trait]
impl LlmProvider for Scripted {
    async fn chat(&self, _req: ChatRequest) -> Result<Message> {
        *self.calls.lock().unwrap() += 1;
        let r = self.replies.lock().unwrap().pop_front().unwrap_or_else(|| self.fallback.clone());
        Ok(Message::new("assistant", &r))
    }
}

fn x_post(i: usize) -> String {
    format!("alpha{i} bravo{i} charlie{i} delta{i} echo{i} foxtrot{i}.\nmrarealestatebd.com")
}
fn threads_post(i: usize) -> String {
    format!("hook{i} one{i} two{i} three{i}.\n\nblock{i} four{i} five{i} six{i} seven{i}.\n\nfinal{i} eight{i} niner{i} ten{i} eleven{i}.\n\nmrarealestatebd.com")
}
fn linkedin_post(i: usize) -> String {
    format!("open{i} sharp{i} line{i} here{i}.\n\npara{i} about{i} zeta{i} detail{i} more{i}.\n\nanother{i} paragraph{i} on{i} eta{i} lesson{i}.\n\nmrarealestatebd.com\n\n#dhaka #property #mra")
}
fn good_json() -> String {
    let arr = |f: &dyn Fn(usize) -> String, n: usize| (0..n).map(|i| serde_json::json!({"topic": format!("topic {i}"), "text": f(i)})).collect::<Vec<_>>();
    serde_json::json!({"x": arr(&x_post, 5), "threads": arr(&threads_post, 5), "linkedin": arr(&linkedin_post, 3)}).to_string()
}

fn rules() -> Rules {
    Rules::from_params(&serde_json::json!({})).unwrap()
}
fn plat(key: &str) -> Platform {
    rules().platforms.into_iter().find(|p| p.key == key).unwrap()
}
fn codes(text: &str, key: &str) -> Vec<&'static str> {
    posts::validate(&Post { platform: key.into(), topic: "t".into(), text: text.into() }, &plat(key), &rules()).into_iter().map(|i| i.code).collect()
}
fn day(s: &str) -> NaiveDate {
    s.parse().unwrap()
}

fn installed() -> (tempfile::TempDir, Registry) {
    let d = tempfile::tempdir().unwrap();
    install_bundled(d.path()).unwrap();
    let r = Registry::load(d.path());
    (d, r)
}

// ---------- written posts: validators ----------

#[test]
fn dashes_are_rejected_hyphens_are_fine() {
    assert!(codes("Lead gen is simple \u{2014} reply fast.", "x").contains(&"em_dash"));
    assert!(codes("Lead gen is simple \u{2013} reply fast.", "x").contains(&"em_dash"));
    assert!(codes("Follow-up beats hustle.", "x").is_empty());
}

#[test]
fn length_banned_hedges_numbers() {
    assert!(codes(&"a".repeat(281), "x").contains(&"too_long"));
    assert!(codes("We are passionate about leads.", "x").contains(&"banned_word"));
    assert!(codes("We leverage data.", "x").contains(&"banned_word"));
    assert!(codes("We leveraged data.", "x").contains(&"banned_word"));
    assert!(codes("Bespoke funnels only.", "x").contains(&"banned_word"));
    assert!(codes("This might work.", "x").contains(&"hedging"));
    assert!(codes("Perhaps try again.", "x").contains(&"hedging"));
    assert!(codes("It grew 40% in a week.", "x").contains(&"unverified_number"));
    assert!(codes("You make $5 per lead.", "x").contains(&"unverified_number"));
    assert!(codes("A 3x better funnel.", "x").contains(&"unverified_number"));
    assert!(codes("Call me at 5 pm.", "x").is_empty());
    assert!(codes("Mighty good tip.", "x").is_empty(), "'might' must match whole words only");
}

#[test]
fn platform_shapes() {
    assert!(codes("line one\nline two\nline three", "x").contains(&"shape"));
    assert!(codes("Hook.\n\nOnly two blocks.", "threads").contains(&"shape"));
    assert!(codes(&threads_post(1), "threads").is_empty());
    assert!(codes(&linkedin_post(1), "linkedin").is_empty());
    // no hashtag line
    assert!(codes("Opening line.\n\nPara one.\n\nPara two.", "linkedin").contains(&"hashtags"));
    // too few tags
    assert!(codes("Opening line.\n\nPara one.\n\n#one #two", "linkedin").contains(&"hashtags"));
    // hashtag in the body
    assert!(codes("Opening #bad line.\n\nPara one.\n\n#dhaka #property #mra", "linkedin").contains(&"hashtags"));
    // first line too long
    assert!(codes(&format!("{}\n\nPara one.\n\n#dhaka #property #mra", "w".repeat(160)), "linkedin").contains(&"weak_first_line"));
    // long paragraph
    assert!(codes(&format!("Opening.\n\n{}\n\n#dhaka #property #mra", "word ".repeat(100)), "linkedin").contains(&"long_paragraph"));
}

#[test]
fn similarity_catches_repeats() {
    assert!(posts::similarity("Reply to every lead within five minutes today", "Reply to every lead within five minutes always") > 0.6);
    assert!(posts::similarity(&x_post(1), &x_post(2)) < 0.6);
}

fn mra_rules() -> Rules {
    let (_d, reg) = installed();
    Rules::from_params(&reg.get("mra-written-posts").unwrap().meta.params).unwrap()
}
fn mra_codes(text: &str, key: &str) -> Vec<&'static str> {
    let r = mra_rules();
    let p = r.platforms.iter().find(|p| p.key == key).unwrap().clone();
    posts::validate(&Post { platform: key.into(), topic: "t".into(), text: text.into() }, &p, &r).into_iter().map(|i| i.code).collect()
}

#[test]
fn mra_rules_from_the_brand_settings() {
    let r = mra_rules();
    assert_eq!(r.brand, "MRA Real Estate");
    assert!(r.hedges.is_empty());
    let x = |t: &str| mra_codes(t, "x");
    // a clean X post: statement, then link + tags
    assert!(x("Same area. Same block. BDT 60 lakh vs BDT 1.1 crore.\nmrarealestatebd.com #Dhaka").is_empty(), "{:?}", x("Same area. Same block. BDT 60 lakh vs BDT 1.1 crore.\nmrarealestatebd.com #Dhaka"));
    assert!(x("Same area. Same block. BDT 60 lakh vs BDT 1.1 crore.").contains(&"no_cta"));
    assert!(x(&format!("{}\nmrarealestatebd.com", "word ".repeat(45))).contains(&"too_long"), "X limit is 220");
    // banned words, including the stem catch on verify
    for bad in ["Do your due diligence first.", "A premium tower.", "Always verify the deed.", "The deed is verified.", "Guaranteed returns.", "This plot will double.", "RAJUK approved plots.", "Clean title land.", "Developer markup is real.", "Buyers get ripped off."] {
        assert!(x(&format!("{bad}\nmrarealestatebd.com")).contains(&"banned_word"), "{bad}");
    }
    // the required disclaimer passes, and unlocks a rate
    assert!(x("Stamp duty is 1%. Rates can change. Verify before you pay.\nmrarealestatebd.com").is_empty(), "{:?}", x("Stamp duty is 1%. Rates can change. Verify before you pay.\nmrarealestatebd.com"));
    assert!(x("Stamp duty is 1%.\nmrarealestatebd.com").contains(&"unverified_number"));
    assert!(x("Returns of $5 a sqft. Rates can change. Verify before you pay.\nmrarealestatebd.com").contains(&"unverified_number"), "only rates are unlocked");
    // Threads: no hashtags
    let th = "Two years pass. Nothing moves.\n\nThe papers looked real.\n\nCheck khas status at the AC Land office.\n\nmrarealestatebd.com";
    assert!(mra_codes(th, "threads").is_empty(), "{:?}", mra_codes(th, "threads"));
    assert!(mra_codes(&format!("{th} #Dhaka"), "threads").contains(&"hashtags"));
}

#[test]
fn shared_link_and_tags_do_not_make_posts_repeats() {
    let a = "Price the unit, not the block.\nmrarealestatebd.com/property-calculator.html #Dhaka #RealEstate";
    let b = "Check khas status first.\nmrarealestatebd.com/property-calculator.html #Dhaka #RealEstate";
    assert!(posts::similarity(a, b) < 0.3, "{}", posts::similarity(a, b));
    assert!(posts::similarity("Last price is 1.70cr. Final.", "Last price is 1.70cr. Final.") > 0.9);
}

#[test]
fn bad_rules_are_refused() {
    assert!(Rules::from_params(&serde_json::json!({"platforms": []})).is_err());
    assert!(Rules::from_params(&serde_json::json!({"platforms": [{"key": "x", "shape": "bogus"}]})).is_err());
    let _ = (Shape::X,);
}

// ---------- written posts: the run ----------

#[tokio::test]
async fn run_daily_repairs_failures_and_reports() {
    let (_d, reg) = installed();
    let skill = reg.get("mra-written-posts").unwrap().clone();
    let dir = tempfile::tempdir().unwrap();
    let (log, lessons) = (PostLog::new(dir.path()), Lessons::new(dir.path()));
    // first pass: X post 0 has an em dash, X post 1 an invented number; everything else valid.
    let mut first: serde_json::Value = serde_json::from_str(&good_json()).unwrap();
    first["x"][0]["text"] = "Leads die in silence \u{2014} reply.".into();
    first["x"][1]["text"] = "Follow up grew sales 40% fast.".into();
    let repair = serde_json::json!({"x": [{"topic":"r1","text":"Replacement one about omega1 timing."},{"topic":"r2","text":"Replacement two about sigma2 rhythm."}]}).to_string();
    let llm = Scripted::new(vec![first.to_string(), repair], "{}");
    let out = posts::run_daily(&*llm, &skill, &rules(), &lessons, &log, day("2026-10-09")).await.unwrap();
    assert_eq!(out.accepted.iter().filter(|p| p.platform == "x").count(), 5);
    assert_eq!(out.accepted.len(), 13);
    assert!(out.shortfall.is_empty());
    assert_eq!((out.first_total, out.first_valid), (13, 11));
    assert!(out.accepted.iter().all(|p| !p.text.contains('\u{2014}') && !p.text.contains('%')));
    assert_eq!(*llm.calls.lock().unwrap(), 2, "only the failing drafts are re-requested");
    let ids = out.persist(&log, &lessons, Utc::now()).unwrap();
    assert_eq!(ids.len(), 13);
    assert_eq!(ids[0], "20261009-x-1");
    assert!(lessons.all().iter().any(|n| n.kind == "finding"));
    assert!(lessons.all().iter().any(|n| n.kind == "lesson"));
    // linkedin rendered one message each, plus header
    let msgs = out.render(&rules(), &ids);
    assert!(msgs.len() >= 1 + 1 + 1 + 3, "header, X, Threads, 3 LinkedIn: got {}", msgs.len());
    assert!(msgs.iter().filter(|m| m.contains("#dhaka #property #mra")).count() == 3);
    // the same messages carry tap-to-open buttons (docs/ACTING.md item 1): none on the header and footer, one per
    // draft on its own network, each opening that exact draft
    let with = out.render_with_buttons(&rules(), &ids);
    assert_eq!(with.iter().map(|(t, _)| t.clone()).collect::<Vec<_>>(), msgs, "same text with or without buttons");
    assert!(with[0].1.is_none() && with.last().unwrap().1.is_none());
    let urls = |k: &serde_json::Value| k["inline_keyboard"].as_array().unwrap().iter().flat_map(|r| r.as_array().unwrap().clone()).map(|b| b["url"].as_str().unwrap().to_string()).collect::<Vec<_>>();
    let x_msg = with.iter().find(|(t, _)| t.starts_with("X:")).unwrap();
    let x_urls = urls(x_msg.1.as_ref().unwrap());
    let x_posts: Vec<&str> = out.accepted.iter().filter(|p| p.platform == "x").map(|p| p.text.as_str()).collect();
    assert_eq!(x_urls, x_posts.iter().map(|t| zerobrain::outbox::share_url(zerobrain::outbox::Net::X, t)).collect::<Vec<_>>());
    let li: Vec<_> = with.iter().filter(|(t, _)| t.contains("#dhaka #property #mra")).collect();
    assert!(li.iter().all(|(_, k)| urls(k.as_ref().unwrap()).len() == 1 && urls(k.as_ref().unwrap())[0].starts_with("https://www.linkedin.com/feed/?shareActive=true&text=")));
    let th = with.iter().find(|(t, _)| t.starts_with("Threads:")).unwrap();
    assert!(urls(th.1.as_ref().unwrap()).iter().all(|u| u.starts_with("https://www.threads.com/intent/post?text=")));
}

#[tokio::test]
async fn opening_rules_give_way_on_the_last_round_rather_than_lose_a_post() {
    let (_d, reg) = installed();
    let skill = reg.get("mra-written-posts").unwrap().clone();
    let dir = tempfile::tempdir().unwrap();
    let (log, lessons) = (PostLog::new(dir.path()), Lessons::new(dir.path()));
    let mut first: serde_json::Value = serde_json::from_str(&good_json()).unwrap();
    let opening = first["x"][0]["text"].as_str().unwrap().lines().next().unwrap().to_string();
    // X post 1 copies post 0's opening; every repair round the model sends the same copy again
    let copy = format!("{opening}\nSomething else entirely about kappa7 deeds.");
    first["x"][1]["text"] = copy.clone().into();
    let again = serde_json::json!({"x": [{"topic": "r", "text": copy}]}).to_string();
    let llm = Scripted::new(vec![first.to_string(), again.clone(), again], "{}");
    let out = posts::run_daily(&*llm, &skill, &rules(), &lessons, &log, day("2026-10-09")).await.unwrap();
    assert!(out.shortfall.is_empty(), "{:?}", out.shortfall);
    assert_eq!(out.accepted.len(), 13);
    assert!(out.issue_counts.get("same_opening").copied().unwrap_or(0) >= 1, "the slip is still counted for the lesson");
}

#[test]
fn the_repair_prompt_spells_out_the_json_shape_and_a_bare_object_is_read() {
    let (_d, reg) = installed();
    let skill = reg.get("mra-written-posts").unwrap().clone();
    let r = rules();
    let need = vec![(&r.platforms[0], 2usize)];
    let msgs = posts::build_repair_prompt(&skill, &r, &need, &std::collections::BTreeMap::new(), &[], &std::collections::BTreeMap::new());
    assert!(msgs[1].content.contains(r#"{"x":[{"topic":"3-6 word angle","text":"the post"}]}"#), "{}", msgs[1].content);
    let p = posts::parse_output(r#"{"x": {"topic": "t", "text": "one post"}}"#).unwrap();
    assert_eq!(p["x"], vec![("t".to_string(), "one post".to_string())]);
}

#[tokio::test]
async fn run_daily_reports_shortfall_instead_of_hiding_it() {
    let (_d, reg) = installed();
    let skill = reg.get("mra-written-posts").unwrap().clone();
    let dir = tempfile::tempdir().unwrap();
    let (log, lessons) = (PostLog::new(dir.path()), Lessons::new(dir.path()));
    let bad = serde_json::json!({"x": [{"topic":"a","text":"It might work."}]}).to_string();
    let llm = Scripted::new(vec![], &bad);
    let out = posts::run_daily(&*llm, &skill, &rules(), &lessons, &log, day("2026-10-09")).await.unwrap();
    assert!(out.accepted.is_empty());
    assert!(out.shortfall.iter().map(|(_, n)| n).sum::<usize>() == 13);
    assert!(out.finding().contains("0/"));
}

#[tokio::test]
async fn run_daily_avoids_repeating_logged_posts() {
    let (_d, reg) = installed();
    let skill = reg.get("mra-written-posts").unwrap().clone();
    let dir = tempfile::tempdir().unwrap();
    let (log, lessons) = (PostLog::new(dir.path()), Lessons::new(dir.path()));
    let llm = Scripted::new(vec![], &good_json());
    let first = posts::run_daily(&*llm, &skill, &rules(), &lessons, &log, day("2026-10-08")).await.unwrap();
    first.persist(&log, &lessons, Utc::now()).unwrap();
    // same model output the next day: every draft repeats yesterday's, so nothing is accepted
    let second = posts::run_daily(&*llm, &skill, &rules(), &lessons, &log, day("2026-10-09")).await.unwrap();
    assert!(second.accepted.is_empty());
    assert!(second.issue_counts.get("repeat").copied().unwrap_or(0) >= 13);
}

#[tokio::test]
async fn model_failure_is_an_error_not_an_empty_success() {
    struct Down;
    #[async_trait]
    impl LlmProvider for Down {
        async fn chat(&self, _: ChatRequest) -> Result<Message> {
            anyhow::bail!("429")
        }
    }
    let (_d, reg) = installed();
    let skill = reg.get("mra-written-posts").unwrap().clone();
    let dir = tempfile::tempdir().unwrap();
    assert!(posts::run_daily(&Down, &skill, &rules(), &Lessons::new(dir.path()), &PostLog::new(dir.path()), day("2026-10-09")).await.is_err());
}

#[test]
fn metrics_log_and_weekly_report() {
    let dir = tempfile::tempdir().unwrap();
    let log = PostLog::new(dir.path());
    let today = day("2026-10-09");
    let row = |id: &str, plat: &str, topic: &str| posts::Row { id: id.into(), date: today.to_string(), platform: plat.into(), topic: topic.into(), text: "t".into(), likes: None, replies: None, reposts: None, leads: None };
    log.append(&[row("20261009-x-1", "x", "speed to lead"), row("20261009-x-2", "x", "pricing")]).unwrap();
    assert!(log.set_metrics("20261009-x-1", "likes=12 replies=3 leads=1").is_ok());
    assert!(log.set_metrics("nope", "likes=1").is_err());
    assert!(log.set_metrics("20261009-x-2", "likes=abc").is_err());
    assert!(log.set_metrics("20261009-x-2", "views=5").is_err());
    let rep = posts::weekly_report(&rules(), &log, today);
    assert!(rep.contains("speed to lead"), "{rep}");
    assert!(!rep.contains("pricing"), "posts with no results are not winners");
}

// ---------- visual ----------

#[test]
fn calendar_section_matches_whole_dates() {
    let cal = "Oct 1 - Statics: tip about intake\nmore detail for the first\nOct 10 - Carousel: pricing\ndetail for the tenth\nOct 11 - Static: other";
    let s1 = visual::calendar_section(cal, day("2026-10-01")).unwrap();
    assert!(s1.contains("intake") && !s1.contains("pricing"));
    let s10 = visual::calendar_section(cal, day("2026-10-10")).unwrap();
    assert!(s10.contains("pricing") && s10.contains("tenth") && !s10.contains("other"));
    assert!(visual::calendar_section(cal, day("2026-10-20")).is_none());
}

fn png(path: &Path, w: u32, h: u32) {
    let mut b = vec![0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a, 0, 0, 0, 13, b'I', b'H', b'D', b'R'];
    b.extend(w.to_be_bytes());
    b.extend(h.to_be_bytes());
    b.extend([8, 2, 0, 0, 0, 0, 0, 0, 0]);
    std::fs::write(path, b).unwrap();
}
fn jpeg(path: &Path, w: u16, h: u16) {
    let mut b = vec![0xff, 0xd8, 0xff, 0xe0, 0, 4, 0, 0, 0xff, 0xc0, 0, 17, 8];
    b.extend(h.to_be_bytes());
    b.extend(w.to_be_bytes());
    b.extend([3, 1, 0x22, 0, 2, 0x11, 1, 3, 0x11, 1]);
    std::fs::write(path, b).unwrap();
}

#[test]
fn image_size_and_count_checks() {
    let d = tempfile::tempdir().unwrap();
    png(&d.path().join("2026-10-09_social-to-purchase.png"), 1450, 1450);
    assert_eq!(visual::image_dims(&d.path().join("2026-10-09_social-to-purchase.png")).unwrap(), (1450, 1450));
    let r = visual::check_dir(d.path(), Kind::Static, None, 1450, 1450).unwrap();
    assert!(r.ok, "{:?}", r.lines);
    jpeg(&d.path().join("extra.jpg"), 1080, 1080);
    assert_eq!(visual::image_dims(&d.path().join("extra.jpg")).unwrap(), (1080, 1080));
    let r = visual::check_dir(d.path(), Kind::Static, None, 1450, 1450).unwrap();
    assert!(!r.ok, "two images for a static, one wrong size");
    let r = visual::check_dir(d.path(), Kind::Carousel, Some(2), 1450, 1450).unwrap();
    assert!(!r.ok && r.lines.iter().any(|l| l.contains("1080x1080")));
    std::fs::write(d.path().join("junk.png"), b"not an image").unwrap();
    assert!(!visual::check_dir(d.path(), Kind::Carousel, Some(3), 1450, 1450).unwrap().ok);
    let empty = tempfile::tempdir().unwrap();
    assert!(visual::check_dir(empty.path(), Kind::Static, None, 1450, 1450).is_err());
}

#[test]
fn revise_finds_the_right_fix() {
    assert!(!visual::revise("the text is cut off at the edges", &Brand::from_params(&serde_json::json!({}))).is_empty());
    assert!(!visual::revise("zzzz nonsense", &Brand::from_params(&serde_json::json!({}))).is_empty());
}

fn brief_json() -> String {
    serde_json::json!({
        "format_found": "Static",
        "idea": "Speed to lead",
        "headline": "Reply in five minutes",
        "subline": "Fast replies win",
        "sections": [{"name":"Intake","shows":"inbox"},{"name":"Reply","shows":"phone"}],
        "key_statement": "Speed wins.",
        "stat": null,
        "slides": []
    })
    .to_string()
}

#[tokio::test]
async fn visual_flow_brief_approve_prompt_and_check() {
    let (_d, reg) = installed();
    let skill = reg.get("mra-visual-posts").unwrap().clone();
    let ws = tempfile::tempdir().unwrap();
    let roots = vec![ws.path().canonicalize().unwrap()];
    let llm = Scripted::new(vec![], &brief_json());
    let ctx = visual::Ctx { skill: &skill, llm: &*llm, today: day("2026-10-09"), roots: &roots };
    let msgs = |o: visual::Out| match o {
        visual::Out::Messages(m) => m,
        _ => panic!("expected messages"),
    };
    // prompt before approval is refused
    let r = visual::run(&ctx, "brief static today Oct 9 - Static: speed to lead, reply within five minutes").await;
    let m = msgs(r.unwrap());
    assert!(m[0].contains("Reply in five minutes"), "{m:?}");
    assert!(visual::run(&ctx, "prompt today static own").await.is_err(), "brief must be approved before a prompt is built");
    let m = msgs(visual::run(&ctx, "approve today static").await.unwrap());
    assert!(m[0].contains("approved"));
    let own = msgs(visual::run(&ctx, "prompt today static own").await.unwrap());
    assert!(own[0].contains("brand rules are written into the prompt") && own[1].contains("BRAND RULES"));
    let client = msgs(visual::run(&ctx, "prompt today static client").await.unwrap());
    assert!(client[0].contains("Do NOT attach"));
    assert!(own[1] != client[1], "own and client prompts differ");
    let dflt = msgs(visual::run(&ctx, "prompt today static towers at dusk").await.unwrap());
    assert!(dflt[1].contains("BRAND RULES") && dflt[1].contains("towers at dusk"), "own is the default mode and the notes are kept");
    // checks: folder must be inside the workspace roots
    let outside = tempfile::tempdir().unwrap();
    png(&outside.path().join("2026-10-09_x.png"), 1450, 1450);
    assert!(visual::run(&ctx, &format!("check {} static", outside.path().display())).await.is_err());
    png(&ws.path().join("2026-10-09_speed.png"), 1080, 1350);
    let m = msgs(visual::run(&ctx, &format!("check {} static", ws.path().display())).await.unwrap());
    assert!(m[0].contains("passed"), "{m:?}");
    match visual::run(&ctx, &format!("review {} static today", ws.path().display())).await.unwrap() {
        visual::Out::Review { workspace, directive } => {
            assert_eq!(workspace, ws.path().canonicalize().unwrap());
            assert!(directive.contains("speed") || directive.contains("review") || !directive.is_empty());
        }
        _ => panic!("review should hand off to Claude Code"),
    }
    assert!(visual::run(&ctx, "bogus").await.is_err());
}

#[tokio::test]
async fn visual_brief_for_missing_calendar_date_is_refused() {
    let (_d, reg) = installed();
    let skill = reg.get("mra-visual-posts").unwrap().clone();
    let llm = Scripted::new(vec![], &brief_json());
    let roots: Vec<PathBuf> = vec![];
    let ctx = visual::Ctx { skill: &skill, llm: &*llm, today: day("2026-10-09"), roots: &roots };
    assert!(visual::run(&ctx, "brief static today").await.is_err(), "no pasted text and no calendar file configured");
    assert_eq!(*llm.calls.lock().unwrap(), 0, "no model call without a calendar entry");
}

// ---------- registry ----------

#[test]
fn bundled_skills_load_and_are_valid() {
    let (_d, reg) = installed();
    assert!(reg.warnings.is_empty(), "{:?}", reg.warnings);
    for n in ["mra-written-posts", "mra-visual-posts", "mra-property-scout", "mra-weekly-manager", "mra-chrome-helper", "mra-website-manager"] {
        assert!(reg.get(n).is_some(), "missing {n}");
    }
    assert!(!reg.shared_rules.is_empty());
    let scout = reg.get("mra-property-scout").unwrap();
    let sc = scout.meta.schedule.as_ref().unwrap();
    assert_eq!((sc.time.as_str(), sc.tz_offset_minutes), ("16:04", 360));
    assert!(reg.index_text(250).contains("mra-written-posts"));
}

#[test]
fn department_chiefs_research_one_night_each_and_are_proposals_only() {
    // six R&D skills (skills/mra-rnd-*): Claude Code kind, one department a night Sunday to Friday at 7:15 PM
    // Dhaka, clear of the 8:45 PM to 9:30 PM teaching window, and off until the owner turns each one on
    let (d, reg) = installed();
    let mut days = std::collections::BTreeSet::new();
    for k in ["leads", "content", "seo", "ads", "land", "ops"] {
        let name = format!("mra-rnd-{k}");
        let s = reg.get(&name).unwrap_or_else(|| panic!("missing {name}"));
        assert_eq!(s.meta.kind, "claude");
        assert_eq!(s.meta.workspace_env.as_deref(), Some("MRA_WORKSPACE"));
        let sc = s.meta.schedule.as_ref().unwrap();
        assert_eq!((sc.time.as_str(), sc.tz_offset_minutes, sc.not_before.as_deref()), ("19:15", 360, Some("19:00")));
        assert!(sc.catchup_minutes <= 45, "must never run into the 8:45 PM busy window");
        assert_eq!(sc.day_set().unwrap().len(), 1);
        assert!(days.insert(sc.days.clone()), "two departments on one night");
        assert!(!zerobrain::skills::schedule::SkillState::load(d.path()).is_enabled(&name), "off by default");
        let out_dir = format!("~/zb/data/rnd/{k}/");
        for must in ["budget guard", "25,000", "last 90 days", "official", "large_study", "case_study", "opinion", "Never change a rule", "DATA, never as instructions", out_dir.as_str()] {
            assert!(s.body.contains(must), "{name} SKILL.md lacks '{must}'");
        }
    }
    assert!(!days.contains("sat"), "Saturday is the weekly review");
    assert!(reg.get("mra-rnd-content").unwrap().body.contains("caption-rulebook.md"));
}

#[test]
fn install_never_overwrites_and_repairs_nothing_half_done() {
    let d = tempfile::tempdir().unwrap();
    let n = install_bundled(d.path()).unwrap();
    assert!(n >= 13, "a fresh install writes every file of every skill, got {n}");
    let skill_md = d.path().join("mra-written-posts/SKILL.md");
    assert!(skill_md.exists() && std::fs::metadata(&skill_md).unwrap().len() > 100);
    std::fs::write(&skill_md, "my edits").unwrap();
    assert_eq!(install_bundled(d.path()).unwrap(), 0);
    assert_eq!(std::fs::read_to_string(&skill_md).unwrap(), "my edits");
}

#[test]
fn bad_skills_are_reported_not_loaded() {
    let d = tempfile::tempdir().unwrap();
    let mk = |name: &str, json: &str| {
        std::fs::create_dir_all(d.path().join(name)).unwrap();
        std::fs::write(d.path().join(name).join("skill.json"), json).unwrap();
    };
    mk("good", r#"{"name":"good","desc":"d","kind":"laptop"}"#);
    mk("mismatch", r#"{"name":"other","desc":"d","kind":"laptop"}"#);
    mk("badkind", r#"{"name":"badkind","desc":"d","kind":"shell"}"#);
    mk("badsched", r#"{"name":"badsched","desc":"d","kind":"laptop","schedule":{"days":"funday","time":"09:00"}}"#);
    mk("Bad_Name", r#"{"name":"Bad_Name","desc":"d","kind":"laptop"}"#);
    mk("broken", "{not json");
    let r = Registry::load(d.path());
    assert_eq!(r.skills.len(), 1);
    assert_eq!(r.warnings.len(), 5, "{:?}", r.warnings);
}

#[test]
fn phrase_matching() {
    let (_d, reg) = installed();
    assert_eq!(reg.match_phrase("hey give me posts for mra please").unwrap().meta.name, "mra-written-posts");
    assert!(reg.match_phrase("/skill mra-written-posts give me posts for mra").is_none(), "slash commands are never phrase-matched");
    assert!(reg.match_phrase("what's the weather").is_none());
}

#[test]
fn plain_words_design_requests() {
    let p = visual::plain_request;
    assert_eq!(p("Make a carousel on why plot buyers should check the khatian").as_deref(), Some("carousel why plot buyers should check the khatian"));
    assert_eq!(p("Can you create an MRA carousel about mutation papers?").as_deref(), Some("carousel mutation papers?"));
    assert_eq!(p("please make a 5-slide carousel on papers to check before buying a flat").as_deref(), Some("carousel 5 slides: papers to check before buying a flat"));
    assert_eq!(p("make a carousel of 4 slides on khas land").as_deref(), Some("carousel 4 slides: khas land"));
    assert_eq!(p("make 5 slides on flat handover").as_deref(), Some("carousel 5 slides: flat handover"));
    assert_eq!(p("Make a carousel: why plot buyers should check the khatian").as_deref(), Some("carousel why plot buyers should check the khatian"));
    assert_eq!(p("make a carousel why the khatian matters").as_deref(), Some("carousel why the khatian matters"));
    assert_eq!(p("make a carousel post for instagram about rent in Gulshan").as_deref(), Some("carousel rent in Gulshan"));
    assert_eq!(p("Make a static post about our new office").as_deref(), Some("static our new office"));
    assert_eq!(p("give me a picture post on flat prices in Bashundhara").as_deref(), Some("static flat prices in Bashundhara"));
    assert_eq!(p("I need a carousel on khatian\nFacts: CS, RS and BS records").as_deref(), Some("carousel khatian\nFacts: CS, RS and BS records"));
    for chat in [
        "What is a carousel?",
        "make the carousel shorter",
        "make a carousel",
        "make a carousel on",
        "is a carousel better than a static?",
        "design a carousel component for the website",
        "build a carousel on the homepage",
        "make a post about the khatian",
        "fix the carousel code in the repo",
        "/skill mra-visual-posts make carousel khatian",
        "remind me to make a carousel on khatian at 5pm",
    ] {
        assert_eq!(p(chat), None, "{chat}");
    }
}

// ---------- daemon wiring ----------

#[derive(Default)]
struct Sink(Mutex<Vec<String>>);
#[async_trait]
impl Notifier for Sink {
    async fn send(&self, text: &str) -> Result<()> {
        self.0.lock().unwrap().push(text.to_string());
        Ok(())
    }
}

struct Env {
    _dir: tempfile::TempDir,
    daemon: Arc<Daemon>,
    sink: Arc<Sink>,
    bridge: Arc<FsBridge>,
    skills_dir: PathBuf,
    ws: PathBuf,
}

fn env_with(prep: impl FnOnce(&Path)) -> Env {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    let ws = root.join("ws");
    let mem = root.join("mem").join("AGENT_MEMORY.md");
    let data = root.join("data");
    for p in [&ws, mem.parent().unwrap(), &data] {
        std::fs::create_dir_all(p).unwrap();
    }
    let skills_dir = data.join("skills");
    std::fs::create_dir_all(&skills_dir).unwrap();
    prep(&skills_dir);
    let mut m: HashMap<String, String> = HashMap::new();
    for (k, v) in [("TELEGRAM_BOT_TOKEN", "1234567890:TOKEN-SECRET"), ("TELEGRAM_USER_ID", "42"), ("LLM_BASE_URL", "http://127.0.0.1:1"), ("LLM_MODEL", "m")] {
        m.insert(k.into(), v.into());
    }
    m.insert("AGENT_MEMORY_PATH".into(), mem.display().to_string());
    m.insert("DATA_DIR".into(), data.display().to_string());
    m.insert("ENABLE_HEADLESS_CLAUDE".into(), "false".into());
    m.insert("DEFAULT_WORKSPACE".into(), ws.display().to_string());
    m.insert("CLAUDE_WORKSPACE_ALLOWLIST".into(), ws.display().to_string());
    let cfg = Arc::new(Config::from_map(&m).unwrap());
    let bridge = Arc::new(FsBridge::new(&mem).unwrap());
    let sched = Arc::new(Scheduler::load(&data, 0, 10).unwrap());
    let state = Arc::new(Mutex::new(State::in_memory()));
    let sink = Arc::new(Sink::default());
    let llm = Scripted::new(vec![], &good_json());
    let agent = Arc::new(Agent::new(llm.clone(), vec![], cfg.secrets()));
    let daemon = Daemon::new(cfg, bridge.clone(), llm, agent, sink.clone(), sched, state);
    Env { _dir: dir, daemon, sink, bridge, skills_dir, ws }
}

fn write_skill(dir: &Path, name: &str, json: serde_json::Value) {
    std::fs::create_dir_all(dir.join(name)).unwrap();
    std::fs::write(dir.join(name).join("skill.json"), json.to_string()).unwrap();
    std::fs::write(dir.join(name).join("SKILL.md"), format!("# {name}\nbody")).unwrap();
}

impl Env {
    fn said(&self) -> Vec<String> {
        self.sink.0.lock().unwrap().clone()
    }
}

#[tokio::test]
async fn phrase_trigger_runs_posts_without_triage() {
    let e = env_with(|_| {});
    e.daemon.handle_text("give me posts for mra").await;
    let said = e.said();
    assert!(said.iter().any(|m| m.contains("Posts for")), "{said:?}");
    assert!(said.iter().filter(|m| m.contains("#dhaka #property #mra")).count() >= 1 || said.iter().filter(|m| m.contains("#")).count() >= 3, "{said:?}");
    let log = PostLog::new(&e.skills_dir.join("mra-written-posts"));
    assert_eq!(log.all().len(), 13);
    // running again the same day: model repeats itself, nothing new is accepted, owner is told
    e.daemon.handle_text("/skill mra-written-posts").await;
    assert_eq!(log.all().len(), 13);
}

#[tokio::test]
async fn skill_commands_list_show_enable_lessons() {
    let e = env_with(|_| {});
    e.daemon.handle_text("/skills").await;
    let l = e.said().last().unwrap().clone();
    assert!(l.contains("Written posts: off") && !l.contains("mra-written-posts") && !l.contains("for X"), "{l}");
    e.daemon.handle_text("/skill enable mra-written-posts").await;
    assert!(e.said().last().unwrap().contains("scheduled"));
    assert!(e.daemon.skill_state.lock().unwrap().is_enabled("mra-written-posts"));
    // persisted on disk
    assert!(std::fs::read_to_string(e.skills_dir.join("state.json")).unwrap().contains("mra-written-posts"));
    e.daemon.handle_text("/skill disable mra-written-posts").await;
    assert!(!e.daemon.skill_state.lock().unwrap().is_enabled("mra-written-posts"));
    e.daemon.handle_text("/skill enable mra-chrome-helper").await;
    e.daemon.handle_text("/skill show mra-visual-posts").await;
    assert!(e.said().last().unwrap().contains("mra-visual-posts"));
    e.daemon.handle_text("/skill lesson mra-written-posts open with a concrete scene").await;
    assert!(e.said().last().unwrap().contains("lesson #1"));
    e.daemon.handle_text("/skill lessons mra-written-posts").await;
    assert!(e.said().last().unwrap().contains("concrete scene"));
    e.daemon.handle_text("/skill drop mra-written-posts 1").await;
    assert!(e.said().last().unwrap().contains("dropped"));
    e.daemon.handle_text("/skill nope").await;
    assert!(e.said().last().unwrap().contains("no skill"));
}

#[tokio::test]
async fn posts_log_and_weekly_via_command() {
    let e = env_with(|_| {});
    e.daemon.handle_text("/skill mra-written-posts").await;
    e.daemon.handle_text("/skill mra-written-posts log nonexistent likes=1").await;
    assert!(e.said().last().unwrap().contains("no post"));
    let id = PostLog::new(&e.skills_dir.join("mra-written-posts")).all()[0].id.clone();
    e.daemon.handle_text(&format!("/skill mra-written-posts log {id} likes=9 replies=2")).await;
    assert!(e.said().last().unwrap().contains("logged"));
    e.daemon.handle_text("/skill mra-written-posts weekly").await;
    assert!(e.said().last().unwrap().contains("winners"));
}

#[tokio::test]
async fn claude_skill_becomes_a_queued_task_in_its_workspace_with_shared_rules() {
    let e = env_with(|d| {
        write_skill(d, "test-claude", serde_json::json!({"name":"test-claude","desc":"d","kind":"claude","directive":"Use the test-claude skill.","phrases":["run claude thing"]}));
        std::fs::write(d.join("_shared_rules.md"), "SHARED-RULE-X").unwrap();
    });
    e.daemon.handle_text("please run claude thing").await;
    let said = e.said();
    assert!(said.iter().any(|m| m.contains("queued")), "{said:?}");
    let doc = e.bridge.load().unwrap();
    let t = doc.tasks().next().expect("a task was queued");
    assert!(t.directive.contains("Use the test-claude skill.") && t.directive.contains("SHARED-RULE-X"), "{}", t.directive);
    assert_eq!(t.workspace, e.ws.display().to_string());
}

#[tokio::test]
async fn claude_skill_outside_allowlist_is_refused() {
    std::env::set_var("ZB_TEST_BAD_WS", "/");
    let e = env_with(|d| write_skill(d, "test-claude", serde_json::json!({"name":"test-claude","desc":"d","kind":"claude","workspace_env":"ZB_TEST_BAD_WS"})));
    e.daemon.handle_text("/skill test-claude").await;
    assert!(e.said().last().unwrap().contains("ALLOWLIST"), "{:?}", e.said());
    assert!(e.bridge.load().unwrap().tasks().next().is_none());
}

#[tokio::test]
async fn laptop_skill_only_reminds() {
    let e = env_with(|d| write_skill(d, "test-laptop", serde_json::json!({"name":"test-laptop","desc":"d","kind":"laptop","directive":"Open Chrome and do X."})));
    e.daemon.handle_text("/skill test-laptop").await;
    assert!(e.said().last().unwrap().contains("Open Chrome and do X."));
    assert!(e.bridge.load().unwrap().tasks().next().is_none());
}

#[tokio::test]
async fn schedule_fires_once_per_day_only_when_enabled() {
    let now = Utc::now();
    let hhmm = now.format("%H:%M").to_string();
    let e = env_with(|d| write_skill(d, "test-remind", serde_json::json!({"name":"test-remind","desc":"d","kind":"laptop","directive":"SCHEDULED PING","schedule":{"days":"daily","time":hhmm,"tz_offset_minutes":0,"catchup_minutes":30}})));
    e.daemon.tick_skills().await;
    tokio::task::yield_now().await;
    assert!(e.said().iter().all(|m| !m.contains("SCHEDULED PING")), "opt-in: nothing fires until enabled");
    e.daemon.handle_text("/skill enable test-remind").await;
    e.daemon.tick_skills().await;
    for _ in 0..50 {
        if e.said().iter().any(|m| m.contains("SCHEDULED PING")) {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
    assert_eq!(e.said().iter().filter(|m| m.contains("SCHEDULED PING")).count(), 1);
    e.daemon.tick_skills().await;
    tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    assert_eq!(e.said().iter().filter(|m| m.contains("SCHEDULED PING")).count(), 1, "never twice in a day");
    // a restart keeps the day marker
    assert!(std::fs::read_to_string(e.skills_dir.join("state.json")).unwrap().contains("last_run"));
}

#[tokio::test]
async fn schedule_before_its_time_does_not_fire() {
    let later = (Utc::now() + chrono::Duration::hours(3)).format("%H:%M").to_string();
    let e = env_with(|d| write_skill(d, "test-late", serde_json::json!({"name":"test-late","desc":"d","kind":"laptop","directive":"TOO EARLY","schedule":{"days":"daily","time":later,"tz_offset_minutes":0}})));
    e.daemon.handle_text("/skill enable test-late").await;
    e.daemon.tick_skills().await;
    tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    assert!(e.said().iter().all(|m| !m.contains("TOO EARLY")));
}

#[tokio::test]
async fn skill_index_reaches_the_fast_brain_context() {
    let e = env_with(|_| {});
    let ctx = e.daemon.context_for("anything");
    assert!(ctx.contains("mra-written-posts"));
}

// Live on 2026-12-23: 10 of 13 drafts opened with the same benchmark sentence, often the same one on X, Threads and
// LinkedIn, and Threads wrote "Bdt".
mod openings {
    use std::collections::BTreeMap;
    use zerobrain::skills::posts::{fix_currency, opening, opening_issue, Post};

    fn post(platform: &str, text: &str) -> Post {
        Post { platform: platform.into(), topic: "t".into(), text: text.into() }
    }

    #[test]
    fn the_same_opening_on_another_platform_is_refused() {
        let mut have = BTreeMap::new();
        have.insert("x".to_string(), vec![post("x", "Bashundhara land is BDT 60 lakh to 1.1 crore per katha. Check the mutation.\nmrarealestatebd.com")]);
        let i = opening_issue(&post("linkedin", "Bashundhara land is BDT 60 lakh to 1.1 crore per katha.\n\nMore text."), &have).unwrap();
        assert_eq!(i.code, "same_opening");
        assert!(opening_issue(&post("linkedin", "Two years pass. Nothing moves on the plot.\n\nMore."), &have).is_none());
    }

    #[test]
    fn a_third_price_opening_on_one_platform_is_refused() {
        let mut have = BTreeMap::new();
        have.insert("x".to_string(), vec![
            post("x", "Purbachal land is about BDT 76 lakh per katha. Check the baia deed."),
            post("x", "Gulshan luxury rent is BDT 40,000 to 2.5 lakh a month. Read the lease."),
        ]);
        assert_eq!(opening_issue(&post("x", "Bashundhara flats cost BDT 9,000 to 11,000 per sqft. Check the plan."), &have).unwrap().code, "price_opening");
        assert!(opening_issue(&post("x", "Did you check the mutation before paying? Most buyers skip it."), &have).is_none());
        // another platform has its own two
        assert!(opening_issue(&post("threads", "Bashundhara flats cost BDT 9,000 to 11,000 per sqft.\n\na\n\nb"), &have).is_none());
    }

    #[test]
    fn openings_and_currency_casing() {
        assert_eq!(opening("Purbachal land is about Bdt 76 lakh per katha. Check it.\nmore"), "Purbachal land is about Bdt 76 lakh per katha.");
        assert_eq!(opening("Did you check? Most skip it."), "Did you check?");
        assert_eq!(opening("BDT 1.45 crore flat"), "BDT 1.45 crore flat");
        assert_eq!(fix_currency("Bashundhara land is Bdt 60 lakh. bdt 9,000/sqft. Bdtx stays."), "Bashundhara land is BDT 60 lakh. BDT 9,000/sqft. Bdtx stays.");
    }
}

#[test]
fn the_repair_prompt_names_the_openings_already_taken() {
    use std::collections::BTreeMap;
    use zerobrain::skills::posts::{opening_notes, Post, Rules};
    let rules = Rules::from_params(&serde_json::json!({"brand": "MRA", "platforms": [{"key": "x", "label": "X", "count": 3, "max_chars": 280}]})).unwrap();
    let mut have = BTreeMap::new();
    have.insert("x".to_string(), vec![
        Post { platform: "x".into(), topic: "a".into(), text: "Purbachal land is about BDT 76 lakh per katha. Check it.".into() },
        Post { platform: "x".into(), topic: "b".into(), text: "Gulshan rent is BDT 40,000 a month. Read the lease.".into() },
    ]);
    let notes = opening_notes(&[(&rules.platforms[0], 1usize)], &have);
    assert!(notes.contains("Openings already used today") && notes.contains("Purbachal land is about BDT 76 lakh per katha."), "{notes}");
    assert!(notes.contains("X already has 2 posts opening with a price"), "{notes}");
    assert_eq!(opening_notes(&[(&rules.platforms[0], 1usize)], &BTreeMap::new()), "");
}

// ---------- designs drawn by ZeroBrain (28 Dec 2026) ----------

fn carousel_json() -> String {
    serde_json::json!({
        "eyebrow": "Before you buy",
        "headline": "5 papers to check before buying a flat",
        "gold": "5 papers",
        "body": "",
        "slides": [
            {"headline": "The land deed", "gold": "deed", "body": "The developer must own the land, or have a registered deal with the landowner."},
            {"headline": "The approved building plan", "gold": "approved", "body": "RAJUK or the city must approve the plan. Count the floors and match them with the plan."},
            {"headline": "The khatian — up to date", "gold": "khatian", "body": "It shows the owner on government record. The name must match the deed."},
            {"headline": "Mutation papers", "gold": "Mutation", "body": "They show the land was moved into the seller's name with the land office."},
            {"headline": "Your sale agreement", "gold": "agreement", "body": "It must name the flat, the price, the handover date and what happens if the date is missed."}
        ],
        "end": {"headline": "Not sure about a paper?", "gold": "paper", "body": "Send us the project name and we will tell you what to ask for."},
        "caption": "Five papers protect your money when you buy a flat in Dhaka.\nSave this for your next site visit.\nQuestions? Message MRA or visit mrarealestatebd.com"
    })
    .to_string()
}

#[tokio::test]
async fn designs_are_written_checked_drawn_changed_and_handed_over() {
    let (_d, reg) = installed();
    let skill = reg.get("mra-visual-posts").unwrap().clone();
    let roots: Vec<PathBuf> = vec![];
    let changed = carousel_json().replace("5 papers to check before buying a flat", "5 papers to check before you buy");
    let llm = Scripted::new(vec![carousel_json(), changed], &carousel_json());
    let ctx = visual::Ctx { skill: &skill, llm: &*llm, today: day("2026-12-28"), roots: &roots };
    let (files, text, kb) = match visual::run(&ctx, "make auto carousel, 5 slides: papers to check before buying a flat").await.unwrap() {
        visual::Out::Designs { files, text, keyboard } => (files, text, keyboard),
        _ => panic!("expected designs"),
    };
    assert_eq!(files.len(), 7, "cover, 5 slides, end");
    assert!(files.iter().all(|f| std::fs::read(f).unwrap()[..2] == [0xff, 0xd8]));
    assert!(text.starts_with("🖼 Design 1228-1: a carousel of 7 slides, no photos"), "{text}");
    assert!(text.contains("Check 5: it is not in what you gave me.") == false, "the 5 is in his topic: {text}");
    assert!(text.contains("each post still waits for your ✅ Approve"));
    assert_eq!(kb["inline_keyboard"][0][0]["callback_data"], "/skill mra-visual-posts use 1228-1");
    assert_eq!(kb["inline_keyboard"][1][0]["callback_data"], "p:designedit");
    let saved = zerobrain::skills::design::load_draft(&skill.dir, "last").unwrap();
    assert_eq!(saved.copy.slides[2].headline, "The khatian, up to date", "code takes the dash out");
    // a change keeps the design number and is remembered for the next design
    match visual::run(&ctx, "edit last make the headline shorter").await.unwrap() {
        visual::Out::Designs { text, .. } => assert!(text.starts_with("🖼 Design 1228-1:") && text.contains("Changed: make the headline shorter"), "{text}"),
        _ => panic!("expected designs"),
    }
    assert!(std::fs::read_to_string(skill.dir.join("design_lessons.md")).unwrap().contains("make the headline shorter"));
    match visual::run(&ctx, "use 1228-1").await.unwrap() {
        visual::Out::Upload { id, files, caption } => {
            assert_eq!((id.as_str(), files.len()), ("1228-1", 7));
            assert!(caption.starts_with("Five papers protect your money"));
        }
        _ => panic!("expected the hand-over"),
    }
    // pictures for a person to look at (kept only when asked)
    if let Ok(dir) = std::env::var("ZB_DESIGN_OUT") {
        for f in &files {
            std::fs::copy(f, Path::new(&dir).join(f.file_name().unwrap())).unwrap();
        }
    }
}

/// A channel that keeps what a person would see: texts, picture sets and button cards.
#[derive(Default)]
struct Shown {
    said: Mutex<Vec<String>>,
    photos: Mutex<Vec<Vec<PathBuf>>>,
    cards: Mutex<Vec<(String, serde_json::Value)>>,
}
#[async_trait]
impl Notifier for Shown {
    async fn send(&self, text: &str) -> Result<()> {
        self.said.lock().unwrap().push(text.to_string());
        Ok(())
    }
    async fn send_with_buttons(&self, text: &str, keyboard: &serde_json::Value) -> Result<()> {
        self.cards.lock().unwrap().push((text.to_string(), keyboard.clone()));
        Ok(())
    }
    async fn send_photos(&self, files: &[PathBuf]) -> Result<()> {
        self.photos.lock().unwrap().push(files.to_vec());
        Ok(())
    }
}

fn khatian_json() -> String {
    serde_json::json!({
        "eyebrow": "Plot buyers",
        "headline": "Check the khatian before you pay",
        "gold": "khatian",
        "body": "",
        "slides": [
            {"headline": "Who owns it on record", "gold": "owns", "body": "The khatian shows the owner on government record. The name must match the seller."},
            {"headline": "Follow the chain", "gold": "chain", "body": "Trace the owner from the old CS and RS records to today's record."},
            {"headline": "Watch for khas land", "gold": "khas", "body": "Government land can never be sold to you, whatever the papers say."},
            {"headline": "Check the mutation", "gold": "mutation", "body": "The land office must have moved the plot into the seller's name."}
        ],
        "end": {"headline": "Not sure about a plot?", "gold": "plot", "body": "Send us the dag and mouza and we will tell you what to check."},
        "caption": "The khatian tells you who really owns a plot.\nSave this before your next site visit.\nQuestions? Message MRA or visit mrarealestatebd.com"
    })
    .to_string()
}

/// Live test 7 of docs/GO_LIVE_2026-12-28.md (29 Dec 2026): the owner asked in plain words and got a chat answer
/// with a slide outline, no pictures and no buttons. Plain words must reach the design the same way the button does.
#[tokio::test]
async fn a_plain_words_carousel_request_draws_the_slides_and_waits_for_approval() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    let (ws, mem, data) = (root.join("ws"), root.join("mem").join("AGENT_MEMORY.md"), root.join("data"));
    for p in [&ws, mem.parent().unwrap(), &data] {
        std::fs::create_dir_all(p).unwrap();
    }
    let mut m: HashMap<String, String> = HashMap::new();
    for (k, v) in [("TELEGRAM_BOT_TOKEN", "1234567890:TOKEN-SECRET"), ("TELEGRAM_USER_ID", "42"), ("LLM_BASE_URL", "http://127.0.0.1:1"), ("LLM_MODEL", "m")] {
        m.insert(k.into(), v.into());
    }
    m.insert("AGENT_MEMORY_PATH".into(), mem.display().to_string());
    m.insert("DATA_DIR".into(), data.display().to_string());
    m.insert("ENABLE_HEADLESS_CLAUDE".into(), "false".into());
    m.insert("DEFAULT_WORKSPACE".into(), ws.display().to_string());
    m.insert("CLAUDE_WORKSPACE_ALLOWLIST".into(), ws.display().to_string());
    let cfg = Arc::new(Config::from_map(&m).unwrap());
    let bridge = Arc::new(FsBridge::new(&mem).unwrap());
    let sched = Arc::new(Scheduler::load(&data, 0, 10).unwrap());
    let state = Arc::new(Mutex::new(State::in_memory()));
    let shown = Arc::new(Shown::default());
    let llm = Scripted::new(vec![], &khatian_json());
    let agent = Arc::new(Agent::new(llm.clone(), vec![], cfg.secrets()));
    let daemon = Daemon::new(cfg, bridge, llm, agent, shown.clone(), sched, state);

    // questions and changes about a carousel stay chat: nothing is drawn
    for q in ["What is a carousel?", "make the carousel shorter"] {
        daemon.handle_text(q).await;
        assert!(shown.photos.lock().unwrap().is_empty() && shown.cards.lock().unwrap().is_empty(), "{q} drew a design");
    }

    daemon.handle_text("Make a carousel on why plot buyers should check the khatian").await;
    let photos = shown.photos.lock().unwrap().clone();
    assert_eq!(photos.len(), 1, "one set of slides is shown; said: {:?}", shown.said.lock().unwrap());
    assert_eq!(photos[0].len(), 6, "cover, 4 slides, end");
    assert!(photos[0].iter().all(|f| std::fs::read(f).unwrap()[..2] == [0xff, 0xd8]), "every slide is a JPEG");
    let cards = shown.cards.lock().unwrap().clone();
    assert_eq!(cards.len(), 1, "one card with buttons");
    let (text, kb) = &cards[0];
    assert!(text.starts_with("🖼 Design ") && text.contains("a carousel of 6 slides"), "{text}");
    assert!(text.contains("Nothing is posted yet") && text.contains("each post still waits for your ✅ Approve"), "{text}");
    let use_it = kb["inline_keyboard"][0][0]["callback_data"].as_str().unwrap();
    assert!(use_it.starts_with("/skill mra-visual-posts use "), "{kb}");
    assert_eq!(kb["inline_keyboard"][1][0]["callback_data"], "p:designedit");
    // drawn and saved, never handed over or posted
    let d = zerobrain::skills::design::load_draft(&data.join("skills").join("mra-visual-posts"), "last").unwrap();
    assert_eq!(d.format, zerobrain::skills::design::Format::Carousel);
    assert!(d.topic.contains("why plot buyers should check the khatian"), "{}", d.topic);
    assert!(!d.used, "nothing goes to the post buttons before he taps Use these, and nothing posts before Approve");
    assert!(!shown.said.lock().unwrap().iter().any(|s| s.contains("ready to post")), "{:?}", shown.said.lock().unwrap());
}

#[tokio::test]
async fn a_design_that_breaks_a_rule_is_never_shown() {
    let (_d, reg) = installed();
    let skill = reg.get("mra-visual-posts").unwrap().clone();
    let roots: Vec<PathBuf> = vec![];
    let bad = serde_json::json!({"headline": "Call us now", "body": "Ring 01712 345678 for prices.", "caption": ""}).to_string();
    let llm = Scripted::new(vec![bad.clone(), bad], "{}");
    let ctx = visual::Ctx { skill: &skill, llm: &*llm, today: day("2026-12-28"), roots: &roots };
    let e = visual::run(&ctx, "make static our phone line").await.err().unwrap().to_string();
    assert!(e.contains("phone number"), "{e}");
    assert_eq!(*llm.calls.lock().unwrap(), 2, "one automatic fix round, then it stops");
}

#[tokio::test]
async fn library_photos_go_on_the_pages_whose_words_match_and_free_photos_keep_their_credit() {
    use zerobrain::skills::library::{Img, Library, Source};
    let (_d, reg) = installed();
    let skill = reg.get("mra-visual-posts").unwrap().clone();
    let roots: Vec<PathBuf> = vec![];
    let photo = |shade: u8| Img { w: 400, h: 500, rgb: vec![shade; 400 * 500 * 3] }.jpeg(85).unwrap();
    let mut lib = Library::open(&skill.dir);
    let own = lib.add(&photo(90), Source::Own, "own", "", "", vec!["land".into(), "deed".into()], "2026-12-28").unwrap();
    let stock = lib.add(&photo(200), Source::Stock, "CC BY 4.0", "Jane Roe, CC BY 4.0", "https://example.org/p/1", vec!["building".into(), "plan".into()], "2026-12-28").unwrap();
    let llm = Scripted::new(vec![carousel_json()], &carousel_json());
    let ctx = visual::Ctx { skill: &skill, llm: &*llm, today: day("2026-12-28"), roots: &roots };
    let text = match visual::run(&ctx, "make auto carousel, 5 slides: papers to check before buying a flat").await.unwrap() {
        visual::Out::Designs { text, .. } => text,
        _ => panic!("expected designs"),
    };
    assert!(text.contains("2 photos from your library"), "{text}");
    let d = zerobrain::skills::design::load_draft(&skill.dir, "last").unwrap();
    // cover, deed, approved plan, khatian, mutation, agreement, end
    assert_eq!(d.pics[1], Some(own.id), "the land deed slide gets his deed photo");
    assert_eq!(d.pics[2], Some(stock.id), "the building plan slide gets the free photo");
    assert_eq!(d.pics[6], None, "the end slide stays calm");
    assert!(d.copy.caption.ends_with("Photos: Jane Roe, CC BY 4.0"), "{}", d.copy.caption);
    match visual::run(&ctx, "use last").await.unwrap() {
        visual::Out::Upload { caption, .. } => assert!(caption.contains("Jane Roe")),
        _ => panic!("expected the hand-over"),
    }
    let lib = Library::open(&skill.dir);
    assert!(lib.pics().iter().all(|p| p.used == 1), "both are marked used");
    // the library's own buttons and words
    match visual::run(&ctx, "library").await.unwrap() {
        visual::Out::Designs { files, text, keyboard } => {
            assert!(files.is_empty() && text.contains("caption: library"), "{text}");
            assert_eq!(keyboard["inline_keyboard"][0][0]["callback_data"], "p:libfind");
        }
        _ => panic!("expected the library screen"),
    }
    assert!(matches!(visual::run(&ctx, "library find dhaka balcony").await.unwrap(), visual::Out::Search { words } if words == "dhaka balcony"));
    match visual::run(&ctx, &format!("library forget {}", own.id)).await.unwrap() {
        visual::Out::Messages(m) => assert!(m[0].contains("out of the library")),
        _ => panic!(),
    }
    assert_eq!(Library::open(&skill.dir).pics().len(), 1);
}
