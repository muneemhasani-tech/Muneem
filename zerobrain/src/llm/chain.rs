//! Free-tier resilience: several models tried in order. Each Gemini model has its own daily free quota, so
//! when one is used up (or overloaded) the next one answers. A model whose daily quota is gone is skipped
//! for an hour instead of being asked again on every message.

use super::{cold_start_of, is_quota_exhausted, ChatRequest, LlmProvider, Message};
use anyhow::{anyhow, Result};
use async_trait::async_trait;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

pub const QUOTA_SKIP: Duration = Duration::from_secs(3600);

pub struct ModelChain {
    links: Vec<(String, Arc<dyn LlmProvider>)>,
    skip_until: Mutex<Vec<Option<Instant>>>,
    skip_for: Duration,
    last: Mutex<Option<String>>,
}

impl ModelChain {
    pub fn new(links: Vec<(String, Arc<dyn LlmProvider>)>) -> ModelChain {
        ModelChain::with_skip(links, QUOTA_SKIP)
    }

    pub fn with_skip(links: Vec<(String, Arc<dyn LlmProvider>)>, skip_for: Duration) -> ModelChain {
        assert!(!links.is_empty(), "a model chain needs at least one model");
        let n = links.len();
        ModelChain { links, skip_until: Mutex::new(vec![None; n]), skip_for, last: Mutex::new(None) }
    }

    pub fn names(&self) -> Vec<&str> {
        self.links.iter().map(|(n, _)| n.as_str()).collect()
    }
}

/// One provider for a model list on the main endpoint, followed by any backup provider's models
/// (e.g. Z.ai's free GLM-4.7-Flash): the first model that answers wins.
pub fn build(
    http: &reqwest::Client,
    base_url: &str,
    api_key: &str,
    list: &str,
    backup: Option<&crate::config::BackupLlm>,
) -> Result<Arc<dyn LlmProvider>> {
    use super::openai_compat::OpenAiCompat;
    let names = parse_models(list);
    if names.is_empty() {
        return Err(anyhow!("LLM_MODEL / LLM_MODEL_LIGHT name no model"));
    }
    let backup_names: Vec<String> = backup.map(|b| parse_models(&b.models)).unwrap_or_default();
    if names.len() == 1 && backup_names.is_empty() {
        return Ok(Arc::new(OpenAiCompat::new(http.clone(), base_url, api_key, &names[0])?));
    }
    let mut links: Vec<(String, Arc<dyn LlmProvider>)> = Vec::new();
    for n in names {
        links.push((n.clone(), Arc::new(OpenAiCompat::new(http.clone(), base_url, api_key, &n)?.with_attempts(2))));
    }
    if let Some(b) = backup {
        for n in backup_names {
            links.push((format!("backup:{n}"), Arc::new(OpenAiCompat::new(http.clone(), &b.base_url, &b.api_key, &n)?.with_attempts(2))));
        }
    }
    Ok(Arc::new(ModelChain::new(links)))
}

/// "a, b ,c" -> ["a","b","c"] (empty items dropped).
pub fn parse_models(list: &str) -> Vec<String> {
    list.split(',').map(str::trim).filter(|s| !s.is_empty()).map(String::from).collect()
}

