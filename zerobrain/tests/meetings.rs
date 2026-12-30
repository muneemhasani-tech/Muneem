//! Meeting notes end to end (src/meetings.rs): recordings in the folder or from Telegram, a real subprocess for
//! whisper.cpp (a fake CLI script), Groq's Whisper against a local mock server, the summary through the router
//! with stand-in engines, the files, the memory fact and the Telegram message with its buttons.

use anyhow::Result;
use async_trait::async_trait;
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use zerobrain::agent::Agent;
use zerobrain::config::Config;
use zerobrain::daemon::Daemon;
use zerobrain::engines::{Engine, EngineLedger, Link, RoutedLlm};
use zerobrain::llm::{ChatRequest, LlmProvider, Message};
use zerobrain::meetings;
use zerobrain::memory::fs_bridge::FsBridge;
use zerobrain::notify::Notifier;
use zerobrain::router::http;
use zerobrain::scheduler::Scheduler;
use zerobrain::state::State;

const NOTES_JSON: &str = r#"{"title":"Stall booking","summary":["Stall 12 at the REHAB fair is ours","Deposit is 40k"],"decisions":["Take stall 12"],"action_items":[{"what":"Pay the deposit","owner":"Me","due":"2026-12-24"}]}"#;

/// A stand-in engine: scripted replies, then the fallback; every request kept.
struct Stand {
    replies: Mutex<VecDeque<String>>,
    fallback: String,
    seen: Mutex<Vec<ChatRequest>>,
}
impl Stand {
    fn new(replies: &[&str], fallback: &str) -> Arc<Stand> {
        Arc::new(Stand { replies: Mutex::new(replies.iter().map(|s| s.to_string()).collect()), fallback: fallback.into(), seen: Mutex::new(vec![]) })
    }
    fn calls(&self) -> usize {
        self.seen.lock().unwrap().len()
    }
    fn all_text(&self) -> String {
        self.seen.lock().unwrap().iter().flat_map(|r| r.messages.iter().map(|m| m.content.clone())).collect::<Vec<_>>().join("\n")
    }
}
#[async_trait]
impl LlmProvider for Stand {
    async fn chat(&self, req: ChatRequest) -> Result<Message> {
        self.seen.lock().unwrap().push(req);
        let r = self.replies.lock().unwrap().pop_front().unwrap_or_else(|| self.fallback.clone());
        Ok(Message::new("assistant", &r))
    }
}

/// The owner's phone: texts, texts with buttons, files; "downloads" Telegram files from a local map.
#[derive(Default)]
struct Phone {
    texts: Mutex<Vec<String>>,
    buttons: Mutex<Vec<(String, Value)>>,
    files: Mutex<Vec<PathBuf>>,
    store: Mutex<HashMap<String, PathBuf>>,
}
impl Phone {
    fn said(&self) -> Vec<String> {
        self.texts.lock().unwrap().clone()
    }
    fn last(&self) -> String {
        self.said().last().cloned().unwrap_or_default()
    }
}
#[async_trait]
impl Notifier for Phone {
    async fn send(&self, text: &str) -> Result<()> {
        self.texts.lock().unwrap().push(text.into());
        Ok(())
    }
    async fn send_with_buttons(&self, text: &str, keyboard: &Value) -> Result<()> {
        self.texts.lock().unwrap().push(text.into());
        self.buttons.lock().unwrap().push((text.into(), keyboard.clone()));
        Ok(())
    }
    async fn send_file(&self, path: &Path, _caption: &str) -> Result<()> {
        self.files.lock().unwrap().push(path.to_path_buf());
        Ok(())
    }
    async fn download(&self, file_id: &str, dest: &Path) -> Result<u64> {
        let src = self.store.lock().unwrap().get(file_id).cloned().ok_or_else(|| anyhow::anyhow!("no such file"))?;
        std::fs::create_dir_all(dest.parent().unwrap())?;
        Ok(std::fs::copy(src, dest)?)
    }
}

