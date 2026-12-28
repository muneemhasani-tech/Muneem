//! `/plotfind`: find which dag(s) a private-project plot most likely sits on, from the least information, with
//! free sources only. It runs `desktop/plotfind.py` on the laptop, which sweeps DLRMS's free mutation dag search
//! (through landlookup.py's guarded browser), crosses out the blocks he says aren't the target, takes the far end
//! when he asks for it, and says how sure it is and what would prove it. Nothing is signed in to, ordered or paid.

use serde_json::{json, Value};

/// What he told us. Asked for up front, all at once.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Ask {
    pub district: String,
    pub upazila: String,
    pub mouza: String,
    pub dags: Vec<String>,
    pub size_katha: Option<f64>,
    /// "far" (far end from a known block), "corner" or "any"
    pub end: String,
    pub not_owners: Vec<String>,
    pub not_dags: Vec<String>,
    pub pin: Option<(f64, f64)>,
    /// he wrote "pin" but no pin inside Bangladesh followed it
    pub bad_pin: bool,
    /// the plot number, when he knows it ("plot 12")
    pub plot: String,
    /// the road the plot faces ("road 113") and its faces, main one first ("face north east")
    pub road: String,
    pub faces: Vec<String>,
    /// deed plots he knows in the sector: number, dags, and the side its road is on ("known 04 dags 19056 19061 19062 north 113")
    pub known: Vec<Known>,
    /// which way plot numbers rise along the row ("rise east")
    pub rise: String,
    /// the block or sector the plot is in ("block K", "sector 1")
    pub block: String,
    /// dags he read off the developer's layout plan, where the plan draws dag lines ("plan dag 19058")
    pub plan_dags: Vec<String>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Known {
    pub plot: String,
    pub dags: Vec<String>,
    pub face: String,
    pub road: String,
}

const DIRS: [&str; 4] = ["north", "south", "east", "west"];

pub const USAGE: &str = "To find a plot, send these in one message (I ask for anything missing):\n/plotfind United City size 10 katha mouza Boro Kathaldia plot 12 road 113 face north east known 04 dags 19056 19061 19062 north 113 rise east\n\n• the project (or district and upazila), the plot size in katha and the mouza\n• the plot number, its road, and which side faces it (two sides for a corner)\n• one deed plot in the same sector: its number, its dags, and the side its road is on\n• which way plot numbers rise (from that deed's neighbours)\n• the block or sector, if the project has them (block K, sector 1)\n• the developer's layout plan as a full PDF, if you have one: where it draws dag lines, read the dag off it and add plan dag 19058. The plan beats every estimate; only what it draws counts, not its summary text\n• a map pin inside the project, if you have one\n\nNo plot number? Send one deed dag and which end instead: dag 19066 far from Karim\n\nI read the free DLRMS records only. Proof of a dag still needs the developer's layout, the mouza map or the Tk 120 copy.";

fn is_num(w: &str) -> bool {
    !w.is_empty() && w.chars().all(|c| c.is_ascii_digit() || ('০'..='৯').contains(&c))
}

