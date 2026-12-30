//! RAJUK areas first: for a plot in Nikunja, Uttara, Purbachal, Jhilmil, Gulshan, Banani, Baridhara and the other
//! RAJUK projects, the owner is RAJUK's lessee, so `/landlook` and `/plotfind` check RAJUK's free ownership search
//! (epms.rajuk.gov.bd, "মালিকানা তথ্য অনুসন্ধান", no sign-in) before DLRMS. It runs `desktop/rajuk.py` on the laptop,
//! which picks the project, sector, road and plot in the site's own menus and reads the owner's name only. The
//! details page (parents' names, ID numbers, home addresses) is never opened, passed on or saved.

use serde_json::Value;

/// The RAJUK projects as people type them, longest first so "nikunja 1" wins over "nikunja".
const AREAS: [&str; 22] = [
    "uttara 1st phase", "uttara 2nd phase", "uttara 3rd phase", "uttara phase 1", "uttara phase 2", "uttara phase 3",
    "nikunja-1", "nikunja-2", "nikunja 1", "nikunja 2", "nam village", "nikunja", "uttara", "purbachal", "jhilmil",
    "gulshan", "banani", "baridhara", "badda", "gendaria", "jurain", "postogola",
];

pub const USAGE: &str = "For a plot in a RAJUK area (Nikunja, Uttara, Purbachal, Jhilmil, Gulshan, Banani, Baridhara and others), send the area, sector, road and plot:\n/landlook Nikunja 1 road 7 plot 33\n/landlook Uttara sector 4 road 13 plot 22\n\nI read RAJUK's free owner search and reply with the owner's name on RAJUK's record only.";

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Ask {
    pub project: String,
    pub sector: String,
    pub road: String,
    pub plot: String,
}

fn words(arg: &str) -> String {
    format!(" {} ", arg.to_lowercase().replace([',', ':'], " ").split_whitespace().collect::<Vec<_>>().join(" "))
}

/// A message about a RAJUK plot: a RAJUK area by name, and no DLRMS words (mouza, dag, khatian), which keep the
/// DLRMS lookup ("Dhaka Gulshan mutation mouza 7 dag 19064" is a DLRMS lookup).
pub fn is_rajuk(arg: &str) -> bool {
    let w = words(arg);
    let dlrms = [" mouza ", " mauza ", " dag ", " dags ", " khatian ", " mutation ", " rs ", " bs ", " brs ", " cs ", " sa "];
    AREAS.iter().any(|a| w.contains(&format!(" {a} "))) && !dlrms.iter().any(|d| w.contains(d))
}

fn after(w: &[&str], keys: &[&str]) -> String {
    w.iter().position(|x| keys.contains(x)).and_then(|i| w.get(i + 1)).map(|x| x.trim_end_matches(['.', ';']).to_string()).unwrap_or_default()
}

pub fn parse(arg: &str) -> Ask {
    let w = words(arg);
    let mut a = Ask { project: AREAS.iter().find(|x| w.contains(&format!(" {x} "))).map(|x| x.to_string()).unwrap_or_default(), ..Default::default() };
    let toks: Vec<&str> = w.split_whitespace().collect();
    a.sector = after(&toks, &["sector", "block", "sec"]);
    a.road = after(&toks, &["road", "rd", "r"]);
    a.plot = after(&toks, &["plot", "house", "h"]);
    // "road lake drive"
    if a.road == "lake" && w.contains(" lake drive ") {
        a.road = "lake drive".into();
    }
    a
}

pub fn missing(a: &Ask) -> Vec<&'static str> {
    let mut m = Vec::new();
    if a.project == "nikunja" {
        m.push("which Nikunja, 1 or 2 (Nikunja 1)");
    }
    if a.road.is_empty() {
        m.push("the road (road 7)");
    }
    if a.plot.is_empty() {
        m.push("the plot number (plot 33)");
    }
    m
}

pub fn command_line(a: &Ask) -> Vec<String> {
    let base = std::env::var("RAJUK_LOOKUP_CMD").unwrap_or_else(|_| "python3 desktop/rajuk.py".into());
    let mut v: Vec<String> = base.split_whitespace().map(String::from).collect();
    for (k, x) in [("--project", &a.project), ("--sector", &a.sector), ("--road", &a.road), ("--plot", &a.plot)] {
        if !x.is_empty() {
            v.push(k.into());
            v.push(x.clone());
        }
    }
    v
}

