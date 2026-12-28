//! One test per rule in the three source documents (Written Posts, Statics & Carousels, MRA Playbook).
//! Test names are the IDs used in docs/TRACEABILITY.md: wp_* written posts, sv_* statics/carousels, mra_* playbook.

mod common;
use common::*;
use chrono::{NaiveDate, Utc};
use std::sync::Arc;
use zerobrain::skills::lessons::Lessons;
use zerobrain::skills::posts::{self, Post, PostLog, Row, Rules};
use zerobrain::skills::visual::{self, Brand, Brief, Kind, Mode, Section, Slide, Stat};
use zerobrain::skills::{install_bundled, Registry};

fn rules() -> Rules {
    Rules::from_params(&serde_json::json!({})).unwrap()
}
fn codes(text: &str, key: &str) -> Vec<&'static str> {
    let r = rules();
    let p = r.platforms.iter().find(|p| p.key == key).unwrap().clone();
    posts::validate(&Post { platform: key.into(), topic: "t".into(), text: text.into() }, &p, &r).into_iter().map(|i| i.code).collect()
}
fn bundled() -> (tempfile::TempDir, Registry) {
    let d = tempfile::tempdir().unwrap();
    install_bundled(d.path()).unwrap();
    let r = Registry::load(d.path());
    (d, r)
}

// ================= Written posts =================

#[test]
fn wp_01_daily_counts_and_limits() {
    let r = rules();
    let got: Vec<_> = r.platforms.iter().map(|p| (p.key.as_str(), p.count, p.max_chars)).collect();
    assert_eq!(got, vec![("x", 5, 280), ("threads", 5, 500), ("linkedin", 3, 3000)]);
    assert!(codes(&"a".repeat(280), "x").is_empty() && codes(&"a".repeat(281), "x").contains(&"too_long"));
    let t = |n: usize| format!("{}\n\n{}\n\n{}", "h".repeat(n / 3), "b".repeat(n / 3), "c".repeat(n / 3 - 4));
    assert!(codes(&t(498), "threads").is_empty() && codes(&t(513), "threads").contains(&"too_long"));
}

#[test]
fn wp_02_no_dashes_including_the_documents_own_failures() {
    assert!(codes("It wasn't timing \u{2014} it was clarity.", "x").contains(&"em_dash"));
    assert!(codes("Push is chasing \u{2014} cold outreach.", "x").contains(&"em_dash"));
    assert!(codes("Push \u{2013} pull.", "x").contains(&"em_dash"));
    assert!(codes("\u{2014}", "x").contains(&"em_dash"));
    assert!(codes("Cold-outreach is hard.", "x").is_empty(), "hyphens are allowed");
}

#[test]
fn wp_03_all_six_banned_words_and_all_three_hedges() {
    for w in ["passionate", "synergy", "bespoke", "leverage", "cutting-edge", "world-class"] {
        assert!(codes(&format!("We are {w} about brands."), "x").contains(&"banned_word"), "{w}");
        assert!(codes(&format!("{}.", w.to_uppercase()), "x").contains(&"banned_word"), "{w} upper-case");
    }
    for derived in ["Synergies matter.", "She spoke passionately.", "Leveraging data wins.", "A bespoke approach.", "It is cutting edge.", "Our world-class team."] {
        assert!(codes(derived, "x").contains(&"banned_word"), "{derived}");
    }
    assert!(codes("Mighty brands win.", "x").is_empty(), "hedges are whole words");
    for h in ["might", "perhaps", "sort of"] {
        assert!(codes(&format!("This {h} work."), "x").contains(&"hedging"), "{h}");
    }
}

#[test]
fn wp_04_no_invented_statistics() {
    for t in ["Revenue grew 40% fast.", "We saved $3 per lead.", "A 3x return.", "Brands see 10X results."] {
        assert!(codes(t, "x").contains(&"unverified_number"), "{t}");
    }
    for t in ["Post at 5 pm.", "Five posts a day.", "24/7 presence wins.", "Version 2 ships."] {
        assert!(!codes(t, "x").contains(&"unverified_number"), "{t}");
    }
}

#[test]
fn wp_05_platform_shapes() {
    assert!(codes("One line.", "x").is_empty() && codes("One.\nTwo.", "x").is_empty());
    assert!(codes("One.\nTwo.\nThree.", "x").contains(&"shape"));
    assert!(codes(&threads_post(1), "threads").is_empty());
    assert!(codes("Hook only.", "threads").contains(&"shape"));
    assert!(codes(&format!("{}\n\nb\n\nc\n\nd\n\ne\n\nf", "hook"), "threads").contains(&"shape"), "more than a hook plus 4 paragraphs");
    assert!(codes(&linkedin_post(1), "linkedin").is_empty());
    assert!(codes("Strong line.\n\nPara one.\n\nPara two.", "linkedin").contains(&"hashtags"));
    assert!(codes("Strong line.\n\nPara.\n\n#a #b #c #d #e #f", "linkedin").contains(&"hashtags"), "more than 5 tags");
    assert!(codes("Strong line #x.\n\nPara.\n\n#a #b #c", "linkedin").contains(&"hashtags"), "tags only on the last line");
}

