//! `/landlook`: the laptop looks up one khatian on DLRMS's free public search, the way a person would, and says
//! who the khatian's first owner on record is. It runs `desktop/landlookup.py` (its own headless browser, never his
//! Chrome); that program only picks from the site's lists and uses the site's search box. Nothing is signed in to,
//! ordered or paid for: copies with dags, areas and shares (Tk 120) stay his to order.

use serde_json::Value;

/// Which kind of land record to read on DLRMS.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Record {
    /// CS, SA, RS, BS, BRS... (needs the survey)
    #[default]
    Survey,
    /// Mutation (namjari): today's owners after a sale. No survey needed.
    Mutation,
}

/// What he asked for.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Ask {
    pub district: String,
    pub upazila: String,
    pub survey: String,
    pub mouza: String,
    pub khatian: String,
    pub dag: String,
    pub record: Record,
    /// With a dag: also this many dags each side (the "dag ladder"), at most 5
    pub around: u8,
    /// Open the site's free preview of what is found (first owner, first dag, area)
    pub preview: bool,
}

pub const USAGE: &str = "To look up land records, send the place and a khatian or dag number:\n/landlook Narayanganj Araihazar RS mouza 9 khatian 5\n/landlook United City mutation mouza Boro Kathaldia dag 19064\n\nPlace: district and upazila (or a project like United City or Bashundhara). Records: a survey (CS, SA, RS, BS, BRS) or mutation for today's owners. Add \"around 3\" to a dag for the dags on each side, and \"preview\" for the site's free preview. The mouza name or JL number comes from the deed's schedule.\n\nFor a plot in a RAJUK area (Nikunja, Uttara, Purbachal, Jhilmil, Gulshan, Banani, Baridhara), send the area, road and plot instead (/landlook Nikunja 1 road 7 plot 33): I check RAJUK's free owner search and reply with the owner's name only.";

const SURVEYS: [&str; 9] = ["cs", "sa", "rs", "bs", "brs", "bds", "peti", "diara", "city"];

/// Private townships: (words as typed, district, revenue circle). The mouza still comes from the deed.
pub(crate) const TOWNSHIPS: [(&str, &str, &str); 4] = [
    ("united city", "Dhaka", "Gulshan"),
    ("bashundhara r/a", "Dhaka", "Gulshan"),
    ("bashundhara", "Dhaka", "Gulshan"),
    ("purbachal", "Narayanganj", "Purbachal"),
];

const DEED_HELP: &str = "From the deed, I need what its schedule (তফসিল) lists: the district, upazila (thana), mouza with its JL number, and a dag or khatian number with its survey (RS, BS, BRS, or mutation). Send those like this:\n/landlook United City mutation mouza Boro Kathaldia dag 19064\nOr send the deed's schedule page as a photo with the caption khatian and I'll read it.";

/// A dropped map pin like "23.802784, 90.455269" (Bangladesh's box).
pub(crate) fn pin(arg: &str) -> Option<(f64, f64)> {
    let nums: Vec<f64> = arg.split(|c: char| !(c.is_ascii_digit() || c == '.' || c == '-')).filter_map(|w| w.parse::<f64>().ok()).collect();
    nums.windows(2).find(|w| (20.0..27.0).contains(&w[0]) && (88.0..93.0).contains(&w[1]) && arg.contains('.')).map(|w| (w[0], w[1]))
}

fn digits_ok(v: &str, dash: bool) -> bool {
    !v.is_empty() && v.chars().all(|c| c.is_ascii_digit() || ('০'..='৯').contains(&c) || (dash && (c == '-' || c == '/'))) && !v.starts_with('-') && !v.ends_with('-')
}

