//! Hash memory: `AGENT_MEMORY.md` chunked into hash-named blocks with a locked manifest index, a
//! token budgeter and a context loader. See docs/DUAL_ENGINE.md.

pub mod budget;
pub mod chunker;
pub mod manifest;
pub mod tokens;

use anyhow::{bail, Context, Result};
use budget::{Cand, Depth, Selection};
use manifest::{hash12, Entry, Manifest, Status};
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use tokens::TokenCount;

pub const MAX_BLOCK_TOKENS: usize = 150;

pub struct Paths {
    pub dir: PathBuf,
    pub blocks: PathBuf,
    pub manifest: PathBuf,
}

impl Paths {
    pub fn new(memory_dir: &Path) -> Paths {
        Paths { dir: memory_dir.to_path_buf(), blocks: memory_dir.join("blocks"), manifest: memory_dir.join("manifest.json") }
    }
}

fn venture_of(text: &str) -> &'static str {
    let l = text.to_lowercase();
    for (k, v) in [("insectech", "InsecTech"), ("aqualight", "Aqualight"), ("mrarealestate", "MRA"), ("mra", "MRA")] {
        if l.contains(k) {
            return v;
        }
    }
    "general"
}

fn is_task_block(text: &str) -> bool {
    text.trim_start().starts_with("### [TASK-")
}

/// A real task block is `task`; the queue section itself (format example, rules) is `protocol`.
fn kind_of(heading: &str, text: &str) -> &'static str {
    if is_task_block(text) {
        "task"
    } else if heading.to_lowercase().contains("persistent context") {
        "fact"
    } else {
        "protocol"
    }
}

const TAG_STOP: &[&str] = &["create", "make", "file", "files", "saying", "with", "from", "that", "this", "into", "then", "please", "write", "update", "containing", "should", "about", "what"];

fn field<'a>(text: &'a str, name: &str) -> Option<&'a str> {
    text.lines().find_map(|l| l.trim_start().strip_prefix(&format!("- **{name}:**")).map(str::trim))
}

/// Task blocks: `task`, its status, the workspace folder name and up to 3 directive keywords.
/// Other blocks: heading words of 4+ letters. Plus the venture.
fn tags_of(heading: &str, text: &str, venture: &str) -> Vec<String> {
    let mut t: BTreeSet<String> = BTreeSet::new();
    if is_task_block(text) {
        t.insert("task".into());
        if let Some(s) = heading.split("Status:").nth(1).and_then(|s| s.split('|').next()) {
            t.insert(s.trim().to_lowercase());
        }
        if let Some(ws) = field(text, "Workspace") {
            if let Some(last) = ws.trim_matches('`').trim_end_matches('/').rsplit('/').next().filter(|s| !s.is_empty()) {
                t.insert(last.to_lowercase());
            }
        }
        if let Some(d) = field(text, "Directive") {
            for w in d.to_lowercase().split(|c: char| !c.is_alphanumeric()).filter(|w| w.len() >= 4 && !TAG_STOP.contains(w) && w.chars().any(|c| c.is_alphabetic())).take(3) {
                t.insert(w.to_string());
            }
        }
    } else {
        t.extend(heading.to_lowercase().split(|c: char| !c.is_alphanumeric()).filter(|w| w.len() >= 4).map(String::from));
    }
    if venture != "general" {
        t.insert(venture.to_lowercase());
    }
    t.into_iter().collect()
}

