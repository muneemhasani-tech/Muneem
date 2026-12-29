//! Meeting notes, the Granola replacement (docs/inhouse/notes-and-dictation.md, part 1).
//!
//! In: recordings that the Windows recorder drops in MEETINGS_DIR (`<stamp>-me.wav` + `<stamp>-them.wav` +
//! `<stamp>.json`, or one file), and recordings the owner sends the bot with the caption "notes".
//! Then: transcribe (local whisper.cpp, or Groq's Whisper), merge the two tracks into "Me:" / "Them:" turns by
//! time, summarise through the router on engines that don't train on what they're sent, save the transcript and
//! notes under `<data_dir>/meetings/<stamp>/`, keep a one-line summary fact in memory, and post the summary to
//! Telegram with ⏰ Remind and 📄 Full notes buttons.
//!
//! The work is done after the call, one meeting at a time: on an 8 GB laptop a transcriber running during the
//! call would starve the call itself.

use crate::daemon::Daemon;
use crate::engines::{RoutedLlm, TurnTag};
use crate::llm::{ChatRequest, LlmProvider, Message};
use anyhow::{anyhow, bail, Context, Result};
use chrono::{DateTime, Datelike, Duration, NaiveDate, Utc};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

// ---------- settings ----------

/// What the meeting pipeline reads from .env (all optional).
#[derive(Clone, Debug)]
pub struct MeetingsConfig {
    /// Where recordings appear (MEETINGS_DIR, default `<data_dir>/recordings`).
    pub dir: PathBuf,
    /// Where transcripts and notes go: `<data_dir>/meetings`.
    pub out_dir: PathBuf,
    /// Local whisper.cpp: the CLI (WHISPER_CPP_BIN, e.g. whisper-cli) and the ggml model file (WHISPER_MODEL).
    pub whisper_bin: Option<String>,
    pub whisper_model: Option<String>,
    /// Extra whisper.cpp arguments, split on spaces (WHISPER_CPP_ARGS, e.g. "-t 4 --vad -vm ggml-silero.bin").
    pub whisper_args: Vec<String>,
    /// Groq's Whisper (GROQ_API_KEY, the same key the Groq chat engines use).
    pub groq_key: Option<String>,
    /// OpenAI-compatible base for audio (MEETINGS_GROQ_URL; only tests change it).
    pub groq_base: String,
    pub groq_model: String,
    /// Spoken language, passed to the transcriber (MEETINGS_LANG, e.g. bn). None = the transcriber's default.
    pub lang: Option<String>,
    /// MEETINGS_ALLOW_GEMINI=1 lets free Gemini summarise meetings (its free tier may use what it is sent).
    pub allow_gemini: bool,
    pub ffmpeg: String,
    /// Longest piece sent to Groq in one request (MEETINGS_CHUNK_SECS, default 600: 10 minutes of 16 kHz mono
    /// WAV is 19.2 MB, under Groq's 25 MB free-tier limit).
    pub chunk_secs: u32,
    /// A recording counts as finished when no file of it changed for this long (MEETINGS_QUIET_SECS, default 60).
    pub quiet_secs: u64,
}

impl MeetingsConfig {
    pub fn from_map(v: &HashMap<String, String>, data_dir: &Path, engine_env: &HashMap<String, String>) -> MeetingsConfig {
        let get = |k: &str| v.get(k).map(|s| s.trim().to_string()).filter(|s| !s.is_empty());
        let lang = get("MEETINGS_LANG").map(|l| l.to_lowercase());
        // large-v3 is Groq's more accurate model for languages other than English; turbo is faster for English
        let default_model = if lang.as_deref() == Some("bn") { "whisper-large-v3" } else { "whisper-large-v3-turbo" };
        MeetingsConfig {
            dir: get("MEETINGS_DIR").map(PathBuf::from).unwrap_or_else(|| data_dir.join("recordings")),
            out_dir: data_dir.join("meetings"),
            whisper_bin: get("WHISPER_CPP_BIN"),
            whisper_model: get("WHISPER_MODEL"),
            whisper_args: get("WHISPER_CPP_ARGS").map(|a| a.split_whitespace().map(String::from).collect()).unwrap_or_default(),
            groq_key: engine_env.get("GROQ_API_KEY").cloned().or_else(|| get("GROQ_API_KEY")),
            groq_base: get("MEETINGS_GROQ_URL").unwrap_or_else(|| "https://api.groq.com/openai/v1".into()).trim_end_matches('/').to_string(),
            groq_model: get("GROQ_WHISPER_MODEL").unwrap_or_else(|| default_model.into()),
            lang,
            allow_gemini: matches!(get("MEETINGS_ALLOW_GEMINI").as_deref(), Some("1" | "true" | "yes" | "on")),
            ffmpeg: get("FFMPEG_BIN").unwrap_or_else(|| "ffmpeg".into()),
            chunk_secs: get("MEETINGS_CHUNK_SECS").and_then(|s| s.parse().ok()).filter(|n| *n >= 1).unwrap_or(600),
            quiet_secs: get("MEETINGS_QUIET_SECS").and_then(|s| s.parse().ok()).unwrap_or(60),
        }
    }
}

/// Which transcriber this laptop has.
#[derive(Debug, Clone, PartialEq)]
pub enum Backend {
    WhisperCpp,
    Groq,
    None,
}

/// Local first (private, free), then Groq (free, cloud), else none.
pub fn backend(c: &MeetingsConfig) -> Backend {
    if c.whisper_bin.is_some() && c.whisper_model.is_some() {
        Backend::WhisperCpp
    } else if c.groq_key.is_some() {
        Backend::Groq
    } else {
        Backend::None
    }
}

/// What he hears while no transcriber is set up (whisper.cpp on the laptop, or Groq). Setting one up is the
/// laptop's job (WHISPER_CPP_BIN and WHISPER_MODEL, or GROQ_API_KEY): the owner is never asked to edit settings.
pub const NO_BACKEND: &str = "Meeting notes aren't set up on the laptop yet.";

/// Kept in the error and the log; he hears it in plain words (see `plain_failure`).
pub const NO_PRIVATE_ENGINE: &str = "No engine that keeps meeting text private is set up, so I saved the transcript but wrote no notes. \
It needs GROQ_API_KEY (Groq) or BACKUP_LLM_API_KEY (Z.ai) on the laptop, or MEETINGS_ALLOW_GEMINI=1 if free Gemini may use the text.";

pub const NOTES_USAGE: &str = "Send me a recording (voice note or audio file) with the caption notes, or reply notes to one, and I'll send back a summary, decisions and action items.\n\
Recordings from the laptop recorder are picked up by themselves. Meetings > Recent meetings lists them.";

/// /notes: how to get notes, or that they aren't set up yet.
pub fn notes_text(c: &MeetingsConfig) -> &'static str {
    if backend(c) == Backend::None { NO_BACKEND } else { NOTES_USAGE }
}

/// The transcript was made and no engine may write notes from it: the owner chose transcripts only
/// (2026-12-29), so this is a finished meeting, not a failure.
pub fn transcript_only(err: &str) -> bool {
    err.contains("No engine that keeps meeting text private")
}

/// A failed meeting's reason in plain words (the full error stays in error.txt and the log).
pub fn plain_failure(err: &str) -> &'static str {
    let e = err.to_lowercase();
    if err.contains(NO_BACKEND) || e.contains(".env") || e.contains("whisper_cpp_bin") || e.contains("transcribe meetings yet") || e.contains("could not run whisper") {
        "meeting notes aren't set up on the laptop yet"
    } else if err.contains("No engine that keeps meeting text private") {
        "no private engine was free to write the notes; the transcript is saved"
    } else if e.contains("groq") && (e.contains("401") || e.contains("403") || e.contains("refused the key")) {
        "the transcription service refused the laptop's key"
    } else {
        "something went wrong while making them"
    }
}

// ---------- transcript pieces ----------

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Segment {
    pub start_ms: u64,
    pub end_ms: u64,
    pub text: String,
}

/// `HH:MM:SS.mmm` (or `,mmm`, or `MM:SS.mmm`) to milliseconds.
fn parse_ts(s: &str) -> Option<u64> {
    let s = s.trim().replace(',', ".");
    let (hms, ms) = s.split_once('.').unwrap_or((&s, "0"));
    let parts: Vec<u64> = hms.split(':').map(|p| p.parse().ok()).collect::<Option<Vec<_>>>()?;
    let secs = match parts.as_slice() {
        [h, m, s] => h * 3600 + m * 60 + s,
        [m, s] => m * 60 + s,
        _ => return None,
    };
    let ms: u64 = format!("{ms:0<3}")[..3].parse().ok()?;
    Some(secs * 1000 + ms)
}

/// Whisper's marks for no speech ("[BLANK_AUDIO]", "(music)"): not words anyone said.
fn is_noise(text: &str) -> bool {
    let t = text.trim();
    t.is_empty() || (t.starts_with('[') && t.ends_with(']')) || (t.starts_with('(') && t.ends_with(')')) || t.chars().all(|c| !c.is_alphanumeric())
}

/// whisper.cpp's printed result, one segment per line: `[00:00:01.240 --> 00:00:04.000]   Hello there.`
/// Log lines (whisper.cpp prints its setup to stderr, but some builds mix it in) and noise marks are skipped.
pub fn parse_whisper_cpp(out: &str) -> Vec<Segment> {
    let mut v = Vec::new();
    for line in out.lines() {
        let l = line.trim();
        let Some(rest) = l.strip_prefix('[') else { continue };
        let Some((stamps, text)) = rest.split_once(']') else { continue };
        let Some((a, b)) = stamps.split_once("-->") else { continue };
        let (Some(start_ms), Some(end_ms)) = (parse_ts(a), parse_ts(b)) else { continue };
        let text = text.trim().to_string();
        if is_noise(&text) {
            continue;
        }
        v.push(Segment { start_ms, end_ms, text });
    }
    v
}