/// "Narayanganj Araihazar RS mouza 9 khatian 5", "United City mutation mouza Boro Kathaldia dag 19064 around 2",
/// or with "district" and "upazila" words, in any order. Inputs that can't name a record yet (only a pin, only
/// road numbers, only "deed") get an answer saying what to send, and nothing is looked up.
pub fn parse(arg: &str) -> Result<Ask, String> {
    let low = arg.to_lowercase();
    let has_record_words = ["khatian", "dag", "mouza", "mauza"].iter().any(|k| low.split_whitespace().any(|w| w == *k));
    if !has_record_words {
        if let Some((lat, lon)) = pin(arg) {
            return Err(format!("📍 Got the pin {lat:.6}, {lon:.6}. A pin alone can't name a dag: the free maps don't show dag lines, so I won't guess one.\n\n{DEED_HELP}"));
        }
        if low.contains("road") || low.contains("rd ") || low.contains("সড়ক") || low.contains("সড়ক") || low.contains("রোড") {
            return Err(format!("🛣 Road numbers alone can't name a plot: private projects' road numbers aren't on the free maps, and roads don't say which dag a plot is on.\n\n{DEED_HELP}"));
        }
        if low.contains("deed") || low.contains("দলিল") {
            return Err(format!("📄 {DEED_HELP}"));
        }
    }
    // join two-word township names so they stay one place
    let mut text = format!(" {} ", arg.replace(',', " "));
    let mut town: Option<(&str, &str)> = None;
    for (name, d, c) in TOWNSHIPS {
        let lower = text.to_lowercase();
        if let Some(i) = lower.find(&format!(" {name} ")) {
            text.replace_range(i..i + name.len() + 2, " ");
            town = Some((d, c));
            break;
        }
    }
    let words: Vec<&str> = text.split_whitespace().collect();
    let keys = ["district", "upazila", "upozila", "thana", "survey", "mouza", "mauza", "khatian", "dag", "around", "record"];
    let flags = ["mutation", "namjari", "নামজারি", "preview"];
    let mut a = Ask::default();
    let mut loose: Vec<String> = Vec::new();
    let mut i = 0;
    while i < words.len() {
        let w = words[i].to_lowercase();
        if flags.contains(&w.as_str()) {
            if w == "preview" {
                a.preview = true;
            } else {
                a.record = Record::Mutation;
            }
            i += 1;
            continue;
        }
        if keys.contains(&w.as_str()) {
            // the value runs until the next key word (mouza names can be two words)
            let mut j = i + 1;
            let mut v = Vec::new();
            while j < words.len() && !keys.contains(&words[j].to_lowercase().as_str()) && !flags.contains(&words[j].to_lowercase().as_str()) && !(w != "survey" && SURVEYS.contains(&words[j].to_lowercase().as_str()) && !v.is_empty()) {
                v.push(words[j]);
                j += 1;
                if ["khatian", "survey", "dag", "around", "record"].contains(&w.as_str()) {
                    break;
                }
            }
            let v = v.join(" ");
            match w.as_str() {
                "district" => a.district = v,
                "upazila" | "upozila" | "thana" => a.upazila = v,
                "survey" => a.survey = v,
                "mouza" | "mauza" => a.mouza = v,
                "khatian" => a.khatian = v,
                "dag" => a.dag = v,
                "record" => {
                    if ["mutation", "namjari"].contains(&v.to_lowercase().as_str()) {
                        a.record = Record::Mutation
                    } else {
                        a.survey = v
                    }
                }
                "around" => a.around = v.parse::<u8>().map_err(|_| format!("\"around\" takes a small number, like around 2 (got '{v}')."))?.min(5),
                _ => {}
            }
            i = j;
            continue;
        }
        if SURVEYS.contains(&w.as_str()) && a.survey.is_empty() {
            a.survey = words[i].to_string();
        } else {
            loose.push(words[i].to_string());
        }
        i += 1;
    }
    let mut loose = loose.into_iter();
    if let Some((d, c)) = town {
        if a.district.is_empty() {
            a.district = d.into();
        }
        if a.upazila.is_empty() {
            a.upazila = c.into();
        }
    }
    if a.district.is_empty() {
        a.district = loose.next().unwrap_or_default();
    }
    if a.upazila.is_empty() {
        a.upazila = loose.next().unwrap_or_default();
    }
    // words left over with no key word in front: the mouza's name ("Dhaka Gulshan Boro Kathaldia dag 19064")
    let rest: Vec<String> = loose.collect();
    if a.mouza.is_empty() && !rest.is_empty() {
        a.mouza = rest.join(" ");
    }
    if a.mouza.is_empty() && town.is_some() {
        return Err(format!("A project spans several mouzas, so I won't guess which one this plot is in.\n\n{DEED_HELP}"));
    }
    // a dag with no survey means "who owns it now": the mutation records
    if !a.dag.is_empty() && a.survey.is_empty() {
        a.record = Record::Mutation;
    }
    if a.record == Record::Mutation {
        a.survey.clear();
    }
    let mut missing: Vec<&str> = [("district", &a.district), ("upazila", &a.upazila), ("mouza", &a.mouza)].iter().filter(|(_, v)| v.trim().is_empty()).map(|(k, _)| *k).collect();
    if a.record == Record::Survey && a.survey.trim().is_empty() {
        missing.push("survey (CS, SA, RS, BS, BRS, or mutation)");
    }
    if a.khatian.trim().is_empty() && a.dag.trim().is_empty() {
        missing.push("khatian or dag number");
    }
    if !missing.is_empty() {
        return Err(format!("I still need the {}.\n\n{USAGE}", missing.join(", ")));
    }
    if !a.khatian.is_empty() && !digits_ok(&a.khatian, true) {
        return Err(format!("The khatian number should be digits, like 5 or 2025-100001 (got '{}').", a.khatian));
    }
    if !a.dag.is_empty() && !digits_ok(&a.dag, false) {
        return Err(format!("The dag number should be digits, like 19064 (got '{}').", a.dag));
    }
    if !a.dag.is_empty() && !a.khatian.is_empty() {
        a.khatian.clear(); // the dag search is the wider one; it lists the khatians too
    }
    Ok(a)
}