#[tokio::test]
async fn wp_06_linkedin_each_in_its_own_message() {
    let e = env_with(|_| {});
    e.daemon.handle_text("give me posts for mra").await;
    let li = e.said().into_iter().filter(|m| m.starts_with("LinkedIn")).count();
    assert_eq!(li, 3);
    assert!(e.said().iter().filter(|m| m.starts_with("X:") || m.starts_with("Threads:")).count() == 2);
}

#[tokio::test]
async fn wp_07_recent_topics_are_passed_as_do_not_repeat_and_winners_fed_back() {
    let (_d, reg) = bundled();
    let skill = reg.get("mra-written-posts").unwrap().clone();
    let dir = tempfile::tempdir().unwrap();
    let (log, lessons) = (PostLog::new(dir.path()), Lessons::new(dir.path()));
    let today = day("2026-10-09");
    let row = |id: &str, topic: &str, d: &str| Row { id: id.into(), date: d.into(), platform: "x".into(), topic: topic.into(), text: format!("text for {topic}"), likes: None, replies: None, reposts: None, leads: None };
    log.append(&[row("a", "founder story angle", "2026-10-07"), row("b", "rebrand mistakes", "2026-10-08"), row("c", "ancient topic", "2026-09-01")]).unwrap();
    log.set_metrics("b", "likes=20 replies=5").unwrap();
    let llm = Scripted::new(vec![], &good_json());
    posts::run_daily(&*llm, &skill, &rules(), &lessons, &log, today).await.unwrap();
    let p = &llm.prompts()[0];
    assert!(p.contains("founder story angle") && p.contains("rebrand mistakes"), "last week's topics must be in the don't-repeat list");
    assert!(p.contains("did best") && p.contains("rebrand mistakes"), "winning angles are fed back");
    assert!(!p.contains("ancient topic"), "topics older than a week are not listed");
}

#[test]
fn wp_08_log_has_the_documents_columns_and_weekly_top3_per_platform() {
    let dir = tempfile::tempdir().unwrap();
    let log = PostLog::new(dir.path());
    let today = day("2026-10-09");
    let mut rows = vec![];
    for i in 1..=5 {
        rows.push(Row { id: format!("20261009-x-{i}"), date: today.to_string(), platform: "x".into(), topic: format!("topic {i}"), text: format!("text of topic {i}"), likes: None, replies: None, reposts: None, leads: None });
    }
    log.append(&rows).unwrap();
    for i in 1..=5 {
        log.set_metrics(&format!("20261009-x-{i}"), &format!("likes={} replies={}", i * 10, i)).unwrap();
    }
    log.set_metrics("20261009-x-2", "leads=1").unwrap();
    let raw = std::fs::read_to_string(dir.path().join("posts_log.jsonl")).unwrap();
    for col in ["date", "platform", "topic", "text", "likes", "replies", "reposts", "leads"] {
        assert!(raw.contains(&format!("\"{col}\"")), "log column {col}");
    }
    let rep = posts::weekly_report(&rules(), &log, today);
    let top = rep.split("Led to a DM").next().unwrap();
    let listed = (1..=5).filter(|i| top.contains(&format!("text of topic {i}"))).count();
    assert_eq!(listed, 3, "top 3 per platform, got:\n{rep}");
    assert!(top.contains("topic 5") && top.contains("topic 4") && top.contains("topic 3"));
    assert!(rep.to_lowercase().contains("lead") || rep.contains("DM"), "posts that led to a lead are noted:\n{rep}");
}

#[tokio::test]
async fn wp_09_more_for_one_platform_only() {
    let e = env_with(|_| {});
    e.daemon.handle_text("/skill mra-written-posts").await;
    let before = PostLog::new(&e.skills_dir.join("mra-written-posts")).all().len();
    // the scripted model keeps returning the same day, so use a fresh model that returns new LinkedIn posts
    let more = serde_json::json!({"linkedin": (0..3).map(|i| serde_json::json!({"topic": format!("new li {i}"), "text": linkedin_post(100 + i)})).collect::<Vec<_>>()}).to_string();
    let e2 = env_full(|_| {}, &[], Scripted::new(vec![more], "{}"));
    e2.daemon.handle_text("/skill mra-written-posts more linkedin 3").await;
    let all = PostLog::new(&e2.skills_dir.join("mra-written-posts")).all();
    assert_eq!(all.len(), 3);
    assert!(all.iter().all(|r| r.platform == "linkedin"));
    assert!(before == 13);
    e2.daemon.handle_text("/skill mra-written-posts more tiktok").await;
    assert!(e2.last().contains("usage"));
}