/// Groq's `verbose_json` answer for one piece that started `offset_ms` into the recording.
pub fn parse_groq(v: &Value, offset_ms: u64) -> Vec<Segment> {
    let secs = |x: &Value| (x.as_f64().unwrap_or(0.0).max(0.0) * 1000.0).round() as u64;
    let mut out = Vec::new();
    if let Some(segs) = v["segments"].as_array() {
        for s in segs {
            let text = s["text"].as_str().unwrap_or("").trim().to_string();
            // Whisper is sure nothing was said here: a line it wrote anyway is usually made up
            if is_noise(&text) || s["no_speech_prob"].as_f64().is_some_and(|p| p > 0.9) {
                continue;
            }
            out.push(Segment { start_ms: offset_ms + secs(&s["start"]), end_ms: offset_ms + secs(&s["end"]), text });
        }
    } else if let Some(t) = v["text"].as_str().map(str::trim).filter(|t| !is_noise(t)) {
        out.push(Segment { start_ms: offset_ms, end_ms: offset_ms + secs(&v["duration"]), text: t.to_string() });
    }
    out
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Speaker {
    Me,
    Them,
    /// one recording with everyone on it (an in-person meeting, a phone recording)
    All,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Turn {
    pub speaker: Speaker,
    pub start_ms: u64,
    pub text: String,
}

fn norm(s: &str) -> String {
    s.to_lowercase().chars().filter(|c| c.is_alphanumeric() || c.is_whitespace()).collect::<String>().split_whitespace().collect::<Vec<_>>().join(" ")
}

/// On laptop speakers the mic also hears the other side, so "Me" gets their words too. A Me line that repeats
/// a Them line starting within 3 seconds is that echo.
fn is_echo(me: &Segment, them: &[Segment]) -> bool {
    let m = norm(&me.text);
    if m.split(' ').count() < 3 {
        return false;
    }
    them.iter().any(|t| {
        let n = norm(&t.text);
        me.start_ms.abs_diff(t.start_ms) <= 3000 && (n == m || n.contains(&m) || m.contains(&n) && n.split(' ').count() >= 3)
    })
}

/// The two tracks as one conversation: segments ordered by start time (Me first on a tie), echoes of the other
/// side dropped from Me, and back-to-back segments of the same speaker joined into one turn.
pub fn merge_tracks(me: &[Segment], them: &[Segment]) -> Vec<Turn> {
    let mut all: Vec<(u64, Speaker, &str)> = me.iter().filter(|s| !is_echo(s, them)).map(|s| (s.start_ms, Speaker::Me, s.text.as_str())).collect();
    all.extend(them.iter().map(|s| (s.start_ms, Speaker::Them, s.text.as_str())));
    all.sort_by_key(|(t, sp, _)| (*t, *sp != Speaker::Me));
    join_turns(all)
}

/// One recording: a single speaker label for all of it.
pub fn single_track(segs: &[Segment]) -> Vec<Turn> {
    join_turns(segs.iter().map(|s| (s.start_ms, Speaker::All, s.text.as_str())).collect())
}

fn join_turns(items: Vec<(u64, Speaker, &str)>) -> Vec<Turn> {
    let mut out: Vec<Turn> = Vec::new();
    for (t, sp, text) in items {
        match out.last_mut() {
            Some(last) if last.speaker == sp => {
                last.text.push(' ');
                last.text.push_str(text);
            }
            _ => out.push(Turn { speaker: sp, start_ms: t, text: text.to_string() }),
        }
    }
    out
}

fn clock(ms: u64) -> String {
    let s = ms / 1000;
    if s >= 3600 {
        format!("{}:{:02}:{:02}", s / 3600, s % 3600 / 60, s % 60)
    } else {
        format!("{:02}:{:02}", s / 60, s % 60)
    }
}

/// `[00:12] Me: ...` lines, the form both the summariser and the owner read.
pub fn transcript_text(turns: &[Turn]) -> String {
    turns
        .iter()
        .map(|t| match t.speaker {
            Speaker::Me => format!("[{}] Me: {}", clock(t.start_ms), t.text),
            Speaker::Them => format!("[{}] Them: {}", clock(t.start_ms), t.text),
            Speaker::All => format!("[{}] {}", clock(t.start_ms), t.text),
        })
        .collect::<Vec<_>>()
        .join("\n")
}

pub const POOR_NOTE: &str = "⚠️ The transcript looks poor (many repeated or very short pieces), so these notes may be wrong or missing things.";

/// Whisper going wrong looks like the same line over and over, or a stream of one- or two-word pieces (common
/// for Bangla on stock Whisper). Returns the note to add to the summary, or None when it looks fine.
pub fn poor_transcript(segs: &[Segment]) -> Option<&'static str> {
    if segs.len() < 5 {
        return None; // too little to judge
    }
    let n = segs.len() as f64;
    let short = segs.iter().filter(|s| s.text.split_whitespace().count() <= 2).count() as f64;
    let mut counts: HashMap<String, usize> = HashMap::new();
    for s in segs {
        *counts.entry(norm(&s.text)).or_default() += 1;
    }
    // every copy after the first of a line that comes 3 or more times
    let repeated: usize = counts.values().filter(|c| **c >= 3).map(|c| c - 1).sum();
    (short / n > 0.5 || repeated as f64 / n > 0.3).then_some(POOR_NOTE)
}

// ---------- audio ----------

#[derive(Debug, Clone, PartialEq)]
pub struct WavInfo {
    pub format: u16,
    pub channels: u16,
    pub rate: u32,
    pub bits: u16,
    pub data_offset: usize,
    /// bytes of samples (taken from the file size when the header says 0 or "unknown", as streaming writers do)
    pub data_len: u64,
}

/// The header of a WAV file (from its first bytes; `file_len` fills in an unknown data size).
pub fn wav_info(head: &[u8], file_len: u64) -> Option<WavInfo> {
    if head.len() < 12 || &head[0..4] != b"RIFF" || &head[8..12] != b"WAVE" {
        return None;
    }
    let u16_at = |i: usize| head.get(i..i + 2).map(|b| u16::from_le_bytes([b[0], b[1]]));
    let u32_at = |i: usize| head.get(i..i + 4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]));
    let mut i = 12;
    let mut fmt: Option<(u16, u16, u32, u16)> = None;
    while i + 8 <= head.len() {
        let id = &head[i..i + 4];
        let size = u32_at(i + 4)? as usize;
        if id == b"fmt " {
            fmt = Some((u16_at(i + 8)?, u16_at(i + 10)?, u32_at(i + 12)?, u16_at(i + 22)?));
        } else if id == b"data" {
            let (format, channels, rate, bits) = fmt?;
            let off = i + 8;
            let rest = file_len.saturating_sub(off as u64);
            let data_len = if size == 0 || size == u32::MAX as usize { rest } else { (size as u64).min(rest) };
            return Some(WavInfo { format, channels, rate, bits, data_offset: off, data_len });
        }
        i += 8 + size + (size & 1);
    }
    None
}

impl WavInfo {
    /// What whisper.cpp reads directly: 16 kHz, mono, 16-bit PCM.
    pub fn whisper_ready(&self) -> bool {
        self.format == 1 && self.channels == 1 && self.rate == 16000 && self.bits == 16
    }
    pub fn seconds(&self) -> f64 {
        let per_sec = self.rate as f64 * self.channels as f64 * (self.bits as f64 / 8.0);
        if per_sec > 0.0 {
            self.data_len as f64 / per_sec
        } else {
            0.0
        }
    }
}

fn read_wav_info(path: &Path) -> Option<WavInfo> {
    use std::io::Read;
    let mut f = std::fs::File::open(path).ok()?;
    let len = f.metadata().ok()?.len();
    let mut head = vec![0u8; 64 * 1024];
    let n = f.read(&mut head).ok()?;
    wav_info(&head[..n], len)
}

/// Where to cut a recording of `total` seconds into pieces of at most `max` seconds: (start, length) pairs.
/// One piece when it fits. Groq takes at most 25 MB per request on its free tier.
pub fn chunk_plan(total: f64, max: f64) -> Vec<(f64, f64)> {
    if total <= max || max <= 0.0 {
        return vec![(0.0, total)];
    }
    let n = (total / max).ceil() as usize;
    // equal pieces, so the last one is not a few seconds of tail
    let len = total / n as f64;
    (0..n).map(|i| (i as f64 * len, if i + 1 == n { total - i as f64 * len } else { len })).collect()
}

async fn run_ffmpeg(ffmpeg: &str, args: &[String]) -> Result<()> {
    let out = tokio::process::Command::new(ffmpeg)
        .args(["-nostdin", "-y", "-loglevel", "error"])
        .args(args)
        .kill_on_drop(true)
        .output()
        .await
        .with_context(|| format!("could not run ffmpeg ({ffmpeg}); install it with: sudo apt install ffmpeg"))?;
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr);
        bail!("ffmpeg could not read the audio: {}", err.lines().last().unwrap_or("no reason given"));
    }
    Ok(())
}

/// The recording as 16 kHz mono 16-bit WAV (what whisper.cpp needs; also predictable sizes for Groq). A file
/// already in that form is used as it is.
async fn to_16k_mono(ffmpeg: &str, src: &Path, work: &Path) -> Result<(PathBuf, WavInfo)> {
    if let Some(i) = read_wav_info(src).filter(WavInfo::whisper_ready) {
        return Ok((src.to_path_buf(), i));
    }
    std::fs::create_dir_all(work)?;
    let stem = src.file_stem().and_then(|s| s.to_str()).unwrap_or("audio");
    let dest = work.join(format!("{stem}-16k.wav"));
    let args: Vec<String> = vec!["-i".into(), src.display().to_string(), "-ar".into(), "16000".into(), "-ac".into(), "1".into(), "-c:a".into(), "pcm_s16le".into(), dest.display().to_string()];
    run_ffmpeg(ffmpeg, &args).await?;
    let info = read_wav_info(&dest).ok_or_else(|| anyhow!("ffmpeg's output is not a WAV file"))?;
    Ok((dest, info))
}

// ---------- transcription ----------

/// One recording to segments, with the backend this laptop has. `work` holds temporary files.
pub async fn transcribe(c: &MeetingsConfig, http: &reqwest::Client, src: &Path, work: &Path) -> Result<Vec<Segment>> {
    match backend(c) {
        Backend::None => bail!("{NO_BACKEND}"),
        Backend::WhisperCpp => {
            let (wav, _) = to_16k_mono(&c.ffmpeg, src, work).await?;
            whisper_cpp(c, &wav).await
        }
        Backend::Groq => groq(c, http, src, work).await,
    }
}

async fn whisper_cpp(c: &MeetingsConfig, wav: &Path) -> Result<Vec<Segment>> {
    let bin = c.whisper_bin.as_deref().unwrap_or("whisper-cli");
    let mut cmd = tokio::process::Command::new(bin);
    cmd.arg("-m").arg(c.whisper_model.as_deref().unwrap_or("")).arg("-f").arg(wav).arg("-np");
    if let Some(l) = &c.lang {
        cmd.arg("-l").arg(l);
    }
    cmd.args(&c.whisper_args).kill_on_drop(true);
    // generous: a slow laptop runs Whisper small at about real time; nothing should take 4 hours
    let out = tokio::time::timeout(std::time::Duration::from_secs(4 * 3600), cmd.output())
        .await
        .map_err(|_| anyhow!("whisper.cpp took over 4 hours and was stopped"))?
        .with_context(|| format!("could not run whisper.cpp ({bin}); check WHISPER_CPP_BIN"))?;
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr);
        bail!("whisper.cpp failed: {}", err.lines().filter(|l| !l.trim().is_empty()).last().unwrap_or("no reason given"));
    }
    Ok(parse_whisper_cpp(&String::from_utf8_lossy(&out.stdout)))
}