fn kind_word(k: &str) -> &'static str {
    match k {
        "government" => " ⚠️ government",
        "company" => " (company)",
        _ => "",
    }
}

/// What to tell him, from the program's JSON.
pub fn answer(a: &Ask, v: &Value) -> String {
    let s = |k: &str| v.get(k).and_then(Value::as_str).unwrap_or("").to_string();
    if v.get("setup").and_then(Value::as_bool) == Some(true) {
        return format!(
            "The laptop can't look up land records yet: {}\nIt needs a free browser helper, installed once in WSL:\n1. python3 -m pip install playwright\n2. python3 -m playwright install --with-deps chromium\nThen send the lookup again.",
            s("error")
        );
    }
    if v.get("ok").and_then(Value::as_bool) != Some(true) {
        return format!("❌ {}", if s("error").is_empty() { "The lookup did not finish.".to_string() } else { s("error") });
    }
    let which = if s("record") == "mutation" { "mutation records".to_string() } else { format!("{} survey", s("survey")) };
    let place = format!("{}, {}, {}", s("mouza"), s("upazila"), s("district"));
    if s("mode") == "dag" {
        return dag_answer(v, &which, &place);
    }
    if v.get("found").and_then(Value::as_bool) != Some(true) {
        return format!(
            "I found no khatian {} in mouza {place} ({which}) on the free DLRMS list.\nCheck the number on the seller's paper, or try another record: RS, BS or mutation.",
            a.khatian
        );
    }
    let mut t = format!("📜 Khatian {}, mouza {place} ({which})\nFirst owner on record: {}", s("khatian"), s("first_owner"));
    if v.get("more_owners").and_then(Value::as_bool) == Some(true) {
        t.push_str(" and others");
    }
    if v.get("government").and_then(Value::as_bool) == Some(true) {
        t.push_str("\n⚠️ This khatian is government land on record. It can't be bought, only leased or allotted.");
    }
    if let Some(p) = v.get("preview") {
        let g = |k: &str| p.get(k).and_then(Value::as_str).unwrap_or("").to_string();
        if !g("first_dag").is_empty() {
            t.push_str(&format!("\nFirst dag on it: {}{}", g("first_dag"), if p.get("more_dags").and_then(Value::as_bool) == Some(true) { " (it has more; the free preview shows only the first)" } else { "" }));
        }
        if !g("area").is_empty() {
            t.push_str(&format!("\nArea on record: {}", g("area")));
        }
    }
    t.push_str("\n\nThe free list shows only the first owner. Every dag, area and share is on the Tk 120 copy, which you can order yourself on dlrms.land.gov.bd.");
    t
}

