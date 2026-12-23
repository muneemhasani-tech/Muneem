//! Zero-token simulation of the post outbox (docs/ACTING.md item 1). Uses a fake browser driver and a
//! throwaway folder: nothing is posted, no Telegram, no model calls. Safe to run by hand.

#[tokio::main(flavor = "current_thread")]
async fn main() -> anyhow::Result<()> {
    let dir = std::env::temp_dir().join(format!("zb-outbox-sim-{}", std::process::id()));
    std::fs::create_dir_all(&dir)?;
    let log = zerobrain::outbox::simulate(&dir).await;
    let _ = std::fs::remove_dir_all(&dir);
    for line in log? {
        println!("{line}");
    }
    Ok(())
}
