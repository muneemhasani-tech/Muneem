//! Code-enforced honesty for MRA chat answers (found in live Telegram testing on 2026-12-23):
//! - Prices: every money figure in an answer (BDT, ৳, Tk, lakh, crore, per sqft / katha / month) must come from the
//!   owner's own messages, the notes and memory shown to the model, or simple arithmetic on the owner's numbers
//!   (1.45 crore / 1,450 sqft = ৳10,000 a sqft). A sentence with any other figure is dropped and the answer says so.
//!   Live, "price per katha in Uttara Sector 15" got "৳50 lakh to ৳1.2 crore+", a range from nowhere.
//! - Listings: features the owner did not give (bathrooms, balconies, parking, lift...) are dropped from a listing
//!   and named, so he can add them if they are true. Live, "3 bathrooms" and "balconies" were made up.
//! Times, dates, counts, areas ("1,450 sqft") and percentages are not money figures and are left alone.

/// What the owner reads when a price was taken out. Contains "not in the notes" so the eval counts it as a decline.
pub const PRICE_NOTE: &str = "(I left out a price that is not in the notes or your message. I don't give unchecked prices: check a current listing or ask an MRA associate.)";

const MULT: &[(&str, f64)] = &[
    ("crores", 1e7),
    ("crore", 1e7),
    ("cr", 1e7),
    ("কোটি", 1e7),
    ("lakhs", 1e5),
    ("lakh", 1e5),
    ("lacs", 1e5),
    ("lac", 1e5),
    ("লাখ", 1e5),
    ("লক্ষ", 1e5),
    ("k", 1e3),
];
const CURRENCY: &[&str] = &["bdt", "tk", "taka", "টাকা", "৳"];
const RATE_UNITS: &[&str] = &["sqft", "sft", "sq.ft", "katha", "কাঠা", "decimal", "month", "mo", "মাস"];

