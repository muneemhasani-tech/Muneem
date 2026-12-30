pub mod browser;
pub mod browser_act;
pub mod cli_help;
pub mod computer;
pub mod email;
pub mod email_read;
pub mod memory_recall;
pub mod memory_write;
pub mod notebook;
pub mod path_policy;
pub mod read_file;
pub mod schedule_job;
pub mod shell;
pub mod status;

use crate::llm::ToolSpec;
use anyhow::Result;
use async_trait::async_trait;
use serde_json::Value;

/// A capability the Fast Brain may call. Swap/extend by implementing this trait.
#[async_trait]
pub trait Tool: Send + Sync {
    fn spec(&self) -> ToolSpec;
    async fn call(&self, args: Value) -> Result<String>;
    /// True if the output carries attacker-controlled text (web pages, email). After such a tool runs, the rest
    /// of the turn is treated as untrusted by the broker, so injected instructions cannot reach owner-level tools.
    fn returns_untrusted(&self) -> bool {
        false
    }
    /// True if calling it changes nothing anywhere (reading a page, a mail, a file, memory). When the model asks for
    /// several such calls at once they run side by side (an idea from Sentient; our own code). Results still go back
    /// in the order asked, and taint and the broker work exactly as if they had run one by one.
    fn read_only(&self) -> bool {
        false
    }
    /// Checks a call would be refused anyway, before it is parked for the owner's approval, so he is never shown an
    /// Approve button for something that cannot run. It changes nothing; `call` checks again when it runs.
    fn precheck(&self, _args: &Value) -> Result<()> {
        Ok(())
    }
}

pub const MAX_OUTPUT: usize = 8 * 1024;

pub fn truncate(mut s: String, max: usize) -> String {
    if s.len() > max {
        let mut cut = max;
        while !s.is_char_boundary(cut) {
            cut -= 1;
        }
        s.truncate(cut);
        s.push_str("\n…[truncated]");
    }
    s
}

#[cfg(test)]
mod policy_coverage {
    use super::*;
    use crate::broker::Broker;
    use std::sync::Arc;

    struct NoMail;
    #[async_trait]
    impl email::Mailer for NoMail {
        async fn send(&self, _: &str, _: &[String], _: &str, _: &str) -> Result<()> {
            Ok(())
        }
    }
    struct NoSource;
    #[async_trait]
    impl email_read::MailSource for NoSource {
        async fn list(&self, _: usize, _: bool) -> Result<Vec<email_read::Header>> {
            Ok(vec![])
        }
        async fn fetch(&self, _: u32) -> Result<Vec<u8>> {
            Ok(vec![])
        }
    }

    /// Every tool main.rs can install must have a broker rule: an unlisted name is default-denied at runtime
    /// (this once silently disabled `system_status`).
    #[test]
    fn every_installable_tool_has_a_broker_rule() {
        let d = tempfile::tempdir().unwrap();
        let p = path_policy::PathPolicy::new(vec![d.path().to_path_buf()]);
        let bridge: Arc<dyn crate::memory::MemoryBridge> = Arc::new(crate::memory::fs_bridge::FsBridge::new(&d.path().join("M.md")).unwrap());
        let sched = Arc::new(crate::scheduler::Scheduler::load(d.path(), 0, 10).unwrap());
        let tools: Vec<Arc<dyn Tool>> = vec![
            Arc::new(shell::ShellTool { policy: p.clone(), cwd: d.path().into(), secrets: vec![] }),
            Arc::new(read_file::ReadFileTool { policy: p }),
            Arc::new(status::StatusTool { bridge, scheduler: sched.clone() }),
            Arc::new(schedule_job::ScheduleJobTool { scheduler: sched }),
            Arc::new(memory_write::MemoryWriteTool { store: Arc::new(crate::brain::store::MemoryStore::open(d.path(), 0, vec![])) }),
            Arc::new(email::EmailDraftTool { dir: d.path().join("x") }),
            Arc::new(email::EmailSendTool::new(Arc::new(NoMail), "a@b.co".into(), 1)),
            Arc::new(email_read::EmailReadTool { source: Arc::new(NoSource) }),
            Arc::new(browser::BrowserReadTool::new(vec![])),
            Arc::new(notebook::NotebookTool { cfg: notebook::NotebookConfig { bin: "nlm".into(), notebooks: String::new(), tags: "mra".into(), timeout_s: 1, inbox: None } }),
            Arc::new(computer::ComputerRunTool::new(vec![], d.path().into(), d.path().into(), vec![], false, 1)),
        ];
        let b = Broker::standard();
        for t in tools {
            let n = t.spec().name;
            assert!(b.has_rule(&n), "tool '{n}' has no broker rule and would be denied");
        }
    }
}
