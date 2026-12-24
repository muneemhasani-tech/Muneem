//! File watching as a *wake-up signal only*. Correctness never depends on events: the
//! dispatcher is idempotent and a poll fallback catches anything inotify misses.
//! We watch the parent directory because atomic rename replaces the file's inode.

use anyhow::Result;
use notify::{RecursiveMode, Watcher};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};
use tokio::sync::mpsc;

pub const DEBOUNCE: Duration = Duration::from_millis(300);
pub const POLL: Duration = Duration::from_secs(5);
const MAX_WAIT: Duration = Duration::from_secs(2);

fn stamp(p: &Path) -> Option<(SystemTime, u64)> {
    std::fs::metadata(p).ok().map(|m| (m.modified().unwrap_or(SystemTime::UNIX_EPOCH), m.len()))
}

/// Keeps the notify watcher alive.
pub struct WatchGuard {
    _w: notify::RecommendedWatcher,
}

pub fn spawn(path: &Path, wake: mpsc::UnboundedSender<()>) -> Result<WatchGuard> {
    spawn_with(path, wake, DEBOUNCE, POLL)
}

pub fn spawn_with(path: &Path, wake: mpsc::UnboundedSender<()>, debounce: Duration, poll: Duration) -> Result<WatchGuard> {
    let path: PathBuf = path.to_path_buf();
    let dir = path.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(Path::new(".")).to_path_buf();
    let name = path.file_name().map(|n| n.to_os_string());
    let (raw_tx, raw_rx) = mpsc::unbounded_channel::<()>();
    let mut watcher = notify::recommended_watcher(move |res: notify::Result<notify::Event>| {
        if let Ok(ev) = res {
            if ev.paths.iter().any(|p| p.file_name().map(|n| n.to_os_string()) == name) {
                let _ = raw_tx.send(());
            }
        }
    })?;
    watcher.watch(&dir, RecursiveMode::NonRecursive)?;

    tokio::spawn(run_loop(path, raw_rx, wake, debounce, poll));
    Ok(WatchGuard { _w: watcher })
}


async fn run_loop(
    path: PathBuf,
    mut raw_rx: mpsc::UnboundedReceiver<()>,
    wake: mpsc::UnboundedSender<()>,
    debounce: Duration,
    poll: Duration,
) {
    let mut last = stamp(&path);
    let mut tick = tokio::time::interval(poll);
    tick.tick().await;
    loop {
        tokio::select! {
            got = raw_rx.recv() => {
                if got.is_none() { return; }
                // Trailing debounce with a max wait so a chatty writer can't starve us.
                let start = tokio::time::Instant::now();
                loop {
                    let remaining = MAX_WAIT.saturating_sub(start.elapsed()).min(debounce);
                    match tokio::time::timeout(remaining, raw_rx.recv()).await {
                        Ok(Some(())) if start.elapsed() < MAX_WAIT => continue,
                        Ok(None) => return,
                        _ => break,
                    }
                }
                last = stamp(&path);
                if wake.send(()).is_err() { return; }
            }
            _ = tick.tick() => {
                let now = stamp(&path);
                if now != last {
                    last = now;
                    if wake.send(()).is_err() { return; }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    async fn count_wakes(rx: &mut mpsc::UnboundedReceiver<()>, window: Duration) -> usize {
        let mut n = 0;
        let end = tokio::time::Instant::now() + window;
        while let Ok(Some(())) = tokio::time::timeout_at(end, rx.recv()).await {
            n += 1;
        }
        n
    }

    #[tokio::test]
    async fn atomic_rename_replace_is_seen() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("AGENT_MEMORY.md");
        std::fs::write(&p, "v1").unwrap();
        let (tx, mut rx) = mpsc::unbounded_channel();
        let _g = spawn_with(&p, tx, Duration::from_millis(100), Duration::from_secs(60)).unwrap();
        tokio::time::sleep(Duration::from_millis(100)).await;
        let tmp = d.path().join(".AGENT_MEMORY.md.tmp");
        std::fs::write(&tmp, "v2").unwrap();
        std::fs::rename(&tmp, &p).unwrap();
        assert!(count_wakes(&mut rx, Duration::from_secs(2)).await >= 1, "rename must wake us (parent-dir watch)");
        // replace again: still watched after the inode changed
        std::fs::write(&tmp, "v3").unwrap();
        std::fs::rename(&tmp, &p).unwrap();
        assert!(count_wakes(&mut rx, Duration::from_secs(2)).await >= 1);
    }

    #[tokio::test]
    async fn burst_of_events_is_coalesced() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("AGENT_MEMORY.md");
        std::fs::write(&p, "0").unwrap();
        let (tx, mut rx) = mpsc::unbounded_channel();
        let _g = spawn_with(&p, tx, Duration::from_millis(300), Duration::from_secs(60)).unwrap();
        tokio::time::sleep(Duration::from_millis(100)).await;
        for i in 0..50 {
            std::fs::write(&p, format!("{i}")).unwrap();
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        let n = count_wakes(&mut rx, Duration::from_millis(1500)).await;
        assert!((1..=2).contains(&n), "50 writes -> {n} wakes (want 1-2)");
    }

    #[tokio::test]
    async fn unrelated_files_do_not_wake() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("AGENT_MEMORY.md");
        std::fs::write(&p, "0").unwrap();
        let (tx, mut rx) = mpsc::unbounded_channel();
        let _g = spawn_with(&p, tx, Duration::from_millis(100), Duration::from_secs(60)).unwrap();
        tokio::time::sleep(Duration::from_millis(100)).await;
        std::fs::write(d.path().join("other.txt"), "x").unwrap();
        std::fs::write(d.path().join("state.json"), "x").unwrap();
        assert_eq!(count_wakes(&mut rx, Duration::from_millis(700)).await, 0);
    }

    #[tokio::test]
    async fn poll_fallback_catches_change_without_any_events() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("AGENT_MEMORY.md");
        std::fs::write(&p, "0").unwrap();
        let (wake_tx, mut rx) = mpsc::unbounded_channel();
        let (_raw_tx, raw_rx) = mpsc::unbounded_channel(); // kept open, never sends: "inotify lost the event"
        tokio::spawn(run_loop(p.clone(), raw_rx, wake_tx, Duration::from_millis(100), Duration::from_millis(150)));
        tokio::time::sleep(Duration::from_millis(50)).await;
        std::fs::write(&p, "changed-content").unwrap();
        assert!(count_wakes(&mut rx, Duration::from_secs(1)).await >= 1, "poll must notice mtime/len change");
        assert_eq!(count_wakes(&mut rx, Duration::from_millis(500)).await, 0, "and not fire again when nothing changed");
    }
}