/// "United City size 10 katha mouza Boro Kathaldia dag 19066 far from Karim pin 23.80, 90.45".
pub fn parse(arg: &str) -> Ask {
    let mut a = Ask { end: "any".into(), ..Default::default() };
    let mut text = format!(" {} ", arg.replace(',', " , "));
    if let Some(p) = crate::landlook::pin(arg) {
        a.pin = Some(p);
        // take the two numbers out so they aren't read as dags
        for x in [p.0, p.1] {
            for s in [format!("{x}"), format!("{x:.6}")] {
                text = text.replace(&s, " ");
            }
        }
    }
    let lower = text.to_lowercase();
    for (name, d, c) in crate::landlook::TOWNSHIPS {
        if let Some(i) = lower.find(&format!(" {name} ")) {
            text.replace_range(i..i + name.len() + 2, " ");
            a.district = d.into();
            a.upazila = c.into();
            break;
        }
    }
    let words: Vec<&str> = text.split_whitespace().filter(|w| *w != ",").collect();
    let keys = ["district", "upazila", "thana", "mouza", "mauza", "dag", "dags", "size", "far", "not", "end", "pin", "corner", "katha", "plot", "road", "face", "faces", "facing", "known", "rise", "rises", "depth", "block", "sector", "plan"];
    let mut i = 0;
    let mut loose = Vec::new();
    while i < words.len() {
        let w = words[i].to_lowercase().trim_matches(|c: char| c == ':' || c == '.').to_string();
        let mut j = i + 1;
        let mut take = |stop_at_num: bool| {
            let mut v = Vec::new();
            if stop_at_num && j < words.len() && is_num(words[j]) {
                v.push(words[j].to_string());
                j += 1;
                return v;
            }
            // "10 katha" is the size, never a dag or a name
            while j < words.len() && !keys.contains(&words[j].to_lowercase().as_str()) && !(stop_at_num && is_num(words[j])) && words.get(j + 1).map(|x| x.to_lowercase()) != Some("katha".into()) {
                v.push(words[j].to_string());
                j += 1;
            }
            v
        };
        match w.as_str() {
            "district" => a.district = take(false).join(" "),
            "upazila" | "thana" => a.upazila = take(false).join(" "),
            // a JL number ("mouza 7") or a name that runs until the next number or key word
            "mouza" | "mauza" => a.mouza = take(true).join(" "),
            "dag" | "dags" => {
                let v = take(false);
                let (nums, rest): (Vec<String>, Vec<String>) = v.into_iter().partition(|x| is_num(x) || x.contains('-'));
                for n in nums {
                    if let Some((lo, hi)) = n.split_once('-') {
                        a.dags.push(lo.into());
                        a.dags.push(hi.into());
                    } else {
                        a.dags.push(n);
                    }
                }
                loose.extend(rest);
            }
            "size" => {
                let v = take(false);
                a.size_katha = v.first().and_then(|x| x.parse::<f64>().ok());
            }
            "katha" => {}
            "far" => {
                a.end = "far".into();
                let mut v = take(false);
                if v.first().map(|x| x.to_lowercase()) == Some("from".into()) {
                    v.remove(0);
                }
                let v: Vec<String> = v.into_iter().filter(|x| !["end", "the", "block", "family", "of", "s", "'s"].contains(&x.to_lowercase().as_str())).collect();
                for x in v {
                    if is_num(&x) {
                        a.not_dags.push(x)
                    } else {
                        a.not_owners.push(x.trim_end_matches("'s").to_string())
                    }
                }
            }
            "not" => {
                for x in take(false) {
                    if is_num(&x) {
                        a.not_dags.push(x)
                    } else {
                        a.not_owners.push(x)
                    }
                }
            }
            "end" => {
                let v = take(false);
                if let Some(x) = v.first() {
                    a.end = match x.to_lowercase().as_str() {
                        "far" => "far",
                        "corner" => "corner",
                        _ => "any",
                    }
                    .into();
                }
            }
            "block" | "sector" => {
                if let Some(x) = words.get(j) {
                    a.block = format!("{} {}", if w == "sector" { "sector" } else { "block" }, x.trim_end_matches(','));
                    j += 1;
                }
            }
            "plan" => {
                // plan dag 19058 19059: dags read off the layout plan's own dag lines
                if words.get(j).map(|x| x.to_lowercase()).is_some_and(|x| x == "dag" || x == "dags") {
                    j += 1;
                }
                while let Some(d) = words.get(j).filter(|d| is_num(d)) {
                    a.plan_dags.push(d.to_string());
                    j += 1;
                }
            }
            "plot" => {
                if let Some(x) = words.get(j).filter(|x| is_num(x)) {
                    a.plot = x.to_string();
                    j += 1;
                }
            }
            "road" => {
                if let Some(x) = words.get(j).filter(|x| is_num(x)) {
                    a.road = x.to_string();
                    j += 1;
                }
            }
            "face" | "faces" | "facing" => {
                // "face north east", "north/east", "North Face/East cornar plot" (his own words on 28 Dec)
                while let Some(x) = words.get(j) {
                    let parts: Vec<String> = x.to_lowercase().split(|c: char| c == '/' || c == '-' || c == ',').map(|p| p.trim_matches(|c: char| !c.is_ascii_alphabetic()).to_string()).collect();
                    let dirs: Vec<String> = parts.iter().filter(|p| DIRS.contains(&p.as_str())).cloned().collect();
                    let filler = parts.iter().all(|p| ["and", "corner", "cornar", "face", "faces", "facing", "plot", ""].contains(&p.as_str()) || DIRS.contains(&p.as_str()));
                    if !filler {
                        break;
                    }
                    for d in dirs {
                        if !a.faces.contains(&d) {
                            a.faces.push(d);
                        }
                    }
                    j += 1;
                }
            }
            "rise" | "rises" => {
                if let Some(x) = words.get(j) {
                    let d = x.to_lowercase();
                    if DIRS.contains(&d.as_str()) {
                        a.rise = d;
                        j += 1;
                    }
                }
            }
            "depth" => {
                j += 1; // the depth is a laptop default (37 m); a typed one is read there later
            }
            "known" => {
                // known 04 dags 19056 19061 19062 north 113
                let mut k = Known::default();
                if let Some(x) = words.get(j).filter(|x| is_num(x)) {
                    k.plot = x.to_string();
                    j += 1;
                }
                while let Some(x) = words.get(j) {
                    let lw = x.to_lowercase();
                    if lw == "dag" || lw == "dags" {
                        j += 1;
                        while let Some(d) = words.get(j).filter(|d| is_num(d)) {
                            k.dags.push(d.to_string());
                            j += 1;
                        }
                    } else if DIRS.contains(&lw.as_str()) {
                        k.face = lw;
                        j += 1;
                        if let Some(r) = words.get(j).filter(|r| is_num(r)) {
                            k.road = r.to_string();
                            j += 1;
                        }
                    } else if lw == "road" {
                        j += 1;
                    } else {
                        break;
                    }
                }
                if k.road.is_empty() {
                    k.road = a.road.clone();
                }
                a.known.push(k);
            }
            "pin" => {
                let v = take(false);
                if a.pin.is_none() {
                    a.bad_pin = true;
                }
                let _ = v;
            }
            "corner" => {
                if a.end == "any" {
                    a.end = "corner".into()
                }
            }
            _ => {
                // "10 katha" without the word size
                if a.size_katha.is_none() && words.get(i + 1).map(|x| x.to_lowercase()) == Some("katha".into()) {
                    a.size_katha = w.parse::<f64>().ok();
                } else {
                    loose.push(words[i].to_string());
                }
            }
        }
        i = j.max(i + 1);
    }
    // the owner list "far from Karim" may run into nothing else; loose words fill the place
    let mut loose = loose.into_iter().filter(|x| !is_num(x));
    if a.district.is_empty() {
        a.district = loose.next().unwrap_or_default();
    }
    if a.upazila.is_empty() {
        a.upazila = loose.next().unwrap_or_default();
    }
    a
}

