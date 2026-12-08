//! Findings and lessons per skill. Every run starts by reading the latest lessons and ends by writing one finding
//! (with a number) and one lesson. The owner can add lessons and drop any lesson by number.

use crate::brain::store::clean;
use anyhow::{bail, Result};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use std::io::Write;
use std::path::PathBuf;

pub const MAX_LESSON_CHARS: usize = 300;

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct Note {
    pub n: u32,
    pub ts: i64,
    /// "finding" | "lesson" | "owner"
    pub kind: String,
    pub text: String,
    #[serde(default)]
    pub dropped: bool,
}

pub struct Lessons {
    path: PathBuf,
}

impl Lessons {
    pub fn new(skill_dir: &std::path::Path) -> Lessons {
        Lessons { path: skill_dir.join("lessons.jsonl") }
    }

    pub fn all(&self) -> Vec<Note> {
        std::fs::read_to_string(&self.path).map(|t| t.lines().filter_map(|l| serde_json::from_str(l).ok()).collect()).unwrap_or_default()
    }

    pub fn append(&self, now: DateTime<Utc>, kind: &str, text: &str) -> Result<u32> {
        let text = clean(text, MAX_LESSON_CHARS);
        if text.is_empty() {
            bail!("empty note");
        }
        let n = self.all().iter().map(|x| x.n).max().unwrap_or(0) + 1;
        let note = Note { n, ts: now.timestamp(), kind: kind.into(), text, dropped: false };
        let mut f = std::fs::OpenOptions::new().create(true).append(true).open(&self.path)?;
        f.write_all(format!("{}\n", serde_json::to_string(&note)?).as_bytes())?;
        Ok(n)
    }

    /// Undo lesson N (kept in the file, marked dropped, never shown to the skill again).
    pub fn drop_note(&self, n: u32) -> Result<bool> {
        let mut notes = self.all();
        let Some(x) = notes.iter_mut().find(|x| x.n == n && !x.dropped) else { return Ok(false) };
        x.dropped = true;
        let text: String = notes.iter().filter_map(|x| serde_json::to_string(x).ok()).map(|l| l + "\n").collect();
        let tmp = self.path.with_extension("tmp");
        std::fs::write(&tmp, text)?;
        std::fs::rename(&tmp, &self.path)?;
        Ok(true)
    }

    /// Latest lessons (owner-written and automatic), newest last, within `max_chars`.
    pub fn recent_lessons(&self, count: usize, max_chars: usize) -> Vec<Note> {
        let mut v: Vec<Note> = self.all().into_iter().filter(|x| !x.dropped && x.kind != "finding").collect();
        let skip = v.len().saturating_sub(count);
        v.drain(..skip);
        let (mut out, mut used) = (Vec::new(), 0usize);
        for x in v.into_iter().rev() {
            used += x.text.chars().count();
            if used > max_chars {
                break;
            }
            out.push(x);
        }
        out.reverse();
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn append_number_drop_and_recent() {
        let d = tempfile::tempdir().unwrap();
        let l = Lessons::new(d.path());
        let now = Utc::now();
        assert_eq!(l.append(now, "finding", "12/13 passed first try").unwrap(), 1);
        assert_eq!(l.append(now, "lesson", "em dashes slipped through").unwrap(), 2);
        assert_eq!(l.append(now, "owner", "Open with the number, not the story\u{202E}").unwrap(), 3);
        assert!(l.append(now, "owner", "   ").is_err());
        let r = l.recent_lessons(5, 1000);
        assert_eq!(r.iter().map(|x| x.n).collect::<Vec<_>>(), vec![2, 3], "findings are not injected as lessons");
        assert!(!r[1].text.contains('\u{202E}'));
        assert!(l.drop_note(2).unwrap() && !l.drop_note(2).unwrap() && !l.drop_note(99).unwrap());
        assert_eq!(l.recent_lessons(5, 1000).iter().map(|x| x.n).collect::<Vec<_>>(), vec![3]);
        assert_eq!(l.append(now, "lesson", "next").unwrap(), 4, "numbers are never reused");
        assert!(l.recent_lessons(5, 5).is_empty() || l.recent_lessons(5, 5).len() <= 1);
    }
}
