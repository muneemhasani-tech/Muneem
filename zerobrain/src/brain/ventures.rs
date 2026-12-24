//! The owner's ventures: one shared profile (`ventures.json`, also imported by the cloud Worker) so both brains
//! know what each venture is. The profile is code-defined; notes the owner adds later are ordinary shared facts
//! tagged with the venture key (`/venture <key> <note>`).

use serde::Deserialize;

pub const BUNDLED: &str = include_str!("../../ventures.json");

#[derive(Deserialize, Clone, Debug)]
pub struct Venture {
    pub key: String,
    pub name: String,
    #[serde(default)]
    pub aliases: Vec<String>,
    pub summary: String,
    #[serde(default)]
    pub not: String,
}

#[derive(Deserialize, Clone, Debug)]
pub struct Ventures {
    #[serde(default)]
    pub owner: String,
    #[serde(default)]
    pub rule: String,
    #[serde(rename = "ventures")]
    pub list: Vec<Venture>,
}

fn tokens(s: &str) -> Vec<String> {
    s.to_lowercase().split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).map(String::from).collect()
}

/// The parsed bundled profile (parsed once).
pub fn get() -> &'static Ventures {
    static V: std::sync::OnceLock<Ventures> = std::sync::OnceLock::new();
    V.get_or_init(Ventures::bundled)
}

impl Ventures {
    pub fn bundled() -> Ventures {
        serde_json::from_str(BUNDLED).expect("ventures.json is valid (checked by a test)")
    }

    pub fn find(&self, key: &str) -> Option<&Venture> {
        let k = key.trim().to_lowercase();
        self.list.iter().find(|v| v.key == k || v.name.to_lowercase() == k || v.aliases.contains(&k))
    }

    /// Ventures a message names, by whole words or phrases ("mra" does not match inside another word).
    pub fn detect(&self, text: &str) -> Vec<&Venture> {
        let q = tokens(text);
        self.list
            .iter()
            .filter(|v| {
                std::iter::once(&v.name).chain(v.aliases.iter()).any(|a| {
                    let t = tokens(a);
                    !t.is_empty() && q.windows(t.len()).any(|w| w == t.as_slice())
                })
            })
            .collect()
    }

    /// True when the message is clearly about some other venture and not about MRA: MRA's Data Center notes
    /// must not be mixed into that answer.
    pub fn is_other_than_mra(&self, text: &str) -> bool {
        let d = self.detect(text);
        !d.is_empty() && d.iter().all(|v| v.key != "mra")
    }

    /// Profile for a message: the full one (with what each venture is NOT, and the no-guessing rule) when the
    /// message names a venture, otherwise a compact one-liner per venture (about 100 tokens).
    pub fn profile_for(&self, query: &str) -> String {
        if self.detect(query).is_empty() {
            self.compact()
        } else {
            self.profile()
        }
    }

    pub fn compact(&self) -> String {
        let mut s = String::from("Owner's ventures: ");
        s.push_str(&self.list.iter().map(|v| format!("{} ({})", v.name, v.summary.split(':').next().unwrap_or(&v.summary).trim_end_matches('.'))).collect::<Vec<_>>().join("; "));
        s.push_str(". Never guess what a venture does from its name; say if it is not in your notes.");
        s
    }

    /// Full profile (about 250 tokens).
    pub fn profile(&self) -> String {
        let mut s = format!("## The owner's ventures ({} owns all of them)\n", if self.owner.is_empty() { "the owner" } else { &self.owner });
        for v in &self.list {
            s.push_str(&format!("- {}: {}{}\n", v.name, v.summary, if v.not.is_empty() { String::new() } else { format!(" {}", v.not) }));
        }
        if !self.rule.is_empty() {
            s.push_str(&format!("Rule: {}\n", self.rule));
        }
        s.push_str("If the venture is unclear from the question, answer briefly for the likeliest one and say which you assumed.");
        s
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bundled_profile_is_valid_and_has_all_four() {
        let v = Ventures::bundled();
        let keys: Vec<_> = v.list.iter().map(|x| x.key.as_str()).collect();
        assert_eq!(keys, vec!["mra", "student", "insectech", "aqualight"]);
        let p = v.profile();
        assert!(p.contains("Black Soldier Fly") && p.contains("NOT a cybersecurity"), "{p}");
        assert!(p.contains("saltwater battery") || p.contains("Saltwater battery"));
        assert!(p.contains("Education consulting") && p.contains("Dhaka property brokerage"));
        assert!(crate::brain::tokens::estimate(&p) < 400u64, "profile must stay small: {}", crate::brain::tokens::estimate(&p));
    }

    #[test]
    fn compact_profile_is_small_and_full_one_loads_when_a_venture_is_named() {
        let v = Ventures::bundled();
        assert!(crate::brain::tokens::estimate(&v.compact()) < 150u64, "{}", v.compact());
        assert!(v.compact().contains("InsecTech") && v.compact().contains("Aqualight"));
        assert!(!v.profile_for("hello").contains("NOT a cybersecurity"));
        assert!(v.profile_for("how is insectech doing").contains("NOT a cybersecurity"));
    }

    #[test]
    fn detect_uses_whole_words() {
        let v = Ventures::bundled();
        let keys = |t: &str| v.detect(t).iter().map(|x| x.key.clone()).collect::<Vec<_>>();
        assert_eq!(keys("what does InsecTech sell?"), vec!["insectech"]);
        assert_eq!(keys("our BSF larvae yield"), vec!["insectech"]);
        assert_eq!(keys("saltwater battery pilot status"), vec!["aqualight"]);
        assert_eq!(keys("student consultancy leads"), vec!["student"]);
        assert_eq!(keys("update mrarealestatebd.com"), vec!["mra"]);
        assert!(keys("premrafoo and amra").is_empty(), "no matches inside other words");
        assert_eq!(keys("compare mra and insectech").len(), 2);
    }

    #[test]
    fn mra_notes_stay_out_of_other_ventures() {
        let v = Ventures::bundled();
        assert!(v.is_other_than_mra("how are insectech sales"));
        assert!(!v.is_other_than_mra("compare mra and insectech"));
        assert!(!v.is_other_than_mra("what is the stamp duty in Gulshan"), "no venture named: keep the old behaviour");
        assert!(!v.is_other_than_mra("mra tax"));
    }

    #[test]
    fn find_by_key_name_or_alias() {
        let v = Ventures::bundled();
        assert_eq!(v.find("InsecTech").unwrap().key, "insectech");
        assert_eq!(v.find("bsf").unwrap().key, "insectech");
        assert_eq!(v.find("Aqualight").unwrap().key, "aqualight");
        assert!(v.find("nope").is_none());
    }
}
