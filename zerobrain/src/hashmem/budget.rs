//! Token budgeter: fit matched blocks under a cap (600 quick / 1500 deep).
//! Units are single blocks, or all parts of one split paragraph (kept or dropped together).
//! Eviction order: (1) pending before approved, (2) fewer hits first, (3) earlier manifest position first.
//! The cap is checked on the exact text that would be loaded (units joined in manifest order).

use super::manifest::{Entry, Status};
use super::tokens::TokenCount;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Depth {
    Quick,
    Deep,
}

impl Depth {
    pub fn cap(self) -> usize {
        match self {
            Depth::Quick => 600,
            Depth::Deep => 1500,
        }
    }
}

#[derive(Clone, Debug)]
pub struct Cand {
    pub entry: Entry,
    pub text: String,
}

#[derive(Debug)]
pub struct Selection {
    /// Kept blocks in manifest order (split parts in part order), ready to join.
    pub kept: Vec<Cand>,
    /// Evicted hashes, in the order they were evicted.
    pub evicted: Vec<String>,
    pub tokens: usize,
}

pub const JOIN: &str = "\n";

struct Unit {
    cands: Vec<Cand>,
    status: Status,
    hits: u32,
    seq: u64,
}

fn unit_key(u: &Unit) -> (Status, u32, u64) {
    // Status::Pending < Status::Approved, so pending sorts (and is evicted) first.
    (u.status, u.hits, u.seq)
}

fn joined(units: &[&Unit]) -> String {
    let mut v: Vec<&Unit> = units.to_vec();
    v.sort_by_key(|u| u.seq);
    v.iter().flat_map(|u| u.cands.iter().map(|c| c.text.as_str())).collect::<Vec<_>>().join(JOIN)
}

pub fn select(cands: Vec<Cand>, cap: usize, tc: &dyn TokenCount) -> Selection {
    // group split parts into one unit
    let mut units: Vec<Unit> = Vec::new();
    for c in cands {
        if let Some(g) = c.entry.group.clone() {
            if let Some(u) = units.iter_mut().find(|u| u.cands[0].entry.group.as_deref() == Some(&g)) {
                u.status = u.status.min(c.entry.status);
                u.hits = u.hits.min(c.entry.hits);
                u.seq = u.seq.min(c.entry.seq);
                u.cands.push(c);
                continue;
            }
        }
        units.push(Unit { status: c.entry.status, hits: c.entry.hits, seq: c.entry.seq, cands: vec![c] });
    }
    for u in &mut units {
        u.cands.sort_by_key(|c| (c.entry.split_part.as_deref().and_then(super::manifest::parse_split).map(|p| p.0).unwrap_or(0), c.entry.seq));
    }
    let mut order: Vec<usize> = (0..units.len()).collect();
    order.sort_by_key(|&i| unit_key(&units[i]));
    let mut alive = vec![true; units.len()];
    let mut evicted = Vec::new();
    let mut next = 0usize;
    loop {
        let live: Vec<&Unit> = units.iter().zip(&alive).filter(|(_, a)| **a).map(|(u, _)| u).collect();
        let text = joined(&live);
        let n = if text.is_empty() { 0 } else { tc.count(&text) };
        if n <= cap || next >= order.len() {
            let mut kept_units: Vec<&Unit> = live;
            kept_units.sort_by_key(|u| u.seq);
            let kept = kept_units.iter().flat_map(|u| u.cands.iter().cloned()).collect();
            return Selection { kept, evicted, tokens: n };
        }
        let i = order[next];
        next += 1;
        alive[i] = false;
        evicted.extend(units[i].cands.iter().map(|c| c.entry.hash.clone()));
    }
}