/// Everything still missing, in one list, with a line he can fill in and send back.
pub fn missing(a: &Ask) -> Vec<&'static str> {
    let mut m = Vec::new();
    if a.district.is_empty() && a.upazila.is_empty() {
        m.push("the project, or the district and upazila");
    }
    if a.size_katha.is_none() && a.plan_dags.is_empty() {
        m.push("the plot size in katha (size 10 katha)");
    }
    if a.mouza.trim().is_empty() {
        m.push("the mouza from the deed's schedule (mouza Boro Kathaldia)");
    }
    if !a.plan_dags.is_empty() {
        return m; // the plan's dags settle it: only the place and the mouza are needed
    }
    if a.plot.is_empty() && a.dags.is_empty() {
        m.push("the plot number if you know it, with one deed plot in the same sector (plot 12 road 113 face north east known 04 dags 19056 19061 19062 north 113); if not, one dag from a deed in the same block (dag 19066)");
    }
    if !a.plot.is_empty() {
        if a.road.is_empty() {
            m.push("the road the plot faces (road 113)");
        }
        if a.faces.is_empty() {
            m.push("which side faces that road (face north, or face north east for a corner)");
        }
        if a.known.iter().all(|k| k.plot.is_empty() || k.dags.is_empty() || k.face.is_empty()) {
            m.push("one deed plot in the same sector with its dags and the side its road is on (known 04 dags 19056 19061 19062 north 113)");
        }
    }
    if a.plot.is_empty() && a.end == "far" && a.not_owners.is_empty() && a.not_dags.is_empty() {
        m.push("the block it's far from: an owner's name there or its dags (far from Karim)");
    }
    if a.bad_pin {
        m.push("the pin as latitude then longitude inside Bangladesh (pin 23.802784, 90.455269), or leave the pin out");
    }
    m
}