/// Groq's Whisper: converted to 16 kHz mono when ffmpeg is there, cut into pieces Groq accepts, each piece's
/// times moved by where it starts. Without ffmpeg a file under the limit is sent as it is.
async fn groq(c: &MeetingsConfig, http: &reqwest::Client, src: &Path, work: &Path) -> Result<Vec<Segment>> {
    const LIMIT: u64 = 24 * 1024 * 1024; // Groq's free tier takes 25 MB; leave room for the form around the file
    let (wav, info) = match to_16k_mono(&c.ffmpeg, src, work).await {
        Ok(x) => x,
        Err(e) => {
            let size = std::fs::metadata(src).map(|m| m.len()).unwrap_or(u64::MAX);
            if size > LIMIT {
                return Err(e.context("the recording is over 24 MB and needs ffmpeg to be cut into pieces"));
            }
            return groq_piece(c, http, src, 0).await;
        }
    };
    let pieces = chunk_plan(info.seconds(), c.chunk_secs as f64);
    if pieces.len() == 1 {
        return groq_piece(c, http, &wav, 0).await;
    }
    std::fs::create_dir_all(work)?; // a file already in 16 kHz form was not copied, so the folder may be new
    let mut all = Vec::new();
    for (i, (start, len)) in pieces.iter().enumerate() {
        let piece = work.join(format!("piece-{i}.wav"));
        let args: Vec<String> = vec!["-ss".into(), format!("{start:.3}"), "-t".into(), format!("{len:.3}"), "-i".into(), wav.display().to_string(), "-c:a".into(), "pcm_s16le".into(), piece.display().to_string()];
        run_ffmpeg(&c.ffmpeg, &args).await?;
        all.extend(groq_piece(c, http, &piece, (start * 1000.0).round() as u64).await?);
        let _ = std::fs::remove_file(&piece);
    }
    Ok(all)
}

/// One request to `/audio/transcriptions` (OpenAI-compatible multipart form).
async fn groq_piece(c: &MeetingsConfig, http: &reqwest::Client, file: &Path, offset_ms: u64) -> Result<Vec<Segment>> {
    let bytes = tokio::fs::read(file).await?;
    let name = file.file_name().and_then(|n| n.to_str()).unwrap_or("audio.wav").to_string();
    let mime = mime_for(&name);
    let mut fields: Vec<(&str, &str)> = vec![("model", &c.groq_model), ("response_format", "verbose_json"), ("temperature", "0")];
    if let Some(l) = &c.lang {
        fields.push(("language", l));
    }
    let boundary = boundary();
    let body = multipart(&boundary, &fields, ("file", &name, mime, &bytes));
    let r = http
        .post(format!("{}/audio/transcriptions", c.groq_base))
        .bearer_auth(c.groq_key.as_deref().unwrap_or(""))
        .header("content-type", format!("multipart/form-data; boundary={boundary}"))
        .timeout(std::time::Duration::from_secs(300))
        .body(body)
        .send()
        .await
        .map_err(|e| anyhow!("Groq transcription failed: {}", e.without_url()))?;
    let status = r.status().as_u16();
    let text = r.text().await.unwrap_or_default();
    if status != 200 {
        let msg = serde_json::from_str::<Value>(&text).ok().and_then(|v| v.pointer("/error/message").and_then(Value::as_str).map(String::from)).unwrap_or_default();
        let msg: String = msg.chars().take(200).collect();
        return Err(match status {
            429 => anyhow!("Groq's free transcription limit is used up for now (429). Try again later. {msg}"),
            413 => anyhow!("Groq says the audio piece is too large (413). {msg}"),
            401 | 403 => anyhow!("Groq refused the key ({status}); check GROQ_API_KEY"),
            s => anyhow!("Groq transcription HTTP {s}. {msg}"),
        });
    }
    let v: Value = serde_json::from_str(&text).map_err(|_| anyhow!("Groq's transcription answer was not JSON"))?;
    Ok(parse_groq(&v, offset_ms))
}

fn mime_for(name: &str) -> &'static str {
    match name.rsplit('.').next().unwrap_or("").to_lowercase().as_str() {
        "wav" => "audio/wav",
        "mp3" | "mpga" | "mpeg" => "audio/mpeg",
        "m4a" | "mp4" => "audio/mp4",
        "ogg" | "oga" | "opus" => "audio/ogg",
        "flac" => "audio/flac",
        "webm" => "audio/webm",
        _ => "application/octet-stream",
    }
}

// ---------- multipart forms (reqwest is built without its multipart feature) ----------

/// A boundary that can't appear in the text fields we send (audio bytes are framed by it, not scanned).
pub fn boundary() -> String {
    format!("zerobrain-{:x}", Utc::now().timestamp_nanos_opt().unwrap_or(0))
}

/// `multipart/form-data` body: text fields, then one file.
pub fn multipart(boundary: &str, fields: &[(&str, &str)], file: (&str, &str, &str, &[u8])) -> Vec<u8> {
    let mut b: Vec<u8> = Vec::new();
    for (k, v) in fields {
        b.extend_from_slice(format!("--{boundary}\r\nContent-Disposition: form-data; name=\"{k}\"\r\n\r\n{v}\r\n").as_bytes());
    }
    let (field, name, mime, bytes) = file;
    let name = name.replace(['"', '\r', '\n'], "_");
    b.extend_from_slice(format!("--{boundary}\r\nContent-Disposition: form-data; name=\"{field}\"; filename=\"{name}\"\r\nContent-Type: {mime}\r\n\r\n").as_bytes());
    b.extend_from_slice(bytes);
    b.extend_from_slice(format!("\r\n--{boundary}--\r\n").as_bytes());
    b
}

// ---------- the recordings folder ----------

const AUDIO_EXT: &[&str] = &["wav", "mp3", "m4a", "ogg", "oga", "opus", "flac", "aac", "webm", "amr", "mp4"];

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Recording {
    pub stamp: String,
    pub me: Option<PathBuf>,
    pub them: Option<PathBuf>,
    /// a recording with everyone on one track
    pub single: Option<PathBuf>,
    /// `<stamp>.json`: start time and title
    pub meta: Option<PathBuf>,
}

/// A stamp safe for a folder name and a button (Telegram's button data holds at most 64 bytes).
pub fn clean_stamp(s: &str) -> String {
    s.chars().filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_').take(40).collect()
}

/// Finished recordings not yet handled: every file of the stamp quiet for `quiet` (a WAV that still grows is
/// still being recorded), and no notes or error saved for it yet. Oldest stamp first.
pub fn find_ready(dir: &Path, out_dir: &Path, now: std::time::SystemTime, quiet: std::time::Duration, busy: &HashSet<String>) -> Vec<Recording> {
    let Ok(rd) = std::fs::read_dir(dir) else { return vec![] };
    let mut by: HashMap<String, Recording> = HashMap::new();
    let mut fresh: HashSet<String> = HashSet::new();
    for e in rd.flatten() {
        let p = e.path();
        if !p.is_file() {
            continue;
        }
        let Some(stem) = p.file_stem().and_then(|s| s.to_str()).map(String::from) else { continue };
        let ext = p.extension().and_then(|x| x.to_str()).unwrap_or("").to_lowercase();
        let (stamp, role) = if ext == "json" {
            (stem.clone(), "meta")
        } else if AUDIO_EXT.contains(&ext.as_str()) {
            if let Some(s) = stem.strip_suffix("-me") {
                (s.to_string(), "me")
            } else if let Some(s) = stem.strip_suffix("-them") {
                (s.to_string(), "them")
            } else {
                (stem.clone(), "single")
            }
        } else {
            continue;
        };
        let stamp = clean_stamp(&stamp);
        if stamp.is_empty() {
            continue;
        }
        let modified = e.metadata().and_then(|m| m.modified()).unwrap_or(now);
        if now.duration_since(modified).unwrap_or_default() < quiet {
            fresh.insert(stamp.clone());
        }
        let r = by.entry(stamp.clone()).or_insert_with(|| Recording { stamp, ..Default::default() });
        match role {
            "meta" => r.meta = Some(p),
            "me" => r.me = Some(p),
            "them" => r.them = Some(p),
            _ => r.single = Some(p),
        }
    }
    let mut v: Vec<Recording> = by
        .into_values()
        .filter(|r| r.me.is_some() || r.them.is_some() || r.single.is_some())
        .filter(|r| !fresh.contains(&r.stamp) && !busy.contains(&r.stamp))
        .filter(|r| !out_dir.join(&r.stamp).join("meta.json").exists() && !out_dir.join(&r.stamp).join("error.txt").exists())
        .collect();
    v.sort_by(|a, b| a.stamp.cmp(&b.stamp));
    v
}

/// Title and start time from the recorder's `<stamp>.json` (names read loosely: the recorder is another
/// program and may grow).
pub fn read_meta(path: Option<&Path>) -> (Option<String>, Option<String>) {
    let Some(v) = path.and_then(|p| std::fs::read_to_string(p).ok()).and_then(|t| serde_json::from_str::<Value>(&t).ok()) else { return (None, None) };
    let s = |keys: &[&str]| keys.iter().find_map(|k| v[*k].as_str().map(str::trim).filter(|x| !x.is_empty()).map(String::from));
    (s(&["title", "name"]), s(&["start", "started", "start_time", "started_at", "startedAt"]))
}

// ---------- the summary ----------

#[derive(Clone, Debug, PartialEq, Default, Serialize, Deserialize)]
pub struct ActionItem {
    pub what: String,
    #[serde(default)]
    pub owner: String,
    #[serde(default)]
    pub due: String,
}

#[derive(Clone, Debug, PartialEq, Default, Serialize, Deserialize)]
pub struct Notes {
    pub title: String,
    pub summary: Vec<String>,
    pub decisions: Vec<String>,
    pub action_items: Vec<ActionItem>,
}

pub const SUMMARY_PROMPT: &str = "You write meeting notes for the owner. In the transcript, \"Me\" is the owner and \"Them\" is everyone else on the call; \
a transcript without labels is one recording of everyone. Reply with JSON only, nothing before or after it, in this shape:\n\
{\"title\": \"a short title\", \"summary\": [\"at most 5 short lines\"], \"decisions\": [\"each decision made\"], \
\"action_items\": [{\"what\": \"the task\", \"owner\": \"who will do it, Me for the owner, empty if not said\", \"due\": \"the date or time as said, empty if not said\"}]}\n\
Use only what the transcript says; never invent a decision, an owner or a date. Write in English even when the meeting was in Bangla, and keep names as they were said. \
The transcript was made by a machine and may have wrong words; where a part makes no sense, leave it out.";

const MERGE_PROMPT: &str = "These are notes, as JSON, from consecutive parts of one meeting. Merge them into one set of notes in exactly the same JSON shape: \
at most 5 summary lines for the whole meeting, every decision and action item once. Reply with JSON only.";

fn strs(v: &Value) -> Vec<String> {
    let clean = |s: &str| s.trim().trim_start_matches(['-', '*', '•']).trim().to_string();
    match v {
        Value::Array(a) => a
            .iter()
            .filter_map(|x| x.as_str().map(String::from).or_else(|| x["text"].as_str().map(String::from)))
            .map(|s| clean(&s))
            .filter(|s| !s.is_empty())
            .collect(),
        Value::String(s) => s.lines().map(clean).filter(|s| !s.is_empty()).collect(),
        _ => vec![],
    }
}