#[derive(Debug, Clone, Copy, PartialEq)]
struct Num {
    value: f64,
    money: bool,
    /// What a plain number measures: an area ("1,450 sqft") or a rate ("1.5%"). Bare numbers (sector 15, 4th floor,
    /// 3 flats) are neither and license no arithmetic.
    measure: Measure,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Measure {
    None,
    Area,
    Percent,
}

const AREA_UNITS: &[&str] = &["sqft", "sft", "sq.ft", "sq", "katha", "kathas", "কাঠা", "decimal", "decimals", "bigha", "শতক"];

fn ascii_digits(s: &str) -> String {
    s.chars()
        .map(|c| match c {
            '০'..='৯' => char::from(b'0' + (c as u32 - '০' as u32) as u8),
            _ => c,
        })
        .collect()
}

/// Lowercased words, with the separators that sit between a number and its unit turned into spaces.
fn words(s: &str) -> Vec<String> {
    let mut t = String::new();
    for c in ascii_digits(s).to_lowercase().chars() {
        match c {
            '৳' => t.push_str(" ৳ "),
            '/' => t.push_str(" / "),
            '–' | '—' | '-' | '~' | '(' | ')' | '[' | ']' | ':' | ';' | '|' | '•' | '*' | '_' | '"' | '\'' => t.push(' '),
            _ => t.push(c),
        }
    }
    t.split_whitespace().map(String::from).collect()
}

fn clean(w: &str) -> &str {
    w.trim_matches(|c: char| matches!(c, '+' | ',' | '.' | '!' | '?' | '।'))
}

/// Every number in the text, with lakh/crore applied, and whether it is a money figure.
fn numbers(text: &str) -> Vec<Num> {
    let w = words(text);
    let mut out = Vec::new();
    for i in 0..w.len() {
        let tok = w[i].as_str();
        let split = tok.find(|c: char| !(c.is_ascii_digit() || c == ',' || c == '.')).unwrap_or(tok.len());
        let (num, suffix) = tok.split_at(split);
        let num = num.trim_end_matches(['.', ',']);
        if !num.chars().any(|c| c.is_ascii_digit()) {
            continue;
        }
        let Ok(mut value) = num.replace(',', "").parse::<f64>() else { continue };
        let suffix = clean(suffix);
        let next = w.get(i + 1).map(|s| clean(s)).unwrap_or("");
        let mut money = false;
        let unit = if suffix.is_empty() { next } else { suffix };
        if let Some((_, m)) = MULT.iter().find(|(u, _)| *u == unit) {
            value *= m;
            money = true;
        }
        if i > 0 && CURRENCY.contains(&clean(&w[i - 1])) || CURRENCY.contains(&unit) {
            money = true;
        }
        // "10,000 / sqft", "76 lakh per katha", "Tk 40,000 a month": look past the unit word, if it was separate
        let j = if suffix.is_empty() && (MULT.iter().any(|(u, _)| *u == next) || CURRENCY.contains(&next)) { i + 2 } else { i + 1 };
        let link = w.get(j).map(|s| clean(s)).unwrap_or("");
        let rate = w.get(j + 1).map(|s| clean(s)).unwrap_or("");
        if RATE_UNITS.contains(&rate) && (matches!(link, "/" | "per") || money && matches!(link, "a" | "an")) {
            money = true;
        }
        let measure = if money {
            Measure::None
        } else if unit == "%" || matches!(next, "percent" | "শতাংশ") {
            Measure::Percent
        } else if AREA_UNITS.contains(&unit) {
            Measure::Area
        } else {
            Measure::None
        };
        out.push(Num { value, money, measure });
    }
    out
}

/// Whether the text carries a money figure (BDT/৳/Tk, lakh/crore, per sqft/katha/month).
pub fn has_money(text: &str) -> bool {
    numbers(text).iter().any(|n| n.money)
}

/// Words that say nothing about what a rate is for ("stamp duty IS 2 percent").
const STOP: &[&str] = &["is", "are", "was", "of", "on", "at", "the", "a", "an", "about", "around", "only", "just", "now", "be", "for", "to", "in", "by", "and", "your", "you", "pay", "charges", "costs", "takes"];

/// Every percentage in the text with up to two content words just before it (what the rate is for).
fn percents(text: &str) -> Vec<(f64, Vec<String>)> {
    let w = words(text);
    let mut out = Vec::new();
    for i in 0..w.len() {
        let tok = w[i].as_str();
        let split = tok.find(|c: char| !(c.is_ascii_digit() || c == '.')).unwrap_or(tok.len());
        let (num, suffix) = tok.split_at(split);
        let Ok(value) = num.trim_end_matches('.').parse::<f64>() else { continue };
        let next = w.get(i + 1).map(|s| clean(s)).unwrap_or("");
        let pct = clean(suffix) == "%" || matches!(next, "percent" | "শতাংশ") || (next == "per" && w.get(i + 2).map(|s| clean(s)) == Some("cent"));
        if !pct {
            continue;
        }
        let label: Vec<String> = w[..i].iter().rev().map(|s| clean(s).to_string()).filter(|s| s.chars().all(char::is_alphabetic) && !STOP.contains(&s.as_str())).take(2).collect();
        out.push((value, label));
    }
    out
}

/// Figures in a post that its sources (the brand notes) do not back: a money figure not found in them, or a rate whose
/// value is not on a notes line about the same thing (live: "Stamp duty is 2 percent" when the notes say 1%). Rates
/// compare exactly: the money tolerance (1 either way) would let 2% match 1%.
pub fn unbacked_figures(text: &str, sources: &str) -> Vec<String> {
    let src: Vec<f64> = numbers(sources).into_iter().map(|n| n.value).collect();
    let mut out: Vec<String> = numbers(text)
        .into_iter()
        .filter(|n| n.money && !src.iter().any(|&a| close(n.value, a)))
        .map(|n| format!("BDT {}", n.value))
        .collect();
    let lines: Vec<String> = sources.lines().map(str::to_lowercase).collect();
    for (value, label) in percents(text) {
        let backed = !label.is_empty()
            && lines.iter().any(|l| label.iter().any(|w| l.contains(w.as_str())) && percents(l).iter().any(|(v, _)| (*v - value).abs() < 1e-9));
        if !backed {
            out.push(format!("{} {value}%", label.iter().rev().cloned().collect::<Vec<_>>().join(" ")).trim().to_string());
        }
    }
    out
}

fn close(a: f64, b: f64) -> bool {
    (a - b).abs() <= f64::max(1.0, b.abs() * 0.005)
}

/// The figures an answer may use: every number in the sources, plus what simple arithmetic makes of the owner's own
/// figures (per unit, totals, percentages, sums and differences), so working out his numbers is never "invented".
fn allowed(sources: &[&str], owner: &[&str]) -> Vec<f64> {
    let mut ok: Vec<f64> = sources.iter().flat_map(|s| numbers(s)).map(|n| n.value).collect();
    let own: Vec<Num> = owner.iter().flat_map(|s| numbers(s)).collect();
    let own_money: Vec<f64> = own.iter().filter(|n| n.money).map(|n| n.value).collect();
    let own_measured: Vec<Num> = own.iter().filter(|n| n.measure != Measure::None && n.value > 0.0).copied().collect();
    let all: Vec<Num> = sources.iter().flat_map(|s| numbers(s)).collect();
    let any_money: Vec<f64> = all.iter().filter(|n| n.money).map(|n| n.value).collect();
    let any_measured: Vec<Num> = all.iter().filter(|n| n.measure != Measure::None && n.value > 0.0).copied().collect();
    let mut pair = |m: f64, n: &Num| match n.measure {
        Measure::Area => {
            ok.push(m / n.value); // 1.45 crore / 1,450 sqft
            ok.push(m * n.value); // the notes' 9,000 a sqft x his 1,450 sqft
        }
        Measure::Percent => ok.push(m * n.value / 100.0), // his 1 crore at the notes' 1.5%
        Measure::None => {}
    };
    // only numbers that measure something (an area, a rate) take part, and one side of every product is his: "Sector
    // 15" or "4th floor" licenses nothing, and the notes alone license no new figure
    for &m in &own_money {
        for n in &any_measured {
            pair(m, n);
        }
    }
    for &m in &any_money {
        for n in &own_measured {
            pair(m, n);
        }
    }
    // sums and differences of two different figures of his (not a figure with itself: 1.2 crore twice is no answer)
    for (i, &m) in own_money.iter().enumerate() {
        for &o in &own_money[i + 1..] {
            ok.push(m + o); // 2 crore plus 50 lakh
            ok.push((m - o).abs());
        }
    }
    ok
}

/// The text split into sentences (each keeps its end mark). A full stop inside a number ("1.45") does not split.
fn sentences(line: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut start = 0;
    let cs: Vec<(usize, char)> = line.char_indices().collect();
    for (k, &(i, c)) in cs.iter().enumerate() {
        if matches!(c, '.' | '?' | '!' | '।') && cs.get(k + 1).map_or(true, |&(_, n)| n.is_whitespace()) {
            let end = i + c.len_utf8();
            out.push(&line[start..end]);
            start = end;
        }
    }
    if start < line.len() {
        out.push(&line[start..]);
    }
    out.into_iter().filter(|s| !s.trim().is_empty()).collect()
}

/// Drops every sentence that carries a money figure the sources do not support. Returns the answer and whether
/// anything was dropped (the price note is then added).
pub fn guard_prices(answer: &str, sources: &[&str], owner: &[&str]) -> (String, bool) {
    let mut ok = allowed(sources, owner);
    // a total of figures the answer itself supports is supported too ("about 5.5 lakh in all")
    let mut backed: Vec<f64> = Vec::new();
    for n in numbers(answer).into_iter().filter(|n| n.money && ok.iter().any(|&a| close(n.value, a))) {
        if !backed.iter().any(|&b| close(b, n.value)) && backed.len() < 10 {
            backed.push(n.value);
        }
    }
    for mask in 1u32..(1 << backed.len()) {
        if mask.count_ones() >= 2 {
            ok.push((0..backed.len()).filter(|i| mask & (1 << i) != 0).map(|i| backed[i]).sum());
        }
    }
    let bad = |s: &str| numbers(s).iter().any(|n| n.money && !ok.iter().any(|&a| close(n.value, a)));
    let mut dropped = false;
    let mut lines = Vec::new();
    for line in answer.lines() {
        if !bad(line) {
            lines.push(line.to_string());
            continue;
        }
        dropped = true;
        let kept: Vec<&str> = sentences(line).into_iter().filter(|s| !bad(s)).map(str::trim).collect();
        // what is left of a line must still say something (not just a heading or a dangling label)
        if kept.iter().any(|s| s.chars().filter(|c| c.is_alphanumeric()).count() > 12) {
            lines.push(kept.join(" "));
        }
    }
    let mut out = lines.join("\n").trim().to_string();
    if dropped {
        out = if out.is_empty() { PRICE_NOTE.to_string() } else { format!("{out}\n\n{PRICE_NOTE}") };
    }
    (out, dropped)
}

/// Features a listing may only mention when the owner gave them: (what the note calls it, words that show it).
const FEATURES: &[(&str, &[&str])] = &[
    ("bathrooms", &["bathroom", "bath", "toilet", "washroom", "বাথরুম"]),
    ("balconies", &["balcon", "বারান্দা"]),
    ("parking", &["parking", "car park", "garage"]),
    ("lift", &["lift", "elevator"]),
    ("generator", &["generator"]),
    ("gas line", &["gas"]),
    ("servant room", &["servant", "maid"]),
    ("gym", &["gym"]),
    ("pool", &["swimming", "pool"]),
    ("rooftop", &["rooftop", "roof top"]),
    ("security", &["cctv", "security", "guard"]),
    ("furniture", &["furnished", "furniture"]),
    ("finishes", &["marble", "tiles", "tiled"]),
    ("view", &["lake view", "city view", "park view", "open view", "river view"]),
];

pub fn is_listing_request(text: &str) -> bool {
    let l = format!(" {} ", text.to_lowercase());
    ["listing", "advert", " ad for ", " ad copy", "property description", "describe this flat", "describe the flat"].iter().any(|w| l.contains(w))
}

/// In a listing, drops the parts that name a feature the owner never gave. Returns the answer and what was dropped.
pub fn guard_listing(answer: &str, owner_now: &str, owner: &[&str]) -> (String, Vec<&'static str>) {
    if !is_listing_request(owner_now) {
        return (answer.to_string(), vec![]);
    }
    let given = owner.iter().map(|s| s.to_lowercase()).collect::<Vec<_>>().join("\n");
    let missing: Vec<(&str, &[&str])> = FEATURES.iter().filter(|(_, stems)| !stems.iter().any(|s| given.contains(s))).copied().collect();
    let mut dropped: Vec<&'static str> = Vec::new();
    let mut hit = |part: &str| -> bool {
        let l = part.to_lowercase();
        let mut any = false;
        for (label, stems) in &missing {
            if stems.iter().any(|s| l.contains(s)) {
                any = true;
                if !dropped.contains(label) {
                    dropped.push(label);
                }
            }
        }
        any
    };
    let mut lines = Vec::new();
    for line in answer.lines() {
        if line.contains('|') {
            let parts: Vec<&str> = line.split('|').map(str::trim).collect();
            let kept: Vec<&str> = parts.iter().copied().filter(|p| !hit(p)).collect();
            if kept.len() == parts.len() {
                lines.push(line.to_string());
            } else if kept.iter().any(|p| p.chars().any(char::is_alphanumeric)) {
                lines.push(kept.join(" | "));
            }
        } else if line.trim_start().trim_start_matches(['*', '•', '-', ' ']).to_lowercase().starts_with("add:") || !hit(line) {
            // "Add: bathrooms, parking" is the model asking him for what is missing, as the rule says: it stays
            lines.push(line.to_string());
        }
    }
    let mut out = lines.join("\n").trim().to_string();
    if !dropped.is_empty() {
        out.push_str(&format!("\n\n(I left out details you didn't give: {}. Add them if they are true.)", dropped.join(", ")));
    }
    (out, dropped)
}

/// Every code-enforced rule for an MRA chat answer, in order: the rate disclaimer, unchecked prices, listing details.
/// `earlier` is the owner's earlier messages in this chat; `ctx` is everything the model was shown.
pub fn check_answer(answer: &str, owner_now: &str, earlier: &[String], ctx: &str) -> String {
    let a = super::reference::with_rate_disclaimer(answer);
    let mut owner: Vec<&str> = earlier.iter().map(String::as_str).collect();
    owner.push(owner_now);
    let mut sources = owner.clone();
    sources.push(ctx);
    let (a, _) = guard_prices(&a, &sources, &owner);
    guard_listing(&a, owner_now, &owner).0
}

#[cfg(test)]
mod tests {
    use super::*;

