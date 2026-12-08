//! Capability broker: every Fast Brain tool call passes through here before it runs.
//!
//! Tiers: `Auto` runs, `Approve` is parked until the owner replies `/approve CAP-n`, `Forbidden` never runs.
//! Unknown capabilities are denied (default-deny), so a newly added tool is unusable until it is given a tier.
//! Content that did not come from the owner (forwarded messages, Claude-authored free text) is `Untrusted`
//! and may only use capabilities explicitly marked `untrusted_ok`.
//! An approval is bound to the exact call that was shown: the stored (tool, canonical args) is what runs,
//! it is never re-derived, so what the owner approved is what executes.

use crate::dispatch::escape_invisible;
use serde_json::Value;
use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tier {
    Auto,
    Approve,
    Forbidden,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Origin {
    Owner,
    Untrusted,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Verdict {
    Allow,
    Deny(String),
    NeedsApproval { id: String, summary: String },
}

#[derive(Clone, Copy)]
struct Rule {
    tier: Tier,
    untrusted_ok: bool,
}

struct Pending {
    tool: String,
    args: Value,
    summary: String,
    at: Instant,
}

pub const MAX_PENDING: usize = 10;
pub const APPROVAL_TTL: Duration = Duration::from_secs(15 * 60);
/// Everything the owner approves must fit in the prompt; bigger calls are refused rather than truncated.
pub const SUMMARY_CHARS: usize = 1800;

pub struct Broker {
    rules: HashMap<String, Rule>,
    pending: Mutex<(u64, HashMap<String, Pending>)>,
    ttl: Duration,
}

impl Broker {
    pub fn empty() -> Broker {
        Broker { rules: HashMap::new(), pending: Mutex::new((0, HashMap::new())), ttl: APPROVAL_TTL }
    }

    /// Policy for the tools that exist today, plus reserved names so future email/browser/computer tools
    /// are gated from the day they are added.
    pub fn standard() -> Broker {
        let mut b = Broker::empty();
        for (name, tier, untrusted_ok) in [
            ("system_status", Tier::Auto, true),
            ("read_file", Tier::Auto, false),
            ("shell", Tier::Auto, false), // already an argv allowlist inside the tool
            ("schedule_job", Tier::Auto, false),
            // browser_read / email_read return attacker-controlled text; the agent taints the turn after they run
            // reserved or not-yet-installed tools
            ("email_draft", Tier::Auto, true),
            ("memory_write", Tier::Auto, false), // persisted text is later trusted in prompts: owner turns only
            ("browser_read", Tier::Auto, false),
            ("email_read", Tier::Auto, false),
            ("agent_status_read", Tier::Auto, false),
            ("email_send", Tier::Approve, false),
            ("browser_act", Tier::Approve, false),
            ("computer_run", Tier::Approve, false),
            ("computer_purchase", Tier::Forbidden, false),
        ] {
            b = b.rule(name, tier, untrusted_ok);
        }
        b
    }

    pub fn rule(mut self, name: &str, tier: Tier, untrusted_ok: bool) -> Broker {
        self.rules.insert(name.to_string(), Rule { tier, untrusted_ok });
        self
    }

    pub fn has_rule(&self, name: &str) -> bool {
        self.rules.contains_key(name)
    }

    pub fn with_ttl(mut self, ttl: Duration) -> Broker {
        self.ttl = ttl;
        self
    }

    fn expire(&self, map: &mut HashMap<String, Pending>) {
        let ttl = self.ttl;
        map.retain(|_, p| p.at.elapsed() < ttl);
    }

    pub fn check(&self, tool: &str, args: &Value, origin: Origin) -> Verdict {
        let Some(rule) = self.rules.get(tool) else {
            return Verdict::Deny(format!("'{tool}' has no policy (default-deny)"));
        };
        if rule.tier == Tier::Forbidden {
            return Verdict::Deny(format!("'{tool}' is forbidden by policy"));
        }
        if origin == Origin::Untrusted && !rule.untrusted_ok {
            return Verdict::Deny(format!("'{tool}' cannot be used from untrusted content"));
        }
        if rule.tier == Tier::Auto {
            return Verdict::Allow;
        }
        let shown = escape_invisible(&args.to_string());
        if shown.chars().count() > SUMMARY_CHARS {
            return Verdict::Deny(format!("'{tool}' call is too large for you to review in full ({} chars, max {SUMMARY_CHARS}); shorten it", shown.chars().count()));
        }
        let mut g = self.pending.lock().unwrap();
        self.expire(&mut g.1);
        if g.1.len() >= MAX_PENDING {
            return Verdict::Deny("too many calls awaiting approval; /deny or wait for them to expire".into());
        }
        g.0 += 1;
        let id = format!("CAP-{}", g.0);
        let summary = format!("{tool} {shown}");
        g.1.insert(id.clone(), Pending { tool: tool.to_string(), args: args.clone(), summary: summary.clone(), at: Instant::now() });
        Verdict::NeedsApproval { id, summary }
    }

    /// Take the exact call the owner approved. One-shot: a second /approve finds nothing.
    pub fn take(&self, id: &str) -> Result<(String, Value), String> {
        let mut g = self.pending.lock().unwrap();
        self.expire(&mut g.1);
        g.1.remove(id).map(|p| (p.tool, p.args)).ok_or_else(|| format!("{id} is not awaiting approval (it may have expired)"))
    }

    pub fn deny(&self, id: &str) -> bool {
        self.pending.lock().unwrap().1.remove(id).is_some()
    }

    pub fn summary(&self, id: &str) -> Option<String> {
        self.pending.lock().unwrap().1.get(id).map(|p| p.summary.clone())
    }

    pub fn pending_count(&self) -> usize {
        self.pending.lock().unwrap().1.len()
    }
}

pub fn is_cap_id(id: &str) -> bool {
    id.starts_with("CAP-")
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn unknown_tool_is_denied() {
        assert!(matches!(Broker::standard().check("rm_rf", &json!({}), Origin::Owner), Verdict::Deny(_)));
    }

    #[test]
    fn tiers_for_owner() {
        let b = Broker::standard();
        assert_eq!(b.check("shell", &json!({}), Origin::Owner), Verdict::Allow);
        assert!(matches!(b.check("email_send", &json!({"to":"a"}), Origin::Owner), Verdict::NeedsApproval { .. }));
        assert!(matches!(b.check("computer_purchase", &json!({}), Origin::Owner), Verdict::Deny(_)));
    }

    #[test]
    fn untrusted_only_gets_marked_capabilities() {
        let b = Broker::standard();
        assert_eq!(b.check("system_status", &json!({}), Origin::Untrusted), Verdict::Allow);
        for t in ["shell", "read_file", "schedule_job", "email_send", "browser_act"] {
            assert!(matches!(b.check(t, &json!({}), Origin::Untrusted), Verdict::Deny(_)), "{t}");
        }
        assert_eq!(b.pending_count(), 0, "denied calls must not be parked");
    }

    #[test]
    fn approval_runs_the_exact_stored_call_once() {
        let b = Broker::standard();
        let Verdict::NeedsApproval { id, .. } = b.check("email_send", &json!({"to":"sam","body":"hi"}), Origin::Owner) else { panic!() };
        let (tool, args) = b.take(&id).unwrap();
        assert_eq!((tool.as_str(), args), ("email_send", json!({"to":"sam","body":"hi"})));
        assert!(b.take(&id).is_err());
    }

    #[test]
    fn deny_and_expiry_remove_the_call() {
        let b = Broker::standard().with_ttl(Duration::from_millis(0));
        let Verdict::NeedsApproval { id, .. } = b.check("computer_run", &json!({"cmd":"x"}), Origin::Owner) else { panic!() };
        assert!(b.take(&id).is_err(), "expired");
        let b = Broker::standard();
        let Verdict::NeedsApproval { id, .. } = b.check("computer_run", &json!({}), Origin::Owner) else { panic!() };
        assert!(b.deny(&id) && !b.deny(&id));
    }

    #[test]
    fn pending_queue_is_capped() {
        let b = Broker::standard();
        for i in 0..MAX_PENDING {
            assert!(matches!(b.check("computer_run", &json!({"i":i}), Origin::Owner), Verdict::NeedsApproval { .. }));
        }
        assert!(matches!(b.check("computer_run", &json!({}), Origin::Owner), Verdict::Deny(_)));
    }

    #[test]
    fn calls_too_big_to_review_in_full_are_refused_not_truncated() {
        let b = Broker::standard();
        let big = json!({"body": "x".repeat(SUMMARY_CHARS + 1)});
        assert!(matches!(b.check("email_send", &big, Origin::Owner), Verdict::Deny(_)));
        assert_eq!(b.pending_count(), 0);
    }

    #[test]
    fn summary_hides_invisible_direction_tricks() {
        let b = Broker::standard();
        let Verdict::NeedsApproval { summary, .. } = b.check("email_send", &json!({"b":"a\u{202E}b"}), Origin::Owner) else { panic!() };
        assert!(!summary.contains('\u{202E}'));
    }
}