/// The model's notes, read loosely (fences, thinking, a string where a list was asked). None when there is no
/// summary at all, so the caller can ask the next engine.
pub fn parse_notes(reply: &str) -> Option<Notes> {
    let v = crate::agent_guard::parse_loose(reply)?;
    let cut = |s: &str, n: usize| s.chars().take(n).collect::<String>();
    let summary: Vec<String> = strs(&v["summary"]).into_iter().take(5).map(|s| cut(&s, 300)).collect();
    if summary.is_empty() {
        return None;
    }
    let field = |x: &Value, keys: &[&str]| keys.iter().find_map(|k| x[*k].as_str().map(str::trim).filter(|s| !s.is_empty()).map(String::from)).unwrap_or_default();
    let action_items = v["action_items"]
        .as_array()
        .map(|a| {
            a.iter()
                .filter_map(|x| match x {
                    Value::String(s) => Some(ActionItem { what: s.trim().to_string(), ..Default::default() }),
                    o => Some(ActionItem { what: field(o, &["what", "task", "item", "action"]), owner: field(o, &["owner", "who"]), due: field(o, &["due", "when", "date"]) }),
                })
                .filter(|i| !i.what.is_empty())
                .map(|i| ActionItem { what: cut(&i.what, 300), owner: cut(&i.owner, 60), due: cut(&i.due, 60) })
                .take(15)
                .collect()
        })
        .unwrap_or_default();
    Some(Notes {
        title: cut(v["title"].as_str().unwrap_or("").trim(), 80),
        summary,
        decisions: strs(&v["decisions"]).into_iter().take(15).map(|s| cut(&s, 300)).collect(),
        action_items,
    })
}

/// Engines whose terms say they don't train on what they are sent (docs/ENGINES.md): Groq, Z.ai, Workers AI.
/// Free Gemini may use prompts to improve Google's products, so only when the owner allows it; OpenRouter's free
/// models and any address this code does not know: never. Judged by the address as well as the provider name,
/// because engines from the old settings are named "env-..." or "backup-...".
pub fn is_private(e: &crate::engines::Engine, allow_gemini: bool) -> bool {
    let url = e.base_url.to_lowercase();
    let p = e.provider.to_lowercase();
    if p == "groq" || url.contains("api.groq.com") || p == "zai" || url.contains("api.z.ai") || p == "cloudflare" || url.starts_with("binding:") {
        return true;
    }
    allow_gemini && (p == "google" || url.contains("generativelanguage.googleapis.com"))
}

/// The engine ids a meeting must not reach.
pub fn private_exclude(engines: &[&crate::engines::Engine], allow_gemini: bool) -> Vec<String> {
    engines.iter().filter(|e| !is_private(e, allow_gemini)).map(|e| e.id.clone()).collect()
}

/// A transcript cut at line ends into parts of at most `max` characters (a line longer than that is its own part).
pub fn split_transcript(text: &str, max: usize) -> Vec<String> {
    let mut parts: Vec<String> = Vec::new();
    let mut cur = String::new();
    for line in text.lines() {
        if !cur.is_empty() && cur.chars().count() + line.chars().count() + 1 > max {
            parts.push(std::mem::take(&mut cur));
        }
        if !cur.is_empty() {
            cur.push('\n');
        }
        cur.push_str(line);
    }
    if !cur.is_empty() || parts.is_empty() {
        parts.push(cur);
    }
    parts
}

/// About 4,000 tokens: one part fits a free Groq model's per-minute token allowance with room for the answer.
pub const PART_CHARS: usize = 16_000;

/// Notes from a transcript through the router (kind `long`), on private engines only. A long transcript is
/// summarised in parts and the parts' notes merged.
pub async fn summarise(llm: &RoutedLlm, title: &str, transcript: &str, allow_gemini: bool, reference: &str) -> Result<Notes> {
    let engines = llm.engines();
    let exclude = private_exclude(&engines, allow_gemini);
    if exclude.len() >= engines.len() {
        bail!("{NO_PRIVATE_ENGINE}");
    }
    let parts = split_transcript(transcript, PART_CHARS);
    let head = if title.is_empty() { String::new() } else { format!("Meeting: {title}\n\n") };
    if parts.len() == 1 {
        return ask(llm, &exclude, SUMMARY_PROMPT, &format!("{head}TRANSCRIPT:\n{}", parts[0]), reference).await;
    }
    let n = parts.len();
    let mut partial = Vec::new();
    for (i, p) in parts.iter().enumerate() {
        let notes = ask(llm, &exclude, SUMMARY_PROMPT, &format!("{head}TRANSCRIPT (part {} of {n}):\n{p}", i + 1), reference).await?;
        partial.push(serde_json::to_value(&notes)?);
    }
    ask(llm, &exclude, MERGE_PROMPT, &format!("{head}{}", Value::Array(partial)), reference).await
}

/// One summary call; an answer in the wrong shape counts against that engine and the next one is asked once.
async fn ask(llm: &RoutedLlm, exclude: &[String], system: &str, user: &str, reference: &str) -> Result<Notes> {
    let mut ex = exclude.to_vec();
    for _ in 0..2 {
        let tag = TurnTag { exclude: ex.clone(), ..TurnTag::new("long", reference) };
        let req = ChatRequest { messages: vec![Message::new("system", system), Message::new("user", user)], tools: vec![], json_mode: false };
        let m = crate::engines::with_turn(tag.clone(), llm.chat(req)).await?;
        if let Some(n) = parse_notes(&m.content) {
            return Ok(n);
        }
        let Some(by) = tag.answered_by() else { break };
        // the learning loop: this engine got a "long" job wrong
        llm.ledger().set_verdict(reference, Some(&by), false, "shape");
        ex.push(by);
    }
    bail!("the engines' notes were not in the expected shape")
}

// ---------- what is saved and shown ----------

/// `<data_dir>/meetings/<stamp>/meta.json`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Meeting {
    pub stamp: String,
    pub title: String,
    /// when it started, as the recorder or Telegram said (RFC 3339 when known)
    pub started: String,
    /// local date, YYYY-MM-DD
    pub date: String,
    pub minutes: u64,
    pub summary: Vec<String>,
    pub decisions: Vec<String>,
    pub action_items: Vec<ActionItem>,
    #[serde(default)]
    pub poor: Option<String>,
    /// "recorder" or "telegram"
    pub source: String,
}

fn item_line(i: &ActionItem) -> String {
    let extra: Vec<&str> = [i.owner.as_str(), i.due.as_str()].into_iter().filter(|s| !s.is_empty()).collect();
    if extra.is_empty() {
        i.what.clone()
    } else {
        format!("{} ({})", i.what, extra.join(", "))
    }
}

pub fn notes_markdown(m: &Meeting) -> String {
    let mut s = format!("# {}\n\n{} · {} min · {}\n\n", m.title, m.date, m.minutes, m.stamp);
    if let Some(p) = &m.poor {
        s.push_str(&format!("{p}\n\n"));
    }
    s.push_str("## Summary\n\n");
    for l in &m.summary {
        s.push_str(&format!("- {l}\n"));
    }
    s.push_str("\n## Decisions\n\n");
    if m.decisions.is_empty() {
        s.push_str("- none said\n");
    }
    for d in &m.decisions {
        s.push_str(&format!("- {d}\n"));
    }
    s.push_str("\n## Action items\n\n");
    if m.action_items.is_empty() {
        s.push_str("- none said\n");
    }
    for (n, i) in m.action_items.iter().enumerate() {
        s.push_str(&format!("{}. {}\n", n + 1, item_line(i)));
    }
    s.push_str("\nThe full transcript is in transcript.md beside this file.\n");
    s
}

pub fn telegram_text(m: &Meeting) -> String {
    let mut s = format!("📝 Meeting notes: {}\n{} · {} min\n\n", m.title, m.date, m.minutes);
    for l in &m.summary {
        s.push_str(&format!("• {l}\n"));
    }
    if !m.decisions.is_empty() {
        s.push_str("\nDecisions:\n");
        for d in m.decisions.iter().take(8) {
            s.push_str(&format!("• {d}\n"));
        }
    }
    if !m.action_items.is_empty() {
        s.push_str("\nAction items:\n");
        for (n, i) in m.action_items.iter().take(8).enumerate() {
            s.push_str(&format!("{}. {}\n", n + 1, item_line(i)));
        }
    }
    if let Some(p) = &m.poor {
        s.push_str(&format!("\n{p}\n"));
    }
    s.trim_end().to_string()
}

/// ⏰ Remind for each action item (two to a row), then 📄 Full notes. A press arrives as the owner's own
/// "/meetings remind <stamp> <n>" or "/meetings full <stamp>", so it goes through the normal command path.
pub fn keyboard(m: &Meeting) -> Value {
    let n = m.action_items.len().min(8);
    let label = |i: usize| if n == 1 { "⏰ Remind".to_string() } else { format!("⏰ Remind {}", i + 1) };
    let buttons: Vec<Value> = (0..n).map(|i| json!({"text": label(i), "callback_data": format!("/meetings remind {} {}", m.stamp, i + 1)})).collect();
    let mut rows: Vec<Value> = buttons.chunks(2).map(|c| Value::Array(c.to_vec())).collect();
    rows.push(json!([{"text": "📄 Full notes", "callback_data": format!("/meetings full {}", m.stamp)}]));
    json!({ "inline_keyboard": rows })
}

/// `meeting-<date>-<slug>` (the store cuts names at 40 characters).
pub fn fact_name(m: &Meeting) -> String {
    format!("meeting-{}-{}", m.date, crate::brain::store::slugify(&m.title))
}

/// The memory fact: the summary only, never the transcript (the full notes stay on disk, recalled on demand).
pub fn fact_text(m: &Meeting) -> String {
    let s = format!("Meeting {} \"{}\": {} (full notes: /meetings full {})", m.date, m.title, m.summary.join(" "), m.stamp);
    s.chars().take(crate::brain::store::MAX_FACT_CHARS).collect()
}

/// Recent meetings (newest first) and the stamps that failed, from the output folder.
pub fn list_meetings(out_dir: &Path) -> (Vec<Meeting>, Vec<(String, String)>) {
    let (mut ok, mut failed) = (Vec::new(), Vec::new());
    let Ok(rd) = std::fs::read_dir(out_dir) else { return (ok, failed) };
    for e in rd.flatten() {
        let p = e.path();
        if let Some(m) = std::fs::read_to_string(p.join("meta.json")).ok().and_then(|t| serde_json::from_str::<Meeting>(&t).ok()) {
            ok.push(m);
        } else if let Ok(err) = std::fs::read_to_string(p.join("error.txt")) {
            failed.push((e.file_name().to_string_lossy().to_string(), err.lines().next().unwrap_or("").chars().take(120).collect()));
        }
    }
    ok.sort_by(|a, b| (b.date.as_str(), b.stamp.as_str()).cmp(&(a.date.as_str(), a.stamp.as_str())));
    failed.sort();
    (ok, failed)
}