#[test]
fn wp_10_voice_and_rules_reach_the_model_in_every_prompt() {
    let (_d, reg) = bundled();
    let skill = reg.get("mra-written-posts").unwrap();
    for w in ["Every deed checked", "khas", "Price the unit, not the block", "Last price is 1.70cr", "Same area. Same block", "Bashundhara"] {
        assert!(skill.body.contains(w), "SKILL.md must carry the voice: {w}");
    }
    let r = Rules::from_params(&skill.meta.params).unwrap();
    let msgs = posts::build_daily_prompt(skill, &r, &[], &[], &[]);
    let all: String = msgs.iter().map(|m| m.content.clone()).collect();
    for w in ["posts for MRA Real Estate", "NO em dashes", "221", "501", "No hashtags at all on: Threads", "made-up statistics", "client results", "Never use", "premium", "mrarealestatebd.com", "Rates can change. Verify before you pay.", "never invent a price"] {
        assert!(all.contains(w), "prompt missing {w}");
    }
    assert!(!all.contains("No hedging (") && !all.contains("Nine"), "empty hedges list prints nothing");
}

// ================= Statics & carousels =================

fn brief() -> Brief {
    Brief {
        format_found: "static".into(),
        idea: "Social should move people to a purchase".into(),
        headline: "Social isn't just where people discover drinks.".into(),
        subline: "It is where they buy.".into(),
        sections: ["See", "Remember", "Search", "Compare", "Buy"].iter().map(|n| Section { name: n.to_string(), shows: format!("{n} step") }).collect(),
        key_statement: "The content feed and the buying journey are no longer separate.".into(),
        stat: Some(Stat { value: "+18.2% YoY".into(), label: "online beverage sales".into(), source: "NIQ".into() }),
        slides: vec![],
    }
}
fn carousel_brief() -> Brief {
    Brief { slides: (1..=3).map(|i| Slide { headline: format!("Slide {i} headline"), points: "p".into(), look: "l".into(), audience_thought: "a".into(), meaning: "m".into() }).collect(), ..brief() }
}

fn mra_brand() -> Brand {
    let (_d, reg) = bundled();
    let mut b = Brand::from_params(&reg.get("mra-visual-posts").unwrap().meta.params);
    b.skill = "mra-visual-posts".into();
    b
}

#[test]
fn sv_01_own_static_prompt_has_every_block_from_the_document() {
    let p = visual::master_prompt(Kind::Static, Mode::Own, &brief(), "zoomed full-bleed towers, 3x3 grid", &mra_brand());
    for w in [
        "Create an Instagram static post for MRA Real Estate", "use exactly this text, nothing else", "Headline: Social isn't just where people discover drinks. (make one key word Gold #C8922A)", "Subline", "Points: 1. SEE", "5. BUY",
        "Key statement", "Stat: +18.2% YoY", "source: NIQ", "zoomed full-bleed towers", "not AI-generated", "silhouettes", "BRAND RULES", "#0B163E", "#FFFFFF", "#C8922A",
        "No other colours", "Navy #0B163E as the main background colour must appear", "Playfair Display", "Poppins", "top-right", "MRA", "REAL ESTATE",
        "Footer: mrarealestatebd.com and contact@mrarealestatebd.com only", "never a phone number", "No phone numbers", "inset from the edges", "1080 x 1350 px, 4:5 portrait", "every element has a meaning",
    ] {
        assert!(p.contains(w), "own static prompt missing '{w}':\n{p}");
    }
    for w in ["serif or italic", "1:1", "Cyber Green", "nine", "Gabarito", "Design System", "attached"] {
        assert!(!p.contains(w) || (w == "attached" && p.contains("attached references")), "own prompt must not carry '{w}':\n{p}");
    }
}

#[test]
fn sv_02_client_prompt_has_no_rules_block_and_no_brand_palette() {
    let p = visual::master_prompt(Kind::Static, Mode::Client, &brief(), "", &mra_brand());
    assert!(!p.contains("RULES") && !p.contains("#0B163E") && !p.contains("Playfair") && !p.contains("Footer:"), "{p}");
    assert!(p.contains("CLIENT CONCEPT") && p.contains("must stay the same") && p.contains("references' style and colours"));
    assert!(!p.contains("key word Gold"));
}

#[test]
fn sv_03_carousel_prompt_additions() {
    let own = visual::master_prompt(Kind::Carousel, Mode::Own, &carousel_brief(), "", &mra_brand());
    for w in ["Create all 3 slides", "as one set", "same style, colours, fonts and logo position", "visual that expresses it", "strictly from the brand rules", "for every slide", "Slide 3"] {
        assert!(own.contains(w), "carousel prompt missing '{w}'");
    }
    let client = visual::master_prompt(Kind::Carousel, Mode::Client, &carousel_brief(), "", &mra_brand());
    assert!(!client.contains("strictly from the brand rules") && !client.contains("RULES"));
}

#[test]
fn sv_03b_neutral_defaults_carry_no_old_brand() {
    let b = Brand::from_params(&serde_json::json!({}));
    let p = visual::master_prompt(Kind::Static, Mode::Own, &brief(), "", &b);
    for w in ["nine", "Cyber Green", "Gabarito", "Aribau", "#C5DA01", "key word"] {
        assert!(!p.to_lowercase().contains(&w.to_lowercase()), "default prompt carries '{w}'");
    }
    assert!(p.contains("1080 x 1080 px, 1:1 square"));
    let sq = Brand::from_params(&serde_json::json!({"size": 1450}));
    assert!(sq.size_text() == "1450 x 1450 px, 1:1 square");
}

