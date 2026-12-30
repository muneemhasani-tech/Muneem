//! Privacy filter for every free-engine call (research-safe-dayplan.md section 1j). Two layers:
//! 1. Fail closed by data class: a request marked seller, customer, buyer or applicant never goes to a free engine
//!    (lead requests do since 31 Dec, scrubbed, by the owner's decision: see `call_class`).
//! 2. Scrub the rest: phones (Bangla and full-width digits too), WhatsApp / tel / viber links, emails, landlines
//!    after a phone word, and names after an honorific or given as structured fields. Prices, sizes, dag,
//!    khatian, plot and road numbers and dates are kept.
//! Hits are counted, never logged as text. The Worker mirrors these rules; both sides run the shared cases in
//! edge/test/privacy-vectors.json. There is no off switch.

use regex::Regex;
use std::sync::OnceLock;

/// Data classes a free engine must never see.
pub const BLOCKED_CLASSES: &[&str] = &["lead", "seller", "customer", "buyer", "applicant"];

/// What the scrub found (counts only).
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Hits {
    pub phone: u32,
    pub contact: u32,
    pub email: u32,
    pub name: u32,
}
impl Hits {
    pub fn total(&self) -> u32 {
        self.phone + self.contact + self.email + self.name
    }
    fn add(&mut self, o: Hits) {
        self.phone += o.phone;
        self.contact += o.contact;
        self.email += o.email;
        self.name += o.name;
    }
}

/// Why a request was refused.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Blocked(pub String);
impl std::fmt::Display for Blocked {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "privacy_block: {}", self.0)
    }
}
impl std::error::Error for Blocked {}

/// The class a model call carries. Lead data runs on the free engines, Gemini included (the owner's decision,
/// 31 Dec: "keep lead data on free models"), with phones and contacts still scrubbed; buyer, seller, customer
/// and applicant text stays blocked. Mirrors the Worker's jobClass (edge/src/work.ts): the class itself, and the
/// shared vectors, still list lead as restricted.
pub fn call_class(class: Option<&str>) -> Option<&str> {
    class.filter(|c| !c.trim().eq_ignore_ascii_case("lead"))
}

/// Refuse a blocked data class.
pub fn check_class(class: Option<&str>) -> Result<(), Blocked> {
    match class.map(|c| c.trim().to_lowercase()) {
        Some(c) if BLOCKED_CLASSES.contains(&c.as_str()) => Err(Blocked(format!("{c} data never goes to a free engine"))),
        _ => Ok(()),
    }
}

/// Bangla and full-width digits to ASCII; invisible characters removed (ZWJ / ZWNJ only next to a digit, since
/// Bangla words use them).
pub fn normalise(s: &str) -> String {
    let chars: Vec<char> = s.chars().map(|c| match c {
        '\u{09E6}'..='\u{09EF}' => char::from(b'0' + (c as u32 - 0x09E6) as u8),
        '\u{FF10}'..='\u{FF19}' => char::from(b'0' + (c as u32 - 0xFF10) as u8),
        _ => c,
    }).collect();
    let mut out = String::with_capacity(s.len());
    for (i, &c) in chars.iter().enumerate() {
        match c {
            '\u{200B}' | '\u{2060}' | '\u{FEFF}' | '\u{00AD}' => continue,
            '\u{200C}' | '\u{200D}' => {
                let near_digit = (i > 0 && chars[i - 1].is_ascii_digit()) || chars.get(i + 1).is_some_and(|n| n.is_ascii_digit());
                if near_digit {
                    continue;
                }
                out.push(c)
            }
            _ => out.push(c),
        }
    }
    out
}

struct Res {
    links: Regex,
    email: Regex,
    phone: Regex,
    phone_word: Regex,
    landline_word: Regex,
    hon_en: Regex,
    hon_bn_pre: Regex,
    hon_bn_post: Regex,
    long_digits: Regex,
}

