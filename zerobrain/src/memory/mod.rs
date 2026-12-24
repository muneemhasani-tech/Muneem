//! Shared-memory abstraction. `MemoryBridge` is the swap point (file today, anything later).

pub mod fs_bridge;
pub mod markdown;

use anyhow::Result;
use markdown::{Document, Task};

pub trait MemoryBridge: Send + Sync {
    /// Read and parse the current document (no lock; may fail retryably on a torn read).
    fn load(&self) -> Result<Document>;
    /// Lock, re-read, apply `f`, and atomically write back — only if `f` changed the text.
    /// Returns whether a write happened.
    fn update(&self, f: &mut (dyn FnMut(&mut Document) -> Result<()> + Send)) -> Result<bool>;
    /// Move terminal tasks older than `days` (and accepted by `can_archive`, e.g. already
    /// notified) into the archive file. Returns the archived ids.
    fn archive(&self, days: i64, can_archive: &(dyn Fn(&Task) -> bool + Sync)) -> Result<Vec<String>>;
}
