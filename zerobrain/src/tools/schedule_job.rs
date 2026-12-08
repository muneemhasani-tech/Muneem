use super::Tool;
use crate::llm::ToolSpec;
use crate::scheduler::{JobKind, Scheduler};
use anyhow::{anyhow, Result};
use async_trait::async_trait;
use chrono::Utc;
use serde_json::{json, Value};
use std::sync::Arc;

pub struct ScheduleJobTool {
    pub scheduler: Arc<Scheduler>,
}

#[async_trait]
impl Tool for ScheduleJobTool {
    fn spec(&self) -> ToolSpec {
        ToolSpec {
            name: "schedule_job".into(),
            description: "Manage persistent reminders. op=add needs schedule ('0 9 * * 1-5' 5-field cron, or 'every 15m') and message; op=list; op=cancel needs id.".into(),
            parameters: json!({"type":"object","properties":{
                "op":{"type":"string","enum":["add","list","cancel"]},
                "schedule":{"type":"string"},"message":{"type":"string"},"id":{"type":"string"}},
                "required":["op"]}),
        }
    }
    async fn call(&self, args: Value) -> Result<String> {
        match args["op"].as_str().unwrap_or("") {
            "add" => {
                let sched = args["schedule"].as_str().ok_or_else(|| anyhow!("schedule required"))?;
                let msg = args["message"].as_str().ok_or_else(|| anyhow!("message required"))?;
                let id = self.scheduler.add(JobKind::Reminder, Some(sched), msg, None, Utc::now())?;
                Ok(format!("scheduled {id}: '{sched}' -> {msg}"))
            }
            "list" => {
                let jobs = self.scheduler.list();
                if jobs.is_empty() {
                    return Ok("no jobs".into());
                }
                Ok(jobs
                    .iter()
                    .map(|j| format!("{} [{:?}] {} {}", j.id, j.kind, j.schedule.clone().unwrap_or_default(), j.message))
                    .collect::<Vec<_>>()
                    .join("\n"))
            }
            "cancel" => {
                let id = args["id"].as_str().ok_or_else(|| anyhow!("id required"))?;
                Ok(if self.scheduler.remove(id)? { format!("cancelled {id}") } else { format!("no job {id}") })
            }
            other => Err(anyhow!("unknown op '{other}'")),
        }
    }
}