pub fn to_json(a: &Ask) -> Value {
    let mut v = json!({"district": a.district, "upazila": a.upazila, "mouza": a.mouza, "dags": a.dags, "size_katha": a.size_katha,
                       "end": a.end, "not_owners": a.not_owners, "not_dags": a.not_dags});
    if let Some((lat, lon)) = a.pin {
        v["pin"] = json!([lat, lon]);
    }
    if !a.plan_dags.is_empty() {
        v["plan_dags"] = json!(a.plan_dags);
    }
    if !a.block.is_empty() {
        v["block"] = json!(a.block);
    }
    if !a.plot.is_empty() {
        v["plot"] = json!(a.plot);
        v["road"] = json!(a.road);
        v["faces"] = json!(a.faces);
        v["rise"] = json!(a.rise);
        v["known"] = Value::Array(a.known.iter().map(|k| json!({"plot": k.plot, "dags": k.dags, "face": k.face, "road": k.road})).collect());
    }
    v
}

pub fn answer(a: &Ask, v: &Value) -> String {
    let s = |k: &str| v.get(k).and_then(Value::as_str).unwrap_or("").to_string();
    let list = |k: &str| -> Vec<String> { v.get(k).and_then(Value::as_array).map(|x| x.iter().filter_map(|y| y.as_str().map(String::from)).collect()).unwrap_or_default() };
    if v.get("setup").and_then(Value::as_bool) == Some(true) {
        return format!("The laptop can't search land records yet: {}\nIt needs a free browser helper, installed once in WSL:\n1. python3 -m pip install playwright\n2. python3 -m playwright install --with-deps chromium", s("error"));
    }
    if let Some(n) = v.get("need").and_then(Value::as_array) {
        let need: Vec<&str> = n.iter().filter_map(Value::as_str).collect();
        return format!("To find the plot I still need: {}.\n\n{USAGE}", need.join("; "));
    }
    if v.get("ok").and_then(Value::as_bool) != Some(true) {
        return format!("❌ {}", if s("error").is_empty() { "The plot search did not finish.".into() } else { s("error") });
    }
    let cands: Vec<String> = v.get("candidates").and_then(Value::as_array).into_iter().flatten().filter_map(|c| c.get("dag").and_then(Value::as_str).map(String::from)).collect();
    let size = a.size_katha.map(|k| format!("{k} katha")).unwrap_or_default();
    let what = if !a.plan_dags.is_empty() {
        format!("dags from your layout plan{}", if a.plot.is_empty() { String::new() } else { format!(", plot {}", a.plot) })
    } else if !a.plot.is_empty() {
        format!("plot {}{}, {size}, road {}, facing {}", a.plot, if a.block.is_empty() { String::new() } else { format!(" ({})", a.block) }, a.road, a.faces.join(" and "))
    } else if a.end == "far" { format!("{size}, far end from {}", if a.not_owners.is_empty() { format!("dags {}", a.not_dags.join(", ")) } else { a.not_owners.join(" ") }) } else { format!("{size} corner") };
    let mut t = format!("🧭 Find a plot: {what}\nMouza {}, {}, {}\n", s("mouza"), s("upazila"), s("district"));
    if cands.is_empty() {
        t.push_str("\nNo dag fits yet: the free records around the deed's dag didn't show a run I could read. Send another dag from a deed in the block.");
    } else {
        let label = if !a.plan_dags.is_empty() { "Dags on the plan" } else if a.plot.is_empty() { "Most likely dags" } else { "Dags to check first" };
        t.push_str(&format!("\n{label}: {} ({} confidence, from the free records only)", cands.join(", "), s("confidence")));
    }
    for r in list("reasons") {
        t.push_str(&format!("\n• {r}"));
    }
    let dev: Vec<String> = v.get("candidates").and_then(Value::as_array).into_iter().flatten().filter(|c| c.get("developer").and_then(Value::as_bool) == Some(true)).filter_map(|c| c.get("dag").and_then(Value::as_str).map(String::from)).collect();
    if !dev.is_empty() {
        t.push_str(&format!("\n• The developer still has a share on {}, so a plot there may be unsold.", dev.join(", ")));
    }
    let only = list("developer_only");
    if !only.is_empty() {
        t.push_str(&format!("\n• Only the developer is on {}: unsold, or kept for a road.", only.join(", ")));
    }
    let blocks: Vec<String> = v.get("clusters").and_then(Value::as_array).into_iter().flatten().take(3).map(|c| {
        let ds: Vec<String> = c.get("dags").and_then(Value::as_array).into_iter().flatten().filter_map(|d| d.as_u64().map(|x| x.to_string())).collect();
        format!("{} on {}", c.get("name_word").and_then(Value::as_str).unwrap_or(""), ds.join(", "))
    }).collect();
    if !blocks.is_empty() {
        t.push_str(&format!("\n• Names that repeat on neighbouring dags (one family's block, names only): {}.", blocks.join("; ")));
    }
    if let Some(b) = v.get("buildings") {
        if b.get("ok").and_then(Value::as_bool) == Some(true) {
            let m = &b["summary"];
            let g = |k: &str| m.get(k).and_then(Value::as_str).unwrap_or("").to_string();
            let n = |k: &str| m.get(k).and_then(Value::as_f64).unwrap_or(0.0);
            let yrs: Vec<String> = m.get("years").and_then(Value::as_array).into_iter().flatten().filter_map(|y| y.as_str().map(String::from).or_else(|| y.as_i64().map(|x| x.to_string()))).collect();
            t.push_str("\n\nAt your pin (Google Open Buildings, free, up to mid-2023):");
            t.push_str(&format!("\n• {}{}", g("pin"), match m.get("unsure_years").and_then(Value::as_u64).unwrap_or(0) { 0 => String::new(), 1 => " (1 year unsure)".into(), k => format!(" ({k} years unsure)") }));
            if yrs.len() == 2 {
                t.push_str(&format!("\n• It's {}: {:.1}% built in {}, {:.1}% in {}, {:+.2} points a year", g("kind"), n("share_from"), yrs[0], n("share_to"), yrs[1], n("trend")));
            }
            let mut l = format!("\n• {} buildings within about {} m", m.get("buildings").and_then(Value::as_u64).unwrap_or(0), b.get("box_m").and_then(Value::as_f64).unwrap_or(400.0) as u64 / 2);
            if let Some(tl) = m.get("tallest") {
                l.push_str(&format!("; the tallest is about {} floors, first seen {}", tl.get("floors").and_then(Value::as_u64).unwrap_or(0), tl.get("first_year").and_then(Value::as_u64).unwrap_or(0)));
            }
            t.push_str(&l);
            if let Some(pm) = m.get("plot_matches").and_then(Value::as_u64) {
                t.push_str(&format!("\n• {pm} buildings have a footprint that fits a {} plot", a.size_katha.map(|k| format!("{k} katha")).unwrap_or_default()));
            }
            t.push_str(&format!("\n• Limits: {}", g("limits")));
        } else if let Some(note) = b.get("note").and_then(Value::as_str) {
            t.push_str(&format!("\n\nBuilding signals at the pin: {note}"));
        }
    }
    if let Some(maps) = v.get("maps").and_then(Value::as_array) {
        t.push_str("\n\nFree maps at your pin:");
        for m in maps {
            t.push_str(&format!("\n• {}: {}", m.get("name").and_then(Value::as_str).unwrap_or(""), m.get("url").and_then(Value::as_str).unwrap_or("")));
        }
    }
    t.push_str(&format!("\n\nTo settle it for free: {}\nProof: {}", s("settle"), s("proof")));
    t
}