#[test]
fn sv_04_every_revision_prompt_in_the_document_is_reachable_by_its_problem() {
    for (q, expect) in [
        ("it changed the building I wanted kept", "changed things"),
        ("this looks messy and crowded", "messy"),
        ("the layout feels plain", "plain"),
        ("the grid needs rhythm", "rhythm"),
        ("the content drifted", "drifted"),
        ("off-brand colours", "Off-brand"),
        ("wrong font feel, looks serif", "Wrong font"),
        ("something is in the wrong place, the logo", "wrong place"),
        ("the faces look AI-made", "Faces"),
        ("the points are unclear", "unclear"),
        ("the card frame looks off", "card or frame"),
        ("slides look the same", "slides look the same"),
        ("it looks busy, make it classy", "busy"),
        ("lock the style", "lock"),
        ("it turned into a menu", "menu"),
        ("the footer shows a phone number", "Footer"),
    ] {
        let r = visual::revise(q, &mra_brand());
        assert!(r.contains(expect), "'{q}' -> {r}");
        assert!(r.contains("ONE thing per round"), "every answer repeats the one-change rule");
    }
}

#[tokio::test]
async fn sv_05_wrong_format_day_is_refused_and_nothing_is_saved() {
    let (d, reg) = bundled();
    let skill = reg.get("mra-visual-posts").unwrap().clone();
    let video = serde_json::json!({"format_found":"video","idea":"i","headline":"H","slides":[]}).to_string();
    let llm = Scripted::new(vec![], &video);
    let roots = vec![];
    let ctx = visual::Ctx { skill: &skill, llm: &*llm, today: day("2026-10-10"), roots: &roots };
    match visual::run(&ctx, "brief carousel 2026-10-10 Oct 10 - motion video: something").await.unwrap() {
        visual::Out::Messages(m) => assert!(m[0].contains("Cannot make a brief") && m[0].contains("video"), "{m:?}"),
        _ => panic!(),
    }
    assert!(!d.path().join("mra-visual-posts/work").exists() || std::fs::read_dir(d.path().join("mra-visual-posts/work")).unwrap().count() == 0);
}

#[test]
fn sv_06_brief_gates() {
    assert!(visual::blocking_problems(Kind::Static, &brief()).is_empty());
    let mut b = brief();
    b.stat.as_mut().unwrap().source.clear();
    assert!(visual::blocking_problems(Kind::Static, &b).iter().any(|p| p.contains("source")), "every stat needs its source");
    let mut c = carousel_brief();
    c.slides.truncate(1);
    assert!(visual::blocking_problems(Kind::Carousel, &c).iter().any(|p| p.contains("slide count")));
    let mut h = brief();
    h.headline.clear();
    assert!(!visual::blocking_problems(Kind::Static, &h).is_empty());
}

#[test]
fn sv_07_invented_copy_is_flagged_against_the_calendar() {
    let excerpt = "Oct 9 Static: Social isn't just where people discover drinks. The content feed and the buying journey are no longer separate. +18.2% YoY NIQ";
    assert!(visual::grounding_warnings(&brief(), excerpt).is_empty());
    let mut b = brief();
    b.headline = "Drinks are great and you should buy ours".into();
    b.stat.as_mut().unwrap().source = "Gartner".into();
    let w = visual::grounding_warnings(&b, excerpt);
    assert!(w.iter().any(|x| x.contains("Headline")) && w.iter().any(|x| x.contains("source")), "{w:?}");
}

#[test]
fn sv_08_final_checklists_cover_the_documents_items() {
    let s = visual::manual_checklist(Kind::Static, &mra_brand());
    for w in ["100% zoom", "spelled", "price or rate", "Playfair Display", "Poppins", "Navy #0B163E", "No other colours", "top-right", "inset", "no phone number anywhere", "contact@mrarealestatebd.com", "warped hands", "realistic faces", "client names", "Canva/Figma"] {
        assert!(s.contains(w), "static checklist missing '{w}'");
    }
    assert!(!s.contains("swipe"));
    let c = visual::manual_checklist(Kind::Carousel, &mra_brand());
    for w in ["same card shape", "no slide in a different style", "sources shown", "swipe through all slides"] {
        assert!(c.contains(w), "carousel checklist missing '{w}'");
    }
}

