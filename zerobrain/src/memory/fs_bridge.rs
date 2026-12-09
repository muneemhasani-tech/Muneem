use super::markdown::{Document, ParseError, Task};
use super::MemoryBridge;
use anyhow::{anyhow, Context, Result};
use chrono::{Duration, Utc};
use fs2::FileExt;
use std::fs::{self, File, OpenOptions};
use std::io::Write;
use std::os::unix::fs::MetadataExt;
use std::time::SystemTime;
use std::path::{Path, PathBuf};
use std::time::{Duration as StdDuration, Instant};

const TEMPLATE: &str = include_str!("../../AGENT_MEMORY.md");

/// File-backed bridge. Mutual exclusion uses a *separate* lock file because `rename`
/// replaces the memory file's inode (an flock on it would not exclude anyone).
pub struct FsBridge {
    path: PathBuf,
    tmp: PathBuf,
    lock: PathBuf,
    archive: PathBuf,
}

impl FsBridge {
    pub fn new(path: &Path) -> Result<FsBridge> {
        let dir = path.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(Path::new("."));
        let name = path.file_name().ok_or_else(|| anyhow!("bad memory path"))?.to_string_lossy();
        let b = FsBridge {
            path: path.to_path_buf(),
            tmp: dir.join(format!(".{name}.tmp")),
            lock: dir.join(format!(".{}.lock", name.trim_end_matches(".md"))),
            archive: dir.join(format!("{}.archive.md", name.trim_end_matches(".md"))),
        };
        if !b.path.exists() {
            fs::create_dir_all(dir)?;
            fs::write(&b.path, TEMPLATE).context("creating AGENT_MEMORY.md from template")?;
        }
        Ok(b)
    }

    fn lock(&self) -> Result<File> {
        let f = OpenOptions::new().create(true).truncate(false).write(true).open(&self.lock)?;
        let start = Instant::now();
        loop {
            match f.try_lock_exclusive() {
                Ok(()) => return Ok(f),
                Err(_) if start.elapsed() < StdDuration::from_secs(5) => {
                    std::thread::sleep(StdDuration::from_millis(20))
                }
                Err(e) => return Err(anyhow!("memory lock timeout: {e}")),
            }
        }
    }

    fn write_atomic(&self, text: &str) -> Result<()> {
        // Resolve a symlinked memory file so we replace the target, not the link, and keep its mode.
        let target = fs::canonicalize(&self.path).unwrap_or_else(|_| self.path.clone());
        let perms = fs::metadata(&target).map(|m| m.permissions()).ok();
        let mut f = File::create(&self.tmp)?;
        if let Some(p) = perms {
            fs::set_permissions(&self.tmp, p)?;
        }
        f.write_all(text.as_bytes())?;
        f.sync_all()?;
        drop(f);
        fs::rename(&self.tmp, &target)?;
        Ok(())
    }

    fn stat(&self) -> Result<(u64, SystemTime, u64)> {
        let m = fs::metadata(&self.path)?;
        Ok((m.len(), m.modified()?, m.ino()))
    }
}

impl MemoryBridge for FsBridge {
    fn load(&self) -> Result<Document> {
        let text = fs::read_to_string(&self.path)?;
        // A fresh file that doesn't end in a newline is almost certainly mid-write: retry later.
        // (A stale one is just an editor that omits the final newline: accept it.)
        if !text.ends_with('\n') && self.stat()?.1.elapsed().map_or(true, |e| e < StdDuration::from_secs(1)) {
            return Err(ParseError::Incomplete("memory file may be mid-write".into()).into());
        }
        Ok(Document::parse(&text)?)
    }