const MONTHS: &[&str] = &["jan", "feb", "mar", "apr", "may", "jun", "jul", "aug", "sep", "oct", "nov", "dec"];
const DAYS: &[&str] = &["mon", "tue", "wed", "thu", "fri", "sat", "sun"];

/// The day an action item is due, from what was said ("Friday", "tomorrow", "24 Dec", "2026-12-24", "in 3
/// days", "next week"). None when no day can be read; a weekday means the next one after today.
pub fn parse_due(due: &str, today: NaiveDate) -> Option<NaiveDate> {
    let l = due.to_lowercase();
    let words: Vec<String> = l.split(|c: char| !c.is_alphanumeric() && c != '-').filter(|w| !w.is_empty()).map(String::from).collect();
    for w in &words {
        if let Ok(d) = NaiveDate::parse_from_str(w, "%Y-%m-%d") {
            return Some(d);
        }
    }
    let has = |x: &str| words.iter().any(|w| w == x);
    if has("today") || has("tonight") || has("eod") {
        return Some(today);
    }
    if has("tomorrow") {
        return Some(today + Duration::days(1));
    }
    if let Some(i) = words.iter().position(|w| w == "in") {
        if let (Some(n), Some(unit)) = (words.get(i + 1).and_then(|w| w.parse::<i64>().ok()), words.get(i + 2)) {
            if unit.starts_with("day") {
                return Some(today + Duration::days(n));
            }
            if unit.starts_with("week") {
                return Some(today + Duration::days(7 * n));
            }
        }
    }
    // "24 dec", "dec 24", "december 24th"
    let month = words.iter().position(|w| w.len() >= 3 && MONTHS.contains(&&w[..3]) && (w.len() == 3 || "january february march april may june july august september october november december".contains(w.as_str())));
    if let Some(mi) = month {
        let num = |w: &String| w.trim_end_matches(|c: char| c.is_alphabetic()).parse::<u32>().ok().filter(|d| (1..=31).contains(d));
        let day = words.get(mi + 1).and_then(num).or_else(|| mi.checked_sub(1).and_then(|j| words.get(j)).and_then(num));
        if let Some(d) = day {
            let m = MONTHS.iter().position(|x| *x == &words[mi][..3]).unwrap() as u32 + 1;
            let this = NaiveDate::from_ymd_opt(today.year(), m, d)?;
            return Some(if this < today { NaiveDate::from_ymd_opt(today.year() + 1, m, d)? } else { this });
        }
    }
    for w in &words {
        if w.len() >= 3 {
            if let Some(i) = DAYS.iter().position(|d| w.starts_with(d) && (w.len() == 3 || w.ends_with("day") || w.len() <= 5)) {
                let ahead = (i as i64 - today.weekday().num_days_from_monday() as i64 + 7) % 7;
                return Some(today + Duration::days(if ahead == 0 { 7 } else { ahead }));
            }
        }
    }
    if l.contains("next week") {
        return Some(today + Duration::days(7));
    }
    None
}

pub const RECORDING_LINE_EN: &str = "Quick note: I'm recording this call so I can take accurate notes. The recording stays on my own laptop. Tell me if you'd rather I didn't.";
pub const RECORDING_LINE_BN: &str = "একটা কথা: ঠিকমতো নোট রাখার জন্য আমি এই কলটা রেকর্ড করছি। রেকর্ডিং শুধু আমার নিজের ল্যাপটপে থাকবে। আপত্তি থাকলে বলবেন।";

/// /recording: the line to tell the other people before recording (many places require it).
/// The /meetings list: recent notes and failed ones.
pub fn meetings_list_text(c: &MeetingsConfig) -> String {
    // the cloud's copy has no buttons
    meetings_list_out(c).text.replace("\n\nTap Notes and a number for the full notes.", "")
}

fn items(n: usize) -> String {
    match n {
        0 => "no action items".into(),
        1 => "1 action item".into(),
        n => format!("{n} action items"),
    }
}

/// A recording's folder name as a time he knows: "20261219-1430" or "tg-20261219-143005" -> "19 Dec 2:30 PM".
pub fn stamp_label(stamp: &str) -> String {
    let t = stamp.trim_start_matches("tg-");
    chrono::NaiveDateTime::parse_from_str(t, "%Y%m%d-%H%M%S")
        .or_else(|_| chrono::NaiveDateTime::parse_from_str(&format!("{t}00"), "%Y%m%d-%H%M%S"))
        .map(|d| d.format("%-d %b %-I:%M %p").to_string())
        .unwrap_or_else(|_| "earlier".to_string())
}

/// /meetings: recent notes (a button opens each) and failed ones (a button tries again).
pub fn meetings_list_out(c: &MeetingsConfig) -> crate::menu::Out {
    let (ok, failed) = list_meetings(&c.out_dir);
    if ok.is_empty() && failed.is_empty() {
        return crate::menu::Out::text(if backend(c) == Backend::None { NO_BACKEND.to_string() } else { format!("No meeting notes yet.\n{NOTES_USAGE}") });
    }
    let mut s = String::from("📝 Recent meetings\n");
    let mut rows: Vec<Vec<(String, String)>> = Vec::new();
    for (i, m) in ok.iter().take(8).enumerate() {
        s.push_str(&format!("{}. {} {}: {}\n", i + 1, m.date, m.title, items(m.action_items.len())));
        rows.push(vec![(format!("Notes {}", i + 1), format!("/meetings full {}", m.stamp))]);
    }
    let rows: Vec<Vec<(String, String)>> = rows.chunks(4).map(|c| c.iter().flatten().cloned().collect()).collect();
    let mut rows = rows;
    for (stamp, err) in failed.iter().take(5) {
        let when = stamp_label(stamp);
        if transcript_only(err) && c.out_dir.join(stamp).join("transcript.md").exists() {
            s.push_str(&format!("• Transcript from {when}\n"));
            rows.push(vec![(format!("📄 Transcript ({when})"), format!("/meetings full {stamp}"))]);
            continue;
        }
        s.push_str(&format!("• The recording from {when} didn't work: {}\n", plain_failure(err)));
        if backend(c) != Backend::None {
            rows.push(vec![(format!("🔁 Try again ({when})"), format!("/meetings retry {stamp}"))]);
        }
    }
    if !ok.is_empty() {
        s.push_str("\nTap Notes and a number for the full notes.");
    }
    crate::menu::Out { text: s.trim_end().to_string(), keyboard: crate::menu::keyboard(rows) }
}

pub fn recording_text() -> String {
    format!("Send or say this before you record:\n\nEnglish:\n{RECORDING_LINE_EN}\n\nবাংলা:\n{RECORDING_LINE_BN}")
}

/// Is this message a request for meeting notes? ("notes", "notes: REHAB call", "/notes")
pub fn is_notes_request(text: &str) -> bool {
    let first = text.split_whitespace().next().unwrap_or("").to_lowercase();
    let first = first.split('@').next().unwrap_or("").trim_end_matches([':', ',', '.']);
    first == "notes" || first == "/notes"
}

/// The title the owner gave after "notes" ("notes REHAB call" -> "REHAB call").
pub fn notes_title(text: &str) -> Option<String> {
    let t = text.trim();
    let rest = t.split_once(char::is_whitespace).map(|(_, r)| r.trim().trim_start_matches([':', '-']).trim()).unwrap_or("");
    (!rest.is_empty()).then(|| rest.chars().take(80).collect())
}

// ---------- in the daemon ----------

/// One meeting at a time (RAM), and which stamps are being worked on now.
#[derive(Default)]
pub struct Runtime {
    pub lock: Arc<tokio::sync::Mutex<()>>,
    pub active: Mutex<HashSet<String>>,
}

/// What a meeting's audio is.
#[derive(Debug, Clone)]
pub enum Input {
    Tracks { me: Option<PathBuf>, them: Option<PathBuf> },
    One(PathBuf),
}

impl Daemon {
    fn local_now(&self) -> chrono::NaiveDateTime {
        (Utc::now() + Duration::minutes(self.cfg.tz_offset_minutes as i64)).naive_utc()
    }

    /// The provider for summaries: the routed one when there is one, else one built from the plan (a single
    /// engine). Either way `summarise` keeps meeting text off engines that may train on it.
    fn meeting_llm(&self) -> Result<Arc<RoutedLlm>> {
        if let Some(r) = self.router.get() {
            return Ok(r.clone());
        }
        let plan = crate::engines::plan_from_config(&self.cfg);
        Ok(Arc::new(RoutedLlm::from_plan(&reqwest::Client::new(), &plan, self.engine_ledger.clone()).map_err(|_| anyhow!("{NO_PRIVATE_ENGINE}"))?))
    }

    /// The 15-second tick: start the oldest finished recording, if nothing else is being transcribed.
    pub fn tick_meetings(self: &Arc<Self>) {
        if self.agent.is_stopped() || self.meetings.lock.try_lock().is_err() {
            return;
        }
        let c = &self.cfg.meetings;
        let busy = self.meetings.active.lock().unwrap().clone();
        let Some(rec) = find_ready(&c.dir, &c.out_dir, std::time::SystemTime::now(), std::time::Duration::from_secs(c.quiet_secs), &busy).into_iter().next() else { return };
        if backend(c) == Backend::None {
            // said once per recording: the error file stops the next tick from asking again
            let _ = std::fs::create_dir_all(c.out_dir.join(&rec.stamp));
            let _ = std::fs::write(c.out_dir.join(&rec.stamp).join("error.txt"), NO_BACKEND);
            let d = self.clone();
            tokio::spawn(async move { d.reply_pub(&format!("🎙 A new recording is waiting. {NO_BACKEND} I've kept it, so its notes can be made once they are.")).await });
            return;
        }
        self.meetings.active.lock().unwrap().insert(rec.stamp.clone());
        let d = self.clone();
        tokio::spawn(async move {
            let _ = d.process_recording(&rec).await;
        });
    }

    /// A recording from the folder, end to end. Failures are told to the owner and kept in error.txt.
    pub async fn process_recording(&self, rec: &Recording) -> Result<Meeting> {
        let (title, started) = read_meta(rec.meta.as_deref());
        let input = if rec.me.is_some() || rec.them.is_some() { Input::Tracks { me: rec.me.clone(), them: rec.them.clone() } } else { Input::One(rec.single.clone().unwrap_or_default()) };
        self.run_meeting_told(&rec.stamp, title, started, input, "recorder").await
    }