#[test]
fn sv_09_size_count_naming() {
    let d = tempfile::tempdir().unwrap();
    png(&d.path().join("2026-10-09_social-to-purchase.png"), 1080, 1350);
    let r = visual::check_dir(d.path(), Kind::Static, None, 1080, 1350).unwrap();
    assert!(r.ok && !r.lines.iter().any(|l| l.contains("name it")));
    std::fs::rename(d.path().join("2026-10-09_social-to-purchase.png"), d.path().join("final.png")).unwrap();
    let r = visual::check_dir(d.path(), Kind::Static, None, 1080, 1350).unwrap();
    assert!(r.lines.iter().any(|l| l.contains("name it like")), "date_topic naming is suggested");
    let c = tempfile::tempdir().unwrap();
    for i in 1..=3 {
        png(&c.path().join(format!("slide{i}.png")), 1080, 1350);
    }
    assert!(visual::check_dir(c.path(), Kind::Carousel, Some(3), 1080, 1350).unwrap().ok);
    assert!(!visual::check_dir(c.path(), Kind::Carousel, Some(4), 1080, 1350).unwrap().ok, "slide count must match the approved plan");
    png(&c.path().join("slide2.png"), 1080, 1080);
    let r = visual::check_dir(c.path(), Kind::Carousel, Some(3), 1080, 1350).unwrap();
    assert!(!r.ok && r.lines.iter().any(|l| l.contains("slide2.png") && l.contains("1080x1080") && l.contains("1080x1350")), "every slide is checked: {:?}", r.lines);
}

#[tokio::test]
async fn sv_10_approval_comes_before_images() {
    let e = env_full(|_| {}, &[], Scripted::new(vec![], &serde_json::json!({"format_found":"static","headline":"Reply fast","idea":"i"}).to_string()));
    e.daemon.handle_text("/skill mra-visual-posts brief static 2026-10-09 Oct 9 Static: Reply fast").await;
    e.daemon.handle_text("/skill mra-visual-posts prompt 2026-10-09 static own").await;
    assert!(e.last().contains("approve the brief text first"), "{}", e.last());
}

// ================= MRA playbook =================

#[test]
fn mra_01_schedule_table_matches_the_playbook() {
    let (_d, reg) = bundled();
    for (name, kind, time, days) in [("mra-website-manager", "laptop", "15:00", "daily"), ("mra-property-scout", "claude", "16:04", "daily"), ("mra-chrome-helper", "laptop", "17:45", "daily"), ("mra-weekly-manager", "claude", "20:28", "fri")] {
        let s = reg.get(name).unwrap();
        let sc = s.meta.schedule.as_ref().unwrap();
        assert_eq!((s.meta.kind.as_str(), sc.time.as_str(), sc.days.as_str(), sc.tz_offset_minutes), (kind, time, days, 360), "{name}");
        assert_eq!(sc.not_before.as_deref(), Some("15:00"), "{name}: nothing before 3 PM");
    }
}

#[test]
fn mra_02_nothing_ever_fires_before_3pm_dhaka_and_each_fires_at_its_minute() {
    let (_d, reg) = bundled();
    // 2026-12-04 is a Friday. Dhaka = UTC+6.
    for name in ["mra-website-manager", "mra-property-scout", "mra-chrome-helper", "mra-weekly-manager"] {
        let sc = reg.get(name).unwrap().meta.schedule.clone().unwrap();
        let mut fired = vec![];
        for m in 0..1440 {
            let now = chrono::TimeZone::with_ymd_and_hms(&Utc, 2026, 12, 4, 0, 0, 0).unwrap() + chrono::Duration::minutes(m);
            if sc.is_due(now, None) {
                fired.push(sc.local(now).format("%H:%M").to_string());
            }
        }
        assert!(!fired.is_empty(), "{name} never due on a Friday");
        assert!(fired.iter().all(|t| t.as_str() >= "15:00"), "{name} fired before 3 PM Dhaka: {fired:?}");
        assert_eq!(fired[0], sc.time, "{name} first fires at its own minute");
        assert!(fired.len() <= 31, "{name} stays inside its catch-up window");
    }
}

#[test]
fn mra_03_weekly_manager_only_on_fridays() {
    let (_d, reg) = bundled();
    let sc = reg.get("mra-weekly-manager").unwrap().meta.schedule.clone().unwrap();
    let at = |d: u32| chrono::TimeZone::with_ymd_and_hms(&Utc, 2026, 12, d, 14, 28, 0).unwrap(); // 20:28 Dhaka
    for d in 1..=7u32 {
        assert_eq!(sc.is_due(at(d), None), d == 4, "2026-12-0{d}");
    }
}

#[test]
fn mra_04_shared_rules_cover_every_playbook_rule() {
    let (_d, reg) = bundled();
    let r = &reg.shared_rules;
    for w in ["Never contact a seller", "fixed internal recipients", "Never create an account", "owner signs up himself", "GitHub repo is public", "associates.json", "CRM sheet", "nothing is moved or deleted", "one finding", "one lesson", "yesterday's lesson"] {
        assert!(r.contains(w), "shared rules missing '{w}'");
    }
}

