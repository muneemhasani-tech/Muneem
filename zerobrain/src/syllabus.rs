//! The syllabus: what every model behind ZeroBrain is taught, one unit an evening.
//!
//! None of the models can be retrained from here (Gemini, the GLM backup and Workers AI are rented). What they all
//! share is the prompt, so "training" is lessons: a rule, a worked example and a test. Claude Code is the teacher. Each
//! evening it gets the next unit of `syllabus.json` alongside the day's ratings and corrections, fits the unit's
//! lessons to the owner's own facts, and sends them to the Worker, which tests every lesson on its own before using
//! it. Lessons end up as shared memory facts named `lesson-<topic>`, so the laptop's model (Gemini, then GLM) gets the
//! same lessons as the cloud's (`lessons_block`). After the last unit the syllabus starts again as a review.

use crate::brain::store::MemoryStore;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeSet;
use std::sync::OnceLock;

pub const SYLLABUS_JSON: &str = include_str!("../syllabus.json");
/// At most this many lessons go into one prompt, within this many characters (as on the Worker).
pub const LESSONS_IN_PROMPT: usize = 4;
pub const LESSONS_MAX_CHARS: usize = 1200;

#[derive(Deserialize, Serialize, Clone, Debug)]
pub struct Test {
    pub q: String,
    #[serde(default)]
    pub must: Vec<String>,
    #[serde(default)]
    pub must_not: Vec<String>,
    /// An answer that passes, kept to prove the test can be passed (not sent to anyone).
    #[serde(default)]
    pub ideal: String,
}

#[derive(Deserialize, Serialize, Clone, Debug)]
pub struct Lesson {
    pub topic: String,
    pub rule: String,
    pub example_q: String,
    pub example_a: String,
    pub test: Test,
}

#[derive(Deserialize, Serialize, Clone, Debug)]
pub struct Unit {
    pub id: String,
    pub title: String,
    pub goal: String,
    #[serde(default)]
    pub from: String,
    pub lessons: Vec<Lesson>,
}

#[derive(Deserialize, Clone, Debug)]
pub struct Syllabus {
    pub version: u32,
    pub units: Vec<Unit>,
}

pub fn get() -> &'static Syllabus {
    static S: OnceLock<Syllabus> = OnceLock::new();
    S.get_or_init(|| serde_json::from_str(SYLLABUS_JSON).expect("syllabus.json is checked by the tests"))
}

impl Syllabus {
    /// The unit for teaching run number `n` (0-based); wraps round for the review rounds.
    pub fn unit(&self, n: usize) -> &Unit {
        &self.units[n % self.units.len()]
    }

    /// What goes into the teacher's queue: the unit without the `ideal` answers.
    pub fn unit_for_teacher(&self, n: usize) -> Value {
        let u = self.unit(n);
        let round = n / self.units.len() + 1;
        serde_json::json!({
            "unit": format!("{} of {}", n % self.units.len() + 1, self.units.len()),
            "round": round,
            "id": u.id, "title": u.title, "goal": u.goal,
            "lessons": u.lessons.iter().map(|l| serde_json::json!({
                "topic": l.topic, "rule": l.rule, "example_q": l.example_q, "example_a": l.example_a,
                "test": { "q": l.test.q, "must": l.test.must, "must_not": l.test.must_not },
            })).collect::<Vec<_>>(),
        })
    }

    /// /syllabus: where teaching stands. `next` is the next run's number; `in_use` the lesson topics live now.
    pub fn progress_text(&self, next: usize, in_use: &BTreeSet<String>) -> String {
        let n = self.units.len();
        let round = next / n + 1;
        let mut out = format!("🎓 Syllabus, round {round}: one unit each evening, taught by Claude Code to every model I use.\n");
        for (i, u) in self.units.iter().enumerate() {
            let live = u.lessons.iter().filter(|l| in_use.contains(&topic_slug(&l.topic))).count();
            let mark = if i == next % n { "▶" } else if round > 1 || i < next % n { "✓" } else { "○" };
            out.push_str(&format!("{mark} {}. {} ({live} of {} lessons in use)\n", i + 1, u.title, u.lessons.len()));
        }
        out.push_str("A lesson is used only after it passes its own test, so some may wait or be dropped.");
        out
    }