fn dag_answer(v: &Value, which: &str, place: &str) -> String {
    let dags = v.get("dags").and_then(Value::as_array).cloned().unwrap_or_default();
    let mut t = format!("📜 Mouza {place} ({which})");
    let mut any = false;
    for d in &dags {
        let n = d.get("dag").and_then(Value::as_str).unwrap_or("");
        let count = d.get("count").and_then(Value::as_u64).unwrap_or(0);
        let ks = d.get("khatians").and_then(Value::as_array).cloned().unwrap_or_default();
        if count == 0 {
            t.push_str(&format!("\n\nDag {n}: no khatian on this list."));
            continue;
        }
        any = true;
        let mut line = format!("\n\nDag {n}: {count} khatian{}", if count == 1 { "" } else { "s" });
        if d.get("only_developer").and_then(Value::as_bool) == Some(true) {
            line.push_str(", all in a company's name (no sale to a person on record)");
        }
        if d.get("government").and_then(Value::as_bool) == Some(true) {
            line.push_str("\n⚠️ Government land is on this dag. It can't be bought, only leased or allotted.");
        }
        t.push_str(&line);
        for k in &ks {
            let g = |x: &str| k.get(x).and_then(Value::as_str).unwrap_or("").to_string();
            let mut row = format!("\n• {} {}{}{}", g("khatian"), g("owner").trim_end_matches(",...").trim_end_matches("..."), if k.get("more_owners").and_then(Value::as_bool) == Some(true) { " and others" } else { "" }, kind_word(&g("kind")));
            if k.get("first_dag_differs").and_then(Value::as_bool) == Some(true) {
                let fd = k.get("preview").and_then(|p| p.get("first_dag")).and_then(Value::as_str).unwrap_or("");
                row.push_str(&format!(" (its preview starts at dag {fd}; the free preview shows only a khatian's first dag)"));
            }
            t.push_str(&row);
        }
        if (ks.len() as u64) < count {
            t.push_str(&format!("\n…and {} more on the site.", count - ks.len() as u64));
        }
    }
    // the same khatian on two neighbouring dags: one plot may straddle both
    let mut seen: std::collections::HashMap<String, Vec<String>> = Default::default();
    for d in &dags {
        let n = d.get("dag").and_then(Value::as_str).unwrap_or("").to_string();
        for k in d.get("khatians").and_then(Value::as_array).into_iter().flatten() {
            if k.get("kind").and_then(Value::as_str) != Some("company") {
                seen.entry(k.get("khatian").and_then(Value::as_str).unwrap_or("").to_string()).or_default().push(n.clone());
            }
        }
    }
    let mut shared: Vec<String> = seen.into_iter().filter(|(k, v)| !k.is_empty() && v.len() > 1).map(|(k, v)| format!("{k} (dags {})", v.join(", "))).collect();
    shared.sort();
    if !shared.is_empty() {
        t.push_str(&format!("\n\nOn more than one dag: {}. Their plot may cross those dags.", shared.join("; ")));
    }
    if !any {
        t.push_str("\n\nCheck the dag on the deed's schedule, or try the survey records (for example BRS) as well.");
    }
    t.push_str("\n\nThis is the free list. Which plot sits on which dag needs the mouza map or the certified copy (Tk 120), which you can order yourself.");
    t
}

/// The program and its arguments: LAND_LOOKUP_CMD (default `python3 desktop/landlookup.py`) plus what he sent.
pub fn command_line(a: &Ask) -> Vec<String> {
    let base = std::env::var("LAND_LOOKUP_CMD").unwrap_or_else(|_| "python3 desktop/landlookup.py".into());
    let mut v: Vec<String> = base.split_whitespace().map(String::from).collect();
    for (k, x) in [("--district", &a.district), ("--upazila", &a.upazila), ("--survey", &a.survey), ("--mouza", &a.mouza), ("--khatian", &a.khatian), ("--dag", &a.dag)] {
        if !x.is_empty() {
            v.push(k.into());
            v.push(x.clone());
        }
    }
    v.push("--record".into());
    v.push(if a.record == Record::Mutation { "mutation" } else { "survey" }.into());
    if a.around > 0 {
        v.push("--around".into());
        v.push(a.around.to_string());
    }
    if a.preview {
        v.push("--preview".into());
    }
    v
}