#[async_trait]
impl LlmProvider for ModelChain {
    fn last_model(&self) -> Option<String> {
        self.last.lock().unwrap().clone()
    }
    async fn chat(&self, req: ChatRequest) -> Result<Message> {
        let now = Instant::now();
        let skipped: Vec<bool> = self.skip_until.lock().unwrap().iter().map(|s| s.is_some_and(|t| t > now)).collect();
        let mut errors: Vec<String> = Vec::new();
        // all models skipped: try them anyway rather than fail without asking (a quota may have reset)
        let all_skipped = skipped.iter().all(|s| *s);
        for (i, (name, llm)) in self.links.iter().enumerate() {
            if skipped[i] && !all_skipped {
                continue;
            }
            match llm.chat(req.clone()).await {
                Ok(m) => {
                    self.skip_until.lock().unwrap()[i] = None;
                    *self.last.lock().unwrap() = Some(name.clone());
                    return Ok(m);
                }
                // a loading local model is not a failure to route around: the caller says "warming up"
                Err(e) if cold_start_of(&e).is_some() => return Err(e),
                Err(e) => {
                    if is_quota_exhausted(&e) {
                        self.skip_until.lock().unwrap()[i] = Some(Instant::now() + self.skip_for);
                        eprintln!("model chain: {name} daily quota used up; skipping it for {} min", self.skip_for.as_secs() / 60);
                    }
                    errors.push(format!("{name}: {e}"));
                }
            }
        }
        Err(anyhow!("no model answered ({})", errors.join("; ")))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::llm::{ColdStart, QuotaExhausted};

    struct Fake {
        name: &'static str,
        mode: Mutex<&'static str>, // ok | quota | down | cold
        calls: Mutex<usize>,
    }
    impl Fake {
        fn new(name: &'static str, mode: &'static str) -> Arc<Fake> {
            Arc::new(Fake { name, mode: Mutex::new(mode), calls: Mutex::new(0) })
        }
        fn calls(&self) -> usize {
            *self.calls.lock().unwrap()
        }
    }
    #[async_trait]
    impl LlmProvider for Fake {
        async fn chat(&self, _req: ChatRequest) -> Result<Message> {
            *self.calls.lock().unwrap() += 1;
            match *self.mode.lock().unwrap() {
                "ok" => Ok(Message::new("assistant", self.name)),
                "quota" => Err(anyhow::Error::new(QuotaExhausted).context("quota")),
                "cold" => Err(anyhow::Error::new(ColdStart { retry_after_secs: 60 })),
                _ => Err(anyhow!("503 after retries")),
            }
        }
    }
    fn chain(fakes: &[&Arc<Fake>]) -> ModelChain {
        ModelChain::new(fakes.iter().map(|f| (f.name.to_string(), (*f).clone() as Arc<dyn LlmProvider>)).collect())
    }

    #[tokio::test]
    async fn first_model_answers_when_it_can() {
        let (a, b) = (Fake::new("a", "ok"), Fake::new("b", "ok"));
        assert_eq!(chain(&[&a, &b]).chat(ChatRequest::default()).await.unwrap().content, "a");
        assert_eq!((a.calls(), b.calls()), (1, 0));
    }

    #[tokio::test]
    async fn used_up_model_is_skipped_for_an_hour() {
        let (a, b) = (Fake::new("a", "quota"), Fake::new("b", "ok"));
        let c = chain(&[&a, &b]);
        assert_eq!(c.chat(ChatRequest::default()).await.unwrap().content, "b");
        assert_eq!(c.chat(ChatRequest::default()).await.unwrap().content, "b");
        assert_eq!(a.calls(), 1, "not asked again while its quota is gone");
    }

    #[tokio::test]
    async fn overloaded_model_falls_through_but_is_asked_again_next_time() {
        let (a, b) = (Fake::new("a", "down"), Fake::new("b", "ok"));
        let c = chain(&[&a, &b]);
        assert_eq!(c.chat(ChatRequest::default()).await.unwrap().content, "b");
        *a.mode.lock().unwrap() = "ok";
        assert_eq!(c.chat(ChatRequest::default()).await.unwrap().content, "a");
    }

    #[tokio::test]
    async fn cold_start_is_returned_not_routed_around() {
        let (a, b) = (Fake::new("a", "cold"), Fake::new("b", "ok"));
        let e = chain(&[&a, &b]).chat(ChatRequest::default()).await.unwrap_err();
        assert!(cold_start_of(&e).is_some());
        assert_eq!(b.calls(), 0);
    }

    #[tokio::test]
    async fn all_used_up_still_tries_and_reports_every_model() {
        let (a, b) = (Fake::new("a", "quota"), Fake::new("b", "quota"));
        let c = chain(&[&a, &b]);
        let e = c.chat(ChatRequest::default()).await.unwrap_err().to_string();
        assert!(e.contains("a:") && e.contains("b:"), "{e}");
        // both skipped now: the next call still tries them (a quota may have reset) instead of failing blind
        *b.mode.lock().unwrap() = "ok";
        assert_eq!(c.chat(ChatRequest::default()).await.unwrap().content, "b");
    }

    #[test]
    fn model_lists_parse() {
        assert_eq!(parse_models(" a, b ,,c "), vec!["a", "b", "c"]);
        assert!(parse_models(" , ").is_empty());
    }
}