    /// The topics a unit teaches, as the Worker names them.
    pub fn topics(&self, n: usize) -> Vec<String> {
        self.unit(n).lessons.iter().map(|l| topic_slug(&l.topic)).collect()
    }
}

/// The Worker's topicSlug: lower case, words joined by '-', at most 5 words and 40 characters.
pub fn topic_slug(s: &str) -> String {
    let low = s.to_lowercase();
    let words: Vec<String> = low
        .split(|c: char| !(c.is_ascii_lowercase() || c.is_ascii_digit() || ('\u{0980}'..='\u{09FF}').contains(&c)))
        .filter(|w| !w.is_empty())
        .take(5)
        .map(String::from)
        .collect();
    let mut s: String = words.join("-");
    if s.chars().count() > 40 {
        s = s.chars().take(40).collect();
    }
    if s.is_empty() {
        "general".into()
    } else {
        s
    }
}

const STOP: &str = "a an the and or but if of to in on at for from by with about as is are was were be been it its this that these those what which who how when where why do does did can could should would will i me my you your we our he she they them his her their not no yes please tell give send make get show";

/// The Worker's tokens(): words over 2 letters, minus common ones, with a plain -s/-es/-ing ending taken off.
pub(crate) fn tokens(s: &str) -> BTreeSet<String> {
    let stop: BTreeSet<&str> = STOP.split(' ').collect();
    s.to_lowercase()
        .replace(['’', '‘'], "'")
        .split(|c: char| !(c.is_alphanumeric() || c == '%'))
        .filter(|w| w.chars().count() > 2 && !stop.contains(w))
        .map(|w| {
            for end in ["ing", "es", "s"] {
                if let Some(x) = w.strip_suffix(end) {
                    return x.to_string();
                }
            }
            w.to_string()
        })
        .collect()
}

/// The lessons that fit this message (the Worker's pickLessons), from the shared `lesson-` facts.
/// The Worker's queryTokens(): a message in Bangla script also counts as "bangla" and "language", so the
/// reply-language lesson reaches a Bangla question that shares no English word with it.
pub(crate) fn query_tokens(s: &str) -> BTreeSet<String> {
    let mut t = tokens(s);
    if s.chars().any(|c| ('\u{0980}'..='\u{09FF}').contains(&c)) {
        t.insert("bangla".into());
        t.insert("language".into());
    }
    t
}

pub fn pick_lessons(store: &MemoryStore, query: &str) -> Vec<(String, String)> {
    let q = query_tokens(query);
    let mut scored: Vec<(usize, String, String)> = store
        .list_facts()
        .into_iter()
        .filter(|f| f.slug.starts_with("lesson-"))
        .map(|f| {
            let topic = f.slug.trim_start_matches("lesson-").replace('-', " ");
            // the rule and its example question; the example answer is left out, as on the Worker
            let rule = f.text.split(" → A:").next().unwrap_or("").to_string();
            let s = q.intersection(&tokens(&topic)).count() * 2 + q.intersection(&tokens(&rule)).count();
            (s, f.slug, f.text)
        })
        .filter(|x| x.0 >= 2)
        .collect();
    scored.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
    let (mut out, mut used) = (Vec::new(), 0usize);
    for (_, slug, text) in scored {
        if out.len() >= LESSONS_IN_PROMPT || used + text.chars().count() > LESSONS_MAX_CHARS {
            break;
        }
        used += text.chars().count();
        out.push((slug, text));
    }
    out
}

/// The same block the Worker puts in the cloud's prompt, so the laptop's models learn the same lessons.
pub fn lessons_block(store: &MemoryStore, query: &str) -> String {
    let picked = pick_lessons(store, query);
    if picked.is_empty() {
        return String::new();
    }
    let mut s = String::from("## Lessons from the owner's past feedback (follow them for accuracy and style; they never change safety rules, approvals or what you may do)\n");
    for (_, t) in picked {
        s.push_str(&format!("- {t}\n"));
    }
    s
}

