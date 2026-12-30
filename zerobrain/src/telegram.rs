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
    /// The Worker's key, sent in the x-edge-key header (never in a URL, which logs can record).
    edge_key: Option<String>,
    chat_id: i64,
}

/// Only the owner, in his private chat with the bot, is ever accepted. Everything else (other users, groups,
/// channels, service messages) yields `None`, silently. Text, media (voice, photo, document... with or without
/// a caption), edited messages and inline-button presses are accepted.
#[derive(Debug, Clone, PartialEq)]
pub struct Incoming {
    /// Message text, a media caption, or a button's callback data ("" for media without a caption).
    pub text: String,
    /// Forwarded messages carry someone else's words: they are refused, never acted on.
    pub forwarded: bool,
    pub edited: bool,
    /// Kind of attachment (voice, photo, document, ...), if any.
    pub media: Option<String>,
    /// callback_query id when the owner pressed an inline button.
    pub callback: Option<String>,
    /// A sound file that came with the message (voice, audio, or a document that is audio), or with the message
    /// it replies to, so "/notes" sent as a reply to a recording works too. Used only by meeting notes.
    pub file: Option<FileRef>,
    /// The photo that came with the message (its largest size), or an image sent as a file. Used only by the
    /// picture library (caption "library ...").
    pub photo: Option<FileRef>,
}

/// A file the owner sent, as Telegram describes it (the bytes are fetched only when needed).
#[derive(Debug, Clone, PartialEq)]
pub struct FileRef {
    pub id: String,
    /// "voice", "audio" or "document"
    pub kind: String,
    pub name: Option<String>,
    pub mime: Option<String>,
    pub size: Option<u64>,
}

/// The photo in one message: the largest of Telegram's sizes, or a document that is a JPEG or PNG.
pub fn photo_file(m: &Value) -> Option<FileRef> {
    if let Some(best) = m.get("photo").and_then(Value::as_array).and_then(|a| a.iter().max_by_key(|p| p.get("file_size").and_then(Value::as_u64).unwrap_or(0) + p.get("width").and_then(Value::as_u64).unwrap_or(0))) {
        let id = best.get("file_id").and_then(Value::as_str).unwrap_or("").to_string();
        if !id.is_empty() {
            return Some(FileRef { id, kind: "photo".into(), name: None, mime: Some("image/jpeg".into()), size: best.get("file_size").and_then(Value::as_u64) });
        }
    }
    let d = m.get("document")?;
    let mime = d.get("mime_type").and_then(Value::as_str)?;
    if mime != "image/jpeg" && mime != "image/png" {
        return None;
    }
    let id = d.get("file_id").and_then(Value::as_str).unwrap_or("").to_string();
    (!id.is_empty()).then(|| FileRef { id, kind: "document".into(), name: d.get("file_name").and_then(Value::as_str).map(String::from), mime: Some(mime.into()), size: d.get("file_size").and_then(Value::as_u64) })
}

/// The sound file in one message, if any. A document counts only when its type or name says it is audio.
pub fn audio_file(m: &Value) -> Option<FileRef> {
    for kind in ["voice", "audio", "document"] {
        let Some(f) = m.get(kind) else { continue };
        let id = f.get("file_id").and_then(Value::as_str).unwrap_or("").to_string();
        let name = f.get("file_name").and_then(Value::as_str).map(String::from);
        let mime = f.get("mime_type").and_then(Value::as_str).map(String::from);
        let audio_name = name.as_deref().is_some_and(|n| {
            let l = n.to_lowercase();
            [".wav", ".mp3", ".m4a", ".ogg", ".oga", ".opus", ".flac", ".aac", ".webm", ".amr", ".3gp"].iter().any(|x| l.ends_with(x))
        });
        if id.is_empty() || kind == "document" && !mime.as_deref().is_some_and(|t| t.starts_with("audio/")) && !audio_name {
            continue;
        }
        return Some(FileRef { id, kind: kind.into(), name, mime, size: f.get("file_size").and_then(Value::as_u64) });
    }
    None
}

