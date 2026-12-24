use super::Tool;
use crate::llm::ToolSpec;
use crate::memory::{markdown::Status, MemoryBridge};
use crate::scheduler::Scheduler;
use anyhow::Result;
use async_trait::async_trait;
use serde_json::{json, Value};
use std::sync::Arc;

pub struct StatusTool {
    pub bridge: Arc<dyn MemoryBridge>,
    pub scheduler: Arc<Scheduler>,
}

fn read(p: &str) -> String {
    std::fs::read_to_string(p).unwrap_or_default()
}

fn meminfo_kb(text: &str, key: &str) -> u64 {
    text.lines()
        .find(|l| l.starts_with(key))
        .and_then(|l| l.split_whitespace().nth(1))
        .and_then(|n| n.parse().ok())
        .unwrap_or(0)
}

pub fn system_status() -> String {
    let mem = read("/proc/meminfo");
    let (total, avail) = (meminfo_kb(&mem, "MemTotal:"), meminfo_kb(&mem, "MemAvailable:"));
    let load = read("/proc/loadavg");
    let up = read("/proc/uptime").split_whitespace().next().and_then(|s| s.parse::<f64>().ok()).unwrap_or(0.0);
    format!(
        "load: {}\nmem: {} MB free of {} MB\nuptime: {:.1} h",
        load.split_whitespace().take(3).collect::<Vec<_>>().join(" "),
        avail / 1024,
        total / 1024,
        up / 3600.0
    )
}

#[async_trait]
impl Tool for StatusTool {
    fn read_only(&self) -> bool {
        true
    }
    fn spec(&self) -> ToolSpec {
        ToolSpec {
            name: "system_status".into(),
            description: "Machine load/memory/uptime plus the agent's own task queue and scheduled jobs.".into(),
            parameters: json!({"type":"object","properties":{}}),
        }
    }
    async fn call(&self, _args: Value) -> Result<String> {
        let mut s = system_status();
        if let Ok(doc) = self.bridge.load() {
            let count = |st: Status| doc.tasks().filter(|t| t.status == st).count();
            s.push_str(&format!(
                "\ntasks: {} pending_claude, {} in_progress, {} pending_daemon",
                count(Status::PendingClaude),
                count(Status::InProgress),
                count(Status::PendingDaemon)
            ));
        }
        s.push_str(&format!("\njobs: {}", self.scheduler.list().len()));
        Ok(s)
    }
}