/// Proposed blocks for a memory file: (entry, text). Existing entries with the same hash keep their
/// hits, status, seq and dates; new ones get the next seq numbers in document order.
pub fn propose(md: &str, existing: &Manifest, tc: &dyn TokenCount, today: &str) -> Result<Vec<(Entry, String)>> {
    let chunks = chunker::chunk(md, tc, MAX_BLOCK_TOKENS);
    let mut seq = existing.next_seq();
    let mut out: Vec<(Entry, String)> = Vec::new();
    let mut seen = BTreeSet::new();
    // group id = hash of the concatenated parts of that split paragraph
    let mut group_hash: std::collections::BTreeMap<usize, String> = std::collections::BTreeMap::new();
    for c in &chunks {
        if let Some(g) = c.group {
            group_hash.entry(g).or_default().push_str(&c.text);
        }
    }
    let group_hash: std::collections::BTreeMap<usize, String> = group_hash.into_iter().map(|(g, t)| (g, hash12(&t))).collect();
    for c in chunks {
        let hash = hash12(&c.text);
        if !seen.insert(hash.clone()) {
            continue; // identical text already proposed: one block serves both places
        }
        let tokens = tc.count(&c.text);
        if tokens > MAX_BLOCK_TOKENS {
            bail!("chunker produced a {tokens}-token block ({hash}); this is a chunker bug");
        }
        let entry = match existing.entries.iter().find(|e| e.hash == hash) {
            Some(e) => Entry { tokens, ..e.clone() },
            None => {
                let venture = venture_of(&c.text).to_string();
                let e = Entry {
                    hash,
                    kind: kind_of(&c.heading, &c.text).to_string(),
                    tags: tags_of(&c.heading, &c.text, &venture),
                    venture,
                    tokens,
                    hits: 0,
                    status: Status::Approved, // the owner's own memory file
                    split_part: c.split_part.map(|(n, t)| format!("{n}|{t}")),
                    group: c.group.map(|g| group_hash[&g].clone()),
                    seq,
                    heading: c.heading.clone(),
                    created: today.to_string(),
                    last_hit: None,
                    archived: false,
                };
                seq += 1;
                e
            }
        };
        out.push((entry, c.text));
    }
    Ok(out)
}

/// Write the proposal: block files first (content-addressed, so rewriting is harmless), then the
/// manifest. Entries no longer in the memory file are kept (archive-not-delete).
pub fn commit(paths: &Paths, proposal: &[(Entry, String)]) -> Result<Manifest> {
    std::fs::create_dir_all(&paths.blocks)?;
    for (e, text) in proposal {
        let p = paths.blocks.join(format!("{}.md", e.hash));
        if !p.exists() {
            let tmp = paths.blocks.join(format!(".{}.tmp", e.hash));
            std::fs::write(&tmp, text)?;
            std::fs::rename(&tmp, &p)?;
        }
    }
    manifest::update(&paths.manifest, |m| {
        for (e, _) in proposal {
            match m.entries.iter_mut().find(|x| x.hash == e.hash) {
                Some(x) => x.tokens = e.tokens,
                None => {
                    let mut e = e.clone();
                    e.seq = m.next_seq();
                    m.entries.push(e);
                }
            }
        }
        Ok(m.clone())
    })
}

fn words(s: &str) -> BTreeSet<String> {
    s.to_lowercase().split(|c: char| !c.is_alphanumeric()).filter(|w| w.len() >= 3).map(String::from).collect()
}

pub struct Loaded {
    pub text: String,
    pub selection: Selection,
}

/// Blocks matching `query` (shared words with the block text or its tags), fitted to the depth's cap.
/// Split paragraphs come back whole and in part order. Hits are counted for every kept block.
pub fn load_context(paths: &Paths, query: &str, depth: Depth, tc: &dyn TokenCount, today: &str) -> Result<Loaded> {
    let m = Manifest::load(&paths.manifest)?;
    let q = words(query);
    let mut matched_groups: BTreeSet<String> = BTreeSet::new();
    let mut cands: Vec<Cand> = Vec::new();
    let texts: Vec<(Entry, String)> = m
        .entries
        .iter()
        .filter(|e| !e.archived)
        .filter_map(|e| std::fs::read_to_string(manifest::block_path(&paths.blocks, e)).ok().map(|t| (e.clone(), t)))
        .collect();
    for (e, t) in &texts {
        let w: BTreeSet<String> = words(t).union(&e.tags.iter().cloned().collect()).cloned().collect();
        if !q.is_disjoint(&w) {
            if let Some(g) = &e.group {
                matched_groups.insert(g.clone());
            } else {
                cands.push(Cand { entry: e.clone(), text: t.clone() });
            }
        }
    }
    // a matched part pulls in its whole paragraph
    for (e, t) in &texts {
        if e.group.as_ref().is_some_and(|g| matched_groups.contains(g)) {
            cands.push(Cand { entry: e.clone(), text: t.clone() });
        }
    }
    let selection = budget::select(cands, depth.cap(), tc);
    let text = selection.kept.iter().map(|c| c.text.as_str()).collect::<Vec<_>>().join(budget::JOIN);
    let kept: BTreeSet<String> = selection.kept.iter().map(|c| c.entry.hash.clone()).collect();
    if !kept.is_empty() {
        manifest::update(&paths.manifest, |m| {
            for e in m.entries.iter_mut().filter(|e| kept.contains(&e.hash)) {
                e.hits += 1;
                e.last_hit = Some(today.to_string());
            }
            Ok(())
        })
        .context("counting hits")?;
    }
    Ok(Loaded { text, selection })
}