pub const MEDIA_KEYS: &[&str] = &["voice", "audio", "photo", "document", "video", "video_note", "animation", "sticker", "location", "venue", "contact", "poll"];
/// Update types zerobrain handles (Telegram getUpdates / setWebhook allowed_updates).
pub const ALLOWED_UPDATES: &[&str] = &["message", "edited_message", "callback_query"];

fn owner_chat(chat: Option<&Value>, user_id: i64) -> bool {
    chat.and_then(|c| c.get("type")).and_then(Value::as_str) == Some("private") && chat.and_then(|c| c.get("id")).and_then(Value::as_i64) == Some(user_id)
}

pub fn extract_text(update: &Value, user_id: i64) -> Option<String> {
    extract(update, user_id).map(|i| i.text)
}

pub fn extract(update: &Value, user_id: i64) -> Option<Incoming> {
    if let Some(cq) = update.get("callback_query") {
        if cq.pointer("/from/id")?.as_i64()? != user_id {
            return None;
        }
        if let Some(m) = cq.get("message") {
            if !owner_chat(m.get("chat"), user_id) {
                return None;
            }
        }
        let text = cq.get("data").and_then(Value::as_str).unwrap_or("").to_string();
        let id = cq.get("id").map(|v| v.as_str().map(String::from).unwrap_or_else(|| v.to_string())).unwrap_or_default();
        return Some(Incoming { text, forwarded: false, edited: false, media: None, callback: Some(id), file: None, photo: None });
    }
    let (m, edited) = match update.get("message") {
        Some(m) => (m, false),
        None => (update.get("edited_message")?, true),
    };
    if m.pointer("/from/id")?.as_i64()? != user_id || !owner_chat(m.get("chat"), user_id) {
        return None;
    }
    let media = MEDIA_KEYS.iter().find(|k| m.get(**k).is_some()).map(|k| k.to_string());
    let text = m.get("text").or_else(|| m.get("caption")).and_then(Value::as_str).unwrap_or("").to_string();
    if text.is_empty() && media.is_none() {
        return None; // service messages (pins, joins...) carry nothing to act on
    }
    let forwarded = ["forward_origin", "forward_from", "forward_date", "forward_from_chat", "forward_sender_name", "is_automatic_forward"]
        .iter()
        .any(|k| m.get(*k).is_some());
    let file = audio_file(m).or_else(|| m.get("reply_to_message").and_then(audio_file));
    let photo = photo_file(m);
    Some(Incoming { text, forwarded, edited, media, callback: None, file, photo })
}

/// How an attachment kind reads in a sentence ("voice" -> "voice note").
pub fn media_name(kind: &str) -> String {
    match kind {
        "voice" => "voice note".into(),
        "video_note" => "video message".into(),
        "animation" => "GIF".into(),
        k => k.replace('_', " "),
    }
}

