use anyhow::{anyhow, Result};
use async_trait::async_trait;
use std::path::Path;

/// Outbound channel to the owner (Telegram in production, a mock in tests).
#[async_trait]
pub trait Notifier: Send + Sync {
    async fn send(&self, text: &str) -> Result<()>;

    /// A message with inline buttons (`reply_markup`'s `inline_keyboard`). A press comes back as the owner's own
    /// message with the button's callback data. Channels without buttons send the text alone.
    async fn send_with_buttons(&self, text: &str, _keyboard: &serde_json::Value) -> Result<()> {
        self.send(text).await
    }

    /// A file for the owner to open (meeting notes). Channels that can't carry files send its text instead.
    async fn send_file(&self, path: &Path, caption: &str) -> Result<()> {
        let body = std::fs::read_to_string(path).map_err(|e| anyhow!("could not read {}: {e}", path.display()))?;
        self.send(&format!("{caption}\n\n{body}")).await
    }

    /// Pictures for the owner to look at (designs), shown together, with no buttons. Channels that can't carry
    /// pictures say so; the caller then tells him where the files are.
    async fn send_photos(&self, _files: &[std::path::PathBuf]) -> Result<()> {
        Err(anyhow!("this channel can't show pictures"))
    }

    /// Save a file the owner sent (by Telegram's file_id) to `dest`. Returns its size in bytes.
    async fn download(&self, _file_id: &str, _dest: &Path) -> Result<u64> {
        Err(anyhow!("this channel can't fetch files"))
    }
}