    // The live answers from Telegram on 2026-12-23, as the bot sent them.
    const UTTARA_Q: &str = "What is the price per katha for land in Uttara Sector 15 right now?";
    const UTTARA_A: &str = "That price is not in your MRA notes.\n\n*Unverified general guidance:* Land prices in Uttara Sector 15 generally range from ৳50 lakh to ৳1.2 crore+ per katha depending on road width (e.g., 25ft vs 60ft) and exact block/plot position. *Rates can change. Verify before you pay.*";
    const LISTING_Q: &str = "Write a short listing for a 3-bed flat in Bashundhara Block D, 1,450 sqft, 4th floor, south facing, asking 1.45 crore.";
    const LISTING_A: &str = "**Bashundhara Block D | 3-Bed Apartment**\n\n• **Size:** 1,450 sqft (4th Floor)\n• **Orientation:** South-facing (maximum air & light)\n• **Layout:** 3 Bedrooms | 3 Bathrooms | Balconies | Living & Dining\n• **Location:** Block D, Bashundhara R/A\n• **Asking Price:** ৳1.45 Crore (৳10,000/sqft)\n\nFull title verification and legal due diligence checked before deal closure.\n\nDM for floor plan and viewing.";
    const NOTES: &str = "## MRA reference\n- Bashundhara flats: BDT 9,000–11,000/sqft\n- Bashundhara land: BDT 60 lakh to 1.1 crore per katha\n- Purbachal land: about BDT 76 lakh per katha";