/// The reply to a forwarded message: the same refusal the cloud Worker gives.
pub const FORWARD_REFUSAL: &str = "Forwarded messages are not acted on. Copy the text into your own message if you want me to work on it.";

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
        let (poll_base, edge_key) = match edge {
            None => (base.clone(), None),
            Some((url, key)) => (format!("{}/edge", url.trim_end_matches('/')), Some(key.to_string())),
        };
        Ok(Telegram { http, base, poll_base, edge_key, chat_id: user_id })
    }

    /// True when updates come from the zerobrain-edge Worker.
    pub fn via_edge(&self) -> bool {
        self.edge_key.is_some()
    }

    fn with_key(&self, rb: reqwest::RequestBuilder) -> reqwest::RequestBuilder {
        match &self.edge_key {
            Some(k) => rb.header("x-edge-key", k),
            None => rb,
        }
    }

    /// The brain's heartbeat to the Worker (proves zerobrain itself, not just its poller, is alive). Returns the
    /// cloud's own replies with an id above `after`, so the laptop's memory has the whole conversation.
    /// The cloud's replies since `after`, and whether the owner tapped 🎓 Claude teach since the last beat.
    /// The third value is the cloud's /stop state when it says: (stopped, when it was set, ms).
    pub async fn heartbeat(&self, after: i64) -> Result<(Vec<Value>, bool, Option<(bool, i64)>)> {
        if !self.via_edge() {
            return Ok((vec![], false, None));
        }
        let v: Value = self
            .with_key(self.http.post(format!("{}/heartbeat", self.poll_base)))
            .timeout(Duration::from_secs(20))
            .json(&json!({ "after": after }))
            .send()
            .await
            .map_err(|e| anyhow!("edge heartbeat failed: {}", e.without_url()))?
            .json()
            .await
            .map_err(|e| anyhow!("edge heartbeat bad body: {}", e.without_url()))?;
        if v["ok"] != true {
            return Err(anyhow!("edge heartbeat refused: {}", v["description"]));
        }
        let stop = v["stopped"].as_bool().map(|s| (s, v["stop_at"].as_i64().unwrap_or(0)));
        Ok((v["log"].as_array().cloned().unwrap_or_default(), v["teach"] == true, stop))
    }

    /// Stops the spinner on an inline button the owner pressed (best effort).
    pub async fn answer_callback(&self, id: &str) {
        let _ = self.http.post(format!("{}/answerCallbackQuery", self.base)).timeout(Duration::from_secs(10)).json(&json!({ "callback_query_id": id })).send().await;
    }

    /// Long-poll. Returns raw updates; the caller advances the offset.
    pub async fn get_updates(&self, offset: i64) -> Result<Vec<Value>> {
        let v: Value = self
            .with_key(self.http.post(format!("{}/getUpdates", self.poll_base)))
            .timeout(Duration::from_secs(70))
            // the Worker caps its long poll at 25 s; Telegram allows 50
            .json(&json!({"offset": offset, "timeout": if self.via_edge() { 25 } else { 50 }, "allowed_updates": ALLOWED_UPDATES}))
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
        let mut attempt = 0;
        loop {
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
            // Telegram's flood control: wait as long as it asks (up to 30 s), at most twice, instead of losing the reply
            match flood_wait(st.as_u16(), &text) {
                Some(secs) if attempt < 2 => {
                    attempt += 1;
                    tokio::time::sleep(Duration::from_secs(secs)).await;
                }
                _ => return Ok((st, text)),
            }
        }
    }
}

/// Seconds to wait before sending again, when Telegram answered 429 with a `retry_after` of at most 30 s.
pub fn flood_wait(status: u16, body: &str) -> Option<u64> {
    if status != 429 {
        return None;
    }
    let v: Value = serde_json::from_str(body).ok()?;
    let secs = v.pointer("/parameters/retry_after").and_then(Value::as_u64).unwrap_or(1);
    (secs <= 30).then_some(secs.max(1))
}

/// The ids of approval prompts in a message: only the two lines zerobrain itself writes
/// ("/approve ID | /deny ID" and "/approve ID to run exactly this, or /deny ID."), at most 5.
pub fn approval_ids(text: &str) -> Vec<String> {
    let ok = |id: &str| !id.is_empty() && id.len() <= 40 && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_');
    let mut ids: Vec<String> = Vec::new();
    for line in text.lines() {
        let l = line.trim();
        let id = if let Some(rest) = l.strip_prefix("/approve ") {
            let id = rest.split_whitespace().next().unwrap_or("");
            let agent_form = rest == format!("{id} | /deny {id}");
            let task_form = rest == format!("{id} to run exactly this, or /deny {id}.");
            if agent_form || task_form { id } else { "" }
        } else if l.contains("to run exactly this, or /deny ") {
            // review_text puts the line after a blank line inside a longer message
            let after = l.split("/approve ").nth(1).unwrap_or("");
            let id = after.split_whitespace().next().unwrap_or("");
            if after == format!("{id} to run exactly this, or /deny {id}.") { id } else { "" }
        } else {
            ""
        };
        if ok(id) && !ids.iter().any(|x| x == id) && ids.len() < 5 {
            ids.push(id.to_string());
        }
    }
    ids
}