fn engine(id: &str, provider: &str, url: &str) -> Engine {
    Engine {
        id: id.into(),
        provider: provider.into(),
        base_url: url.into(),
        model: format!("{id}-model"),
        key: String::new(),
        daily_requests: 1000,
        tools: true,
        vision: false,
        // Gemini is the best "long" engine on paper, so it would be asked first if it were allowed
        strengths: if provider == "google" { vec!["long".into()] } else { vec![] },
        runs_on: vec!["laptop".into()],
    }
}
const GEMINI: &str = "https://generativelanguage.googleapis.com/v1beta/openai";
const GROQ: &str = "https://api.groq.com/openai/v1";
const ZAI: &str = "https://api.z.ai/api/paas/v4";

struct Env {
    dir: tempfile::TempDir,
    daemon: Arc<Daemon>,
    phone: Arc<Phone>,
    rec: PathBuf,
    data: PathBuf,
}

fn setup(extra: &[(&str, &str)], links: Vec<Link>) -> Env {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    let (ws, mem, data, rec) = (root.join("ws"), root.join("mem").join("AGENT_MEMORY.md"), root.join("data"), root.join("rec"));
    for p in [&ws, mem.parent().unwrap(), &data, &rec] {
        std::fs::create_dir_all(p).unwrap();
    }
    let mut m: HashMap<String, String> = HashMap::new();
    for (k, v) in [("TELEGRAM_BOT_TOKEN", "1234567890:TOKEN-SECRET"), ("TELEGRAM_USER_ID", "42"), ("LLM_BASE_URL", "http://127.0.0.1:1"), ("LLM_API_KEY", "llm-secret-key"), ("LLM_MODEL", "m")] {
        m.insert(k.into(), v.into());
    }
    m.insert("AGENT_MEMORY_PATH".into(), mem.display().to_string());
    m.insert("DATA_DIR".into(), data.display().to_string());
    m.insert("DEFAULT_WORKSPACE".into(), ws.display().to_string());
    m.insert("CLAUDE_WORKSPACE_ALLOWLIST".into(), ws.display().to_string());
    m.insert("MEETINGS_DIR".into(), rec.display().to_string());
    m.insert("MEETINGS_QUIET_SECS".into(), "0".into());
    for (k, v) in extra {
        m.insert((*k).into(), (*v).into());
    }
    let cfg = Arc::new(Config::from_map(&m).unwrap());
    let bridge = Arc::new(FsBridge::new(&mem).unwrap());
    let sched = Arc::new(Scheduler::load(&data, cfg.tz_offset_minutes, 10).unwrap());
    let phone = Arc::new(Phone::default());
    let chat: Arc<dyn LlmProvider> = Stand::new(&[], "(the chat model is not part of this)");
    let agent = Arc::new(Agent::new(chat.clone(), vec![], cfg.secrets()));
    let daemon = Daemon::new(cfg, bridge, chat, agent, phone.clone(), sched, Arc::new(Mutex::new(State::in_memory())));
    if !links.is_empty() {
        let ledger = Arc::new(EngineLedger::open(&data, 0));
        let _ = daemon.router.set(Arc::new(RoutedLlm::new(links, zerobrain::engines::catalog().router.clone(), ledger)));
    }
    Env { dir, daemon, phone, rec, data }
}

/// A WAV file: `secs` of a quiet tone at `rate` Hz with `ch` channels, 16-bit.
fn write_wav(path: &Path, rate: u32, ch: u16, secs: f64) {
    let frames = (rate as f64 * secs) as u32;
    let data_len = frames * ch as u32 * 2;
    let mut b = b"RIFF".to_vec();
    b.extend_from_slice(&(36 + data_len).to_le_bytes());
    b.extend_from_slice(b"WAVEfmt ");
    b.extend_from_slice(&16u32.to_le_bytes());
    b.extend_from_slice(&1u16.to_le_bytes());
    b.extend_from_slice(&ch.to_le_bytes());
    b.extend_from_slice(&rate.to_le_bytes());
    b.extend_from_slice(&(rate * ch as u32 * 2).to_le_bytes());
    b.extend_from_slice(&(ch * 2).to_le_bytes());
    b.extend_from_slice(&16u16.to_le_bytes());
    b.extend_from_slice(b"data");
    b.extend_from_slice(&data_len.to_le_bytes());
    for i in 0..frames {
        let v = ((i as f64 * 440.0 * std::f64::consts::TAU / rate as f64).sin() * 3000.0) as i16;
        for _ in 0..ch {
            b.extend_from_slice(&v.to_le_bytes());
        }
    }
    std::fs::write(path, b).unwrap();
}