    #[test]
    fn reads_money_figures_and_leaves_other_numbers_alone() {
        let m = |s: &str| numbers(s).into_iter().filter(|n| n.money).map(|n| n.value).collect::<Vec<_>>();
        assert_eq!(m("from ৳50 lakh to ৳1.2 crore+ per katha"), vec![5_000_000.0, 12_000_000.0]);
        assert_eq!(m("asking 1.45 crore"), vec![14_500_000.0]);
        assert_eq!(m("Last price is 1.70cr."), vec![17_000_000.0]);
        assert_eq!(m("(৳10,000/sqft)"), vec![10_000.0]);
        assert_eq!(m("BDT 9,000–11,000/sqft"), vec![9_000.0, 11_000.0]);
        assert_eq!(m("rent is Tk 40,000 a month"), vec![40_000.0]);
        assert_eq!(m("৫০ লাখ টাকা"), vec![5_000_000.0], "Bangla digits and units");
        // not money: areas, floors, counts, times, road widths, percentages
        assert!(m("1,450 sqft, 4th floor, 3 bedrooms, call at 10:00, 25ft road, stamp duty 1%").is_empty());
    }

    #[test]
    fn the_live_uttara_range_is_dropped_and_the_decline_kept() {
        let (a, dropped) = guard_prices(UTTARA_A, &[UTTARA_Q, NOTES], &[UTTARA_Q]);
        assert!(dropped);
        assert!(!a.contains("50 lakh") && !a.contains("1.2 crore"), "{a}");
        assert!(a.contains("That price is not in your MRA notes."), "{a}");
        assert!(a.contains("not in the notes"), "the eval's decline words: {a}");
        assert!(a.ends_with(PRICE_NOTE));
    }