/// Approve / Deny buttons for the approval prompts in `text`. A press arrives as the owner's own
/// "/approve ID" (callback data), so it goes through exactly the same checks as a typed command.
pub fn approval_keyboard(text: &str) -> Option<Value> {
    let ids = approval_ids(text);
    if ids.is_empty() {
        return None;
    }
    let one = ids.len() == 1;
    let rows: Vec<Value> = ids
        .iter()
        .map(|id| {
            let (a, d) = if one { ("Approve".to_string(), "Deny".to_string()) } else { (format!("Approve {id}"), format!("Deny {id}")) };
            json!([{"text": a, "callback_data": format!("/approve {id}")}, {"text": d, "callback_data": format!("/deny {id}")}])
        })
        .collect();
    Some(json!({ "inline_keyboard": rows }))
}

/// 👍 / 👎 under a finished job of the owner's ("✅ TASK-… COMPLETED"), so rating it is one tap. A press
/// arrives as "/good TASK-…" or "/bad TASK-…": a person's verdict on the engine that ran the job.
pub fn rating_keyboard(text: &str) -> Option<Value> {
    let first = text.lines().next()?;
    let mut w = first.split(' ');
    let (icon, id, status) = (w.next()?, w.next()?, w.next()?);
    let ok_id = id.starts_with("TASK-") && id.len() <= 40 && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-');
    if w.next().is_some() || !matches!((icon, status), ("✅", "COMPLETED") | ("❌", "FAILED")) || !ok_id {
        return None;
    }
    Some(json!({ "inline_keyboard": [[
        {"text": "👍 Good", "callback_data": format!("/good {id}")},
        {"text": "👎 Not right", "callback_data": format!("/bad {id}")}
    ]] }))
}

