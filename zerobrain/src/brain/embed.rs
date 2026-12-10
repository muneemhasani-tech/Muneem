//! Local embeddings (meaning search) from a llama.cpp server on the laptop, reached directly or, from WSL,
//! through Windows' curl.exe. Used only to pick which of the owner's notes to show the model: it never writes.
//!
//! Optional everywhere: no embedder, a slow answer or any error means the caller falls back to word search.

use crate::router::{HttpUpstream, Upstream, WinCurlUpstream};
use anyhow::{anyhow, bail, Result};
use std::sync::Arc;
use std::time::Duration;

/// How a model expects queries and documents to be prefixed (each model card prescribes its own).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Style {
    /// EmbeddingGemma: "task: search result | query: ..." / "title: ... | text: ..."
    Gemma,
    /// Nomic Embed v1.5: "search_query: ..." / "search_document: ..."
    Nomic,
    Plain,
}

impl Style {
    pub fn parse(s: &str) -> Result<Style> {
        match s.trim().to_lowercase().as_str() {
            "gemma" | "embeddinggemma" => Ok(Style::Gemma),
            "nomic" => Ok(Style::Nomic),
            "plain" | "" => Ok(Style::Plain),
            o => bail!("embedding style '{o}'? (gemma | nomic | plain)"),
        }
    }
}

pub struct Embedder {
    up: Arc<dyn Upstream>,
    model: String,
    style: Style,
    timeout: Duration,
}

impl Embedder {
    /// `transport`: "http" (direct) or "wincurl" (from WSL through Windows' curl.exe).
    pub fn new(http: reqwest::Client, base: &str, transport: &str, model: &str, style: Style, timeout: Duration) -> Result<Embedder> {
        let up: Arc<dyn Upstream> = match transport {
            "http" | "" => Arc::new(HttpUpstream::new(http, base, None)),
            "wincurl" => Arc::new(WinCurlUpstream::new(base)),
            t => bail!("EMBED_TRANSPORT '{t}'? (http | wincurl)"),
        };
        Ok(Embedder { up, model: model.to_string(), style, timeout })
    }

    pub fn model(&self) -> &str {
        &self.model
    }

    pub fn query_text(&self, q: &str) -> String {
        match self.style {
            Style::Gemma => format!("task: search result | query: {q}"),
            Style::Nomic => format!("search_query: {q}"),
            Style::Plain => q.to_string(),
        }
    }

    pub fn doc_text(&self, title: &str, body: &str) -> String {
        let body: String = body.chars().take(1800).collect();
        match self.style {
            Style::Gemma => format!("title: {title} | text: {body}"),
            Style::Nomic => format!("search_document: {title}\n{body}"),
            Style::Plain => format!("{title}\n{body}"),
        }
    }

    pub fn with_timeout(&self, t: Duration) -> Embedder {
        Embedder { up: self.up.clone(), model: self.model.clone(), style: self.style, timeout: t }
    }

    /// One vector per input, in order.
    pub async fn embed(&self, inputs: &[String]) -> Result<Vec<Vec<f32>>> {
        if inputs.is_empty() {
            return Ok(vec![]);
        }
        let body = serde_json::to_vec(&serde_json::json!({ "model": self.model, "input": inputs }))?;
        let fut = self.up.post_json("/embeddings", &body, self.timeout);
        let (code, bytes) = tokio::time::timeout(self.timeout + Duration::from_secs(1), fut).await.map_err(|_| anyhow!("embeddings timed out"))??;
        if code != 200 {
            bail!("embeddings HTTP {code}: {}", String::from_utf8_lossy(&bytes).chars().take(200).collect::<String>());
        }
        parse_embeddings(&bytes, inputs.len())
    }
}

pub fn parse_embeddings(bytes: &[u8], n: usize) -> Result<Vec<Vec<f32>>> {
    let v: serde_json::Value = serde_json::from_slice(bytes)?;
    let data = v["data"].as_array().ok_or_else(|| anyhow!("embeddings: no data"))?;
    let mut out: Vec<(usize, Vec<f32>)> = data
        .iter()
        .enumerate()
        .map(|(i, d)| {
            let idx = d["index"].as_u64().map(|x| x as usize).unwrap_or(i);
            let e = d["embedding"].as_array().map(|a| a.iter().filter_map(|x| x.as_f64()).map(|x| x as f32).collect()).unwrap_or_default();
            (idx, e)
        })
        .collect();
    out.sort_by_key(|(i, _)| *i);
    if out.len() != n || out.iter().any(|(_, e)| e.is_empty()) {
        bail!("embeddings: expected {n} vectors, got {}", out.len());
    }
    Ok(out.into_iter().map(|(_, e)| e).collect())
}

pub fn cosine(a: &[f32], b: &[f32]) -> f32 {
    if a.len() != b.len() || a.is_empty() {
        return 0.0;
    }
    let (mut d, mut na, mut nb) = (0f32, 0f32, 0f32);
    for (x, y) in a.iter().zip(b) {
        d += x * y;
        na += x * x;
        nb += y * y;
    }
    if na == 0.0 || nb == 0.0 {
        0.0
    } else {
        d / (na.sqrt() * nb.sqrt())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vectors_come_back_in_input_order() {
        let body = br#"{"data":[{"index":1,"embedding":[0.0,1.0]},{"index":0,"embedding":[1.0,0.0]}]}"#;
        let v = parse_embeddings(body, 2).unwrap();
        assert_eq!(v[0], vec![1.0, 0.0]);
        assert!(parse_embeddings(body, 3).is_err());
    }

    #[test]
    fn cosine_basics() {
        assert!((cosine(&[1.0, 0.0], &[1.0, 0.0]) - 1.0).abs() < 1e-6);
        assert_eq!(cosine(&[1.0, 0.0], &[0.0, 1.0]), 0.0);
        assert_eq!(cosine(&[], &[]), 0.0);
    }

    #[test]
    fn prefixes_follow_the_model_card() {
        let e = Embedder::new(reqwest::Client::new(), "http://127.0.0.1:1/v1", "http", "m", Style::Gemma, Duration::from_secs(1)).unwrap();
        assert_eq!(e.query_text("q"), "task: search result | query: q");
        assert!(e.doc_text("T", "b").starts_with("title: T | text: b"));
        assert!(Style::parse("x").is_err());
    }
}
