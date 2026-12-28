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
use std::path::PathBuf;
use std::sync::Mutex;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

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
    /// Where parked calls are kept so a restart neither loses them nor reuses their ids (`with_store`).
    store: Option<PathBuf>,
}

fn unix_now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

impl Broker {
    pub fn empty() -> Broker {
        Broker { rules: HashMap::new(), pending: Mutex::new((0, HashMap::new())), ttl: APPROVAL_TTL, store: None }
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
            ("memory_recall", Tier::Auto, false), // read-only, but private memory: owner turns only
            ("browser_read", Tier::Auto, false),
            ("browser_open", Tier::Auto, false), // ZeroBrain's own browser: open/look only; taints the turn
            ("notebook_ask", Tier::Auto, false), // his NotebookLM: read-only, owner turns only
            ("email_read", Tier::Auto, false),
            ("agent_status_read", Tier::Auto, false),
            ("cli_help", Tier::Auto, false), // instructions of the installed CLI-Anything programs: owner turns only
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

    /// Keep parked calls in `path` (approvals.json in the data dir). Calls that waited past the TTL while the
    /// laptop was off are dropped on load; the id counter carries on, so an old `/approve CAP-3` can never
    /// approve a different, newer call that happens to get the same number.
    pub fn with_store(self, path: PathBuf) -> Broker {
        let mut b = self;
        if let Ok(raw) = std::fs::read_to_string(&path) {
            if let Ok(v) = serde_json::from_str::<Value>(&raw) {
                let now = unix_now();
                let mut g = b.pending.lock().unwrap();
                g.0 = v["next"].as_u64().unwrap_or(0);
                for (id, p) in v["items"].as_object().cloned().unwrap_or_default() {
                    let age = Duration::from_secs(now.saturating_sub(p["at"].as_u64().unwrap_or(0)));
                    let (Some(tool), Some(summary)) = (p["tool"].as_str(), p["summary"].as_str()) else { continue };
                    if age >= b.ttl || !is_cap_id(&id) || !b.rules.contains_key(tool) {
                        continue;
                    }
                    let Some(at) = Instant::now().checked_sub(age) else { continue };
                    g.1.insert(id, Pending { tool: tool.to_string(), args: p["args"].clone(), summary: summary.to_string(), at });
                }
            }
        }
        b.store = Some(path);
        b.save();
        b
    }

    /// Best effort: a failed write only means a restart forgets the parked calls (the old behaviour).
    fn save(&self) {
        let Some(path) = &self.store else { return };
        let g = self.pending.lock().unwrap();
        let now = unix_now();
        let items: serde_json::Map<String, Value> = g
            .1
            .iter()
            .map(|(id, p)| (id.clone(), serde_json::json!({"tool": p.tool, "args": p.args, "summary": p.summary, "at": now.saturating_sub(p.at.elapsed().as_secs())})))
            .collect();
        let body = serde_json::json!({"next": g.0, "items": items}).to_string();
        drop(g);
        let tmp = path.with_extension("json.tmp");
        if std::fs::write(&tmp, body).and_then(|_| std::fs::rename(&tmp, path)).is_err() {
            eprintln!("could not save pending approvals to {}", path.display());
        }
    }

    fn expire(&self, map: &mut HashMap<String, Pending>) {
        let ttl = self.ttl;
        map.retain(|_, p| p.at.elapsed() < ttl);
    }

    /// Would `check` allow this call straight away? Changes nothing (no approval is queued).
    pub fn peek(&self, tool: &str, args: &Value, origin: Origin) -> Verdict {
        match self.rules.get(tool) {
            Some(r) if r.tier == Tier::Auto && (origin != Origin::Untrusted || r.untrusted_ok) && !(tool == "schedule_job" && args["op"].as_str() == Some("watch")) => Verdict::Allow,
            _ => Verdict::Deny(format!("'{tool}' is not allowed straight away")),
        }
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
        // plan approval: a new recurring web watch runs on its own for weeks, so the owner sees the plan and approves it first
        let watch_plan = tool == "schedule_job" && args["op"].as_str() == Some("watch");
        if rule.tier == Tier::Auto && !watch_plan {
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
        let summary = if watch_plan {
            escape_invisible(&format!(
                "plan: check {} {} and message you only when its text changes ({}{}). Exact call: {tool} {shown}",
                args["url"].as_str().unwrap_or("?"),
                args["schedule"].as_str().unwrap_or("every 1h"),
                args["message"].as_str().unwrap_or("page watch"),
                if args["ignore_numbers"].as_bool() == Some(true) { "; counters and clocks ignored" } else { "" }
            ))
        } else {
            format!("{tool} {shown}")
        };
        g.1.insert(id.clone(), Pending { tool: tool.to_string(), args: args.clone(), summary: summary.clone(), at: Instant::now() });
        drop(g);
        self.save();
        Verdict::NeedsApproval { id, summary }
    }

    /// Take the exact call the owner approved. One-shot: a second /approve finds nothing.
    pub fn take(&self, id: &str) -> Result<(String, Value), String> {
        let mut g = self.pending.lock().unwrap();
        self.expire(&mut g.1);
        let r = g.1.remove(id).map(|p| (p.tool, p.args)).ok_or_else(|| format!("{id} is not awaiting approval (it may have expired)"));
        drop(g);
        self.save();
        r
    }

    pub fn deny(&self, id: &str) -> bool {
        let had = self.pending.lock().unwrap().1.remove(id).is_some();
        self.save();
        had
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
    fn parked_calls_survive_a_restart_and_ids_are_never_reused() {
        let dir = std::env::temp_dir().join(format!("zb-broker-{}-{}", std::process::id(), unix_now()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("approvals.json");
        let b = Broker::standard().with_store(path.clone());
        let Verdict::NeedsApproval { id: first, .. } = b.check("email_send", &json!({"to":"sam"}), Origin::Owner) else { panic!() };
        let Verdict::NeedsApproval { id: second, .. } = b.check("computer_run", &json!({"cmd":"x"}), Origin::Owner) else { panic!() };
        assert!(b.deny(&second));
        drop(b);
        // "restart"
        let b = Broker::standard().with_store(path.clone());
        assert_eq!(b.pending_count(), 1);
        assert_eq!(b.take(&first).unwrap(), ("email_send".to_string(), json!({"to":"sam"})));
        let Verdict::NeedsApproval { id: third, .. } = b.check("email_send", &json!({}), Origin::Owner) else { panic!() };
        assert!(third != first && third != second, "ids keep counting after a restart");
        drop(b);
        let b = Broker::standard().with_store(path.clone());
        assert!(b.take(&first).is_err(), "taken calls stay taken");
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn expired_or_unknown_calls_are_dropped_on_load() {
        let dir = std::env::temp_dir().join(format!("zb-broker2-{}-{}", std::process::id(), unix_now()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("approvals.json");
        let old = unix_now() - APPROVAL_TTL.as_secs() - 5;
        std::fs::write(
            &path,
            json!({"next": 7, "items": {
                "CAP-5": {"tool":"email_send","args":{},"summary":"s","at": old},
                "CAP-6": {"tool":"rm_everything","args":{},"summary":"s","at": unix_now()},
                "CAP-7": {"tool":"email_send","args":{"a":1},"summary":"s","at": unix_now()}
            }})
            .to_string(),
        )
        .unwrap();
        let b = Broker::standard().with_store(path);
        assert_eq!(b.pending_count(), 1);
        assert!(b.summary("CAP-7").is_some());
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn summary_hides_invisible_direction_tricks() {
        let b = Broker::standard();
        let Verdict::NeedsApproval { summary, .. } = b.check("email_send", &json!({"b":"a\u{202E}b"}), Origin::Owner) else { panic!() };
        assert!(!summary.contains('\u{202E}'));
    }
}