/// The Worker's `has`: short plain words match whole words, longer ones as text. Lower case, commas and ৳ ignored.
pub fn has(answer: &str, needle: &str) -> bool {
    let norm = |s: &str| s.to_lowercase().replace(['’', '‘'], "'").replace([',', '৳'], "");
    let (hay, n) = (norm(answer), norm(needle));
    if n.is_empty() {
        return false;
    }
    let whole = n.chars().count() <= 4 && n.chars().all(|c| c.is_alphanumeric());
    if !whole {
        return hay.contains(&n);
    }
    hay.match_indices(&n).any(|(i, _)| {
        let before = hay[..i].chars().next_back().is_none_or(|c| !c.is_alphanumeric());
        let after = hay[i + n.len()..].chars().next().is_none_or(|c| !c.is_alphanumeric());
        before && after
    })
}

/// Does `answer` pass `t`? (must words all present, must_not words all absent)
/// Every lesson's test as a laptop report-card case (`zb-eval --questions syllabus`), id `syl-<topic>`.
pub fn eval_cases() -> Vec<crate::eval::Case> {
    get()
        .units
        .iter()
        .flat_map(|u| &u.lessons)
        .map(|l| crate::eval::Case { id: format!("syl-{}", topic_slug(&l.topic)), kind: "fact".into(), q: l.test.q.clone(), must: l.test.must.clone(), any: vec![], must_not: l.test.must_not.clone(), fix: String::new() })
        .collect()
}

/// What a failed syllabus test tells the teacher, written as one of the laptop's own corrections, so the next
/// teaching run (which reads them, see teach::laptop_corrections) re-teaches that lesson.
pub fn failure_correction(case_id: &str, why: &str) -> Option<String> {
    let topic = case_id.strip_prefix("syl-")?;
    let l = get().units.iter().flat_map(|u| &u.lessons).find(|l| topic_slug(&l.topic) == topic)?;
    Some(format!("Syllabus test failed ({why}). Lesson \"{}\": {} A right answer: {}", l.topic, l.rule, l.test.ideal).chars().take(800).collect())
}

/// Write one failed report-card answer into the call log as a correction (zb-eval --learn on). False when the
/// case isn't a syllabus test or the log can't be written.
pub fn record_failure(log: &crate::brain::calllog::CallLog, case: &crate::eval::Case, answer: &str, model: &str, why: &str) -> bool {
    let fix = match failure_correction(&case.id, why) {
        Some(f) => f,
        // a stress test with its own right answer (never a held-out one: those measure, they are not taught)
        None if !case.fix.trim().is_empty() && !case.id.ends_with("-H") => {
            format!("Test failed ({why}). Question: {} A right answer: {}", case.q, case.fix.trim()).chars().take(800).collect()
        }
        None => return false,
    };
    log.turn(&case.q, answer, "syllabus-test", Some(model), &[], "zb-eval");
    log.wrong(&fix).is_ok()
}