fn res() -> &'static Res {
    static R: OnceLock<Res> = OnceLock::new();
    R.get_or_init(|| {
        const SEP: &str = r"[\s.\-()]*";
        Res {
            links: Regex::new(r"(?i)(?:https?://)?(?:wa\.me/\+?\d+|api\.whatsapp\.com/send/?\?phone=\+?\d+\S*|chat\.whatsapp\.com/\S+|whatsapp://\S+|viber://\S+|tel:\+?\d[\d\-().]{5,})").unwrap(),
            email: Regex::new(r"[A-Za-z0-9._%+\-]+@[A-Za-z0-9\-]+(?:\.[A-Za-z0-9\-]+)*\.[A-Za-z]{2,}").unwrap(),
            // a BD mobile with its 0 or 88 prefix
            phone: Regex::new(&format!(r"(?:(?:\+|00)?88{SEP}0?|0){SEP}1[3-9](?:{SEP}\d){{8}}")).unwrap(),
            // a bare 10-digit mobile only right after a phone word
            phone_word: Regex::new(&format!(r"(?i)((?:\+?880|\btel\b|\bcall\b|\bphone\b|\bmobile\b|\bcell\b|ফোন|মোবাইল|\bwhatsapp\b|\bimo\b)[\s:.\-()]*)1[3-9](?:{SEP}\d){{8}}")).unwrap(),
            landline_word: Regex::new(r"(?i)((?:\btel\b|\bcall\b|\bphone\b|\bland ?line\b|ফোন)[\s:.\-()]*)0?2[\s\-]?\d{7,8}").unwrap(),
            hon_en: Regex::new(r"\b(?:Mr|Mrs|Ms|Md|Mst|Mohammad|Mohammed|Muhammad|Sheikh)\b\.?(?:\s+\p{Lu}[\p{L}'\-]*\.?){1,3}").unwrap(),
            hon_bn_pre: Regex::new(r"(?:জনাব|বেগম|মোঃ|মোছাঃ)(?:\s+[\u0980-\u09FF]+){1,2}").unwrap(),
            hon_bn_post: Regex::new(r"[\u0980-\u09FF]+\s+(?:সাহেব|ভাই|আপা)").unwrap(),
            long_digits: Regex::new(r"\d{10,}").unwrap(),
        }
    })
}

/// Replace matches whose edges are not inside a longer digit run.
fn replace_bounded(text: &str, re: &Regex, with: &str) -> (String, u32) {
    let mut out = String::with_capacity(text.len());
    let mut last = 0;
    let mut n = 0;
    for m in re.find_iter(text) {
        let before = text[..m.start()].chars().next_back();
        let after = text[m.end()..].chars().next();
        if before.is_some_and(|c| c.is_ascii_digit()) || after.is_some_and(|c| c.is_ascii_digit()) {
            continue;
        }
        out.push_str(&text[last..m.start()]);
        out.push_str(with);
        last = m.end();
        n += 1;
    }
    out.push_str(&text[last..]);
    (out, n)
}

fn replace_after_word(text: &str, re: &Regex, with: &str) -> (String, u32) {
    let mut n = 0;
    let out = re
        .replace_all(text, |c: &regex::Captures| {
            n += 1;
            format!("{}{with}", &c[1])
        })
        .into_owned();
    (out, n)
}

/// Scrub one text. `names` are exact strings from the request's structured fields (owner, seller, contact...).
pub fn scrub(text: &str, names: &[String]) -> (String, Hits) {
    let r = res();
    let mut h = Hits::default();
    let mut t = normalise(text);
    for name in names.iter().map(|n| n.trim()).filter(|n| n.chars().count() >= 3) {
        let c = t.matches(name).count() as u32;
        if c > 0 {
            t = t.replace(name, "[NAME]");
            h.name += c;
        }
    }
    let mut n_links = 0;
    t = r.links.replace_all(&t, |_: &regex::Captures| {
        n_links += 1;
        "[CONTACT]"
    }).into_owned();
    h.contact += n_links;
    let mut n_mail = 0;
    t = r.email.replace_all(&t, |_: &regex::Captures| {
        n_mail += 1;
        "[EMAIL]"
    }).into_owned();
    h.email += n_mail;
    let (x, n) = replace_bounded(&t, &r.phone, "[PHONE]");
    t = x;
    h.phone += n;
    let (x, n) = replace_after_word(&t, &r.phone_word, "[PHONE]");
    t = x;
    h.phone += n;
    let (x, n) = replace_after_word(&t, &r.landline_word, "[PHONE]");
    t = x;
    h.phone += n;
    for re in [&r.hon_en, &r.hon_bn_pre, &r.hon_bn_post] {
        let mut c = 0;
        t = re.replace_all(&t, |_: &regex::Captures| {
            c += 1;
            "[NAME]"
        }).into_owned();
        h.name += c;
    }
    (t, h)
}

