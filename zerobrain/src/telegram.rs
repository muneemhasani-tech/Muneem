use crate::notify::Notifier;
use anyhow::{anyhow, Result};
use async_trait::async_trait;
use serde_json::{json, Value};
use std::time::Duration;

pub struct Telegram {
    http: reqwest::Client,
    /// Telegram Bot API, for sending.
    base: String,
    /// Where updates are collected: Telegram itself, or the zerobrain-edge Worker (same getUpdates API).
    poll_base: String,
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
        Telegram::with_edge(http, token, user_id, None)
    }

    /// `edge` = (Worker URL, EDGE_KEY): collect updates from the Worker. There is deliberately no fallback
    /// to Telegram's getUpdates: while the Worker holds the webhook Telegram refuses it anyway.
    pub fn with_edge(http: reqwest::Client, token: &str, user_id: i64, edge: Option<(&str, &str)>) -> Result<Telegram> {
        let base = format!("https://api.telegram.org/bot{token}");
        let poll_base = match edge {
            None => base.clone(),
            Some((url, key)) => format!("{}/bot{}", url.trim_end_matches('/'), key),
        };
        Ok(Telegram { http, base, poll_base, chat_id: user_id })
    }

    /// True when updates come from the zerobrain-edge Worker.
    pub fn via_edge(&self) -> bool {
        self.poll_base != self.base
    }

    /// Long-poll. Returns raw updates; the caller advances the offset.
    pub async fn get_updates(&self, offset: i64) -> Result<Vec<Value>> {
        let v: Value = self
            .http
            .post(format!("{}/getUpdates", self.poll_base))
            .timeout(Duration::from_secs(70))
            // the Worker caps its long poll at 25 s; Telegram allows 50
            .json(&json!({"offset": offset, "timeout": if self.via_edge() { 25 } else { 50 }, "allowed_updates": ["message"]}))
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

impl Telegram {
    async fn post_message(&self, body: Value) -> Result<(reqwest::StatusCode, String)> {
        let r = self
            .http
            .post(format!("{}/sendMessage", self.base))
            .timeout(Duration::from_secs(30))
            .json(&body)
            .send()
            .await
            .map_err(|e| anyhow!("telegram send failed: {}", e.without_url()))?;
        let st = r.status();
        let text = if st.is_success() { String::new() } else { r.text().await.unwrap_or_default() };
        Ok((st, text))
    }
}

#[async_trait]
impl Notifier for Telegram {
    async fn send(&self, text: &str) -> Result<()> {
        // 3500 leaves room for the tags the formatting adds (Telegram's limit is 4096)
        for part in split_message(text, 3500) {
            let html = crate::tgformat::to_html(&part);
            let r = self.post_message(json!({"chat_id": self.chat_id, "text": html, "parse_mode": "HTML", "disable_web_page_preview": true})).await?;
            if r.0.is_success() {
                continue;
            }
            // Telegram refused the formatting: send the same words without marks rather than fail
            if r.0.as_u16() == 400 && r.1.contains("parse entities") {
                let p = self.post_message(json!({"chat_id": self.chat_id, "text": crate::tgformat::plain(&part), "disable_web_page_preview": true})).await?;
                if p.0.is_success() {
                    continue;
                }
                return Err(anyhow!("telegram send HTTP {}", p.0));
            }
            return Err(anyhow!("telegram send HTTP {}", r.0));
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
    fn edge_changes_only_where_updates_come_from() {
        let h = reqwest::Client::new();
        let t = Telegram::new(h.clone(), "123:abc", 1).unwrap();
        assert!(!t.via_edge());
        assert_eq!(t.poll_base, "https://api.telegram.org/bot123:abc");
        let e = Telegram::with_edge(h, "123:abc", 1, Some(("https://e.workers.dev/", "0123456789abcdef"))).unwrap();
        assert!(e.via_edge());
        assert_eq!(e.poll_base, "https://e.workers.dev/bot0123456789abcdef");
        assert_eq!(e.base, "https://api.telegram.org/bot123:abc");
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