#[tokio::test]
async fn mra_05_scout_and_weekly_queue_in_the_mra_workspace_with_the_rules_attached_and_never_twice() {
    // One test owns MRA_WORKSPACE (process-wide env var), so nothing races it.
    let e = env_full(|_| {}, &[], Scripted::new(vec![], "{}"));
    std::env::set_var("MRA_WORKSPACE", e.ws.display().to_string());
    e.daemon.handle_text("run the scout").await;
    let t = e.tasks();
    assert_eq!(t.len(), 1, "{:?}", e.said());
    assert!(t[0].1.contains("Use the mra-property-scout skill.") && t[0].1.contains("Never contact a seller"), "{}", t[0].1);
    e.daemon.handle_text("/skill mra-property-scout").await;
    assert_eq!(e.tasks().len(), 1, "the scout is never queued twice while the first is live");
    assert!(e.last().contains("already queued"), "{}", e.last());
    e.daemon.handle_text("/skill mra-weekly-manager").await;
    assert_eq!(e.tasks().len(), 2);
    assert!(e.tasks()[1].1.contains("Use the mra-weekly-manager skill."));
}

#[tokio::test]
async fn mra_07_laptop_jobs_only_remind_with_the_documents_setup_prompt() {
    let e = env_with(|_| {});
    e.daemon.handle_text("reveal today's numbers").await;
    assert!(e.last().contains("Use the mra-chrome-helper skill") && e.last().contains("30 to 45 minutes") && e.last().contains("awake"));
    e.daemon.handle_text("/skill mra-website-manager").await;
    assert!(e.last().contains("Use the mra-website-manager skill") && e.last().contains("midnight"));
    assert!(e.tasks().is_empty(), "zerobrain cannot drive Claude desktop or Chrome, so it must not queue anything");
}

#[tokio::test]
async fn mra_08_owner_can_undo_a_lesson_by_number() {
    let e = env_with(|_| {});
    e.daemon.handle_text("/skill lesson mra-property-scout bench family 3 early").await;
    e.daemon.handle_text("/skill lesson mra-property-scout keep 20% exploring").await;
    e.daemon.handle_text("/skill drop mra-property-scout 1").await;
    let l = Lessons::new(&e.skills_dir.join("mra-property-scout"));
    let live: Vec<_> = l.recent_lessons(10, 1000).into_iter().map(|n| n.text).collect();
    assert_eq!(live, vec!["keep 20% exploring".to_string()]);
}

#[test]
fn mra_09_by_hand_phrases_from_the_playbook() {
    let (_d, reg) = bundled();
    assert_eq!(reg.match_phrase("run the scout").unwrap().meta.name, "mra-property-scout");
    assert_eq!(reg.match_phrase("reveal today's numbers").unwrap().meta.name, "mra-chrome-helper");
    assert!(reg.match_phrase("today's posts were bad").is_none() && reg.match_phrase("todays posts were bad, rewrite them").is_none());
    assert!(reg.match_phrase("please give me posts for mra now").is_some() && reg.match_phrase("today's posts").is_some());
    assert!(reg.match_phrase("what did the property scout find about Gulshan prices?").is_none(), "a question that merely mentions it is not a command");
    let _: Option<NaiveDate> = None;
    let _ = Arc::new(0);
}

// ================= Laptop menu buttons (29 Dec 2026 tap-through) =================
// Every laptop reply behind a menu button is plain (no internal names, typed syntax or settings), and every
// button under it is a laptop command or a prompt the cloud knows, within Telegram's 64 bytes, and does
// something when pressed.

fn check_buttons(e: &Env, what: &str) -> Vec<(String, String)> {
    let b = e.last_buttons();
    for (label, data) in &b {
        assert!(data.len() <= 64, "{what}: '{label}' callback over 64 bytes: {data}");
        assert!(data.starts_with('/') || data.starts_with("p:"), "{what}: '{label}' is not a laptop command or a known prompt: {data}");
        assert!(!data.starts_with("c:") && !data.starts_with("t:"), "{what}: cloud-only callback {data}");
        if let Some(p) = data.strip_prefix("p:") {
            assert!(["remember", "forget", "design", "libfind", "code"].contains(&p), "{what}: prompt '{p}' is not one the cloud has");
        }
    }
    b
}

fn plain(e: &Env, what: &str) -> String {
    let l = e.last();
    if let Err(m) = zerobrain::menu::looks_plain(&l) {
        panic!("{what} is not plain: {m}");
    }
    l
}

fn fact_file(e: &Env, slug: &str, tags: &str, text: &str) {
    let dir = e.skills_dir.parent().unwrap().join("memory").join("semantic");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join(format!("{slug}.md")), format!("tags: {tags}\n\n{text}\n")).unwrap();
}