/// After scrubbing: three or more runs of 10+ digits still left look like phone lists, so the call is refused.
/// (Runs of 7 to 9 digits are prices in taka and stay.)
pub fn leftover_check(text: &str) -> Result<(), Blocked> {
    let n = res().long_digits.find_iter(text).count();
    if n >= 3 {
        return Err(Blocked(format!("{n} long digit runs left after scrubbing")));
    }
    Ok(())
}

/// The whole filter for one request: class check, scrub every text, leftover check. Returns the scrubbed texts.
pub fn filter_texts(class: Option<&str>, names: &[String], texts: &[&str]) -> Result<(Vec<String>, Hits), Blocked> {
    check_class(class)?;
    let mut all = Hits::default();
    let mut out = Vec::with_capacity(texts.len());
    for t in texts {
        let (s, h) = scrub(t, names);
        leftover_check(&s)?;
        all.add(h);
        out.push(s);
    }
    Ok((out, all))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(t: &str) -> String {
        scrub(t, &[]).0
    }

    #[test]
    fn p01_to_p13_the_plan_cases() {
        assert_eq!(s("call 01700000001 today"), "call [PHONE] today");
        assert_eq!(s("+880 1700-000-001"), "[PHONE]");
        assert_eq!(s("০১৭০০০০০০০১"), "[PHONE]");
        assert_eq!(s("017 00 00 00 01"), "[PHONE]");
        assert_eq!(s("wa.me/8801700000001"), "[CONTACT]");
        assert_eq!(s("Md. Testname Placeholder sells"), "[NAME] sells");
        assert_eq!(s("জনাব টেস্ট নাম"), "[NAME]");
        assert_eq!(s("x@example.com"), "[EMAIL]");
        for keep in ["1.2 crore, 1450 sqft", "dag 3381 khatian 1245 mouza X", "BDT 12000000", "plot 12 road 7 sector 3", "2026-12-30 and 30/12/2026"] {
            assert_eq!(s(keep), keep);
        }
    }

    #[test]
    fn p14_blocked_classes_are_refused() {
        for c in ["lead", "seller", "customer", "applicant", " Lead "] {
            assert!(check_class(Some(c)).is_err(), "{c}");
        }
        assert!(check_class(Some("public")).is_ok() && check_class(None).is_ok());
        assert!(filter_texts(Some("lead"), &[], &["nothing private"]).unwrap_err().to_string().starts_with("privacy_block"));
    }

    #[test]
    fn lead_calls_go_through_scrubbed_but_the_other_private_classes_stay_blocked() {
        assert_eq!(call_class(Some("lead")), None);
        assert_eq!(call_class(Some(" Lead ")), None);
        let (out, h) = filter_texts(call_class(Some("lead")), &[], &["lead @test_user asked about 5 katha, call 01700000001"]).unwrap();
        assert_eq!(out[0], "lead @test_user asked about 5 katha, call [PHONE]");
        assert_eq!(h.phone, 1);
        for c in ["seller", "customer", "buyer", "applicant"] {
            assert!(filter_texts(call_class(Some(c)), &[], &["anything"]).is_err(), "{c}");
        }
    }

    #[test]
    fn bare_ten_digits_need_a_phone_word_and_prices_stay() {
        assert_eq!(s("BDT 1500000000"), "BDT 1500000000");
        assert_eq!(s("WhatsApp: 1700000001"), "WhatsApp: [PHONE]");
        assert_eq!(s("phone 02-9000000"), "phone [PHONE]");
        assert_eq!(s("api.whatsapp.com/send?phone=8801700000001"), "[CONTACT]");
        assert_eq!(s("tel:+8801700000001"), "[CONTACT]");
    }

    #[test]
    fn structured_names_and_leftover_digits() {
        let (t, h) = scrub("Testowner Fakename owns it", &["Testowner Fakename".into()]);
        assert_eq!((t.as_str(), h.name), ("[NAME] owns it", 1));
        assert!(leftover_check("1234567890 1234567891 1234567892").is_err());
        assert!(leftover_check("12000000 15000000 9500000 13000000").is_ok(), "taka prices are not phones");
    }

    #[test]
    fn invisible_characters_do_not_hide_a_phone() {
        assert_eq!(s("01700\u{200B}000001"), "[PHONE]");
        assert_eq!(s("০১৭০০\u{200D}০০০০০১"), "[PHONE]");
    }
}