    /// Read-modify-write under the lock file, with torn-read defences against writers that
    /// ignore the lock (Claude Code's Edit/Write truncates and rewrites in place):
    ///  * the file must be stable across the read (len/mtime/inode) and end with a newline;
    ///  * a fresh file containing half-written-looking blocks is re-read after a short pause;
    ///  * just before the rename the file is re-stat'ed (compare-and-swap); if anything changed,
    ///    the closure is re-run on the new content instead of overwriting it.
    fn update(&self, f: &mut (dyn FnMut(&mut Document) -> Result<()> + Send)) -> Result<bool> {
        let _guard = self.lock()?;
        for attempt in 0..6 {
            let last = attempt == 5;
            let before = self.stat()?;
            let text = fs::read_to_string(&self.path)?;
            let after = self.stat()?;
            let mut doc = Document::parse(&text)?;
            let fresh = before.1.elapsed().map_or(true, |e| e < StdDuration::from_secs(1));
            let suspicious = before != after
                || !text.ends_with('\n')
                || (fresh && (!doc.warnings.is_empty() || doc.tasks().any(|t| t.missing_result)));
            if suspicious {
                if last {
                    // Still being written after ~500ms: refuse to write back a possibly torn
                    // snapshot. Callers retry with backoff (retryable error).
                    return Err(ParseError::Incomplete("memory file is still being written".into()).into());
                }
                std::thread::sleep(StdDuration::from_millis(100));
                continue;
            }
            f(&mut doc)?;
            let new = doc.serialize();
            if new == text {
                return Ok(false); // no-op writes would only create watcher noise
            }
            if self.stat()? != after {
                if last {
                    return Err(ParseError::Incomplete("memory file changed during update".into()).into());
                }
                continue; // someone wrote since we read: redo on fresh content
            }
            self.write_atomic(&new)?;
            return Ok(true);
        }
        Err(anyhow!("memory file kept changing"))
    }

    fn archive(&self, days: i64, can_archive: &(dyn Fn(&Task) -> bool + Sync)) -> Result<Vec<String>> {
        let _guard = self.lock()?;
        let text = fs::read_to_string(&self.path)?;
        let mut doc = Document::parse(&text)?;
        let removed = doc.drain_old_terminal(Utc::now() - Duration::days(days), can_archive);
        if removed.is_empty() {
            return Ok(vec![]);
        }
        let mut a = OpenOptions::new().create(true).append(true).open(&self.archive)?;
        for t in &removed {
            a.write_all(t.serialize().as_bytes())?;
        }
        a.sync_all()?;
        self.write_atomic(&doc.serialize())?;
        Ok(removed.into_iter().map(|t| t.id).collect())
    }
}

