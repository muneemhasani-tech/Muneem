//! The end of a free skill's task (src/freeskill.rs): the code check, then one morning-brief line. Never a message.

use crate::daemon::Daemon;
use crate::freeskill::{self, Check};
use chrono::Utc;
use serde_json::json;

impl Daemon {
    /// The free skill a finished task belongs to (None for every other task).
    pub async fn free_skill_task(&self, id: &str) -> Option<String> {
        let doc = crate::executor::load_retry(&*self.bridge).await.ok()?;
        freeskill::skill_of(&doc.get(id)?.directive)
    }

    /// Check the result; it passes → one line waits for the 09:00 brief; it fails → nothing is shown, and the
    /// brief says only that it didn't pass. Each outcome is logged (counts and reasons, no result text).
    pub async fn free_skill_done(&self, id: &str, name: &str) {
        let Ok(doc) = crate::executor::load_retry(&*self.bridge).await else { return };
        let Some(task) = doc.get(id) else { return };
        let meta = self.skills.lock().unwrap().get(name).map(|s| s.meta.clone());
        let check = Check { sections: meta.as_ref().map(|m| m.required_sections.clone()).unwrap_or_default(), figures: meta.as_ref().and_then(|m| m.figures.clone()) };
        let title = meta.as_ref().map(|m| m.desc.split(['.', ':']).next().unwrap_or(name).trim().to_string()).filter(|t| !t.is_empty()).unwrap_or_else(|| name.to_string());
        let done = task.status == crate::memory::markdown::Status::Completed;
        // OpenCode marks the block done before it exits; the executor keeps its full answer a moment later
        for _ in 0..60 {
            if !done || freeskill::saved(&self.cfg.data_dir, id) {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(500)).await;
        }
        let text = freeskill::output(&self.cfg.data_dir, id, &task.result);
        let verdict = if done { freeskill::check(&text, &check) } else { Err("the run did not finish".to_string()) };
        let line = match &verdict {
            Ok(()) => freeskill::brief_line(&title, &text, meta.as_ref().and_then(|m| m.brief_from.as_deref())),
            // the reason without the doubtful figure itself (that stays in the private run log only)
            Err(why) => format!("🆓 {title}: last night's free run didn't pass its check ({}), so nothing is shown.", why.split(" (").next().unwrap_or(why).trim()),
        };
        self.store.log(if verdict.is_ok() { "free_skill_ok" } else { "free_skill_failed" }, crate::brain::store::Origin::System, &format!("{id} {name}"), true);
        let dir = self.cfg.data_dir.join("freeskill");
        let _ = std::fs::create_dir_all(&dir);
        let row = json!({"at": Utc::now().to_rfc3339(), "id": id, "skill": name, "ok": verdict.is_ok(), "why": verdict.as_ref().err()});
        let _ = std::fs::OpenOptions::new().create(true).append(true).open(dir.join("runs.jsonl")).and_then(|mut f| std::io::Write::write_all(&mut f, format!("{row}\n").as_bytes()));
        let Some(edge) = self.cfg.edge.clone() else { return };
        let body = json!({ "key": format!("free:{name}"), "line": line });
        let sent = reqwest::Client::new()
            .post(format!("{}/edge/brief/line", edge.url.trim_end_matches('/')))
            .header("x-edge-key", &edge.key)
            .timeout(std::time::Duration::from_secs(20))
            .json(&body)
            .send()
            .await;
        if let Err(e) = sent.and_then(|r| r.error_for_status()) {
            eprintln!("free skill brief line not sent: {}", e.without_url());
        }
    }
}
