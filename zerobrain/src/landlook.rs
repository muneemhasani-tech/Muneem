//! `/landlook`: the laptop looks up one khatian on DLRMS's free public search, the way a person would, and says
//! who the khatian's first owner on record is. It runs `desktop/landlookup.py` (its own headless browser, never his
//! Chrome); that program only picks from the site's lists and uses the site's search box. Nothing is signed in to,
//! ordered or paid for: copies with dags, areas and shares (Tk 120) stay his to order.

use serde_json::Value;

/// What he asked for. Every field is needed for a lookup.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Ask {
    pub district: String,
    pub upazila: String,
    pub survey: String,
    pub mouza: String,
    pub khatian: String,
}

pub const USAGE: &str = "To look up a khatian, send all five parts:\n/landlook Narayanganj Araihazar RS mouza 9 khatian 5\n\nThat is: district, upazila, survey (CS, SA, RS, BS, BRS), the mouza's name or JL number, and the khatian number. I read the free DLRMS search and tell you the first owner on record.";

const SURVEYS: [&str; 9] = ["cs", "sa", "rs", "bs", "brs", "bds", "peti", "diara", "city"];

/// "Narayanganj Araihazar RS mouza 9 khatian 5", or with "district" and "upazila" words, in any order.
pub fn parse(arg: &str) -> Result<Ask, String> {
    let words: Vec<&str> = arg.split(|c: char| c.is_whitespace() || c == ',').filter(|w| !w.is_empty()).collect();
    let keys = ["district", "upazila", "upozila", "thana", "survey", "mouza", "mauza", "khatian", "dag"];
    let mut a = Ask::default();
    let mut loose: Vec<String> = Vec::new();
    let mut i = 0;
    while i < words.len() {
        let w = words[i].to_lowercase();
        if keys.contains(&w.as_str()) {
            // the value runs until the next key word (mouza names can be two words)
            let mut j = i + 1;
            let mut v = Vec::new();
            while j < words.len() && !keys.contains(&words[j].to_lowercase().as_str()) && !(w != "survey" && SURVEYS.contains(&words[j].to_lowercase().as_str()) && v.len() > 0) {
                v.push(words[j]);
                j += 1;
                if w == "khatian" || w == "survey" || w == "dag" {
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
                "dag" => return Err("Looking up by dag number isn't built yet: the free search needs the khatian number. Send the khatian number, or send the khatian photo with the caption khatian and I'll read it.".into()),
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
    if a.district.is_empty() {
        a.district = loose.next().unwrap_or_default();
    }
    if a.upazila.is_empty() {
        a.upazila = loose.next().unwrap_or_default();
    }
    let missing: Vec<&str> = [("district", &a.district), ("upazila", &a.upazila), ("survey", &a.survey), ("mouza", &a.mouza), ("khatian number", &a.khatian)]
        .iter()
        .filter(|(_, v)| v.trim().is_empty())
        .map(|(k, _)| *k)
        .collect();
    if !missing.is_empty() {
        return Err(format!("I still need the {}.\n\n{USAGE}", missing.join(", ")));
    }
    if !a.khatian.chars().all(|c| c.is_ascii_digit() || ('০'..='৯').contains(&c) || c == '/') {
        return Err(format!("The khatian number should be digits, like 5 (got '{}').", a.khatian));
    }
    Ok(a)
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
    let place = format!("{}, {} ({}), {}", s("mouza"), s("upazila"), s("survey"), s("district"));
    if v.get("found").and_then(Value::as_bool) != Some(true) {
        return format!(
            "I found no khatian {} in mouza {place} on the free DLRMS list.\nCheck the number on the seller's paper, or try another survey (RS, SA or BS). The mutation (namjari) record is a separate tab on the site.",
            a.khatian
        );
    }
    let mut t = format!("📜 Khatian {}, mouza {place}\nFirst owner on record: {}", s("khatian"), s("first_owner"));
    if v.get("government").and_then(Value::as_bool) == Some(true) {
        t.push_str("\n⚠️ This khatian is government land on record. It can't be bought, only leased or allotted.");
    }
    t.push_str("\n\nThe free list shows only the first owner's name. Dags, areas and shares are on the Tk 120 copy, which you can order yourself on dlrms.land.gov.bd. Or send me the khatian photo with the caption khatian and I'll check it against the deed.");
    t
}

/// The program and its arguments: LAND_LOOKUP_CMD (default `python3 desktop/landlookup.py`) plus the five parts.
pub fn command_line(a: &Ask) -> Vec<String> {
    let base = std::env::var("LAND_LOOKUP_CMD").unwrap_or_else(|_| "python3 desktop/landlookup.py".into());
    let mut v: Vec<String> = base.split_whitespace().map(String::from).collect();
    for (k, x) in [("--district", &a.district), ("--upazila", &a.upazila), ("--survey", &a.survey), ("--mouza", &a.mouza), ("--khatian", &a.khatian)] {
        v.push(k.into());
        v.push(x.clone());
    }
    v
}

/// Run one lookup (at most 2 minutes) and word the answer.
pub async fn run(arg: &str) -> String {
    let a = match parse(arg) {
        Ok(a) => a,
        Err(e) => return e,
    };
    let argv = command_line(&a);
    let mut cmd = tokio::process::Command::new(&argv[0]);
    cmd.args(&argv[1..]);
    match crate::executor::output_reaped(cmd, 120, None).await {
        Err(e) => format!("❌ The land lookup {e}. The site may be slow; try again later."),
        Ok(out) => {
            let text = String::from_utf8_lossy(&out.stdout);
            match text.lines().rev().find_map(|l| serde_json::from_str::<Value>(l.trim()).ok()) {
                Some(v) => answer(&a, &v),
                None if !out.status.success() && text.trim().is_empty() => answer(&a, &serde_json::json!({"ok": false, "setup": true, "error": "the lookup program did not run"})),
                None => "❌ The land lookup gave no answer I could read. Try again later.".into(),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_short_form_and_the_keyword_form_mean_the_same() {
        let want = Ask { district: "Narayanganj".into(), upazila: "Araihazar".into(), survey: "RS".into(), mouza: "9".into(), khatian: "5".into() };
        assert_eq!(parse("Narayanganj Araihazar RS mouza 9 khatian 5").unwrap(), want);
        assert_eq!(parse("khatian 5 mouza 9 survey RS district Narayanganj upazila Araihazar").unwrap(), want);
        let two = parse("Chattogram Mirsarai BS mouza Paschim Joara khatian 12").unwrap();
        assert_eq!((two.mouza.as_str(), two.survey.as_str()), ("Paschim Joara", "BS"));
    }

    #[test]
    fn a_missing_part_or_a_dag_is_explained() {
        assert!(parse("Narayanganj Araihazar mouza 9 khatian 5").unwrap_err().contains("survey"));
        assert!(parse("Narayanganj RS mouza 9").unwrap_err().contains("upazila, khatian number"));
        assert!(parse("Narayanganj Araihazar RS mouza 9 dag 3381").unwrap_err().contains("dag number isn't built"));
        assert!(parse("Narayanganj Araihazar RS mouza 9 khatian abc").is_err());
    }

    #[test]
    fn answers_say_the_owner_flag_government_land_and_explain_setup() {
        let a = parse("Narayanganj Araihazar RS mouza 9 khatian 5").unwrap();
        let v = serde_json::json!({"ok": true, "found": true, "district": "নারায়ণগঞ্জ", "upazila": "আড়াইহাজার", "survey": "আর এস", "mouza": "৯ - পাঁচরুখী", "khatian": "5", "first_owner": "বাংলাদেশ সরকার পক্ষে সড়ক ও জনপথ বিভাগ", "government": true});
        let t = answer(&a, &v);
        assert!(t.starts_with("📜 Khatian 5, mouza ৯ - পাঁচরুখী") && t.contains("সড়ক ও জনপথ") && t.contains("government land"), "{t}");
        assert!(answer(&a, &serde_json::json!({"ok": false, "setup": true, "error": "Playwright is not installed on this laptop."})).contains("playwright install"));
        assert!(answer(&a, &serde_json::json!({"ok": true, "found": false, "mouza": "x", "upazila": "y", "survey": "z", "district": "w"})).contains("found no khatian 5"));
    }

    #[tokio::test]
    async fn the_program_is_run_with_the_five_parts_and_its_json_is_read() {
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
}