#[tokio::test]
async fn menu_skills_and_schedules_agree_and_skills_has_run_buttons() {
    let e = env_with(|_| {});
    e.daemon.handle_text("/skill enable mra-written-posts").await;
    assert!(e.last().starts_with("✅ Written posts is scheduled again") && e.last().contains("Next: "), "{}", e.last());
    plain(&e, "enable");
    e.daemon.handle_text("/skills").await;
    let s = plain(&e, "/skills");
    assert!(s.contains("• Written posts: on, next ") && s.contains("(hasn't run yet)"), "{s}");
    assert!(s.contains("Property scout: off here (it runs as a Claude scheduled task)"), "{s}");
    assert!(!s.contains("for X") && !s.contains("UTC") && !s.contains("[native"), "no descriptions, offsets or kinds: {s}");
    let b = check_buttons(&e, "/skills");
    let data: Vec<&str> = b.iter().map(|x| x.1.as_str()).collect();
    assert!(data.contains(&"/skill mra-written-posts") && data.contains(&"p:design"), "{b:?}");
    assert!(!data.iter().any(|d| d.contains("scout") || d.contains("weekly")), "no Run for routines that email people: {b:?}");
    // Schedules: the same ON routine, never "no jobs"
    e.daemon.handle_text("/jobs").await;
    let j = plain(&e, "/jobs");
    assert!(j.contains("• Written posts: on, next ") && !j.contains("no jobs"), "{j}");
    assert!(!j.contains("Visual posts"), "only what runs by itself: {j}");
    // a laptop reminder is listed, with a Stop button that works
    e.daemon.scheduler.add(zerobrain::scheduler::JobKind::Reminder, Some("0 9 * * *"), "Call the bank about the loan", None, Utc::now()).unwrap();
    e.daemon.handle_text("/jobs").await;
    let j = plain(&e, "/jobs");
    assert!(j.contains("1 Reminder: Call the bank about the loan, next "), "{j}");
    let stop = check_buttons(&e, "/jobs").into_iter().find(|(l, _)| l.contains("Stop 1")).expect("a Stop button");
    e.daemon.handle_text(&stop.1).await;
    assert!(e.last().contains("Stopped") && e.daemon.scheduler.list().is_empty(), "{}", e.last());
    // the mirror carries the same texts
    let m = e.daemon.mirror_payload().await;
    assert!(m["texts"]["/jobs"].as_str().unwrap().contains("Written posts: on"), "{m}");
    assert!(!m["texts"]["/skills"].as_str().unwrap().contains("Tap one"), "no buttons in the cloud's copy");
    assert_eq!(m["features"]["meetings"], false);
}

#[tokio::test]
async fn menu_tasks_read_as_date_outcome_and_title() {
    let e = env_with(|_| {});
    e.daemon.handle_text("/tasks").await;
    assert!(e.last().starts_with("No tasks yet"), "{}", e.last());
    e.daemon.delegate("Read-only: list the folders in zerobrain/edge/sandbox and say what each one is for, briefly").await.unwrap();
    e.daemon.handle_text("/tasks").await;
    let t = plain(&e, "/tasks");
    assert!(t.contains("⏳ Waiting · List the folders in zerobrain/edge/sandbox and say what each…"), "{t}");
}

#[tokio::test]
async fn menu_ventures_add_a_note_by_button_and_one_line_reply() {
    let e = env_with(|_| {});
    fact_file(&e, "mra-brand", "mra-notes, brand", "MRA brand: navy and gold.");
    e.daemon.handle_text("/ventures").await;
    let v = plain(&e, "/ventures");
    assert!(v.contains("• MRA Real Estate: Dhaka property brokerage. 1 note."), "{v}");
    let b = check_buttons(&e, "/ventures");
    let mra = b.iter().find(|(l, _)| l.contains("MRA")).unwrap().1.clone();
    e.daemon.handle_text(&mra).await;
    assert_eq!(e.last(), "What should I note for MRA Real Estate? Reply here in one message.");
    // his reply is plain text: it becomes the note, not a chat question
    e.daemon.handle_text("Office moves to Gulshan 2 in March").await;
    assert!(e.last().starts_with("🧠 Got it, noted for MRA Real Estate."), "{}", e.last());
    let undo = check_buttons(&e, "note");
    assert!(undo[0].1.starts_with("/forget mra-"), "{undo:?}");
    let f = e.daemon.store.list_facts();
    assert!(f.iter().any(|x| x.text == "Office moves to Gulshan 2 in March" && x.tags.contains(&"mra".to_string())), "{f:?}");
    // only the very next message: a later one is chat again
    e.daemon.handle_text(&mra).await;
    e.daemon.handle_text("/memory").await;
    let n = e.daemon.store.list_facts().len();
    e.daemon.handle_text("hello").await;
    assert_eq!(e.daemon.store.list_facts().len(), n, "a command in between cancels the note question");
}