/// Run one plot search (at most 10 minutes). It shares the land lookup's one-at-a-time lock and uses 5 of its
/// 30 lookups an hour, since it searches many dags.
pub async fn run(arg: &str) -> String {
    let a = parse(arg);
    let m = missing(&a);
    if !m.is_empty() {
        return format!("To find the plot I still need: {}.\n\nSend it all in one message, like:\n/plotfind United City size 10 katha mouza Boro Kathaldia plot 12 road 113 face north east known 04 dags 19056 19061 19062 north 113 rise east\n\nIf you have the developer's layout plan as a full PDF and it draws dag lines, add the dag you read off it (plan dag 19058): that settles it without any estimate.", m.join("; "));
    }
    let Ok(_turn) = crate::landlook::ONE_AT_A_TIME.try_lock() else {
        return "⏳ A land lookup is running. Send this again when it answers.".into();
    };
    {
        let mut recent = crate::landlook::RECENT.lock().unwrap();
        let now = std::time::Instant::now();
        let mut ok = true;
        for _ in 0..5 {
            ok &= crate::landlook::take_slot(now, &mut recent);
        }
        if !ok {
            return format!("⏳ That's the limit of {} land lookups this hour for the government site. Send it again in a while.", crate::landlook::PER_HOUR);
        }
    }
    let base = std::env::var("PLOT_FIND_CMD").unwrap_or_else(|_| "python3 desktop/plotfind.py".into());
    let mut argv: Vec<String> = base.split_whitespace().map(String::from).collect();
    argv.push("--json".into());
    argv.push(to_json(&a).to_string());
    let mut cmd = tokio::process::Command::new(&argv[0]);
    cmd.args(&argv[1..]);
    match crate::executor::output_reaped(cmd, 600, None).await {
        Err(e) => format!("❌ The plot search {e}. The site may be slow; try again later."),
        Ok(out) => {
            let text = String::from_utf8_lossy(&out.stdout);
            match text.lines().rev().find_map(|l| serde_json::from_str::<Value>(l.trim()).ok()) {
                Some(v) => answer(&a, &v),
                None => "❌ The plot search gave no answer I could read. Try again later.".into(),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn f01_the_united_city_ask_in_one_line() {
        let a = parse("United City size 10 katha mouza Boro Kathaldia dag 19066 far from Karim pin 23.802784, 90.455269");
        assert_eq!((a.district.as_str(), a.upazila.as_str(), a.mouza.as_str()), ("Dhaka", "Gulshan", "Boro Kathaldia"));
        assert_eq!((a.dags.clone(), a.size_katha, a.end.as_str(), a.not_owners.clone()), (vec!["19066".to_string()], Some(10.0), "far", vec!["Karim".to_string()]));
        assert_eq!(a.pin, Some((23.802784, 90.455269)));
        assert!(missing(&a).is_empty());
    }

    #[test]
    fn f02_the_tapped_start_asks_for_the_rest_all_at_once() {
        let a = parse("United City size 10 end far");
        let m = missing(&a);
        assert_eq!(m.len(), 3, "{m:?}");
        assert!(m[0].contains("mouza") && m[1].starts_with("the plot number if you know it") && m[2].contains("far from"));
        let a = parse("");
        assert_eq!(missing(&a).len(), 4);
    }

    #[test]
    fn f06_a_bad_pin_is_asked_again_and_a_reversed_pin_is_not_used() {
        let a = parse("United City size 10 katha mouza 7 dag 19066 corner pin 90.455269, 23.802784");
        assert!(a.pin.is_none() && missing(&a).iter().any(|m| m.contains("latitude then longitude")), "{a:?}");
        let b = parse("United City size 10 katha mouza 7 dag 19066 corner pin here");
        assert!(b.bad_pin && b.district == "Dhaka");
        let c = parse("United City size 10 katha mouza 7 dag 19066 corner");
        assert!(!c.bad_pin && missing(&c).is_empty());
    }

    #[test]
    fn f07_building_notes_are_passed_on() {
        let a = parse("United City size 10 katha mouza 7 dag 19066 corner pin 23.802784, 90.455269");
        let v = json!({"ok": true, "candidates": [], "buildings": {"ok": false, "note": "Google's Open Buildings data doesn't cover this pin, so there are no building signals."}});
        assert!(answer(&a, &v).contains("Building signals at the pin: Google's Open Buildings data doesn't cover this pin"));
    }

    #[test]
    fn f08_plot_12_from_plot_04() {
        let a = parse("United City size 10 katha mouza Boro Kathaldia plot 12 road 113 face north/east corner known 04 dags 19056 19061 19062 north 113 known 34 dag 19066 south 113 rise east pin 23.802784, 90.455269");
        assert_eq!((a.plot.as_str(), a.road.as_str(), a.faces.clone(), a.rise.as_str()), ("12", "113", vec!["north".to_string(), "east".to_string()], "east"));
        assert_eq!(a.known.len(), 2);
        assert_eq!(a.known[0], Known { plot: "04".into(), dags: vec!["19056".into(), "19061".into(), "19062".into()], face: "north".into(), road: "113".into() });
        assert_eq!((a.known[1].face.as_str(), a.known[1].dags.clone()), ("south", vec!["19066".to_string()]));
        assert!(a.dags.is_empty() && a.pin.is_some() && missing(&a).is_empty(), "{:?}", missing(&a));
        let v = to_json(&a);
        assert_eq!(v["plot"], "12");
        assert_eq!(v["known"][0]["dags"][2], "19062");
    }

    #[test]
    fn f08b_his_own_words_for_the_faces() {
        let a = parse("United City size 10 katha mouza 7 plot 12 road 113 Face: North Face/East cornar plot. known 04 dags 19056 north 113");
        assert_eq!(a.faces, vec!["north".to_string(), "east".to_string()]);
        assert_eq!(a.known.len(), 1);
    }

    #[test]
    fn f10_dags_off_the_layout_plan_need_only_the_place() {
        let a = parse("Bashundhara block K plot 12 road 5 mouza Vatara plan dag 1234 1235");
        assert_eq!((a.plan_dags.clone(), a.block.as_str()), (vec!["1234".to_string(), "1235".to_string()], "block K"));
        assert!(missing(&a).is_empty(), "{:?}", missing(&a));
        assert_eq!(to_json(&a)["plan_dags"][1], "1235");
        let v = json!({"ok": true, "mouza": "১৫ - ভাটারা", "upazila": "গুলশান রাজস্ব সার্কেল", "district": "ঢাকা", "confidence": "high for the dag (from the plan)",
            "candidates": [{"dag": "1234"}, {"dag": "1235"}], "reasons": ["Dags 1234, 1235 read from the layout plan you sent: no estimate needed."], "settle": "x", "proof": "y"});
        let t = answer(&a, &v);
        assert!(t.starts_with("🧭 Find a plot: dags from your layout plan, plot 12") && t.contains("Dags on the plan: 1234, 1235 (high for the dag"), "{t}");
    }

    #[test]
    fn f09_a_plot_number_asks_for_the_deed_plot_first() {
        let m = missing(&parse("United City size 10 katha mouza Boro Kathaldia plot 12 road 113 face north east"));
        assert_eq!(m.len(), 1, "{m:?}");
        assert!(m[0].contains("known 04 dags"));
        let m = missing(&parse("United City size 10 katha mouza Boro Kathaldia plot 12"));
        assert_eq!(m.len(), 3, "{m:?}");
    }

    #[test]
    fn f03_other_ways_he_says_it() {
        let a = parse("Dhaka Gulshan mouza 7 dags 19066 19064 10 katha far from the Karim family");
        assert_eq!((a.dags.len(), a.size_katha, a.not_owners.clone()), (2, Some(10.0), vec!["Karim".to_string()]));
        let b = parse("United City size 5 mouza বড় কাঠালদিয়া dag 19060-19070 not 19065 19066 end far");
        assert_eq!((b.dags.clone(), b.not_dags.clone(), b.end.as_str()), (vec!["19060".to_string(), "19070".to_string()], vec!["19065".to_string(), "19066".to_string()], "far"));
        assert!(missing(&b).is_empty());
        assert_eq!(parse("Bashundhara corner size 3 katha mouza Vatara dag 500").end, "corner");
    }

    #[test]
    fn f04_answers_lead_with_the_dags_and_end_with_the_proof() {
        let a = parse("United City size 10 katha mouza Boro Kathaldia dag 19066 far from Karim");
        let v = json!({"ok": true, "mode": "plotfind", "mouza": "৭ - বড় কাঠালদিয়া", "upazila": "গুলশান রাজস্ব সার্কেল", "district": "ঢাকা",
            "candidates": [{"dag": "19070", "developer": true}, {"dag": "19069", "developer": true}, {"dag": "19068", "developer": true}],
            "reasons": ["The blocks that aren't it sit on dags 19061, 19062, 19065, 19066, at the low end of the run 19060-19070, so the far end is the high end."],
            "developer_only": ["19064"], "clusters": [{"name_word": "karim", "dags": [19065, 19066]}], "confidence": "low-medium",
            "settle": "One deed for a plot at that end.", "proof": "The developer's layout with dags, the mouza map, or the certified khatian copy (Tk 120).",
            "maps": [{"name": "Esri World Imagery Wayback", "url": "https://livingatlas.arcgis.com/wayback/#mapCenter=90.455269%2C23.802784%2C18"}]});
        let t = answer(&a, &v);
        assert!(t.starts_with("🧭 Find a plot: 10 katha, far end from Karim"), "{t}");
        assert!(t.contains("Most likely dags: 19070, 19069, 19068 (low-medium confidence"));
        assert!(t.contains("Only the developer is on 19064: unsold, or kept for a road."));
        assert!(t.contains("karim on 19065, 19066") && t.contains("wayback") && t.ends_with("(Tk 120)."), "{t}");
        let need = answer(&a, &json!({"ok": false, "need": ["the mouza"]}));
        assert!(need.starts_with("To find the plot I still need: the mouza."));
    }

    /// His message -> ZeroBrain -> the real plotfind.py -> the fake United City records -> the answer.
    #[tokio::test]
    async fn f05_end_to_end_on_the_united_city_case() {
        if std::process::Command::new("python3").arg("--version").output().is_err() {
            return;
        }
        let _turn = crate::landlook::TEST_TURN.lock().await;
        let here = env!("CARGO_MANIFEST_DIR");
        std::env::set_var("PLOT_FIND_CMD", format!("python3 {here}/desktop/tests/fake_plotfind.py"));
        let t = run("United City size 10 katha mouza Boro Kathaldia dag 19066 far from Karim pin 23.802784, 90.455269").await;
        let p12 = run("United City size 10 katha mouza Boro Kathaldia plot 12 road 113 face north east known 04 dags 19056 19061 19062 north 113 known 34 dag 19066 south 113 rise east not Karim pin 23.802784, 90.455269").await;
        let missing = run("United City size 10 end far").await;
        std::env::remove_var("PLOT_FIND_CMD");
        assert!(t.contains("Most likely dags: 19070, 19069, 19068"), "{t}");
        assert!(t.contains("At your pin (Google Open Buildings, free, up to mid-2023):\n• no building at the pin in any year 2016-2023"), "{t}");
        assert!(t.contains("an empty frontier area") && t.contains("about 12 floors, first seen 2022") && t.contains("a road reads as empty"), "{t}");
        assert!(!t.contains("Most likely dags: 19064"));
        assert!(p12.starts_with("🧭 Find a plot: plot 12, 10 katha, road 113, facing north and east"), "{p12}");
        assert!(p12.contains("Plot 12 is in plot 04's row (road 113 on their north side), 4 plots east of plot 04"), "{p12}");
        assert!(p12.contains("Dags to check first: 19055, 19057"), "{p12}");
        assert!(!p12.contains("19068,") && !p12.contains("19069,") && p12.contains("leaving out 19063-19070 across the road"), "{p12}");
        assert!(missing.starts_with("To find the plot I still need: the mouza"), "{missing}");
    }
}