/// Is this error a torn-read (worth retrying after a short sleep)?
pub fn is_retryable(e: &anyhow::Error) -> bool {
    e.downcast_ref::<ParseError>().is_some_and(|p| p.is_retryable())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::memory::markdown::{Author, Status, Task};
    use std::sync::Arc;

    #[test]
    fn template_tells_an_interactive_claude_the_final_status_words() {
        // Claude Code started in a task workspace never sees zerobrain's CLAUDE.md, only this file.
        assert!(TEMPLATE.contains("Status: COMPLETED") && TEMPLATE.contains("Status: FAILED"));
        let d = crate::memory::markdown::Document::parse(TEMPLATE).unwrap();
        assert!(d.tasks().next().is_none());
    }

    #[test]
    fn concurrent_updates_both_survive() {
        let dir = tempfile::tempdir().unwrap();
        let b = Arc::new(FsBridge::new(&dir.path().join("AGENT_MEMORY.md")).unwrap());
        let mut hs = vec![];
        for i in 0..2 {
            let b = b.clone();
            hs.push(std::thread::spawn(move || {
                for n in 0..25 {
                    b.update(&mut |d| {
                        let id = format!("TASK-20260101-1200{:02}-{}", n, i);
                        d.append_task(Task::new(id, Status::PendingClaude, Author::TelegramUser, "/w", "d"));
                        Ok(())
                    })
                    .unwrap();
                }
            }));
        }
        for h in hs {
            h.join().unwrap();
        }
        assert_eq!(b.load().unwrap().tasks().count(), 50);
    }

    #[test]
    fn noop_update_does_not_write() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("AGENT_MEMORY.md");
        let b = FsBridge::new(&p).unwrap();
        let before = fs::metadata(&p).unwrap().modified().unwrap();
        assert!(!b.update(&mut |_| Ok(())).unwrap());
        assert_eq!(before, fs::metadata(&p).unwrap().modified().unwrap());
    }

    #[test]
    fn archive_moves_old_terminal_tasks() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("AGENT_MEMORY.md");
        let b = FsBridge::new(&p).unwrap();
        b.update(&mut |d| {
            let mut t = Task::new("TASK-20200101-000000".into(), Status::Completed, Author::TelegramUser, "/w", "old");
            t.result = "done".into();
            d.append_task(t);
            d.append_task(Task::new("TASK-20200101-000001".into(), Status::PendingClaude, Author::TelegramUser, "/w", "keep"));
            Ok(())
        })
        .unwrap();
        assert_eq!(b.archive(30, &|_| true).unwrap().len(), 1);
        assert_eq!(b.load().unwrap().tasks().count(), 1);
        assert!(fs::read_to_string(dir.path().join("AGENT_MEMORY.archive.md")).unwrap().contains("old"));
    }

    #[test]
    fn archive_skips_tasks_the_predicate_rejects() {
        let dir = tempfile::tempdir().unwrap();
        let b = FsBridge::new(&dir.path().join("AGENT_MEMORY.md")).unwrap();
        b.update(&mut |d| {
            d.append_task(Task::new("TASK-20200101-000000".into(), Status::Completed, Author::TelegramUser, "/w", "unnotified"));
            Ok(())
        })
        .unwrap();
        assert!(b.archive(30, &|_| false).unwrap().is_empty());
        assert_eq!(b.load().unwrap().tasks().count(), 1);
    }

    #[test]
    fn write_preserves_mode_and_follows_symlink() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let real = dir.path().join("real.md");
        let link = dir.path().join("AGENT_MEMORY.md");
        fs::write(&real, TEMPLATE).unwrap();
        fs::set_permissions(&real, fs::Permissions::from_mode(0o600)).unwrap();
        std::os::unix::fs::symlink(&real, &link).unwrap();
        let b = FsBridge::new(&link).unwrap();
        b.update(&mut |d| {
            d.append_task(Task::new("TASK-20260101-000000".into(), Status::PendingClaude, Author::TelegramUser, "/w", "x"));
            Ok(())
        })
        .unwrap();
        assert!(fs::symlink_metadata(&link).unwrap().file_type().is_symlink(), "link must survive");
        assert_eq!(fs::metadata(&real).unwrap().permissions().mode() & 0o777, 0o600);
        assert!(fs::read_to_string(&real).unwrap().contains("TASK-20260101-000000"));
    }

    /// A writer that ignores our lock truncates + rewrites in place (like Claude's Edit tool)
    /// while we do many updates. No block may ever be lost.
    #[test]
    fn torn_concurrent_writer_never_loses_blocks() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("AGENT_MEMORY.md");
        let b = Arc::new(FsBridge::new(&p).unwrap());
        // Claude's three blocks, written in place in slow chunks.
        let mut full = fs::read_to_string(&p).unwrap();
        for i in 0..3 {
            full.push_str(&format!("### [TASK-20260101-00010{i}] | Status: PENDING_DAEMON | Author: CLAUDE_CODE\n- **Workspace:** `/w`\n- **Directive:** claude block {i}\n- **Action:** notify\n- **Args:** hi\n- **Result:** -\n\n"));
        }
        let p2 = p.clone();
        let full2 = full.clone();
        let writer = std::thread::spawn(move || {
            for _ in 0..20 {
                let mut f = File::create(&p2).unwrap(); // truncate
                for chunk in full2.as_bytes().chunks(97) {
                    f.write_all(chunk).unwrap();
                    f.flush().unwrap();
                    std::thread::sleep(StdDuration::from_millis(2));
                }
            }
        });
        let b2 = b.clone();
        let updater = std::thread::spawn(move || {
            for n in 0..40 {
                let _ = b2.update(&mut |d| {
                    d.append_task(Task::new(format!("TASK-20260101-2000{n:02}"), Status::PendingClaude, Author::TelegramUser, "/w", "d"));
                    Ok(())
                });
                std::thread::sleep(StdDuration::from_millis(3));
            }
        });
        writer.join().unwrap();
        updater.join().unwrap();
        // Final rewrite by Claude is complete: all three blocks must be intact on disk.
        let text = fs::read_to_string(&p).unwrap();
        let doc = Document::parse(&text).unwrap();
        for i in 0..3 {
            assert!(doc.get(&format!("TASK-20260101-00010{i}")).is_some(), "claude block {i} lost");
        }
    }
}