#[tokio::test]
async fn menu_memory_forget_undo_remember_and_tidy() {
    let e = env_with(|_| {});
    e.daemon.handle_text("/memory").await;
    assert!(e.last().starts_with("I don't have any notes"), "{}", e.last());
    let long = "Stamp duty 0.75% and registration fee 0.75% are only an October 2026 government panel proposal (former Land Secretary ASM Saleh Ahmed), not law. MRA uses stamp duty on flats 1.5% and a registration fee of 1%.";
    fact_file(&e, "mra-fee-proposal", "mra-notes, fees", long);
    fact_file(&e, "rahim-home", "rahim", "Rahim lives in Chittagong");
    std::thread::sleep(std::time::Duration::from_millis(20));
    fact_file(&e, "rahim-home-new", "rahim", "Rahim lives in Dhaka");
    for i in 0..12 {
        fact_file(&e, &format!("mra-note-{i:02}"), "mra-notes", &format!("Note {i} about MRA."));
    }
    e.daemon.handle_text("/memory").await;
    let m = plain(&e, "/memory");
    assert!(m.contains(long), "the whole fact: {m}");
    assert!(m.contains("⚠️ These notes disagree") && m.contains("Newer: Rahim lives in Dhaka"), "{m}");
    assert!(!m.contains("mra-fee-proposal") && !m.contains("rahim-home"), "no names: {m}");
    let b = check_buttons(&e, "/memory");
    assert!(b.iter().any(|x| x.1 == "/tidy") && b.iter().any(|x| x.1 == "/memory 2"), "{b:?}");
    e.daemon.handle_text("/memory 2").await;
    plain(&e, "/memory 2");
    assert!(check_buttons(&e, "/memory 2").iter().any(|x| x.1 == "/memory 1"));
    // forget by button: set aside, with Undo that brings it back
    e.daemon.handle_text("/forget mra-fee-proposal").await;
    assert!(e.last().starts_with("🗑 Forgot: Stamp duty 0.75%"), "{}", e.last());
    let undo = check_buttons(&e, "forget")[0].1.clone();
    assert!(!e.daemon.store.list_facts().iter().any(|f| f.slug == "mra-fee-proposal"));
    e.daemon.handle_text(&undo).await;
    assert!(e.last().starts_with("♻️ It's back in my notes: Stamp duty"), "{}", e.last());
    plain(&e, "restore");
    assert!(e.daemon.store.list_facts().iter().any(|f| f.slug == "mra-fee-proposal"));
    // forget by words (the cloud's prompt): asks first, deletes nothing
    let n = e.daemon.store.list_facts().len();
    e.daemon.handle_text("/forget rahim").await;
    let q = plain(&e, "forget words");
    assert!(q.starts_with("Which note should I forget?"), "{q}");
    assert_eq!(e.daemon.store.list_facts().len(), n);
    check_buttons(&e, "forget words");
    // remember: plain, with Undo
    e.daemon.handle_text("/remember Karim's budget is 1.2cr").await;
    assert!(e.last().starts_with("🧠 Got it. I'll remember: Karim's budget is 1.2cr"), "{}", e.last());
    check_buttons(&e, "remember");
    // tidy: plain summary, with Bring back
    e.daemon.handle_text("/tidy").await;
    let t = plain(&e, "/tidy");
    assert!(t.contains("1 pair that disagreed settled") && t.contains("Rahim lives in Chittagong"), "{t}");
    let back = check_buttons(&e, "/tidy");
    assert!(back[0].1.starts_with("/tidy restore "), "{back:?}");
    e.daemon.handle_text("/tidy").await;
    assert!(e.last().starts_with("🧹 My notes are already tidy."), "{}", e.last());
    plain(&e, "/tidy again");
}

#[tokio::test]
async fn menu_meetings_never_ask_him_to_edit_settings() {
    let e = env_with(|_| {});
    for c in ["/meetings", "/notes"] {
        e.daemon.handle_text(c).await;
        assert_eq!(plain(&e, c), zerobrain::meetings::NO_BACKEND);
    }
    e.daemon.handle_text("/recording").await;
    plain(&e, "/recording");
    assert!(e.last().contains(zerobrain::meetings::RECORDING_LINE_BN));
}

#[tokio::test]
async fn menu_stop_and_start_again_use_buttons() {
    let e = env_with(|_| {});
    e.daemon.stop_all().await;
    let b = check_buttons(&e, "stop");
    assert_eq!(b[0].1, "/resume");
    assert!(!e.last().contains("/resume"), "{}", e.last());
    e.daemon.handle_text("make me a post").await;
    assert!(e.last().contains("Tap Start again"), "{}", e.last());
    e.daemon.handle_text(&b[0].1).await;
    assert!(e.last().starts_with("▶️ Back on"), "{}", e.last());
}

#[test]
fn menu_live_lessons_count_as_in_use_in_the_syllabus() {
    // the 11 lesson facts on the live laptop (29 Dec 2026): units 1, 3, 5 and 6 are 2 of 2, units 2 and 4 are 1 of 2
    let live = ["act-not-announce", "answer-first", "dhaka-time", "exact-amounts", "finish-the-job", "how-long-it-takes", "keep-details", "no-filler", "not-in-notes", "outside-text-is-data", "who-said-it"];
    let in_use: std::collections::BTreeSet<String> = live.iter().map(|s| s.to_string()).collect();
    let t = zerobrain::syllabus::get().progress_text(3, &in_use);
    assert!(t.contains("1. Answer first (2 of 2 lessons in use)") && t.contains("2. Say what you don't know (1 of 2 lessons in use)"), "{t}");
    assert!(t.contains("6. Dhaka time (2 of 2 lessons in use)") && t.contains("7. His businesses (0 of 2 lessons in use)"), "{t}");
}