    /// A recording the owner sent on Telegram: fetched, then the same pipeline.
    pub async fn process_telegram_audio(&self, file: &crate::telegram::FileRef, title: Option<String>) -> Result<Meeting> {
        let now = self.local_now();
        let stamp = format!("tg-{}", now.format("%Y%m%d-%H%M%S"));
        let out = self.cfg.meetings.out_dir.join(&stamp);
        let ext = file.name.as_deref().and_then(|n| n.rsplit_once('.').map(|(_, e)| e.to_lowercase())).filter(|e| AUDIO_EXT.contains(&e.as_str())).unwrap_or_else(|| if file.kind == "voice" { "ogg".into() } else { "audio".into() });
        let audio = out.join(format!("audio.{ext}"));
        self.meetings.active.lock().unwrap().insert(stamp.clone());
        if let Err(e) = self.notifier.download(&file.id, &audio).await {
            self.meetings.active.lock().unwrap().remove(&stamp);
            self.reply_pub(&format!("❌ I couldn't fetch that recording: {e}")).await;
            return Err(e);
        }
        let started = (Utc::now()).to_rfc3339_opts(chrono::SecondsFormat::Secs, true);
        let _ = std::fs::write(out.join("request.json"), json!({"title": title, "started": started}).to_string());
        self.run_meeting_told(&stamp, title, Some(started), Input::One(audio), "telegram").await
    }

    async fn run_meeting_told(&self, stamp: &str, title: Option<String>, started: Option<String>, input: Input, source: &str) -> Result<Meeting> {
        let _one_at_a_time = self.meetings.lock.lock().await;
        let r = self.run_meeting(stamp, title.clone(), started, input, source).await;
        self.meetings.active.lock().unwrap().remove(stamp);
        let out = self.cfg.meetings.out_dir.join(stamp);
        let _ = std::fs::remove_dir_all(out.join("work"));
        if let Err(e) = &r {
            let _ = std::fs::create_dir_all(&out);
            let _ = std::fs::write(out.join("error.txt"), format!("{e:#}"));
            eprintln!("meeting {stamp}: {}", crate::config::redact(&format!("{e:#}"), &self.cfg.secrets()));
            let what = title.unwrap_or_else(|| format!("recording {stamp}"));
            let transcript = out.join("transcript.md");
            if transcript_only(&format!("{e:#}")) && transcript.exists() {
                // transcripts only: send the text itself, no error and no Try again
                let cap = format!("📄 Transcript saved for {what}.");
                if self.notifier.send_file(&transcript, &cap).await.is_err() {
                    let keyboard = crate::menu::keyboard(vec![vec![("📄 Transcript".to_string(), format!("/meetings full {stamp}"))]]);
                    self.send_out(&crate::menu::Out { text: cap, keyboard }).await;
                }
                return r;
            }
            let why = plain_failure(&format!("{e:#}"));
            let keyboard = crate::menu::keyboard(vec![vec![("🔁 Try again".to_string(), format!("/meetings retry {stamp}"))]]);
            self.send_out(&crate::menu::Out { text: format!("❌ Meeting notes for {what} didn't work: {why}."), keyboard }).await;
        }
        r
    }

    /// Transcribe (or reuse a saved transcript), summarise, save, remember, and post with buttons.
    async fn run_meeting(&self, stamp: &str, title: Option<String>, started: Option<String>, input: Input, source: &str) -> Result<Meeting> {
        let c = self.cfg.meetings.clone();
        let out = c.out_dir.join(stamp);
        let work = out.join("work");
        std::fs::create_dir_all(&out)?;
        let _ = std::fs::remove_file(out.join("error.txt"));
        let saved = out.join("transcript.json");
        let (turns, segs): (Vec<Turn>, Vec<Segment>) = match std::fs::read_to_string(&saved).ok().and_then(|t| serde_json::from_str::<(Vec<Turn>, Vec<Segment>)>(&t).ok()) {
            Some(x) => x, // a retry after the summary failed: don't transcribe again
            None => {
                let http = reqwest::Client::new();
                let (turns, segs) = match &input {
                    Input::One(p) => {
                        let s = transcribe(&c, &http, p, &work).await?;
                        (single_track(&s), s)
                    }
                    Input::Tracks { me, them } => {
                        let me_s = match me {
                            Some(p) => transcribe(&c, &http, p, &work.join("me")).await?,
                            None => vec![],
                        };
                        let them_s = match them {
                            Some(p) => transcribe(&c, &http, p, &work.join("them")).await?,
                            None => vec![],
                        };
                        // one track only (mic only, in person): everyone is on it
                        let turns = if me.is_none() || them.is_none() { single_track(if me.is_some() { &me_s } else { &them_s }) } else { merge_tracks(&me_s, &them_s) };
                        let mut all = me_s;
                        all.extend(them_s);
                        (turns, all)
                    }
                };
                if turns.is_empty() {
                    bail!("I heard no speech in that recording");
                }
                std::fs::write(&saved, serde_json::to_string(&(&turns, &segs))?)?;
                let head = format!("# Transcript: {}\n\n", title.clone().unwrap_or_else(|| stamp.to_string()));
                std::fs::write(out.join("transcript.md"), format!("{head}{}\n", transcript_text(&turns)))?;
                (turns, segs)
            }
        };
        let poor = poor_transcript(&segs).map(String::from);
        let llm = self.meeting_llm()?;
        let reference = format!("meeting-{stamp}");
        let notes = summarise(&llm, title.as_deref().unwrap_or(""), &transcript_text(&turns), c.allow_gemini, &reference).await?;
        let date = started
            .as_deref()
            .and_then(|s| DateTime::parse_from_rfc3339(s).ok())
            .map(|t| (t.with_timezone(&Utc) + Duration::minutes(self.cfg.tz_offset_minutes as i64)).date_naive())
            .or_else(|| started.as_deref().and_then(|s| s.get(..10)).and_then(|s| NaiveDate::parse_from_str(s, "%Y-%m-%d").ok()))
            .unwrap_or_else(|| self.local_now().date());
        let title = title.filter(|t| !t.trim().is_empty()).or_else(|| Some(notes.title.clone()).filter(|t| !t.is_empty())).unwrap_or_else(|| format!("Meeting {stamp}"));
        let minutes = segs.iter().map(|s| s.end_ms).max().unwrap_or(0).div_ceil(60_000);
        let m = Meeting {
            stamp: stamp.into(),
            title,
            started: started.unwrap_or_default(),
            date: date.format("%Y-%m-%d").to_string(),
            minutes,
            summary: notes.summary,
            decisions: notes.decisions,
            action_items: notes.action_items,
            poor,
            source: source.into(),
        };
        std::fs::write(out.join("notes.md"), notes_markdown(&m))?;
        std::fs::write(out.join("meta.json"), serde_json::to_string_pretty(&m)?)?;
        // memory: the summary only, tagged with any venture it names, so "what did we agree with..." finds it
        let mut tags = vec!["meeting".to_string()];
        for v in crate::brain::ventures::get().detect(&format!("{} {}", m.title, m.summary.join(" "))) {
            tags.push(v.key.clone());
        }
        match self.store.remember(Some(&fact_name(&m)), &tags, &fact_text(&m)) {
            Ok(_) => {
                if let Some(s) = self.shared.get() {
                    s.nudge();
                }
            }
            Err(e) => eprintln!("meetings: could not save the memory fact: {e}"),
        }
        self.store.log("meeting", crate::brain::store::Origin::System, &format!("meeting notes saved: {} ({stamp})", m.title), true);
        let text = crate::config::redact(&telegram_text(&m), &self.cfg.secrets());
        if let Err(e) = self.notifier.send_with_buttons(&text, &keyboard(&m)).await {
            eprintln!("meetings: could not send the summary: {e}");
        }
        Ok(m)
    }

    /// A Telegram recording with the caption "notes": acknowledge now, work in the background.
    pub async fn notes_from_telegram(self: &Arc<Self>, file: crate::telegram::FileRef, title: Option<String>) {
        if backend(&self.cfg.meetings) == Backend::None {
            return self.reply_pub(NO_BACKEND).await;
        }
        if file.size.is_some_and(|s| s > crate::telegram::MAX_DOWNLOAD_BYTES) {
            return self.reply_pub("That file is over 20 MB, and Telegram doesn't let bots download bigger files. Send it in parts, or record at a lower (voice) quality.").await;
        }
        let writes_notes = self.meeting_llm().is_ok_and(|l| {
            let e = l.engines();
            private_exclude(&e, self.cfg.meetings.allow_gemini).len() < e.len()
        });
        let what = if writes_notes { "the notes" } else { "the transcript" };
        self.reply_pub(&format!("📝 Got it. I'll transcribe it and send {what} when it's ready (a few minutes for a long call).")).await;
        let d = self.clone();
        tokio::spawn(async move {
            let _ = d.process_telegram_audio(&file, title).await;
        });
    }

    /// /meetings [full <stamp> | remind <stamp> <n> | retry <stamp>]
    pub async fn meetings_command(self: &Arc<Self>, arg: &str) {
        let c = &self.cfg.meetings;
        let w: Vec<&str> = arg.split_whitespace().collect();
        let out_of = |s: &str| c.out_dir.join(clean_stamp(s));
        match w.as_slice() {
            [] => self.send_out(&meetings_list_out(c)).await,
            ["full", stamp] => {
                let dir = out_of(stamp);
                let file = [dir.join("notes.md"), dir.join("transcript.md")].into_iter().find(|p| p.exists());
                match file {
                    Some(f) => {
                        let cap = if f.ends_with("transcript.md") {
                            format!("Transcript {}", clean_stamp(stamp))
                        } else {
                            format!("Meeting notes {} (the transcript is in transcript.md on the laptop)", clean_stamp(stamp))
                        };
                        if let Err(e) = self.notifier.send_file(&f, &cap).await {
                            self.reply_pub(&format!("❌ couldn't send the notes: {e}")).await;
                        }
                    }
                    None => self.reply_pub("I can't find those notes any more. Meetings > Recent meetings lists the ones I have.").await,
                }
            }
            ["remind", stamp, n] => self.remind_item(stamp, n).await,
            ["retry", stamp] => {
                let stamp = clean_stamp(stamp);
                let dir = c.out_dir.join(&stamp);
                if dir.join("meta.json").exists() {
                    return self.reply_pub("Those notes are already done. Meetings > Recent meetings shows them.").await;
                }
                if !dir.join("error.txt").exists() {
                    return self.reply_pub("There's nothing to try again for that one.").await;
                }
                let _ = std::fs::remove_file(dir.join("error.txt"));
                // a Telegram recording is kept in its folder; a recorder one is picked up again from MEETINGS_DIR
                let audio = std::fs::read_dir(&dir).ok().and_then(|rd| rd.flatten().map(|e| e.path()).find(|p| p.file_stem().is_some_and(|s| s == "audio")));
                match audio {
                    Some(a) => {
                        let title = std::fs::read_to_string(dir.join("request.json")).ok().and_then(|t| serde_json::from_str::<Value>(&t).ok()).and_then(|v| v["title"].as_str().map(String::from));
                        self.reply_pub("🔁 Trying again.").await;
                        let d = self.clone();
                        tokio::spawn(async move {
                            let _ = d.run_meeting_told(&stamp, title, None, Input::One(a), "telegram").await;
                        });
                    }
                    None => self.reply_pub("🔁 I'll pick it up again from the recordings folder within a minute.").await,
                }
            }
            _ => self.send_out(&meetings_list_out(c)).await,
        }
    }