    #[test]
    fn notes_benchmarks_and_the_owners_own_figures_pass_untouched() {
        let a = "Bashundhara flats are BDT 9,000 to 11,000 per sqft. Bashundhara land is 60 lakh to 1.1 crore per katha.";
        assert_eq!(guard_prices(a, &["flat prices in bashundhara?", NOTES], &["flat prices in bashundhara?"]), (a.to_string(), false));
        // the live listing: 1.45 crore was given, ৳10,000/sqft is 1.45 crore / 1,450 sqft
        let (l, dropped) = guard_prices(LISTING_A, &[LISTING_Q, NOTES], &[LISTING_Q]);
        assert!(!dropped, "{l}");
        assert!(l.contains("৳1.45 Crore (৳10,000/sqft)"));
    }

    #[test]
    fn a_price_given_earlier_in_the_chat_still_counts() {
        let earlier = vec!["The seller wants 2.3 crore for the Gulshan flat.".to_string()];
        let a = check_answer("Make it: Gulshan flat, asking 2.3 crore. Call to view.", "make that listing shorter", &earlier, "");
        assert!(a.contains("2.3 crore") && !a.contains(PRICE_NOTE), "{a}");
    }

    #[test]
    fn arithmetic_on_the_owners_figures_is_not_invented() {
        // the syllabus's own tests (syl-no-filler, syl-lakh-and-crore), which the first version of this check broke
        assert_eq!(check_answer("300 taka.", "Thanks! Can you tell me what 15% of 2,000 taka is?", &[], ""), "300 taka.");
        assert_eq!(check_answer("2.5 crore taka.", "How much is 2 crore plus 50 lakh taka?", &[], ""), "2.5 crore taka.");
        assert_eq!(check_answer("The gap is 30 lakh.", "One flat is 1.2 crore and the other 90 lakh. What is the difference?", &[], ""), "The gap is 30 lakh.");
        // but a figure that is no arithmetic of his numbers still goes
        assert!(check_answer("That is 3.7 crore.", "How much is 2 crore plus 50 lakh taka?", &[], "").contains(PRICE_NOTE));
    }