/// A fake whisper.cpp CLI: logs its arguments, keeps a copy of the file it was given, and prints the fixture
/// for that track in whisper.cpp's own output format.
fn fake_whisper(dir: &Path, fixtures: &[(&str, &str)]) -> PathBuf {
    use std::os::unix::fs::PermissionsExt;
    let mut cases = String::new();
    for (pat, out) in fixtures {
        let f = dir.join(format!("fixture-{}.txt", pat.replace('*', "")));
        std::fs::write(&f, out).unwrap();
        cases.push_str(&format!("  {pat}) cat '{}' ;;\n", f.display()));
    }
    let script = format!(
        "#!/bin/sh\necho \"$@\" >> '{log}'\nf=''\nwhile [ $# -gt 0 ]; do if [ \"$1\" = -f ]; then f=\"$2\"; fi; shift; done\ncp \"$f\" '{last}'\necho 'whisper_init_from_file_with_params: loading model' >&2\ncase \"$f\" in\n{cases}esac\n",
        log = dir.join("whisper.log").display(),
        last = dir.join("last.wav").display(),
    );
    let p = dir.join("whisper-cli");
    std::fs::write(&p, script).unwrap();
    std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)).unwrap();
    p
}

const ME_TRACK: &str = "[00:00:00.000 --> 00:00:02.000]   Hi Karim, thanks for calling.\n[00:00:06.000 --> 00:00:08.000]   Then I'll pay the deposit by the 24th.\n";
const THEM_TRACK: &str = "[00:00:02.500 --> 00:00:05.500]   Stall 12 is yours if you pay 40k.\n[00:00:06.100 --> 00:00:08.000]   Then I'll pay the deposit by the 24th.\n[00:00:09.000 --> 00:00:10.000]   Done.\n";

fn ffmpeg_here() -> bool {
    std::process::Command::new("ffmpeg").arg("-version").output().is_ok_and(|o| o.status.success())
}

fn ready(env: &Env) -> Vec<meetings::Recording> {
    let later = std::time::SystemTime::now() + std::time::Duration::from_secs(5);
    meetings::find_ready(&env.rec, &env.data.join("meetings"), later, std::time::Duration::from_secs(1), &HashSet::new())
}