pub fn answer(a: &Ask, v: &Value) -> String {
    let s = |k: &str| v.get(k).and_then(Value::as_str).unwrap_or("").to_string();
    if v.get("setup").and_then(Value::as_bool) == Some(true) {
        return format!("The laptop can't search RAJUK's records yet: {}\nIt needs a free browser helper, installed once in WSL:\n1. python3 -m pip install playwright\n2. python3 -m playwright install --with-deps chromium", s("error"));
    }
    if v.get("ok").and_then(Value::as_bool) != Some(true) {
        return format!("❌ {}", if s("error").is_empty() { "RAJUK's search did not finish.".into() } else { s("error") });
    }
    let place = format!("{}{}, road {}, plot {}", s("project"), if s("sector").is_empty() { String::new() } else { format!(", {}", s("sector")) }, a.road, a.plot);
    let owners: Vec<String> = v.get("owners").and_then(Value::as_array).into_iter().flatten().filter_map(|x| x.as_str().map(String::from)).collect();
    let mut t = format!("🏛 RAJUK record: {place}\n");
    if owners.is_empty() {
        t.push_str(&format!("\nRAJUK's free search shows no owner on record for plot {}.", a.plot));
    } else {
        t.push_str(&format!("\nOwner on RAJUK's record: {}", owners.join("; ")));
    }
    let plots: Vec<String> = v.get("plots_on_road").and_then(Value::as_array).into_iter().flatten().filter_map(|x| x.as_str().map(String::from)).collect();
    if !plots.is_empty() {
        t.push_str(&format!("\n• Plots RAJUK lists on road {}: {}", a.road, plots.join(", ")));
    }
    t.push_str("\n• From RAJUK's free owner search (name match only). The lease deed or RAJUK's own letter is the proof.");
    t.push_str("\n• I read the owner's name only: no parents' names, ID numbers or home addresses, and nothing is saved.");
    t
}

/// Run one RAJUK lookup (at most 2 minutes). It shares the land lookup's one-at-a-time lock and hourly limit.
pub async fn run(arg: &str) -> String {
    let a = parse(arg);
    let m = missing(&a);
    if !m.is_empty() {
        return format!("For RAJUK's free owner search I still need: {}.\n\n{USAGE}", m.join("; "));
    }
    let _browser = match crate::landlook::owner_browser("rajuk").await {
        Ok(g) => g,
        Err(e) => return e,
    };
    let Ok(_turn) = crate::landlook::ONE_AT_A_TIME.try_lock() else {
        return "⏳ Another land lookup is running. Send this one again when it answers.".into();
    };
    if !crate::landlook::take_slot(std::time::Instant::now(), &mut crate::landlook::RECENT.lock().unwrap()) {
        return format!("⏳ That's {} land lookups this hour, which is my limit for the government sites. Send it again in a while.", crate::landlook::PER_HOUR);
    }
    match lookup_value(&a).await {
        Ok(v) => answer(&a, &v),
        Err(e) => e,
    }
}

