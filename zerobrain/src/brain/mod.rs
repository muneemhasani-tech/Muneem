//! Memory tiers, per-call context budgets and the token ledger.
//!
//! Tiers (all plain files under DATA_DIR, deterministic, no LLM needed to maintain them):
//!   persistent context  – `## Persistent Context` in AGENT_MEMORY.md (owner-curated, shared with Claude)
//!   semantic            – `memory/semantic/*.md` durable facts, written only by the owner (/remember or an owner turn)
//!   episodic            – `memory/episodic/YYYY/MM/DD.jsonl` append-only event log
//!   summaries           – `memory/summaries/{daily,weekly}`: counts + important events, built by compaction
//!   archive             – `memory/archive/*.jsonl`: raw days after compaction, never loaded into a prompt
//! Ledger: `ledger/tokens/YYYY-MM-DD.jsonl`, one line per model call / headless run.
//!
//! Nothing attacker-controlled is stored verbatim: forwarded/untrusted messages are logged by size only.

pub mod calllog;
pub mod context;
pub mod embed;
pub mod figures;
pub mod reference;
pub mod store;
pub mod tokens;
pub mod mirror;
pub mod shared;
pub mod ventures;