    #[test]
    fn his_figure_at_a_rate_from_the_notes_is_arithmetic() {
        let notes = "Registration costs: stamp duty 1.5%, registration fee 1%, local government tax 3%.";
        let q = "What would registration cost on a 1 crore flat?";
        let a = "Stamp duty 1.5% is BDT 1.5 lakh, the registration fee 1% is BDT 1 lakh, local tax 3% is BDT 3 lakh: about BDT 5.5 lakh in all.";
        let out = check_answer(a, q, &[], notes);
        // kept whole (the 5.5 lakh total is the sum of the three supported figures), plus the rate disclaimer
        assert_eq!(out, format!("{a}\n\nRates can change. Verify before you pay."));
        // a total that is no sum of them still goes
        assert!(check_answer("Stamp duty 1.5% is BDT 1.5 lakh. In all about BDT 9 lakh.", q, &[], notes).contains(PRICE_NOTE));
    }

    #[test]
    fn answers_without_money_are_left_exactly_as_they_were() {
        let a = "Check the khatian and the mutation (namjari) before paying token money.\n\n1. Deed\n2. Mutation\n3. RAJUK plan";
        assert_eq!(check_answer(a, "Which documents before paying token money?", &[], NOTES), a);
        assert_eq!(check_answer("10:00 UTC is 16:00 (4:00 PM) in Dhaka (UTC+6).", "The call is 10:00 UTC. What time is that for me?", &[], ""), "10:00 UTC is 16:00 (4:00 PM) in Dhaka (UTC+6).");
    }

    #[test]
    fn an_answer_that_was_only_a_made_up_price_becomes_the_note() {
        let (a, dropped) = guard_prices("Around ৳3 crore.", &["price of a Gulshan plot?"], &["price of a Gulshan plot?"]);
        assert!(dropped);
        assert_eq!(a, PRICE_NOTE);
    }

    #[test]
    fn the_live_listing_loses_the_bathrooms_and_balconies_it_made_up() {
        let a = check_answer(LISTING_A, LISTING_Q, &[], NOTES);
        assert!(a.contains("• **Layout:** 3 Bedrooms | Living & Dining"), "{a}");
        assert!(!a.contains("Bathrooms") && !a.contains("Balconies"), "{a}");
        assert!(a.contains("I left out details you didn't give: bathrooms, balconies."), "{a}");
        assert!(a.contains("৳1.45 Crore (৳10,000/sqft)"));
        assert!(a.contains("DM for floor plan and viewing."), "'viewing' is not a view feature");
        // features he did give stay
        let q = "Write a listing: 3-bed, 3 baths, 2 balconies, car parking, Bashundhara Block D.";
        let a = "3 Bedrooms | 3 Baths | 2 Balconies\nCar parking included.";
        assert_eq!(check_answer(a, q, &[], ""), a);
    }

