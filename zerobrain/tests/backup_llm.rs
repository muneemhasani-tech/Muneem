//! Backup provider: when every main (Gemini) model has used up its free daily quota, or the main endpoint is
//! down, the chain asks the backup endpoint (Z.ai's free GLM-4.7-Flash in real use) with its own key.

use serde_json::{json, Value};
use std::sync::{Arc, Mutex};
use zerobrain::config::BackupLlm;
use zerobrain::llm::{ChatRequest, Message};
use zerobrain::router::http;

#[derive(Default)]
struct Seen {
    models: Vec<String>,
    auth: Vec<String>,
    bodies: Vec<Value>,
}

/// mode: "quota" = Gemini-style daily quota 429, "down" = 500, "ok" = answers with `answer`
async fn mock(mode: &'static str, answer: &'static str, seen: Arc<Mutex<Seen>>) -> String {
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = l.local_addr().unwrap();
    tokio::spawn(http::serve(l, Arc::new(move |req: http::Request| {
        let seen = seen.clone();
        async move {
            if req.method != "POST" || req.path != "/chat/completions" {
                return http::Response::error(404, "nope");
            }
            let body: Value = serde_json::from_slice(&req.body).unwrap();
            let mut s = seen.lock().unwrap();
            s.models.push(body["model"].as_str().unwrap_or("").to_string());
            s.auth.push(req.headers.iter().find(|(k, _)| k.eq_ignore_ascii_case("authorization")).map(|(_, v)| v.clone()).unwrap_or_default());
            s.bodies.push(body);
            match mode {
                "quota" => http::Response::json(429, &json!({"error": {"code": 429, "details": [{"quotaId": "GenerateRequestsPerDayPerProjectPerModel-FreeTier"}]}})),
                "down" => http::Response::error(500, "down"),
                _ => http::Response::json(200, &json!({"choices": [{"index": 0, "message": {"role": "assistant", "content": answer}, "finish_reason": "stop"}]})),
            }
        }
    })));
    format!("http://{addr}")
}

fn backup(base: &str) -> BackupLlm {
    BackupLlm { base_url: base.into(), api_key: "zai-test-key-0123456789".into(), models: "glm-4.7-flash".into() }
}

fn ask() -> ChatRequest {
    ChatRequest { messages: vec![Message::new("user", "hi")], ..Default::default() }
}

#[tokio::test]
async fn gemini_answers_first_and_backup_is_not_asked() {
    let (g, z) = (Arc::new(Mutex::new(Seen::default())), Arc::new(Mutex::new(Seen::default())));
    let gb = mock("ok", "from-gemini", g.clone()).await;
    let zb = mock("ok", "from-glm", z.clone()).await;
    let b = backup(&zb);
    let llm = zerobrain::llm::chain::build(&reqwest::Client::new(), &gb, "gemini-key-0123456789", "gemini-a,gemini-b", Some(&b)).unwrap();
    assert_eq!(llm.chat(ask()).await.unwrap().content, "from-gemini");
    assert!(z.lock().unwrap().models.is_empty(), "backup must not be called while Gemini answers");
}

#[tokio::test]
async fn backup_answers_when_every_gemini_model_is_used_up_with_its_own_key_and_model() {
    let (g, z) = (Arc::new(Mutex::new(Seen::default())), Arc::new(Mutex::new(Seen::default())));
    let gb = mock("quota", "", g.clone()).await;
    let zb = mock("ok", "from-glm", z.clone()).await;
    let b = backup(&zb);
    let llm = zerobrain::llm::chain::build(&reqwest::Client::new(), &gb, "gemini-key-0123456789", "gemini-a,gemini-b", Some(&b)).unwrap();
    assert_eq!(llm.chat(ask()).await.unwrap().content, "from-glm");
    assert_eq!(llm.last_model().as_deref(), Some("backup:glm-4.7-flash"));
    assert_eq!(g.lock().unwrap().models, vec!["gemini-a", "gemini-b"]);
    let z = z.lock().unwrap();
    assert_eq!(z.models, vec!["glm-4.7-flash"]);
    assert_eq!(z.auth, vec!["Bearer zai-test-key-0123456789"], "backup uses its own key, never Gemini's");
    // used-up Gemini models are skipped for an hour: the next message goes straight to the backup
    drop(z);
    assert_eq!(llm.chat(ask()).await.unwrap().content, "from-glm");
    assert_eq!(g.lock().unwrap().models.len(), 2);
}

#[tokio::test]
async fn backup_answers_when_the_main_endpoint_is_down_and_tool_calls_still_go_through() {
    let (g, z) = (Arc::new(Mutex::new(Seen::default())), Arc::new(Mutex::new(Seen::default())));
    let gb = mock("down", "", g.clone()).await;
    let zb = mock("ok", "from-glm", z.clone()).await;
    let b = backup(&zb);
    let llm = zerobrain::llm::chain::build(&reqwest::Client::new(), &gb, "k-0123456789", "gemini-a", Some(&b)).unwrap();
    let mut req = ask();
    req.tools = vec![zerobrain::llm::ToolSpec { name: "status".into(), description: "bot status".into(), parameters: json!({"type": "object", "properties": {}}) }];
    assert_eq!(llm.chat(req).await.unwrap().content, "from-glm");
    assert_eq!(z.lock().unwrap().bodies[0]["tools"][0]["function"]["name"], "status");
}

#[tokio::test]
async fn no_backup_means_the_old_single_model_path() {
    let g = Arc::new(Mutex::new(Seen::default()));
    let gb = mock("ok", "from-gemini", g.clone()).await;
    let llm = zerobrain::llm::chain::build(&reqwest::Client::new(), &gb, "k-0123456789", "gemini-a", None).unwrap();
    assert_eq!(llm.chat(ask()).await.unwrap().content, "from-gemini");
    assert_eq!(llm.last_model().as_deref(), Some("gemini-a"));
}