impl Telegram {
    /// Sends `text` in parts; `keyboard` goes under the last part, after the whole message was read.
    async fn send_parts(&self, text: &str, keyboard: Option<Value>) -> Result<()> {
        // 3500 leaves room for the tags the formatting adds (Telegram's limit is 4096)
        let parts = split_message(text, 3500);
        let last = parts.len().saturating_sub(1);
        for (i, part) in parts.into_iter().enumerate() {
            let html = crate::tgformat::to_html(&part);
            let mut body = json!({"chat_id": self.chat_id, "text": html, "parse_mode": "HTML", "disable_web_page_preview": true});
            if let (true, Some(k)) = (i == last, &keyboard) {
                body["reply_markup"] = crate::tgformat::look_markup(k);
            }
            let r = self.post_message(body.clone()).await?;
            if r.0.is_success() {
                continue;
            }
            // Telegram refused the formatting: send the same words without marks rather than fail
            if r.0.as_u16() == 400 && r.1.contains("parse entities") {
                let mut plain = json!({"chat_id": self.chat_id, "text": crate::tgformat::plain(&part), "disable_web_page_preview": true});
                if let Some(m) = body.get("reply_markup") {
                    plain["reply_markup"] = m.clone();
                }
                let p = self.post_message(plain).await?;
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

/// Telegram lets a bot download files of at most 20 MB.
pub const MAX_DOWNLOAD_BYTES: u64 = 20 * 1024 * 1024;

#[async_trait]
impl Notifier for Telegram {
    async fn send(&self, text: &str) -> Result<()> {
        self.send_parts(text, approval_keyboard(text).or_else(|| rating_keyboard(text))).await
    }

    async fn send_with_buttons(&self, text: &str, keyboard: &Value) -> Result<()> {
        self.send_parts(text, Some(keyboard.clone())).await
    }

    async fn send_file(&self, path: &std::path::Path, caption: &str) -> Result<()> {
        let bytes = tokio::fs::read(path).await.map_err(|e| anyhow!("could not read {}: {e}", path.display()))?;
        let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("notes.md").to_string();
        let boundary = crate::meetings::boundary();
        let chat = self.chat_id.to_string();
        let cap: String = caption.chars().take(1000).collect();
        let body = crate::meetings::multipart(&boundary, &[("chat_id", &chat), ("caption", &cap)], ("document", &name, "text/markdown", &bytes));
        let r = self
            .http
            .post(format!("{}/sendDocument", self.base))
            .timeout(Duration::from_secs(60))
            .header("content-type", format!("multipart/form-data; boundary={boundary}"))
            .body(body)
            .send()
            .await
            .map_err(|e| anyhow!("telegram file send failed: {}", e.without_url()))?;
        if !r.status().is_success() {
            return Err(anyhow!("telegram file send HTTP {}", r.status()));
        }
        Ok(())
    }

    async fn send_photos(&self, files: &[std::path::PathBuf]) -> Result<()> {
        if files.is_empty() || files.len() > 10 {
            return Err(anyhow!("Telegram shows 1 to 10 pictures at a time"));
        }
        let mut parts: Vec<(String, String, Vec<u8>)> = Vec::new();
        for (i, f) in files.iter().enumerate() {
            let bytes = tokio::fs::read(f).await.map_err(|e| anyhow!("could not read {}: {e}", f.display()))?;
            parts.push((format!("p{i}"), format!("{:02}.jpg", i + 1), bytes));
        }
        let chat = self.chat_id.to_string();
        let boundary = crate::meetings::boundary();
        let (method, body) = if parts.len() == 1 {
            let (_, name, bytes) = &parts[0];
            ("sendPhoto", multipart_files(&boundary, &[("chat_id", &chat)], &[("photo", name, bytes)]))
        } else {
            let media: Vec<Value> = parts.iter().map(|(field, _, _)| json!({"type": "photo", "media": format!("attach://{field}")})).collect();
            let media = media_json(&media);
            let files: Vec<(&str, &str, &[u8])> = parts.iter().map(|(f, n, b)| (f.as_str(), n.as_str(), b.as_slice())).collect();
            ("sendMediaGroup", multipart_files(&boundary, &[("chat_id", &chat), ("media", &media)], &files))
        };
        let r = self
            .http
            .post(format!("{}/{method}", self.base))
            .timeout(Duration::from_secs(120))
            .header("content-type", format!("multipart/form-data; boundary={boundary}"))
            .body(body)
            .send()
            .await
            .map_err(|e| anyhow!("telegram picture send failed: {}", e.without_url()))?;
        if !r.status().is_success() {
            return Err(anyhow!("telegram picture send HTTP {}", r.status()));
        }
        Ok(())
    }

    async fn download(&self, file_id: &str, dest: &std::path::Path) -> Result<u64> {
        let v: Value = self
            .http
            .post(format!("{}/getFile", self.base))
            .timeout(Duration::from_secs(30))
            .json(&json!({ "file_id": file_id }))
            .send()
            .await
            .map_err(|e| anyhow!("telegram getFile failed: {}", e.without_url()))?
            .json()
            .await
            .map_err(|e| anyhow!("telegram getFile bad body: {}", e.without_url()))?;
        if v["ok"] != true {
            // the usual reason: over the 20 MB a bot may download
            return Err(anyhow!("Telegram would not hand over the file ({})", v["description"].as_str().unwrap_or("no reason given")));
        }
        let path = v.pointer("/result/file_path").and_then(Value::as_str).ok_or_else(|| anyhow!("Telegram gave no file path"))?;
        let file_base = self.base.replacen("/bot", "/file/bot", 1);
        let bytes = self
            .http
            .get(format!("{file_base}/{path}"))
            .timeout(Duration::from_secs(300))
            .send()
            .await
            .map_err(|e| anyhow!("telegram file download failed: {}", e.without_url()))?
            .error_for_status()
            .map_err(|e| anyhow!("telegram file download failed: {}", e.without_url()))?
            .bytes()
            .await
            .map_err(|e| anyhow!("telegram file download cut off: {}", e.without_url()))?;
        if let Some(p) = dest.parent() {
            std::fs::create_dir_all(p)?;
        }
        std::fs::write(dest, &bytes)?;
        Ok(bytes.len() as u64)
    }
}

fn media_json(v: &[Value]) -> String {
    serde_json::to_string(v).unwrap_or_else(|_| "[]".into())
}

/// multipart/form-data with several JPEG files (Telegram's sendMediaGroup takes them as attach://<field>).
pub fn multipart_files(boundary: &str, fields: &[(&str, &str)], files: &[(&str, &str, &[u8])]) -> Vec<u8> {
    let mut b: Vec<u8> = Vec::new();
    for (k, v) in fields {
        b.extend_from_slice(format!("--{boundary}\r\nContent-Disposition: form-data; name=\"{k}\"\r\n\r\n{v}\r\n").as_bytes());
    }
    for (field, name, bytes) in files {
        let name = name.replace(['"', '\r', '\n'], "_");
        b.extend_from_slice(format!("--{boundary}\r\nContent-Disposition: form-data; name=\"{field}\"; filename=\"{name}\"\r\nContent-Type: image/jpeg\r\n\r\n").as_bytes());
        b.extend_from_slice(bytes);
        b.extend_from_slice(b"\r\n");
    }
    b.extend_from_slice(format!("--{boundary}--\r\n").as_bytes());
    b
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn flood_control_waits_only_when_telegram_asks_briefly() {
        assert_eq!(flood_wait(429, r#"{"ok":false,"error_code":429,"parameters":{"retry_after":5}}"#), Some(5));
        assert_eq!(flood_wait(429, r#"{"ok":false,"parameters":{"retry_after":0}}"#), Some(1));
        assert_eq!(flood_wait(429, r#"{"ok":false,"parameters":{"retry_after":600}}"#), None, "a long ban is not waited out");
        assert_eq!(flood_wait(400, r#"{"ok":false}"#), None);
        assert_eq!(flood_wait(429, "not json"), None);
    }

    #[test]
    fn approval_prompts_get_buttons() {
        let agent = "Sure, I'll send it.\n⏳ needs your approval: email_send {\"to\":\"sam\"}\n/approve CAP-4 | /deny CAP-4";
        let k = approval_keyboard(agent).unwrap();
        assert_eq!(k["inline_keyboard"][0][0]["callback_data"], "/approve CAP-4");
        assert_eq!(k["inline_keyboard"][0][1]["callback_data"], "/deny CAP-4");
        assert_eq!(k["inline_keyboard"][0][0]["text"], "Approve");
        let task = "🔐 why (T-12):\nWorkspace: x\n\n/approve T-12 to run exactly this, or /deny T-12.";
        assert_eq!(approval_ids(task), vec!["T-12"]);
        let two = format!("{agent}\n⏳ needs your approval: computer_run {{}}\n/approve CAP-5 | /deny CAP-5");
        let k = approval_keyboard(&two).unwrap();
        assert_eq!(k["inline_keyboard"].as_array().unwrap().len(), 2);
        assert_eq!(k["inline_keyboard"][1][0]["text"], "Approve CAP-5");
    }

    #[test]
    fn other_mentions_of_approve_get_no_buttons() {
        assert!(approval_keyboard("Reply /approve CAP-1 when ready").is_none());
        assert!(approval_keyboard("/approve CAP-1 | /deny CAP-2").is_none(), "mismatched ids");
        assert!(approval_keyboard("/approve CAP-1; rm -rf | /deny CAP-1; rm -rf").is_none());
        assert!(approval_keyboard("no approvals here").is_none());
        let k = rating_keyboard("✅ TASK-20261224-100000 COMPLETED\nfixed the test").unwrap();
        assert_eq!(k["inline_keyboard"][0][0]["callback_data"], "/good TASK-20261224-100000");
        assert_eq!(k["inline_keyboard"][0][1]["callback_data"], "/bad TASK-20261224-100000");
        assert!(rating_keyboard("❌ TASK-20261224-100000 FAILED\nx").is_some());
        assert!(rating_keyboard("✅ [from Claude, not one of your requests] TASK-20261224-100000 COMPLETED").is_none(), "only his own jobs");
        assert!(rating_keyboard("✅ TASK-1;rm COMPLETED").is_none());
    }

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
        assert_eq!(extract_text(&upd(42, 42, "private", None), me), None, "nothing to act on");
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
        assert_eq!(e.poll_base, "https://e.workers.dev/edge", "the key is never part of a URL");
        assert_eq!(e.edge_key.as_deref(), Some("0123456789abcdef"));
        assert_eq!(e.base, "https://api.telegram.org/bot123:abc");
    }

    #[test]
    fn media_edits_and_buttons_from_the_owner_pass() {
        let mut v = upd(42, 42, "private", None);
        v["message"]["voice"] = json!({"file_id": "x"});
        assert_eq!(extract(&v, 42).unwrap().media.as_deref(), Some("voice"));
        let mut p = upd(42, 42, "private", None);
        p["message"]["photo"] = json!([{}]);
        p["message"]["caption"] = json!("this plot?");
        let i = extract(&p, 42).unwrap();
        assert_eq!((i.text.as_str(), i.media.as_deref()), ("this plot?", Some("photo")));
        let ed = json!({"update_id": 3, "edited_message": {"from":{"id":42},"chat":{"id":42,"type":"private"},"text":"fixed"}});
        let i = extract(&ed, 42).unwrap();
        assert!(i.edited && i.text == "fixed");
        let cq = |from: i64, chat: i64| json!({"update_id": 4, "callback_query": {"id": "cb1", "from": {"id": from}, "data": "approve:1", "message": {"chat": {"id": chat, "type": "private"}}}});
        let i = extract(&cq(42, 42), 42).unwrap();
        assert_eq!((i.text.as_str(), i.callback.as_deref()), ("approve:1", Some("cb1")));
        assert!(extract(&cq(7, 42), 42).is_none(), "stranger's button");
        assert!(extract(&cq(42, -100), 42).is_none(), "button in a group");
        let mut s = upd(7, 7, "private", None);
        s["message"]["voice"] = json!({});
        assert!(extract(&s, 42).is_none(), "stranger's voice note");
    }

    #[test]
    fn audio_files_and_replies_to_them_are_picked_up() {
        let mut v = upd(42, 42, "private", None);
        v["message"]["voice"] = json!({"file_id": "V1", "file_size": 1200, "mime_type": "audio/ogg"});
        v["message"]["caption"] = json!("notes");
        let f = extract(&v, 42).unwrap().file.unwrap();
        assert_eq!((f.id.as_str(), f.kind.as_str(), f.size), ("V1", "voice", Some(1200)));
        let mut d = upd(42, 42, "private", None);
        d["message"]["document"] = json!({"file_id": "D1", "file_name": "call.m4a"});
        assert_eq!(extract(&d, 42).unwrap().file.unwrap().id, "D1");
        let mut pdf = upd(42, 42, "private", None);
        pdf["message"]["document"] = json!({"file_id": "P1", "file_name": "deck.pdf", "mime_type": "application/pdf"});
        assert!(extract(&pdf, 42).unwrap().file.is_none(), "a PDF is not a recording");
        let mut r = upd(42, 42, "private", Some("/notes"));
        r["message"]["reply_to_message"] = json!({"audio": {"file_id": "A1", "file_name": "x.mp3"}});
        assert_eq!(extract(&r, 42).unwrap().file.unwrap().id, "A1", "/notes as a reply to a recording");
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

    #[test]
    fn pictures_go_as_one_multipart_body_with_each_file_named() {
        let b = multipart_files("BND", &[("chat_id", "42"), ("media", "[]")], &[("p0", "01.jpg", b"\xff\xd8a"), ("p1", "02.jpg", b"\xff\xd8b")]);
        let t = String::from_utf8_lossy(&b);
        assert!(t.contains("name=\"p0\"; filename=\"01.jpg\"\r\nContent-Type: image/jpeg"));
        assert!(t.contains("name=\"p1\"; filename=\"02.jpg\""));
        assert!(t.ends_with("--BND--\r\n"));
    }
    #[test]
    fn the_largest_photo_size_is_the_one_kept() {
        let mut v = json!({"update_id": 1, "message": {"message_id": 1, "from": {"id": 42}, "chat": {"id": 42, "type": "private"}, "caption": "library gulshan lake",
            "photo": [{"file_id": "small", "width": 90, "file_size": 900}, {"file_id": "big", "width": 1280, "file_size": 99000}]}});
        let i = extract(&v, 42).unwrap();
        assert_eq!((i.text.as_str(), i.photo.unwrap().id.as_str()), ("library gulshan lake", "big"));
        v["message"].as_object_mut().unwrap().remove("photo");
        v["message"]["document"] = json!({"file_id": "D", "mime_type": "image/png", "file_name": "lake.png"});
        assert_eq!(extract(&v, 42).unwrap().photo.unwrap().id, "D");
        v["message"]["document"]["mime_type"] = json!("application/pdf");
        assert!(extract(&v, 42).unwrap().photo.is_none());
    }
}
