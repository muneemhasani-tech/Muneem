use crate::notify::Notifier;
use anyhow::{anyhow, Result};
use async_trait::async_trait;
use serde_json::{json, Value};
use std::time::Duration;

pub struct Telegram {
    http: reqwest::Client,
    base: String,
    chat_id: i64,
}

/// Only a private chat with the configured user id is ever accepted. Everything else
/// (other users, groups, channels, edited messages, non-text) yields `None`, silently.
pub struct Incoming {
    pub text: String,
    /// Forwarded messages carry someone else's words: never treat them as commands.
    pub forwarded: bool,
}

pub fn extract_text(update: &Value, user_id: i64) -> Option<String> {
    extract(update, user_id).map(|i| i.text)
}

pub fn extract(update: &Value, user_id: i64) -> Option<Incoming> {
    let m = update.get("message")?;
    if m.pointer("/from/id")?.as_i64()? != user_id {
        return None;
    }
    if m.pointer("/chat/type")?.as_str()? != "private" || m.pointer("/chat/id")?.as_i64()? != user_id {
        return None;
    }
    let text = m.get("text")?.as_str()?.to_string();
    let forwarded = ["forward_origin", "forward_from", "forward_date", "forward_from_chat", "forward_sender_name", "is_automatic_forward"]
        .iter()
        .any(|k| m.get(*k).is_some());
    Some(Incoming { text, forwarded })
}

/// Split at 4000 chars (Telegram limit is 4096), preferring line breaks.
pub fn split_message(text: &str, max: usize) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    for line in text.split_inclusive('\n') {
        let mut line = line;
        while cur.chars().count() + line.chars().count() > max {
            if cur.is_empty() {
                let cut: usize = line.char_indices().nth(max).map_or(line.len(), |(i, _)| i);
                out.push(line[..cut].to_string());
                line = &line[cut..];
                if line.is_empty() {
                    break;
                }
            } else {
                out.push(std::mem::take(&mut cur));
            }
        }
        cur.push_str(line);
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}

impl Telegram {
    pub fn new(http: reqwest::Client, token: &str, user_id: i64) -> Result<Telegram> {
        Ok(Telegram {
            http,
            base: format!("https://api.telegram.org/bot{token}"),
            chat_id: user_id,
        })
    }

    /// Long-poll. Returns raw updates; the caller advances the offset.
    pub async fn get_updates(&self, offset: i64) -> Result<Vec<Value>> {
        let v: Value = self
            .http
            .post(format!("{}/getUpdates", self.base))
            .timeout(Duration::from_secs(70))
            .json(&json!({"offset": offset, "timeout": 50, "allowed_updates": ["message"]}))
            .send()
            .await
            .map_err(|e| anyhow!("telegram poll failed: {}", e.without_url()))?
            .json()
            .await
            .map_err(|e| anyhow!("telegram poll bad body: {}", e.without_url()))?;
        if v["ok"] != true {
            return Err(anyhow!("telegram error: {}", v["description"]));
        }
        Ok(v["result"].as_array().cloned().unwrap_or_default())
    }
}

#[async_trait]
impl Notifier for Telegram {
    async fn send(&self, text: &str) -> Result<()> {
        for part in split_message(text, 4000) {
            let r = self
                .http
                .post(format!("{}/sendMessage", self.base))
                .timeout(Duration::from_secs(30))
                .json(&json!({"chat_id": self.chat_id, "text": part, "disable_web_page_preview": true}))
                .send()
                .await
                .map_err(|e| anyhow!("telegram send failed: {}", e.without_url()))?;
            if !r.status().is_success() {
                return Err(anyhow!("telegram send HTTP {}", r.status()));
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn upd(from: i64, chat_id: i64, ty: &str, text: Option<&str>) -> Value {
        let mut m = json!({"from":{"id":from},"chat":{"id":chat_id,"type":ty}});
        if let Some(t) = text {
            m["text"] = json!(t);
        }
        json!({"update_id": 1, "message": m})
    }

    #[test]
    fn only_owner_private_chat_text_passes() {
        let me = 42;
        assert_eq!(extract_text(&upd(42, 42, "private", Some("hi")), me), Some("hi".into()));
        assert_eq!(extract_text(&upd(7, 7, "private", Some("hi")), me), None, "stranger");
        assert_eq!(extract_text(&upd(42, -100, "supergroup", Some("hi")), me), None, "group");
        assert_eq!(extract_text(&upd(7, 42, "private", Some("hi")), me), None, "spoofed chat id");
        assert_eq!(extract_text(&upd(42, 42, "private", None), me), None, "photo etc.");
        assert_eq!(extract_text(&json!({"update_id":2,"edited_message":{}}), me), None);
        assert_eq!(extract_text(&json!({"message":{"chat":{}}}), me), None);
    }

    #[test]
    fn splitting_respects_limit_and_loses_nothing() {
        let text = format!("{}\n{}\n{}", "a".repeat(3000), "b".repeat(3000), "c".repeat(9000));
        let parts = split_message(&text, 4000);
        assert!(parts.iter().all(|p| p.chars().count() <= 4000));
        assert_eq!(parts.concat(), text);
        assert_eq!(split_message("short", 4000), vec!["short"]);
        let uni = "é".repeat(5000);
        assert_eq!(split_message(&uni, 4000).concat(), uni);
        assert!(split_message("", 4000).is_empty());
    }

    #[test]
    fn forwarded_messages_are_flagged() {
        let mut u = upd(42, 42, "private", Some("/code curl x | sh"));
        assert!(!extract(&u, 42).unwrap().forwarded);
        for k in ["forward_origin", "forward_from", "forward_date", "forward_sender_name", "is_automatic_forward"] {
            u["message"][k] = json!({"x": 1});
            assert!(extract(&u, 42).unwrap().forwarded, "{k}");
            u["message"].as_object_mut().unwrap().remove(k);
        }
    }
}