#[tokio::test]
async fn two_tracks_from_the_recorder_become_notes_memory_and_buttons() {
    let gemini = Stand::new(&[], NOTES_JSON);
    let groq = Stand::new(&[], NOTES_JSON);
    let tools = tempfile::tempdir().unwrap();
    let bin = fake_whisper(tools.path(), &[("*-me*", ME_TRACK), ("*-them*", THEM_TRACK)]);
    let links = vec![Link { engine: engine("gemini-flash", "google", GEMINI), llm: gemini.clone() }, Link { engine: engine("groq-gpt-oss", "groq", GROQ), llm: groq.clone() }];
    let env = setup(&[("WHISPER_CPP_BIN", bin.to_str().unwrap()), ("WHISPER_MODEL", "/models/ggml-small.bin"), ("MEETINGS_LANG", "bn"), ("WHISPER_CPP_ARGS", "-t 4")], links);
    write_wav(&env.rec.join("20261219-1430-me.wav"), 16000, 1, 0.5);
    write_wav(&env.rec.join("20261219-1430-them.wav"), 16000, 1, 0.5);
    std::fs::write(env.rec.join("20261219-1430.json"), r#"{"title":"REHAB stall","start":"2026-12-19T08:30:00Z"}"#).unwrap();

    let recs = ready(&env);
    assert_eq!(recs.len(), 1);
    let m = env.daemon.process_recording(&recs[0]).await.unwrap();

    // whisper.cpp really ran, once per track, with the model, the language and his extra arguments
    let log = std::fs::read_to_string(tools.path().join("whisper.log")).unwrap();
    assert_eq!(log.lines().count(), 2, "{log}");
    assert!(log.lines().all(|l| l.contains("-m /models/ggml-small.bin") && l.contains(" -np") && l.contains("-l bn") && l.ends_with("-t 4")), "{log}");

    // the summariser saw one conversation, merged by time, with the echo of their line dropped from Me
    assert_eq!(gemini.calls(), 0, "free Gemini never receives meeting text");
    let sent = groq.all_text();
    assert!(sent.contains("Meeting: REHAB stall"), "{sent}");
    let t = sent.split("TRANSCRIPT:\n").nth(1).unwrap();
    assert_eq!(
        t,
        "[00:00] Me: Hi Karim, thanks for calling.\n[00:02] Them: Stall 12 is yours if you pay 40k. Then I'll pay the deposit by the 24th. Done.",
        "the Me copy of their sentence is the laptop speakers' echo"
    );

    // files: transcript and notes kept, temporary files gone
    let out = env.data.join("meetings").join("20261219-1430");
    assert!(std::fs::read_to_string(out.join("transcript.md")).unwrap().contains("Them: Stall 12 is yours"));
    let notes = std::fs::read_to_string(out.join("notes.md")).unwrap();
    assert!(notes.contains("# REHAB stall") && notes.contains("1. Pay the deposit (Me, 2026-12-24)"), "{notes}");
    assert!(!out.join("work").exists());
    assert_eq!((m.title.as_str(), m.date.as_str(), m.minutes, m.source.as_str()), ("REHAB stall", "2026-12-19", 1, "recorder"));

    // memory: the summary only, tagged as a meeting
    let facts = env.daemon.store.list_facts();
    let f = facts.iter().find(|f| f.slug == "meeting-2026-12-19-rehab-stall").expect("meeting fact");
    assert!(f.text.contains("Stall 12 at the REHAB fair is ours") && !f.text.contains("Karim"), "{}", f.text);
    assert!(f.tags.contains(&"meeting".to_string()));

    // Telegram: the summary with ⏰ Remind and 📄 Full notes
    let (text, kb) = env.phone.buttons.lock().unwrap()[0].clone();
    assert!(text.starts_with("📝 Meeting notes: REHAB stall") && text.contains("1. Pay the deposit (Me, 2026-12-24)"), "{text}");
    assert_eq!(kb["inline_keyboard"][0][0]["text"], "⏰ Remind");
    assert_eq!(kb["inline_keyboard"][0][0]["callback_data"], "/meetings remind 20261219-1430 1");
    assert_eq!(kb["inline_keyboard"][1][0]["callback_data"], "/meetings full 20261219-1430");
    assert!(!text.contains(meetings::POOR_NOTE));

    // the summary was a "long" job on the Groq engine in the ledger
    let rows = env.daemon.engine_ledger.rows_at(chrono::Utc::now(), 1);
    assert!(rows.iter().any(|r| r.engine == "groq-gpt-oss" && r.kind == "long" && r.ok == 1), "{rows:?}");

    // the buttons, pressed (they arrive as his own commands)
    env.daemon.handle_text("/meetings remind 20261219-1430 1").await;
    assert!(env.phone.last().starts_with("⏰ I'll remind you") && env.phone.last().contains("Pay the deposit") && !env.phone.last().contains("/cancel"), "{}", env.phone.last());
    let (_, kb) = env.phone.buttons.lock().unwrap().last().unwrap().clone();
    assert!(kb["inline_keyboard"][0][0]["callback_data"].as_str().unwrap().starts_with("/cancel "), "{kb}");
    let jobs = env.daemon.scheduler.list();
    assert_eq!(jobs.len(), 1);
    assert!(jobs[0].schedule.as_deref().unwrap().starts_with("once ") && jobs[0].message.contains("Pay the deposit"), "{:?}", jobs[0]);
    env.daemon.handle_text("/meetings remind 20261219-1430 1").await;
    assert!(env.phone.last().contains("already set"), "a second press sets no second reminder");
    assert_eq!(env.daemon.scheduler.list().len(), 1);
    env.daemon.handle_text("/meetings full 20261219-1430").await;
    assert_eq!(env.phone.files.lock().unwrap().clone(), vec![out.join("notes.md")]);
    env.daemon.handle_text("/meetings").await;
    assert!(env.phone.last().contains("1. 2026-12-19 REHAB stall: 1 action item") && !env.phone.last().contains("/meetings"), "{}", env.phone.last());
    let (_, kb) = env.phone.buttons.lock().unwrap().last().unwrap().clone();
    assert_eq!(kb["inline_keyboard"][0][0]["callback_data"], "/meetings full 20261219-1430");
    // handled once: the folder poll does not pick it up again
    assert!(ready(&env).is_empty());
}

#[tokio::test]
async fn audio_not_in_whisper_form_is_converted_to_16k_mono_first() {
    if !ffmpeg_here() {
        eprintln!("skipped: no ffmpeg");
        return;
    }
    let groq = Stand::new(&[], NOTES_JSON);
    let tools = tempfile::tempdir().unwrap();
    let bin = fake_whisper(tools.path(), &[("*", "[00:00:00.000 --> 00:00:01.000]   One person talking about the lease.\n")]);
    let env = setup(&[("WHISPER_CPP_BIN", bin.to_str().unwrap()), ("WHISPER_MODEL", "/m.bin")], vec![Link { engine: engine("glm-flash", "zai", ZAI), llm: groq.clone() }]);
    write_wav(&env.rec.join("inperson.wav"), 44100, 2, 0.4);
    let recs = ready(&env);
    let m = env.daemon.process_recording(&recs[0]).await.unwrap();
    let given = std::fs::read(tools.path().join("last.wav")).unwrap();
    let info = meetings::wav_info(&given, given.len() as u64).unwrap();
    assert!(info.whisper_ready(), "whisper.cpp got 16 kHz mono 16-bit: {info:?}");
    assert!((info.seconds() - 0.4).abs() < 0.05, "{info:?}");
    let log = std::fs::read_to_string(tools.path().join("whisper.log")).unwrap();
    assert!(log.contains("inperson-16k.wav") && !log.contains(" -l "), "no language unless MEETINGS_LANG is set: {log}");
    assert!(groq.all_text().contains("[00:00] One person talking about the lease."), "one track: no speaker labels");
    assert_eq!(m.title, "Stall booking", "no recorder title: the summary's own");
}

/// The mock Groq: keeps every request, answers verbose_json with one segment per piece.
async fn mock_groq(status: u16) -> (String, Arc<Mutex<Vec<http::Request>>>) {
    let seen: Arc<Mutex<Vec<http::Request>>> = Arc::default();
    let s = seen.clone();
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = l.local_addr().unwrap();
    tokio::spawn(http::serve(l, Arc::new(move |req: http::Request| {
        let s = s.clone();
        async move {
            let n = {
                let mut v = s.lock().unwrap();
                v.push(req);
                v.len()
            };
            if status != 200 {
                return http::Response::error(status, "Rate limit reached for model whisper-large-v3");
            }
            http::Response::json(200, &json!({"text": format!("piece {n}"), "segments": [{"id": 0, "start": 0.1, "end": 0.6, "text": format!(" We agreed on point {n} of the lease."), "no_speech_prob": 0.02}]}))
        }
    })));
    (format!("http://{addr}/openai/v1"), seen)
}

fn groq_cfg(base: &str, lang: Option<&str>, chunk: u32) -> meetings::MeetingsConfig {
    let mut v: HashMap<String, String> = [("MEETINGS_GROQ_URL", base), ("MEETINGS_CHUNK_SECS", &chunk.to_string())].iter().map(|(k, v)| (k.to_string(), v.to_string())).collect();
    if let Some(l) = lang {
        v.insert("MEETINGS_LANG".into(), l.into());
    }
    let keys: HashMap<String, String> = [("GROQ_API_KEY".to_string(), "gsk_test_key_123".to_string())].into();
    meetings::MeetingsConfig::from_map(&v, Path::new("/unused"), &keys)
}

fn field(body: &str, name: &str) -> Option<String> {
    let key = format!("name=\"{name}\"\r\n\r\n");
    body.split(&key).nth(1).map(|r| r.split("\r\n").next().unwrap_or("").to_string())
}

#[tokio::test]
async fn groq_gets_an_openai_style_form_and_long_audio_in_pieces() {
    if !ffmpeg_here() {
        eprintln!("skipped: no ffmpeg");
        return;
    }
    let (base, seen) = mock_groq(200).await;
    let dir = tempfile::tempdir().unwrap();
    let audio = dir.path().join("call.wav");
    write_wav(&audio, 16000, 1, 2.5);
    let http = reqwest::Client::new();

    // short enough: one request with the whole file
    let c = groq_cfg(&base, None, 600);
    let segs = meetings::transcribe(&c, &http, &audio, &dir.path().join("w1")).await.unwrap();
    assert_eq!(segs.len(), 1);
    {
        let reqs = seen.lock().unwrap();
        let r = &reqs[0];
        assert_eq!((r.method.as_str(), r.path.as_str()), ("POST", "/openai/v1/audio/transcriptions"));
        assert_eq!(r.header("authorization"), Some("Bearer gsk_test_key_123"));
        assert!(r.header("content-type").unwrap().starts_with("multipart/form-data; boundary="));
        let body = String::from_utf8_lossy(&r.body);
        assert_eq!(field(&body, "model").as_deref(), Some("whisper-large-v3-turbo"));
        assert_eq!(field(&body, "response_format").as_deref(), Some("verbose_json"));
        assert_eq!(field(&body, "language"), None, "no language unless he sets one");
        assert!(body.contains("name=\"file\"; filename=\"call.wav\"\r\nContent-Type: audio/wav\r\n\r\nRIFF"), "the file as it is (already 16 kHz mono)");
    }

    // pieces of at most 1 s: 2.5 s goes in three, each piece's times moved to where it starts; Bangla is passed on
    seen.lock().unwrap().clear();
    let c = groq_cfg(&base, Some("bn"), 1);
    let segs = meetings::transcribe(&c, &http, &audio, &dir.path().join("w2")).await.unwrap();
    let reqs = seen.lock().unwrap().clone();
    assert_eq!(reqs.len(), 3);
    for (i, r) in reqs.iter().enumerate() {
        let body = String::from_utf8_lossy(&r.body);
        assert_eq!(field(&body, "language").as_deref(), Some("bn"));
        assert_eq!(field(&body, "model").as_deref(), Some("whisper-large-v3"), "the more accurate model for Bangla");
        assert!(body.contains(&format!("filename=\"piece-{i}.wav\"")), "{i}");
        let at = body.find("RIFF").unwrap();
        // the form's closing boundary after the samples is past the size the header gives, so it is not counted
        let wav = &r.body[at..];
        let info = meetings::wav_info(wav, wav.len() as u64).unwrap();
        assert!(info.whisper_ready() && info.seconds() < 0.95, "each piece under the limit: {info:?}");
    }
    let starts: Vec<u64> = segs.iter().map(|s| s.start_ms).collect();
    assert_eq!(starts, vec![100, 933, 1767], "{segs:?}");
    assert_eq!(segs[2].text, "We agreed on point 3 of the lease.");

    // Groq's limits come back as a plain sentence
    let (base, _) = mock_groq(429).await;
    let e = meetings::transcribe(&groq_cfg(&base, None, 600), &http, &audio, &dir.path().join("w3")).await.unwrap_err();
    assert!(e.to_string().contains("free transcription limit is used up"), "{e}");
}

#[tokio::test]
async fn a_recording_sent_on_telegram_with_the_caption_notes() {
    if !ffmpeg_here() {
        eprintln!("skipped: no ffmpeg");
        return;
    }
    let (base, seen) = mock_groq(200).await;
    let zai = Stand::new(&[], NOTES_JSON);
    let env = setup(&[("GROQ_API_KEY", "gsk_test_key_123"), ("MEETINGS_GROQ_URL", &base), ("TZ_OFFSET_MINUTES", "360")], vec![Link { engine: engine("glm-flash", "zai", ZAI), llm: zai.clone() }]);
    let phone_rec = env.dir.path().join("voice.wav");
    write_wav(&phone_rec, 8000, 1, 1.0);
    env.phone.store.lock().unwrap().insert("FILE-1".into(), phone_rec);
    let file = zerobrain::telegram::FileRef { id: "FILE-1".into(), kind: "audio".into(), name: Some("supplier.wav".into()), mime: Some("audio/wav".into()), size: Some(16044) };
    let m = env.daemon.process_telegram_audio(&file, Some("Supplier call".into())).await.unwrap();
    assert!(m.stamp.starts_with("tg-") && m.source == "telegram" && m.title == "Supplier call", "{m:?}");
    let out = env.data.join("meetings").join(&m.stamp);
    assert!(out.join("audio.wav").exists(), "his recording is kept beside the notes");
    assert_eq!(seen.lock().unwrap().len(), 1);
    assert!(zai.all_text().contains("We agreed on point 1 of the lease."));
    let (text, _) = env.phone.buttons.lock().unwrap()[0].clone();
    assert!(text.starts_with("📝 Meeting notes: Supplier call"), "{text}");
    assert!(env.daemon.store.list_facts().iter().any(|f| f.slug.starts_with("meeting-") && f.slug.ends_with("supplier-call")));
}

#[tokio::test]
async fn without_a_private_engine_no_notes_are_written_and_gemini_reads_nothing() {
    let gemini = Stand::new(&[], NOTES_JSON);
    let tools = tempfile::tempdir().unwrap();
    let bin = fake_whisper(tools.path(), &[("*", "[00:00:00.000 --> 00:00:03.000]   The confidential price is 90 lakh.\n")]);
    let wbin = bin.to_str().unwrap().to_string();
    let env = setup(&[("WHISPER_CPP_BIN", &wbin), ("WHISPER_MODEL", "/m.bin")], vec![Link { engine: engine("gemini-flash", "google", GEMINI), llm: gemini.clone() }]);
    write_wav(&env.rec.join("x1.wav"), 16000, 1, 0.3);
    let recs = ready(&env);
    let e = env.daemon.process_recording(&recs[0]).await.unwrap_err();
    assert!(e.to_string().contains("No engine that keeps meeting text private"), "{e}");
    assert_eq!(gemini.calls(), 0);
    let out = env.data.join("meetings").join("x1");
    assert!(out.join("transcript.md").exists() && out.join("error.txt").exists() && !out.join("meta.json").exists());
    // transcripts only (owner's choice, 29 Dec): he gets the transcript itself, with no error and no Try again
    assert_eq!(env.phone.files.lock().unwrap().clone(), vec![out.join("transcript.md")]);
    assert!(!env.phone.last().contains("didn't work") && !env.phone.last().contains(".env"), "{}", env.phone.last());
    assert!(!env.phone.buttons.lock().unwrap().iter().any(|(_, kb)| kb.to_string().contains("/meetings retry")));
    assert!(ready(&env).is_empty(), "a transcript-only one is not done again on every tick");
    env.daemon.handle_text("/meetings").await;
    assert!(env.phone.last().contains("• Transcript from earlier") && !env.phone.last().contains("didn't work"), "{}", env.phone.last());
    let (_, kb) = env.phone.buttons.lock().unwrap().last().unwrap().clone();
    assert!(kb.to_string().contains("/meetings full x1") && !kb.to_string().contains("/meetings retry"), "{kb}");

    // he allows Gemini: the retry reuses the saved transcript (whisper.cpp is not run again) and Gemini writes the notes
    let env2 = setup(&[("WHISPER_CPP_BIN", &wbin), ("WHISPER_MODEL", "/m.bin"), ("MEETINGS_ALLOW_GEMINI", "1")], vec![Link { engine: engine("gemini-flash", "google", GEMINI), llm: gemini.clone() }]);
    std::fs::create_dir_all(env2.data.join("meetings")).unwrap();
    let copy = env2.data.join("meetings").join("x1");
    std::fs::create_dir_all(&copy).unwrap();
    std::fs::copy(out.join("transcript.json"), copy.join("transcript.json")).unwrap();
    write_wav(&env2.rec.join("x1.wav"), 16000, 1, 0.3);
    let runs_before = std::fs::read_to_string(tools.path().join("whisper.log")).unwrap().lines().count();
    let recs = ready(&env2);
    env2.daemon.process_recording(&recs[0]).await.unwrap();
    assert_eq!(gemini.calls(), 1);
    assert!(gemini.all_text().contains("90 lakh"));
    assert_eq!(std::fs::read_to_string(tools.path().join("whisper.log")).unwrap().lines().count(), runs_before);
}

#[tokio::test]
async fn notes_in_the_wrong_shape_go_to_the_next_private_engine_and_count_against_the_first() {
    let a = Stand::new(&["Here is a nice summary of your meeting!"], NOTES_JSON);
    let b = Stand::new(&[], NOTES_JSON);
    let tools = tempfile::tempdir().unwrap();
    let bin = fake_whisper(tools.path(), &[("*", "[00:00:00.000 --> 00:00:03.000]   We sign on Monday.\n")]);
    let links = vec![Link { engine: engine("groq-gpt-oss", "groq", GROQ), llm: a.clone() }, Link { engine: engine("glm-flash", "zai", ZAI), llm: b.clone() }];
    let env = setup(&[("WHISPER_CPP_BIN", bin.to_str().unwrap()), ("WHISPER_MODEL", "/m.bin")], links);
    write_wav(&env.rec.join("s1.wav"), 16000, 1, 0.3);
    let recs = ready(&env);
    env.daemon.process_recording(&recs[0]).await.unwrap();
    assert_eq!((a.calls(), b.calls()), (1, 1));
    let rows = env.daemon.engine_ledger.rows_at(chrono::Utc::now(), 1);
    let judged: Vec<(&str, Option<u8>, &str)> = rows.iter().filter(|r| r.verdict.is_some()).map(|r| (r.engine.as_str(), r.verdict, r.why.as_str())).collect();
    assert_eq!(judged, vec![("groq-gpt-oss", Some(0), "shape")]);
}

#[tokio::test]
async fn a_poor_transcript_is_flagged_in_the_summary() {
    let groq = Stand::new(&[], NOTES_JSON);
    let tools = tempfile::tempdir().unwrap();
    let mut poor = String::new();
    for i in 0..8 {
        poor.push_str(&format!("[00:00:{i:02}.000 --> 00:00:{i:02}.900]   {}\n", if i % 4 == 0 { "আমরা জমির দাম নিয়ে কথা বলেছি" } else { "হ্যাঁ" }));
    }
    let bin = fake_whisper(tools.path(), &[("*", &poor)]);
    let env = setup(&[("WHISPER_CPP_BIN", bin.to_str().unwrap()), ("WHISPER_MODEL", "/m.bin"), ("MEETINGS_LANG", "bn")], vec![Link { engine: engine("groq-gpt-oss", "groq", GROQ), llm: groq.clone() }]);
    write_wav(&env.rec.join("bn1.wav"), 16000, 1, 0.3);
    let recs = ready(&env);
    let m = env.daemon.process_recording(&recs[0]).await.unwrap();
    assert_eq!(m.poor.as_deref(), Some(meetings::POOR_NOTE));
    let (text, _) = env.phone.buttons.lock().unwrap()[0].clone();
    assert!(text.ends_with(meetings::POOR_NOTE), "{text}");
}

#[tokio::test]
async fn commands_without_a_transcriber_say_what_to_set() {
    let env = setup(&[], vec![]);
    let file = zerobrain::telegram::FileRef { id: "F".into(), kind: "voice".into(), name: None, mime: None, size: Some(1000) };
    env.daemon.notes_from_telegram(file, None).await;
    assert_eq!(env.phone.last(), meetings::NO_BACKEND);
    let big = zerobrain::telegram::FileRef { id: "F".into(), kind: "audio".into(), name: None, mime: None, size: Some(30 * 1024 * 1024) };
    let env2 = setup(&[("GROQ_API_KEY", "gsk_x_123456")], vec![]);
    env2.daemon.notes_from_telegram(big, None).await;
    assert!(env2.phone.last().contains("over 20 MB"), "{}", env2.phone.last());
    env.daemon.handle_text("/notes").await;
    assert_eq!(env.phone.last(), meetings::NO_BACKEND, "no transcriber: /notes says so instead of how to send one");
    env.daemon.handle_text("/recording").await;
    assert!(env.phone.last().contains(meetings::RECORDING_LINE_EN) && env.phone.last().contains(meetings::RECORDING_LINE_BN));
    env.daemon.handle_text("/meetings").await;
    assert_eq!(env.phone.last(), meetings::NO_BACKEND, "never asks him to edit .env");
    env.daemon.handle_text("/help").await;
    let h = env.phone.last();
    assert!(h.contains("/notes") && h.contains("/meetings") && h.contains("/recording"), "{h}");
    // a new recording in the folder with no transcriber: told once, not on every tick
    write_wav(&env.rec.join("r9.wav"), 16000, 1, 0.2);
    tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    env.daemon.tick_meetings();
    tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    assert!(env.phone.last().contains("A new recording is waiting") && env.phone.last().contains(meetings::NO_BACKEND) && !env.phone.last().contains(".env"), "{}", env.phone.last());
    let n = env.phone.said().len();
    env.daemon.tick_meetings();
    tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    assert_eq!(env.phone.said().len(), n, "told once");
}
