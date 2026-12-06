use anyhow::Result;
use async_trait::async_trait;

/// Outbound channel to the owner (Telegram in production, a mock in tests).
#[async_trait]
pub trait Notifier: Send + Sync {
    async fn send(&self, text: &str) -> Result<()>;
}