/// Run RAJUK's search for one ask and read its JSON (the caller holds the lock and the hourly slot).
pub async fn lookup_value(a: &Ask) -> Result<Value, String> {
    let argv = command_line(a);
    let mut cmd = tokio::process::Command::new(&argv[0]);
    cmd.args(&argv[1..]);
    match crate::executor::output_reaped(cmd, 120, None).await {
        Err(e) => Err(format!("❌ The RAJUK lookup {e}. The site may be slow; try again later.")),
        Ok(out) => {
            let text = String::from_utf8_lossy(&out.stdout);
            text.lines().rev().find_map(|l| serde_json::from_str::<Value>(l.trim()).ok()).ok_or_else(|| "❌ The RAJUK lookup gave no answer I could read. Try again later.".into())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn j01_rajuk_areas_go_to_rajuk_and_dlrms_words_keep_dlrms() {
        assert!(is_rajuk("Nikunja 1 road 7 plot 33"));
        assert!(is_rajuk("Uttara sector 4, road 13, plot 22"));
        assert!(is_rajuk("Purbachal sector 1 road 201 plot 11"));
        assert!(is_rajuk("Gulshan road 79 plot 5"));
        assert!(!is_rajuk("Dhaka Gulshan mutation mouza 7 dag 19064"), "a DLRMS lookup stays DLRMS");
        assert!(!is_rajuk("Purbachal RS mouza 12 khatian 5"));
        assert!(!is_rajuk("United City size 10 katha plot 12 road 113"));
        assert!(!is_rajuk("Bashundhara block K road 5 plot 12"));
    }

    #[test]
    fn j02_parse_the_parts() {
        assert_eq!(parse("Nikunja 1 road 7 plot 33"), Ask { project: "nikunja 1".into(), road: "7".into(), plot: "33".into(), ..Default::default() });
        let u = parse("Uttara sector 4, road 13, plot 22");
        assert_eq!((u.project.as_str(), u.sector.as_str(), u.road.as_str(), u.plot.as_str()), ("uttara", "4", "13", "22"));
        assert_eq!(parse("Nikunja 1 road 7B house 2").road, "7b");
        assert_eq!(parse("Nikunja 1 road 7B house 2").plot, "2");
        assert_eq!(parse("Uttara 3rd phase sector 15 road 3 plot 7").project, "uttara 3rd phase");
        assert_eq!(parse("Nikunja 1 road lake drive plot 1").road, "lake drive");
    }

    #[test]
    fn j03_missing_parts_are_asked_for_at_once() {
        let m = missing(&parse("Nikunja plot 33"));
        assert!(m[0].contains("which Nikunja") && m[1].contains("road"), "{m:?}");
        assert!(missing(&parse("Nikunja 1 road 7 plot 33")).is_empty());
    }

    #[test]
    fn j04_the_answer_names_the_owner_only_and_says_what_is_left_out() {
        let a = parse("Nikunja 1 road 7 plot 33");
        let v = json!({"ok": true, "project": "নিকুঞ্জ-১ আবাসিক এলাকা", "sector": "নিকুঞ্জ ১", "owners": ["পরীক্ষা মালিক"], "plots_on_road": ["1", "3", "33"], "found": true});
        let t = answer(&a, &v);
        assert!(t.starts_with("🏛 RAJUK record: নিকুঞ্জ-১ আবাসিক এলাকা, নিকুঞ্জ ১, road 7, plot 33"), "{t}");
        assert!(t.contains("Owner on RAJUK's record: পরীক্ষা মালিক") && t.contains("Plots RAJUK lists on road 7: 1, 3, 33"));
        assert!(t.contains("no parents' names, ID numbers or home addresses"));
        let none = answer(&a, &json!({"ok": true, "project": "x", "owners": [], "found": false}));
        assert!(none.contains("no owner on record for plot 33"));
        assert!(answer(&a, &json!({"ok": false, "error": "RAJUK's list has no plot 34"})).starts_with("❌ RAJUK's list has no plot 34"));
    }

    /// His message -> ZeroBrain -> the real rajuk.py -> the fake RAJUK site -> the answer.
    #[tokio::test]
    async fn j05_end_to_end_on_the_fake_site() {
        if std::process::Command::new("python3").arg("--version").output().is_err() {
            return;
        }
        let _turn = crate::landlook::TEST_TURN.lock().await;
        let here = env!("CARGO_MANIFEST_DIR");
        std::env::set_var("RAJUK_LOOKUP_CMD", format!("python3 {here}/desktop/tests/fake_rajuk.py"));
        let t = run("Nikunja 1 road 7 plot 33").await;
        let u = run("Uttara sector 15 road 3 plot 7").await;
        let bad = run("Nikunja 1 road 7 plot 34").await;
        let ask = run("Nikunja plot 33").await;
        std::env::remove_var("RAJUK_LOOKUP_CMD");
        assert!(t.contains("Owner on RAJUK's record: পরীক্ষা মালিক") && t.contains("Plots RAJUK lists on road 7: 1, 3, 31, 33, 35"), "{t}");
        assert!(u.contains("৩য় পর্যায়") && u.contains("পরীক্ষা তৃতীয়"), "{u}");
        assert!(bad.starts_with("❌ RAJUK's list has no plot 34 on road 7"), "{bad}");
        assert!(ask.starts_with("For RAJUK's free owner search I still need: which Nikunja"), "{ask}");
    }
}