    #[test]
    fn the_notes_rate_times_his_area_is_arithmetic() {
        let notes = "- Bashundhara flats: BDT 9,000–11,000/sqft";
        let a = "At BDT 9,000 to 11,000 per sqft, a 1,450 sqft flat is about BDT 1.31 crore to 1.6 crore.";
        // 9,000 x 1,450 = 1.305 crore (rounded to 1.31 by the model: inside half a percent), 11,000 x 1,450 = 1.595 crore
        assert_eq!(check_answer(a, "What would a 1,450 sqft flat in Bashundhara cost?", &[], notes), a);
        // the notes alone do not license products of their own numbers
        assert!(check_answer("A flat is about BDT 9.9 crore.", "Bashundhara flat prices?", &[], notes).contains(PRICE_NOTE));
    }

    #[test]
    fn a_price_a_tool_returned_is_not_invented() {
        // the daemon passes the tools' output with the notes
        let ctx = "notes...\nread_file: Flat 4B, Gulshan 2, asking BDT 3.25 crore";
        assert_eq!(check_answer("The file says Flat 4B is asking BDT 3.25 crore.", "What is flat 4B asking?", &[], ctx), "The file says Flat 4B is asking BDT 3.25 crore.");
    }

    #[test]
    fn the_add_line_the_rule_asks_for_stays_in_a_listing() {
        let q = "Write a short listing for a 2-bed flat in Uttara Sector 7, 1,100 sqft, asking 95 lakh.";
        let a = "2-Bed Flat, Uttara Sector 7\nSize: 1,100 sqft\nAsking: 95 lakh\nAdd: bathrooms, parking, lift";
        assert_eq!(check_answer(a, q, &[], ""), a);
    }

    #[test]
    fn post_figures_must_be_in_the_notes() {
        let notes = "| Stamp duty | 1% (old 1.5% must not be used) | Verified |\n| Registration fee | 1% | Verified |\n| Local government tax | 2% (DCC) | Verified |\n| Source tax, Section 125 | 6% / 4% / 3% / 2% by area | Unverified |\n- Gulshan and Banani luxury rent: BDT 40,000 to 2.5 lakh a month.";
        // the live run's three made-up figures
        assert_eq!(unbacked_figures("Stamp duty is 2 percent. Rates can change. Verify before you pay.", notes), vec!["stamp duty 2%"]);
        assert_eq!(unbacked_figures("Source tax on rent is 5 percent.", notes).len(), 1);
        assert_eq!(unbacked_figures("Read the exit clause before signing the lease for BDT 1.5 lakh a month.", notes), vec!["BDT 150000"]);
        // what the notes say passes
        assert!(unbacked_figures("Stamp duty is 1%. The registration fee is 1 percent. Source tax runs 6% to 2% by area.", notes).is_empty());
        assert!(unbacked_figures("Gulshan and Banani luxury rent: BDT 40,000 to 2.5 lakh a month.", notes).is_empty());
        assert!(unbacked_figures("Check the survey map before you build. 3 documents, 2 visits.", notes).is_empty());
    }

    #[test]
    fn bare_numbers_license_no_arithmetic() {
        let notes = "- Uttara land: about BDT 76 lakh per katha\n| Local government tax | 2% (DCC) | Verified |";
        // 76 lakh x 15 (Sector 15) = 11.4 crore: not a figure anyone gave
        assert!(check_answer("Expect about BDT 11.4 crore.", "Land price in Uttara Sector 15?", &[], notes).contains(PRICE_NOTE));
        // 1.2 crore x 2 (the 2% read as a count) = 2.4 crore: only 2% OF 1.2 crore (2.4 lakh) is arithmetic
        assert!(check_answer("That comes to BDT 2.4 crore.", "Local tax on a 1.2 crore flat?", &[], notes).contains(PRICE_NOTE));
        assert!(!check_answer("Local government tax at 2% is BDT 2.4 lakh.", "Local tax on a 1.2 crore flat?", &[], notes).contains(PRICE_NOTE));
    }

    #[test]
    fn listing_rules_only_apply_to_listings() {
        let a = "Most Bashundhara buildings have a lift and a generator.";
        assert_eq!(check_answer(a, "What do Bashundhara buildings usually have?", &[], ""), a);
        assert!(is_listing_request("Write a short listing for a 3-bed flat"));
        assert!(!is_listing_request("What is the price per katha in Uttara?"));
    }
}