/// At most this many site lookups an hour, one at a time, so ZeroBrain is a polite visitor to a government site.
pub const PER_HOUR: usize = 30;
/// Tests that run lookups take turns, since the one-at-a-time lock and the command settings are shared.
#[cfg(test)]
pub(crate) static TEST_TURN: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
pub(crate) static ONE_AT_A_TIME: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
pub(crate) static RECENT: std::sync::Mutex<Vec<std::time::Instant>> = std::sync::Mutex::new(Vec::new());

/// Room for one more lookup this hour? Counts it if so.
pub(crate) fn take_slot(now: std::time::Instant, recent: &mut Vec<std::time::Instant>) -> bool {
    recent.retain(|t| now.duration_since(*t) < std::time::Duration::from_secs(3600));
    if recent.len() >= PER_HOUR {
        return false;
    }
    recent.push(now);
    true
}

/// The owner's own lookups take the browser lock (src/browserlock.rs): they wait up to 2 minutes for a scheduled
/// browser job to finish, then need enough free memory. None = go ahead (the guard is held by the caller).
pub(crate) async fn owner_browser(job: &str) -> Result<crate::browserlock::Guard, String> {
    crate::browserlock::acquire_owner(job, std::time::Duration::from_secs(crate::browserlock::OWNER_WAIT_SECS))
        .await
        .map_err(|e| format!("⏳ I can't start the browser yet: {e}. Send it again in a few minutes."))
}

/// Run the lookup program for one ask and read its JSON (no lock, no hourly slot: the caller holds both).
pub async fn lookup_value(a: &Ask) -> Result<Value, String> {
    let argv = command_line(a);
    let mut cmd = tokio::process::Command::new(&argv[0]);
    cmd.args(&argv[1..]);
    match crate::executor::output_reaped(cmd, if a.around > 0 || a.preview { 240 } else { 120 }, None).await {
        Err(e) => Err(format!("❌ The land lookup {e}. The site may be slow; try again later.")),
        Ok(out) => {
            let text = String::from_utf8_lossy(&out.stdout);
            match text.lines().rev().find_map(|l| serde_json::from_str::<Value>(l.trim()).ok()) {
                Some(v) => Ok(v),
                None if !out.status.success() && text.trim().is_empty() => Ok(serde_json::json!({"ok": false, "setup": true, "error": "the lookup program did not run"})),
                None => Err("❌ The land lookup gave no answer I could read. Try again later.".into()),
            }
        }
    }
}