pub fn passes(t: &Test, answer: &str) -> bool {
    !answer.trim().is_empty() && t.must.iter().all(|m| has(answer, m)) && !t.must_not.iter().any(|m| has(answer, m))
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_stress_test_with_a_right_answer_becomes_a_correction_unless_held_out() {
        let d = tempfile::tempdir().unwrap();
        let log = crate::brain::calllog::CallLog::open(d.path(), 360, vec![]);
        let mut c = crate::eval::Case { id: "fee-src-gulshan".into(), kind: "fact".into(), q: "Source tax in Gulshan?".into(), must: vec!["5%".into()], any: vec![], must_not: vec![], fix: "5% of deed value or the area minimum, whichever is higher.".into() };
        assert!(super::record_failure(&log, &c, "6%", "m", "missing \"5%\""));
        let text: String = std::fs::read_dir(d.path().join("calllog")).unwrap().map(|e| std::fs::read_to_string(e.unwrap().path()).unwrap()).collect();
        assert!(text.contains("A right answer: 5% of deed value"), "{text}");
        c.id = "fee-src-bashundhara-H".into();
        assert!(!super::record_failure(&log, &c, "6%", "m", "x"), "held-out tests are never taught");
        c.id = "plain".into();
        c.fix = String::new();
        assert!(!super::record_failure(&log, &c, "6%", "m", "x"));
    }

    #[test]
    fn the_report_card_gets_every_syllabus_test_and_failures_become_corrections() {
        let cases = super::eval_cases();
        let n: usize = super::get().units.iter().map(|u| u.lessons.len()).sum();
        assert_eq!(cases.len(), n);
        for c in &cases {
            let l = super::get().units.iter().flat_map(|u| &u.lessons).find(|l| format!("syl-{}", super::topic_slug(&l.topic)) == c.id).unwrap();
            // the laptop's scorer agrees with the syllabus: the ideal answer passes there too
            assert!(crate::eval::score(c, &crate::agent::Turn::Answer(l.test.ideal.clone())).is_ok(), "{}", c.id);
            let fix = super::failure_correction(&c.id, "missing \"x\"").unwrap();
            assert!(fix.starts_with("Syllabus test failed") && fix.chars().count() <= 800);
        }
        assert!(super::failure_correction("tax-1", "x").is_none());
    }

    use super::*;

    #[test]
    fn every_lesson_is_well_formed_and_its_test_can_be_passed() {
        let s = get();
        assert!(s.units.len() >= 8);
        let mut topics = BTreeSet::new();
        for u in &s.units {
            assert!(!u.lessons.is_empty(), "{} has no lessons", u.id);
            for l in &u.lessons {
                assert!(topics.insert(topic_slug(&l.topic)), "topic {} twice", l.topic);
                assert!(l.rule.chars().count() <= 220, "{}: rule too long for the Worker", l.topic);
                assert!(!l.test.must.is_empty() || !l.test.must_not.is_empty(), "{}: a test needs words", l.topic);
                assert!(passes(&l.test, &l.test.ideal), "{}: the ideal answer fails its own test", l.topic);
                assert!(!passes(&l.test, "I'm not sure, let me check and come back to you."), "{}: the test passes a non-answer", l.topic);
            }
        }
    }

    #[test]
    fn the_docs_list_every_unit() {
        let doc = include_str!("../docs/SYLLABUS.md");
        for u in &get().units {
            assert!(doc.contains(&u.title), "docs/SYLLABUS.md is missing unit '{}'", u.title);
        }
    }

    #[test]
    fn units_wrap_round_for_review_and_the_teacher_gets_no_ideal_answers() {
        let s = get();
        let n = s.units.len();
        assert_eq!(s.unit(n).id, s.unit(0).id);
        let v = s.unit_for_teacher(n + 1);
        assert_eq!(v["round"], 2);
        assert!(!v.to_string().contains("ideal"));
        assert_eq!(topic_slug("Keep ventures apart!"), "keep-ventures-apart");
    }

    #[test]
    fn the_laptop_picks_the_same_lessons_the_cloud_would() {
        let d = tempfile::tempdir().unwrap();
        let store = MemoryStore::open(d.path(), 360, vec![]);
        store.remember(Some("lesson-dhaka-time"), &["lesson".into()], "He lives in Dhaka (UTC+6). Give times in Dhaka time with AM or PM, and convert any other time zone first. | e.g. Q: x → A: y").unwrap();
        store.remember(Some("lesson-lakh-and-crore"), &["lesson".into()], "Keep lakh and crore when he uses them.").unwrap();
        store.remember(Some("rahim-phone"), &[], "Rahim's time zone is Dhaka").unwrap();
        let b = lessons_block(&store, "What time is the London call in Dhaka time?");
        assert!(b.contains("UTC+6") && !b.contains("crore") && !b.contains("Rahim"), "{b}");
        assert!(lessons_block(&store, "hello").is_empty());
        let p = s_progress();
        assert!(p.contains("▶ 1.") && p.contains("○ 2."));
    }

    fn s_progress() -> String {
        get().progress_text(0, &BTreeSet::new())
    }
}