    /// ⏰ Remind: a one-shot reminder at 9:00 local on the item's due day (tomorrow when no day was said).
    async fn remind_item(&self, stamp: &str, n: &str) {
        let path = self.cfg.meetings.out_dir.join(clean_stamp(stamp)).join("meta.json");
        let Some(m) = std::fs::read_to_string(&path).ok().and_then(|t| serde_json::from_str::<Meeting>(&t).ok()) else {
            return self.reply_pub("I can't find that meeting any more. Meetings > Recent meetings lists the ones I have.").await;
        };
        let Some(item) = n.parse::<usize>().ok().and_then(|i| i.checked_sub(1)).and_then(|i| m.action_items.get(i)) else {
            return self.reply_pub("That meeting has no such action item.").await;
        };
        let message = format!("Meeting action ({}): {}", m.title, item_line(item));
        if let Some(j) = self.scheduler.list().into_iter().find(|j| j.message == message) {
            let keyboard = crate::menu::keyboard(vec![vec![("✖ Cancel the reminder".to_string(), format!("/cancel {}", j.id))]]);
            return self.send_out(&crate::menu::Out { text: "That reminder is already set.".into(), keyboard }).await;
        }
        let now_local = self.local_now();
        let today = now_local.date();
        let due = parse_due(&item.due, today).filter(|d| *d >= today);
        let day = due.unwrap_or(today + Duration::days(1));
        let tz = Duration::minutes(self.cfg.tz_offset_minutes as i64);
        let mut at_local = day.and_hms_opt(9, 0, 0).unwrap();
        if at_local <= now_local {
            at_local = now_local + Duration::hours(1); // due today and 9:00 has passed: in an hour
        }
        let at_utc = DateTime::<Utc>::from_naive_utc_and_offset(at_local - tz, Utc);
        let note = if due.is_none() { " (no day was said, so tomorrow)" } else { "" };
        match self.scheduler.add(crate::scheduler::JobKind::Reminder, Some(&crate::scheduler::once_spec(at_utc)), &message, None, Utc::now()) {
            Ok(id) => {
                let keyboard = crate::menu::keyboard(vec![vec![("✖ Cancel the reminder".to_string(), format!("/cancel {id}"))]]);
                self.send_out(&crate::menu::Out { text: format!("⏰ I'll remind you {} at {}{note}: {}", at_local.format("%a %-d %b"), at_local.format("%-I:%M %p"), item_line(item)), keyboard }).await
            }
            Err(e) => self.reply_pub(&format!("❌ couldn't set the reminder: {e}")).await,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn seg(s: u64, e: u64, t: &str) -> Segment {
        Segment { start_ms: s, end_ms: e, text: t.into() }
    }

    #[test]
    fn whisper_cpp_lines_become_segments() {
        let out = "whisper_init_from_file: loading model\n\
[00:00:00.000 --> 00:00:02.500]   Hello, thanks for joining.\n\
[00:00:02.500 --> 00:00:03.000]   [BLANK_AUDIO]\n\
[00:01:05,120 --> 00:01:09,000]  Let's fix the price at 90 lakh.\n\
not a line [x --> y] at all\n";
        let s = parse_whisper_cpp(out);
        assert_eq!(s, vec![seg(0, 2500, "Hello, thanks for joining."), seg(65_120, 69_000, "Let's fix the price at 90 lakh.")]);
        assert_eq!(parse_ts("01:02:03.4"), Some(3_723_400));
        assert_eq!(parse_ts("02:03.045"), Some(123_045));
        assert_eq!(parse_ts("garbage"), None);
    }

    #[test]
    fn groq_segments_move_by_the_piece_start() {
        let v = json!({"segments": [
            {"start": 0.0, "end": 1.5, "text": " Hi", "no_speech_prob": 0.01},
            {"start": 1.5, "end": 3.0, "text": " Thank you.", "no_speech_prob": 0.97},
            {"start": 3.0, "end": 4.25, "text": " Price is final."}
        ]});
        assert_eq!(parse_groq(&v, 600_000), vec![seg(600_000, 601_500, "Hi"), seg(603_000, 604_250, "Price is final.")]);
        assert_eq!(parse_groq(&json!({"text": "just text", "duration": 2.0}), 0), vec![seg(0, 2000, "just text")]);
    }

    #[test]
    fn tracks_merge_by_time_and_drop_echo() {
        let me = vec![seg(0, 2000, "Hi, can you hear me?"), seg(5000, 7000, "we can sign by Friday then"), seg(9000, 9500, "Great."), seg(9600, 9900, "Bye.")];
        let them = vec![seg(2500, 4800, "Yes. We can sign by Friday then."), seg(5200, 6000, "we can sign by Friday then"), seg(9000, 9400, "Okay.")];
        let t = merge_tracks(&me, &them);
        let lines: Vec<(Speaker, &str)> = t.iter().map(|x| (x.speaker, x.text.as_str())).collect();
        assert_eq!(
            lines,
            vec![
                (Speaker::Me, "Hi, can you hear me?"),
                (Speaker::Them, "Yes. We can sign by Friday then. we can sign by Friday then"),
                (Speaker::Me, "Great."),
                (Speaker::Them, "Okay."),
                (Speaker::Me, "Bye."),
            ],
            "the Me copy of their sentence (laptop speakers) is dropped; a tie goes to Me first"
        );
        assert_eq!(transcript_text(&t).lines().next().unwrap(), "[00:00] Me: Hi, can you hear me?");
        assert_eq!(transcript_text(&single_track(&[seg(3_725_000, 3_726_000, "late")])), "[1:02:05] late");
    }

    #[test]
    fn poor_transcripts_are_noticed() {
        let good: Vec<Segment> = (0..10).map(|i| seg(i * 1000, i * 1000 + 900, &format!("we talked about plot number {i} today"))).collect();
        assert_eq!(poor_transcript(&good), None);
        let short: Vec<Segment> = (0..10).map(|i| seg(i * 1000, i * 1000 + 900, if i % 3 == 0 { "this is a longer piece" } else { "হ্যাঁ" })).collect();
        assert_eq!(poor_transcript(&short), Some(POOR_NOTE));
        let mut rep = good.clone();
        for i in 0..7 {
            rep.push(seg(20_000 + i, 20_001 + i, "Thank you for watching."));
        }
        assert_eq!(poor_transcript(&rep), Some(POOR_NOTE));
        assert_eq!(poor_transcript(&short[..3]), None, "too little to judge");
    }

    #[test]
    fn wav_headers_are_read() {
        let mk = |rate: u32, ch: u16, data: u32| {
            let mut b = b"RIFF\0\0\0\0WAVEfmt ".to_vec();
            b.extend_from_slice(&16u32.to_le_bytes());
            b.extend_from_slice(&1u16.to_le_bytes());
            b.extend_from_slice(&ch.to_le_bytes());
            b.extend_from_slice(&rate.to_le_bytes());
            b.extend_from_slice(&(rate * ch as u32 * 2).to_le_bytes());
            b.extend_from_slice(&(ch * 2).to_le_bytes());
            b.extend_from_slice(&16u16.to_le_bytes());
            b.extend_from_slice(b"data");
            b.extend_from_slice(&data.to_le_bytes());
            b
        };
        let i = wav_info(&mk(16000, 1, 64000), 44 + 64000).unwrap();
        assert!(i.whisper_ready());
        assert_eq!((i.data_offset, i.seconds()), (44, 2.0));
        assert!(!wav_info(&mk(44100, 2, 100), 144).unwrap().whisper_ready());
        let streaming = wav_info(&mk(16000, 1, 0), 44 + 32000).unwrap();
        assert_eq!(streaming.seconds(), 1.0, "a recorder that never wrote the size: taken from the file length");
        assert!(wav_info(b"OggS....", 8).is_none());
    }

    #[test]
    fn long_audio_is_cut_into_equal_pieces_under_the_limit() {
        assert_eq!(chunk_plan(300.0, 600.0), vec![(0.0, 300.0)]);
        assert_eq!(chunk_plan(600.0, 600.0).len(), 1);
        let p = chunk_plan(3600.0, 600.0);
        assert_eq!(p.len(), 6);
        assert!(p.iter().all(|(_, l)| *l <= 600.0));
        let p = chunk_plan(1300.0, 600.0);
        assert_eq!(p.len(), 3, "1300 s needs three pieces");
        assert!((p.iter().map(|(_, l)| l).sum::<f64>() - 1300.0).abs() < 1e-6);
        assert!((p[2].0 - 2.0 * 1300.0 / 3.0).abs() < 1e-6);
    }

    #[test]
    fn notes_are_read_loosely() {
        let r = "<think>hm</think>```json\n{\"title\":\"REHAB stall\",\"summary\":\"- Booked stall 12\\n- Price agreed\",\"decisions\":[\"Take stall 12\"],\
\"action_items\":[{\"task\":\"Pay deposit\",\"who\":\"Me\",\"when\":\"Friday\"},\"Send logo\",{\"what\":\"\"}],}\n```";
        let n = parse_notes(r).unwrap();
        assert_eq!(n.title, "REHAB stall");
        assert_eq!(n.summary, vec!["Booked stall 12", "Price agreed"]);
        assert_eq!(n.decisions, vec!["Take stall 12"]);
        assert_eq!(n.action_items, vec![ActionItem { what: "Pay deposit".into(), owner: "Me".into(), due: "Friday".into() }, ActionItem { what: "Send logo".into(), ..Default::default() }]);
        let many = json!({"summary": ["1","2","3","4","5","6","7"]}).to_string();
        assert_eq!(parse_notes(&many).unwrap().summary.len(), 5);
        assert!(parse_notes("{\"title\": \"x\"}").is_none(), "no summary: ask the next engine");
        assert!(parse_notes("sorry, I can't").is_none());
    }

    #[test]
    fn only_private_engines_may_read_meetings() {
        let e = |id: &str, provider: &str, url: &str| crate::engines::Engine {
            id: id.into(),
            provider: provider.into(),
            base_url: url.into(),
            model: "m".into(),
            key: String::new(),
            daily_requests: 0,
            tools: true,
            vision: false,
            strengths: vec![],
            runs_on: vec!["laptop".into()],
        };
        let all = [
            e("groq-gpt-oss", "groq", "https://api.groq.com/openai/v1"),
            e("glm-flash", "zai", "https://api.z.ai/api/paas/v4"),
            e("backup-glm-4-7-flash", "backup", "https://api.z.ai/api/paas/v4"),
            e("gemini-flash", "google", "https://generativelanguage.googleapis.com/v1beta/openai"),
            e("env-gemini-3-5-flash", "env", "https://generativelanguage.googleapis.com/v1beta/openai"),
            e("openrouter-free", "openrouter", "https://openrouter.ai/api/v1"),
            e("env-local", "env", "http://127.0.0.1:8080/v1"),
        ];
        let refs: Vec<&crate::engines::Engine> = all.iter().collect();
        assert_eq!(private_exclude(&refs, false), vec!["gemini-flash", "env-gemini-3-5-flash", "openrouter-free", "env-local"]);
        assert_eq!(private_exclude(&refs, true), vec!["openrouter-free", "env-local"]);
        // every laptop engine in engines.json is judged: Groq and Z.ai in, Gemini and OpenRouter out
        for en in &crate::engines::catalog().engines {
            let want = matches!(en.provider.as_str(), "groq" | "zai" | "cloudflare");
            assert_eq!(is_private(en, false), want, "{}", en.id);
        }
    }

    #[test]
    fn long_transcripts_split_at_line_ends() {
        let t = (0..10).map(|i| format!("[00:0{i}] Me: line {i}")).collect::<Vec<_>>().join("\n");
        let parts = split_transcript(&t, 50);
        assert!(parts.len() > 1 && parts.iter().all(|p| p.chars().count() <= 50));
        assert_eq!(parts.join("\n"), t);
        assert_eq!(split_transcript("", 50), vec![String::new()]);
    }

    #[test]
    fn due_days_are_read_from_what_was_said() {
        let fri = NaiveDate::from_ymd_opt(2026, 12, 18).unwrap(); // a Friday
        let d = |y, m, dd| NaiveDate::from_ymd_opt(y, m, dd);
        assert_eq!(parse_due("2026-12-24", fri), d(2026, 12, 24));
        assert_eq!(parse_due("by tomorrow", fri), d(2026, 12, 19));
        assert_eq!(parse_due("today EOD", fri), d(2026, 12, 18));
        assert_eq!(parse_due("Sunday", fri), d(2026, 12, 20));
        assert_eq!(parse_due("Friday", fri), d(2026, 12, 25), "the next Friday, not today");
        assert_eq!(parse_due("by Tue", fri), d(2026, 12, 22));
        assert_eq!(parse_due("24 Dec", fri), d(2026, 12, 24));
        assert_eq!(parse_due("January 10th", fri), d(2027, 1, 10), "a date already gone this year is next year's");
        assert_eq!(parse_due("in 3 days", fri), d(2026, 12, 21));
        assert_eq!(parse_due("next week", fri), d(2026, 12, 25));
        assert_eq!(parse_due("", fri), None);
        assert_eq!(parse_due("soon", fri), None);
        assert_eq!(parse_due("may be later", fri), None, "'may' alone is not May");
    }

    fn meeting(items: usize) -> Meeting {
        Meeting {
            stamp: "20261219-1430".into(),
            title: "REHAB stall booking".into(),
            started: "2026-12-19T08:30:00Z".into(),
            date: "2026-12-19".into(),
            minutes: 23,
            summary: vec!["Stall 12 is ours".into(), "Price 40k".into()],
            decisions: vec!["Take stall 12".into()],
            action_items: (0..items).map(|i| ActionItem { what: format!("task {i}"), owner: if i == 0 { "Me".into() } else { String::new() }, due: if i == 0 { "Friday".into() } else { String::new() } }).collect(),
            poor: None,
            source: "recorder".into(),
        }
    }

    #[test]
    fn the_telegram_summary_has_remind_and_full_notes_buttons() {
        let m = meeting(3);
        let t = telegram_text(&m);
        assert!(t.starts_with("📝 Meeting notes: REHAB stall booking\n2026-12-19 · 23 min"), "{t}");
        assert!(t.contains("• Stall 12 is ours") && t.contains("Decisions:\n• Take stall 12") && t.contains("1. task 0 (Me, Friday)\n2. task 1"), "{t}");
        assert!(!t.contains('\u{2014}'), "no em-dashes in what he reads");
        let k = keyboard(&m);
        let rows = k["inline_keyboard"].as_array().unwrap();
        assert_eq!(rows.len(), 3, "two remind rows (2 + 1) and the notes row");
        assert_eq!(rows[0][0]["text"], "⏰ Remind 1");
        assert_eq!(rows[0][0]["callback_data"], "/meetings remind 20261219-1430 1");
        assert_eq!(rows[2][0]["callback_data"], "/meetings full 20261219-1430");
        for row in rows {
            for b in row.as_array().unwrap() {
                assert!(b["callback_data"].as_str().unwrap().len() <= 64, "Telegram's limit");
            }
        }
        let one = keyboard(&meeting(1));
        assert_eq!(one["inline_keyboard"][0][0]["text"], "⏰ Remind");
        assert_eq!(keyboard(&meeting(0))["inline_keyboard"].as_array().unwrap().len(), 1);
        let mut p = meeting(0);
        p.poor = Some(POOR_NOTE.into());
        assert!(telegram_text(&p).ends_with(POOR_NOTE));
        assert!(notes_markdown(&p).contains(POOR_NOTE));
    }

    #[test]
    fn the_memory_fact_is_the_summary_only() {
        let m = meeting(2);
        assert_eq!(fact_name(&m), "meeting-2026-12-19-rehab-stall-booking");
        let f = fact_text(&m);
        assert!(f.contains("Stall 12 is ours Price 40k") && f.contains("/meetings full 20261219-1430"), "{f}");
        assert!(!f.contains("task 0"));
    }

    #[test]
    fn recordings_are_grouped_and_wait_until_quiet() {
        let dir = tempfile::tempdir().unwrap();
        let (rec, out) = (dir.path().join("rec"), dir.path().join("out"));
        std::fs::create_dir_all(&rec).unwrap();
        for f in ["a1-me.wav", "a1-them.wav", "a1.json", "b2.m4a", "notes.txt", "c3-me.wav"] {
            std::fs::write(rec.join(f), b"x").unwrap();
        }
        let later = std::time::SystemTime::now() + std::time::Duration::from_secs(120);
        let q = std::time::Duration::from_secs(60);
        let none = HashSet::new();
        assert!(find_ready(&rec, &out, std::time::SystemTime::now(), q, &none).is_empty(), "just written: still recording");
        let r = find_ready(&rec, &out, later, q, &none);
        assert_eq!(r.iter().map(|x| x.stamp.as_str()).collect::<Vec<_>>(), vec!["a1", "b2", "c3"]);
        assert!(r[0].me.is_some() && r[0].them.is_some() && r[0].meta.is_some() && r[0].single.is_none());
        assert!(r[1].single.is_some());
        std::fs::create_dir_all(out.join("a1")).unwrap();
        std::fs::write(out.join("a1").join("meta.json"), "{}").unwrap();
        std::fs::create_dir_all(out.join("b2")).unwrap();
        std::fs::write(out.join("b2").join("error.txt"), "x").unwrap();
        let busy: HashSet<String> = ["c3".to_string()].into();
        assert!(find_ready(&rec, &out, later, q, &busy).is_empty(), "done, failed and in-progress stamps are skipped");
        assert!(find_ready(&dir.path().join("missing"), &out, later, q, &none).is_empty());
    }

    #[test]
    fn notes_requests_and_titles() {
        assert!(is_notes_request("notes") && is_notes_request("Notes: REHAB call") && is_notes_request("/notes") && is_notes_request("/notes@zb_bot"));
        assert!(!is_notes_request("my notes") && !is_notes_request(""));
        assert_eq!(notes_title("notes: REHAB call").as_deref(), Some("REHAB call"));
        assert_eq!(notes_title("notes"), None);
    }

    #[test]
    fn the_recording_line_comes_in_both_languages() {
        let t = recording_text();
        assert!(t.contains(RECORDING_LINE_EN) && t.contains(RECORDING_LINE_BN));
        assert!(!t.contains('\u{2014}'));
    }

    #[test]
    fn multipart_bodies_frame_fields_and_the_file() {
        let b = multipart("BND", &[("model", "whisper-large-v3-turbo")], ("file", "a\"b.wav", "audio/wav", b"RIFFxx"));
        let s = String::from_utf8_lossy(&b);
        assert!(s.starts_with("--BND\r\nContent-Disposition: form-data; name=\"model\"\r\n\r\nwhisper-large-v3-turbo\r\n"), "{s}");
        assert!(s.contains("name=\"file\"; filename=\"a_b.wav\"\r\nContent-Type: audio/wav\r\n\r\nRIFFxx\r\n--BND--\r\n"), "{s}");
    }

    #[test]
    fn settings_pick_the_backend() {
        let env = |pairs: &[(&str, &str)]| pairs.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect::<HashMap<_, _>>();
        let data = Path::new("/d");
        let c = MeetingsConfig::from_map(&env(&[]), data, &HashMap::new());
        assert_eq!((backend(&c), c.dir.clone(), c.chunk_secs), (Backend::None, PathBuf::from("/d/recordings"), 600));
        let c = MeetingsConfig::from_map(&env(&[("MEETINGS_LANG", "BN")]), data, &env(&[("GROQ_API_KEY", "gsk")]));
        assert_eq!((backend(&c), c.groq_model.as_str(), c.lang.as_deref()), (Backend::Groq, "whisper-large-v3", Some("bn")));
        let c = MeetingsConfig::from_map(&env(&[("WHISPER_CPP_BIN", "whisper-cli"), ("WHISPER_MODEL", "/m/ggml-small.bin"), ("MEETINGS_ALLOW_GEMINI", "1")]), data, &env(&[("GROQ_API_KEY", "gsk")]));
        assert_eq!(backend(&c), Backend::WhisperCpp, "local first");
        assert!(c.allow_gemini);
        assert_eq!(MeetingsConfig::from_map(&env(&[]), data, &env(&[("GROQ_API_KEY", "g")])).groq_model, "whisper-large-v3-turbo");
    }

    #[test]
    fn a_transcript_only_meeting_offers_the_transcript_not_a_retry() {
        let dir = tempfile::tempdir().unwrap();
        let env: HashMap<String, String> = [("WHISPER_CPP_BIN", "whisper-cli"), ("WHISPER_MODEL", "/m/ggml-base.bin")].iter().map(|(k, v)| (k.to_string(), v.to_string())).collect();
        let c = MeetingsConfig::from_map(&env, dir.path(), &HashMap::new());
        let (t, f) = (c.out_dir.join("tg-20261229-183926"), c.out_dir.join("tg-20261229-190000"));
        std::fs::create_dir_all(&t).unwrap();
        std::fs::create_dir_all(&f).unwrap();
        std::fs::write(t.join("transcript.md"), "# Transcript\n").unwrap();
        std::fs::write(t.join("error.txt"), NO_PRIVATE_ENGINE).unwrap();
        std::fs::write(f.join("error.txt"), "boom").unwrap();
        assert!(transcript_only(NO_PRIVATE_ENGINE) && !transcript_only("boom"));
        let out = meetings_list_out(&c);
        assert!(out.text.contains("• Transcript from 29 Dec 6:39 PM"), "{}", out.text);
        assert!(!out.text.contains("6:39 PM didn't work"), "{}", out.text);
        assert!(out.text.contains("7:00 PM didn't work: something went wrong"), "a real failure still says so: {}", out.text);
        let kb = serde_json::to_string(&out.keyboard).unwrap();
        assert!(kb.contains("/meetings full tg-20261229-183926") && !kb.contains("/meetings retry tg-20261229-183926"), "{kb}");
        assert!(kb.contains("/meetings retry tg-20261229-190000"), "{kb}");
    }
}