/// Run one lookup (at most 2 minutes, 4 for a dag ladder) and word the answer.
pub async fn run(arg: &str) -> String {
    let a = match parse(arg) {
        Ok(a) => a,
        Err(e) => return e,
    };
    let _browser = match owner_browser("landlook").await {
        Ok(g) => g,
        Err(e) => return e,
    };
    let Ok(_turn) = ONE_AT_A_TIME.try_lock() else {
        return "⏳ Another land lookup is running. Send this one again when it answers.".into();
    };
    if !take_slot(std::time::Instant::now(), &mut RECENT.lock().unwrap()) {
        return format!("⏳ That's {PER_HOUR} land lookups this hour, which is my limit for the government site. Send it again in a while.");
    }
    match lookup_value(&a).await {
        Ok(v) => answer(&a, &v),
        Err(e) => e,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    use super::TEST_TURN as ENV;

    #[test]
    fn the_short_form_and_the_keyword_form_mean_the_same() {
        let want = Ask { district: "Narayanganj".into(), upazila: "Araihazar".into(), survey: "RS".into(), mouza: "9".into(), khatian: "5".into(), ..Default::default() };
        assert_eq!(parse("Narayanganj Araihazar RS mouza 9 khatian 5").unwrap(), want);
        assert_eq!(parse("khatian 5 mouza 9 survey RS district Narayanganj upazila Araihazar").unwrap(), want);
        let two = parse("Chattogram Mirsarai BS mouza Paschim Joara khatian 12").unwrap();
        assert_eq!((two.mouza.as_str(), two.survey.as_str()), ("Paschim Joara", "BS"));
    }

    #[test]
    fn a_missing_part_is_explained() {
        assert!(parse("Narayanganj Araihazar mouza 9 khatian 5").unwrap_err().contains("survey"));
        assert!(parse("Narayanganj RS mouza 9").unwrap_err().contains("upazila, khatian or dag number"));
        assert!(parse("Narayanganj Araihazar RS mouza 9 khatian abc").is_err());
        assert!(parse("Dhaka Gulshan mutation mouza 7 dag 19x64").unwrap_err().contains("dag number should be digits"));
        assert!(parse("Dhaka Gulshan mutation mouza 7 dag 19064 around lots").unwrap_err().contains("around"));
    }

    // The stress syllabus, ZeroBrain's half (docs/LAND_STRESS_TESTS.md): what he sends, and what is run.

    #[test]
    fn s01_united_city_known_answer_form() {
        let a = parse("United City mutation mouza Boro Kathaldia dag 19064").unwrap();
        assert_eq!((a.district.as_str(), a.upazila.as_str(), a.mouza.as_str(), a.dag.as_str()), ("Dhaka", "Gulshan", "Boro Kathaldia", "19064"));
        assert_eq!(a.record, Record::Mutation);
        let argv = command_line(&a).join(" ");
        assert!(argv.ends_with("--district Dhaka --upazila Gulshan --mouza Boro Kathaldia --dag 19064 --record mutation"), "{argv}");
        // a dag with no survey means today's owners
        assert_eq!(parse("Dhaka Gulshan mouza 7 dag 19064").unwrap().record, Record::Mutation);
        // the same in Bangla words for mutation, and with the ladder and the preview
        let b = parse("united city নামজারি mouza বড় কাঠালদিয়া dag ১৯০৬৪ around 9 preview").unwrap();
        assert_eq!((b.mouza.as_str(), b.dag.as_str(), b.around, b.preview, b.record), ("বড় কাঠালদিয়া", "১৯০৬৪", 5, true, Record::Mutation));
        assert!(command_line(&b).join(" ").ends_with("--record mutation --around 5 --preview"));
    }

    #[test]
    fn s10_at_most_30_lookups_an_hour() {
        let now = std::time::Instant::now();
        let mut recent = Vec::new();
        for _ in 0..PER_HOUR {
            assert!(take_slot(now, &mut recent));
        }
        assert!(!take_slot(now, &mut recent));
        assert!(take_slot(now + std::time::Duration::from_secs(3601), &mut recent), "an hour later there is room again");
    }

    #[test]
    fn s01b_a_mouza_sent_without_the_word_mouza() {
        let a = parse("Dhaka Gulshan mutation Boro Kathaldia dag 19064").unwrap();
        assert_eq!(a.mouza, "Boro Kathaldia");
        assert_eq!(parse("United City Boro Kathaldia dag 19064").unwrap().mouza, "Boro Kathaldia");
    }

    #[test]
    fn s02_brs_dag_keeps_the_survey() {
        let a = parse("Dhaka Gulshan BRS mouza 7 dag 19064").unwrap();
        assert_eq!((a.record, a.survey.as_str()), (Record::Survey, "BRS"));
        assert!(command_line(&a).join(" ").contains("--survey BRS --mouza 7 --dag 19064 --record survey"));
    }

    #[test]
    fn s03_a_project_with_no_mouza_is_not_guessed() {
        let e = parse("Bashundhara dag 500").unwrap_err();
        assert!(e.contains("won't guess") && e.contains("তফসিল"), "{e}");
        let a = parse("Bashundhara R/A mouza Vatara dag 500").unwrap();
        assert_eq!((a.district.as_str(), a.upazila.as_str(), a.mouza.as_str()), ("Dhaka", "Gulshan", "Vatara"));
    }

    #[test]
    fn s04_only_a_pin_only_roads_only_a_deed_say_what_to_send_and_look_up_nothing() {
        for (input, mark) in [
            ("23.802784, 90.455269", "📍"),
            ("23.802784 90.455269 United City", "📍"),
            ("road 109 and 113 United City", "🛣"),
            ("roads 109 x 113", "🛣"),
            ("I only have the deed", "📄"),
            ("দলিল", "📄"),
        ] {
            let e = parse(input).unwrap_err();
            assert!(e.starts_with(mark) && e.contains("/landlook United City mutation"), "{input}: {e}");
        }
        // a pin plus the record words is a normal lookup, not a pin answer
        assert!(parse("United City mouza 7 dag 19064 23.80 90.45").is_ok());
    }

    #[test]
    fn s05_year_khatians_and_bangla_digits() {
        let a = parse("Dhaka Gulshan mutation mouza 7 khatian 2025-100001").unwrap();
        assert_eq!(a.khatian, "2025-100001");
        assert!(parse("Dhaka Gulshan mutation mouza 7 khatian ২০২৫-১০০০০১").is_ok());
        assert!(parse("Dhaka Gulshan mutation mouza 7 khatian -5").is_err());
        // both numbers: the dag search lists the khatians too, so only the dag is sent
        let b = parse("Dhaka Gulshan mutation mouza 7 khatian 11223 dag 19064").unwrap();
        assert!(b.khatian.is_empty() && b.dag == "19064");
    }

    #[test]
    fn s06_dag_answers_read_the_ladder() {
        let a = parse("United City mutation mouza 7 dag 19064 around 1 preview").unwrap();
        let v = serde_json::json!({"ok": true, "mode": "dag", "record": "mutation", "district": "ঢাকা", "upazila": "গুলশান রাজস্ব সার্কেল", "survey": "নামজারি", "mouza": "৭ - বড় কাঠালদিয়া",
            "dags": [
                {"dag": "19063", "count": 0, "shown": 0, "khatians": [], "only_developer": false, "government": false},
                {"dag": "19064", "count": 2, "shown": 2, "only_developer": true, "government": false, "khatians": [
                    {"khatian": "11223", "owner": "নেপচুন ল্যান্ড ডেভেলপমেন্ট লিঃ", "kind": "company", "more_owners": false, "first_dag_differs": true, "preview": {"first_dag": "18136"}},
                    {"khatian": "15933", "owner": "নেপচুন ল্যান্ড ডেঃ", "kind": "company", "more_owners": false}]},
                {"dag": "19065", "count": 30, "shown": 2, "only_developer": false, "government": true, "khatians": [
                    {"khatian": "2025-101050", "owner": "পরীক্ষা মালিক চার", "kind": "person", "more_owners": false},
                    {"khatian": "2026-101051", "owner": "পরীক্ষা মালিক পাঁচ,...", "kind": "person", "more_owners": true}]},
                {"dag": "19066", "count": 1, "shown": 1, "only_developer": false, "government": false, "khatians": [
                    {"khatian": "2025-101050", "owner": "পরীক্ষা মালিক চার", "kind": "person", "more_owners": false}]}
            ]});
        let t = answer(&a, &v);
        assert!(t.starts_with("📜 Mouza ৭ - বড় কাঠালদিয়া, গুলশান রাজস্ব সার্কেল, ঢাকা (mutation records)"), "{t}");
        assert!(t.contains("Dag 19063: no khatian on this list."));
        assert!(t.contains("Dag 19064: 2 khatians, all in a company's name"));
        assert!(t.contains("its preview starts at dag 18136"), "first-dag-only preview explained");
        assert!(t.contains("পরীক্ষা মালিক পাঁচ and others") && !t.contains(",..."));
        assert!(t.contains("…and 28 more on the site."));
        assert!(t.contains("Government land is on this dag"));
        assert!(t.contains("On more than one dag: 2025-101050 (dags 19065, 19066)"), "{t}");
        assert!(t.contains("mouza map or the certified copy"));
    }

    #[test]
    fn s07_an_empty_dag_answer_suggests_the_next_try() {
        let a = parse("Dhaka Gulshan mutation mouza 7 dag 1").unwrap();
        let v = serde_json::json!({"ok": true, "mode": "dag", "record": "mutation", "dags": [{"dag": "1", "count": 0, "khatians": []}]});
        assert!(answer(&a, &v).contains("try the survey records"));
    }

    #[test]
    fn s08_site_down_and_safety_stops_are_passed_on_word_for_word() {
        let a = parse("Dhaka Gulshan mutation mouza 7 dag 1").unwrap();
        let t = answer(&a, &serde_json::json!({"ok": false, "error": "DLRMS didn't open after 3 tries (TimeoutError). The site is down or very slow; try again later."}));
        assert!(t.starts_with("❌ DLRMS didn't open after 3 tries"));
    }

    #[test]
    fn answers_say_the_owner_flag_government_land_and_explain_setup() {
        let a = parse("Narayanganj Araihazar RS mouza 9 khatian 5").unwrap();
        let v = serde_json::json!({"ok": true, "found": true, "district": "নারায়ণগঞ্জ", "upazila": "আড়াইহাজার", "survey": "আর এস", "mouza": "৯ - পাঁচরুখী", "khatian": "5", "first_owner": "বাংলাদেশ সরকার পক্ষে সড়ক ও জনপথ বিভাগ", "government": true});
        let t = answer(&a, &v);
        assert!(t.starts_with("📜 Khatian 5, mouza ৯ - পাঁচরুখী") && t.contains("(আর এস survey)") && t.contains("সড়ক ও জনপথ") && t.contains("government land"), "{t}");
        assert!(answer(&a, &serde_json::json!({"ok": false, "setup": true, "error": "Playwright is not installed on this laptop."})).contains("playwright install"));
        assert!(answer(&a, &serde_json::json!({"ok": true, "found": false, "mouza": "x", "upazila": "y", "survey": "z", "district": "w"})).contains("found no khatian 5"));
    }

    #[tokio::test]
    async fn the_program_is_run_with_the_five_parts_and_its_json_is_read() {
        let _turn = ENV.lock().await;
        let dir = tempfile::tempdir().unwrap();
        let fake = dir.path().join("fake.sh");
        // prints its own arguments back inside the JSON, so the test sees what it was given
        std::fs::write(&fake, "#!/bin/sh\necho 'some log line'\nprintf '{\"ok\":true,\"found\":true,\"district\":\"D\",\"upazila\":\"U\",\"survey\":\"S\",\"mouza\":\"M\",\"khatian\":\"5\",\"first_owner\":\"%s\",\"government\":false}\\n' \"$*\"\n").unwrap();
        std::fs::set_permissions(&fake, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
        std::env::set_var("LAND_LOOKUP_CMD", fake.display().to_string());
        let t = run("Narayanganj Araihazar RS mouza 9 khatian 5").await;
        std::env::remove_var("LAND_LOOKUP_CMD");
        assert!(t.contains("First owner on record: --district Narayanganj --upazila Araihazar --survey RS --mouza 9 --khatian 5"), "{t}");
        assert!(!t.contains("government land"));
    }

    /// The whole chain: what he sends -> ZeroBrain -> the real landlookup.py program -> a fake DLRMS with the
    /// lists copied from the real site -> the answer he reads. Skipped where python3 is missing.
    #[tokio::test]
    async fn s09_end_to_end_simulation_on_the_known_answer() {
        if std::process::Command::new("python3").arg("--version").output().is_err() {
            return;
        }
        let _turn = ENV.lock().await;
        let here = env!("CARGO_MANIFEST_DIR");
        std::env::set_var("LAND_LOOKUP_CMD", format!("python3 {here}/desktop/tests/fake_landlookup.py"));
        let t = run("United City mutation mouza Boro Kathaldia dag 19064 around 2 preview").await;
        let bad = run("United City mutation mouza Mirpur dag 19064").await;
        std::env::set_var("LAND_FAKE_DOWN", "1");
        let down = run("United City mutation mouza 7 dag 19064").await;
        std::env::remove_var("LAND_FAKE_DOWN");
        std::env::remove_var("LAND_LOOKUP_CMD");
        assert!(t.contains("Dag 19064: 2 khatians, all in a company's name"), "{t}");
        assert!(t.contains("11223") && t.contains("15933") && t.contains("its preview starts at dag 18136"), "{t}");
        assert!(t.contains("On more than one dag: 2025-101050 (dags 19065, 19066)"), "{t}");
        assert!(bad.starts_with("❌ I couldn't tell which mouza 'Mirpur' is"), "{bad}");
        assert!(down.starts_with("❌ DLRMS didn't open after 3 tries"), "{down}");
    }
}
