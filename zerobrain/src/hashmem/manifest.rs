//! `manifest.json`: the index of hash-named blocks. Every write takes an exclusive lock on
//! `manifest.json.lock`, writes a temp file in the same directory, fsyncs it and renames it over the
//! manifest, so readers never see a half-written file and parallel writers never lose an entry.

use anyhow::{anyhow, bail, Context, Result};
use fs2::FileExt;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::io::Write;
use std::path::{Path, PathBuf};

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
#[serde(rename_all = "lowercase")]
pub enum Status {
    Pending,
    Approved,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub hash: String,
    pub venture: String,
    #[serde(rename = "type")]
    pub kind: String,
    pub tags: Vec<String>,
    pub tokens: usize,
    pub hits: u32,
    pub status: Status,
    /// "n|N" for parts of one hard-split paragraph.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub split_part: Option<String>,
    /// Shared by all parts of one split paragraph (hash of the whole paragraph).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub group: Option<String>,
    /// Insertion order (1-based, never reused).
    pub seq: u64,
    pub heading: String,
    pub created: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_hit: Option<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub archived: bool,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct Manifest {
    pub version: u32,
    pub entries: Vec<Entry>,
}

impl Default for Manifest {
    fn default() -> Self {
        Manifest { version: 1, entries: Vec::new() }
    }
}

pub fn sha256_hex(text: &str) -> String {
    let d = Sha256::digest(text.as_bytes());
    d.iter().map(|b| format!("{b:02x}")).collect()
}

pub fn hash12(text: &str) -> String {
    sha256_hex(text)[..12].to_string()
}

pub fn parse_split(s: &str) -> Option<(usize, usize)> {
    let (a, b) = s.split_once('|')?;
    let (n, t): (usize, usize) = (a.trim().parse().ok()?, b.trim().parse().ok()?);
    (n >= 1 && n <= t).then_some((n, t))
}

pub fn block_path(blocks_dir: &Path, e: &Entry) -> PathBuf {
    if e.archived {
        blocks_dir.join("archived").join(format!("{}.md", e.hash))
    } else {
        blocks_dir.join(format!("{}.md", e.hash))
    }
}

impl Manifest {
    pub fn load(path: &Path) -> Result<Manifest> {
        match std::fs::read_to_string(path) {
            Ok(t) => serde_json::from_str(&t).with_context(|| format!("{} is not a valid manifest", path.display())),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Manifest::default()),
            Err(e) => Err(e.into()),
        }
    }

    pub fn next_seq(&self) -> u64 {
        self.entries.iter().map(|e| e.seq).max().unwrap_or(0) + 1
    }

    /// Schema and integrity checks. With `blocks_dir`, also checks every block file exists and its
    /// SHA-256 starts with its hash.
    pub fn validate(&self, blocks_dir: Option<&Path>) -> Result<()> {
        if self.version != 1 {
            bail!("unknown manifest version {}", self.version);
        }
        let mut hashes = BTreeSet::new();
        let mut seqs = BTreeSet::new();
        let mut groups: BTreeMap<String, Vec<(usize, usize)>> = BTreeMap::new();
        for e in &self.entries {
            if e.hash.len() != 12 || !e.hash.chars().all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase()) {
                bail!("bad hash '{}'", e.hash);
            }
            if !hashes.insert(e.hash.clone()) {
                bail!("duplicate hash {}", e.hash);
            }
            if !seqs.insert(e.seq) || e.seq == 0 {
                bail!("bad or duplicate seq {} ({})", e.seq, e.hash);
            }
            if e.tokens == 0 {
                bail!("{} has 0 tokens", e.hash);
            }
            match (&e.split_part, &e.group) {
                (Some(s), Some(g)) => groups.entry(g.clone()).or_default().push(parse_split(s).ok_or_else(|| anyhow!("bad split_part '{s}' on {}", e.hash))?),
                (None, None) => {}
                _ => bail!("{}: split_part and group must come together", e.hash),
            }
            if let Some(dir) = blocks_dir {
                let p = block_path(dir, e);
                let text = std::fs::read_to_string(&p).with_context(|| format!("block file {} missing", p.display()))?;
                if !sha256_hex(&text).starts_with(&e.hash) {
                    bail!("block {} content does not match its hash", e.hash);
                }
            }
        }
        for (g, mut parts) in groups {
            parts.sort();
            let n = parts[0].1;
            if parts.len() != n || parts.iter().enumerate().any(|(i, (k, t))| *k != i + 1 || *t != n) {
                bail!("split group {g} is not a complete 1..={n} sequence");
            }
        }
        Ok(())
    }
}

fn lock_path(path: &Path) -> PathBuf {
    let mut s = path.as_os_str().to_owned();
    s.push(".lock");
    PathBuf::from(s)
}

/// Read-modify-write under the exclusive lock, then atomic replace. `f` sees the current manifest.
pub fn update<T>(path: &Path, f: impl FnOnce(&mut Manifest) -> Result<T>) -> Result<T> {
    let dir = path.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(Path::new("."));
    std::fs::create_dir_all(dir)?;
    let lock = std::fs::OpenOptions::new().create(true).truncate(false).write(true).open(lock_path(path))?;
    lock.lock_exclusive().context("locking manifest")?;
    let r = (|| {
        let mut m = Manifest::load(path)?;
        let out = f(&mut m)?;
        m.validate(None)?;
        let tmp = dir.join(format!(".manifest.{}.{:?}.tmp", std::process::id(), std::thread::current().id()).replace(['(', ')'], ""));
        {
            let mut fh = std::fs::File::create(&tmp)?;
            fh.write_all(serde_json::to_string_pretty(&m)?.as_bytes())?;
            fh.write_all(b"\n")?;
            fh.sync_all()?;
        }
        std::fs::rename(&tmp, path)?;
        Ok(out)
    })();
    let _ = fs2::FileExt::unlock(&lock);
    r
}

/// Archive, never delete: blocks with fewer than 3 hits and no hit (or creation) in the last
/// `days` days move to `blocks/archived/` and are flagged `archived`. Returns the hashes moved.
pub fn archive_stale(path: &Path, blocks_dir: &Path, today: chrono::NaiveDate, days: i64) -> Result<Vec<String>> {
    update(path, |m| {
        let mut moved = Vec::new();
        std::fs::create_dir_all(blocks_dir.join("archived"))?;
        for e in m.entries.iter_mut().filter(|e| !e.archived && e.hits < 3) {
            let last = e.last_hit.as_deref().unwrap_or(&e.created);
            let Ok(d) = chrono::NaiveDate::parse_from_str(&last[..last.len().min(10)], "%Y-%m-%d") else { continue };
            if (today - d).num_days() < days {
                continue;
            }
            let from = block_path(blocks_dir, e);
            e.archived = true;
            let to = block_path(blocks_dir, e);
            if from.exists() {
                std::fs::rename(&from, &to)?;
            }
            moved.push(e.hash.clone());
        }
        Ok(moved)
    })
}
