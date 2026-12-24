# In-house meeting notes and dictation for ZeroBrain

Written 19 Dec 2026. A plan, nothing built yet. It replaces two paid tools with ZeroBrain features that run on
Abdul's own laptop (Windows plus WSL Ubuntu, 8 GB RAM, no GPU) and, when the laptop is off, on the Cloudflare
Worker. Target cost: zero.

| Paid tool | What it does | ZeroBrain replacement |
|---|---|---|
| Granola (about $14 a month) | records calls, writes notes and action items | **Meeting notes**: `zb-recorder.exe` on Windows records mic plus system audio, the daemon transcribes and summarises, notes go to memory and Telegram |
| Wispr Flow (about $15 a month) | hold a key, speak, text appears in any app | **Dictation**: `zb-dictate.exe` on Windows, hold a key, speak, text is pasted where the cursor is |

How numbers were read: from each project's own page on 19 Dec 2026 (some came back as the fetch tool's stored
copy, dated in the source list at the end). Where a page gave no number, this file says "not stated". No speed
number here was measured on Abdul's laptop; his CPU model is not in the repo, so every speed is a figure from
someone else's machine and must be checked with a 20 clip test on his own voice (see "First weekend").

---

## The one big finding: Bangla

Plain Whisper is weak at Bangla, and that includes the Whisper that the Worker already uses for voice notes.

- Mozilla's card for its Bangla fine-tune gives the stock `whisper-large-v3-turbo` (the model behind
  `transcribe()` in `edge/src/index.ts`) a normalised word error rate of **78.8%** on Common Voice Bangla
  (orthographic 107.0%). Their fine-tune of the same model gets **11.1%** normalised (26.4% orthographic).
- BuzzASR's Bangla card gives stock `whisper-large-v3` a character error rate of 34.0% on its combined test set,
  against 7.8% for its fine-tune.
- Small Bangla fine-tunes vary a lot: one Whisper-small fine-tune (`bangla-speech-processing/BanglaASR`, MIT)
  claims 4.58% WER, but on its own validation split, not a named test set; another (`arif11/bangla-ASR-v7`,
  Apache-2.0) reports 36.1% on Common Voice 13. So nobody's number tells us how it will do on Abdul's voice,
  his accent, and his Bangla mixed with English.
- Google's `gemini-3.5-transcribe` lists Bengali (Bangladesh, `bn-BD`), handles code switching, speaker labels
  for up to 8 speakers, and up to 1 hour of audio per request. It is **free of charge on the free tier**, but the
  free tier line "Used to improve our products" is **Yes**. Google gives no Bangla accuracy number.
- NVIDIA Parakeet v3 (25 European languages), Moonshine (English, Spanish, Mandarin, Japanese, Korean,
  Vietnamese, Ukrainian, Arabic) and Vosk (no Bengali model listed) do **not** do Bangla.
- Two small local models that do: `udgamlabs/Shruti-ONNX` (Bengali plus English and mixed speech, 55M
  parameters, about 120 MB of RAM in int8, Apache-2.0, no speed or absolute WER given) and AI4Bharat
  IndicConformer (Bengali, MIT; a third-party int8 ONNX wrapper `indic-asr-onnx` exists; no WER or speed given on
  the pages read).

So the design keeps two paths everywhere: **English** on fast local models, and **Bangla** on a Bangla
fine-tune locally (private, slower, accuracy to be tested) or Gemini Transcribe in the cloud (likely the best
Bangla, but Google may use the audio). Abdul picks per meeting; the default is private.

It also means the Worker's voice-note transcription is probably poor for Bangla voice notes today. A small fix,
outside this plan but worth noting: for voice notes he marks as Bangla, try Gemini Transcribe first.

---

## Building blocks

Speeds are from the source named. "x realtime" means how many times faster than the audio's length.

| Block | Job | CPU speed (source's hardware) | RAM | Bangla | Licence | Source |
|---|---|---|---|---|---|---|
| WASAPI loopback (Windows itself) | capture what the speakers play | n/a | n/a | n/a | part of Windows | learn.microsoft.com/en-us/windows/win32/coreaudio/loopback-recording |
| `cpal` (Rust audio crate) | mic capture, and loopback: building an input stream on an output device sets `AUDCLNT_STREAMFLAGS_LOOPBACK` | n/a | small, not stated | n/a | Apache-2.0 | docs.rs/crate/cpal (README 0.18.0; `src/host/wasapi/device.rs` latest) |
| Silero VAD | cut silence before transcribing (stops Whisper making up text on silence) | under 1 ms per 30 ms chunk on one CPU thread | model about 2 MB | language-free (trained on 6000+ languages) | MIT per page text (the page's badge says CC BY-NC 4.0; check the LICENSE file before shipping) | github.com/snakers4/silero-vad |
| whisper.cpp | Whisper in plain C/C++, Windows (MSVC, MinGW) and Linux builds, `--vad` with Silero, int8/Q5 quantising | small, 13 min of audio: 2m05s on i7-12700K, 8 threads, fp32 (about 6x realtime); base-q4_0, 10 s clip: 2.5 s on i7-8850H | tiny ~273 MB, base ~388 MB, small ~852 MB, medium ~2.1 GB, large ~3.9 GB | stock Whisper: weak (see above); can run a Bangla fine-tune after conversion to ggml (not tested) | MIT | github.com/ggml-org/whisper.cpp; faster-whisper README benchmark; sachachua.com (Jan 2026) |
| faster-whisper (CTranslate2) | Whisper in Python, int8 on CPU | small int8, 13 min: 1m42s on i7-12700K, 8 threads (about 7.6x realtime); small, 10 s clip: 4.1 s on i7-8850H | small int8: 1,477 MB | same as Whisper; fine-tunes convert to CT2 | MIT | github.com/SYSTRAN/faster-whisper; sachachua.com |
| Moonshine (streaming) | English live dictation | from end of speech to final text, Linux x86: Tiny 69 ms, Small 165 ms, Medium 269 ms (Whisper Small 3,425 ms, Whisper Large v3 16,919 ms on the same table) | not stated; Tiny 34M, Small 123M, Medium 245M parameters | no | MIT (except legacy non-English non-streaming models, which are non-commercial) | github.com/moonshine-ai/moonshine; Moonshine benchmark page on mintlify.com |
| NVIDIA Parakeet TDT 0.6B v3 | English (and 24 European languages) | 10 s clip: 3.7 s on i7-8850H (one blog); NVIDIA's own RTFx 3,332 has no hardware given | not stated; 600M parameters | no | CC-BY-4.0 | huggingface.co/nvidia/parakeet-tdt-0.6b-v3; sachachua.com |
| Vosk | light offline ASR | not stated | English small model about 40 MB | no Bengali model listed | mostly Apache-2.0, per model | alphacephei.com/vosk/models |
| BanglaASR (Whisper small fine-tune) | Bangla, local | as Whisper small: about 3.4 s from end of speech on Linux x86 (Moonshine's table), not measured for this model | as Whisper small (~852 MB in whisper.cpp) | yes; 4.58% WER claimed on its own validation set | MIT | huggingface.co/bangla-speech-processing/BanglaASR |
| `mozilla-ai/whisper-large-v3-turbo-bn` | Bangla, local batch | not stated; 0.8B parameters, so much slower than small on CPU | not stated (large is ~3.9 GB in whisper.cpp; turbo not in that table) | yes; 11.1% normalised WER on Common Voice | Apache-2.0 | huggingface.co/mozilla-ai/whisper-large-v3-turbo-bn |
| Shruti-ONNX (bn) | Bangla plus English, local, small | not stated ("on a phone the original engine is faster") | int8 about 120 MB loaded (measured on Hindi); fp about 1 GB | yes, no absolute WER given | Apache-2.0 | huggingface.co/udgamlabs/Shruti-ONNX |
| IndicConformer (bn) | Bangla, local | not stated | not stated; 120M (bn-only large) or 600M (multilingual) | yes, no WER on the card | MIT (wrapper `indic-asr-onnx` also MIT, third party) | huggingface.co/ai4bharat/indicconformer_stt_bn_hybrid_ctc_rnnt_large; pypi.org/project/indic-asr-onnx |
| sherpa-onnx | one runtime for Whisper, Moonshine, NeMo, VAD; Windows builds; C and **Rust** APIs; streaming | depends on model | depends on model | via models above | not stated on the page read; check the repo | k2-fsa.github.io/sherpa/onnx |
| Workers AI Whisper (`@cf/openai/whisper-large-v3-turbo`) | cloud transcription, already wired in the Worker | not stated; current code gives it 20 s | cloud | weak (78.8% WER stock, above) | n/a (Cloudflare service) | developers.cloudflare.com/workers-ai/models/whisper-large-v3-turbo |
| Gemini 3.5 Transcribe / Transcribe Live | cloud transcription with speaker labels; Live for streaming | not stated | cloud | yes, `bn-BD` listed; no accuracy number | free tier: free, prompts used to improve Google products | ai.google.dev/gemini-api/docs/models/gemini-3.5-transcribe; aistudio.google.com/docs/pricing |
| Handy (ready app) | open source Wispr Flow-style app: hold key, speak, paste; Windows; Whisper or Parakeet v3; Silero VAD | not stated | not stated | only through stock Whisper models | MIT (name and logo not) | github.com/cjpais/Handy |
| Meetily (ready app) | open source Granola-style app: mic plus system audio at once, Whisper or Parakeet, summary by Ollama or any OpenAI-compatible endpoint, stored locally; Windows installer needs an AVX2 CPU; "Pre-Release" | not stated | not stated | not listed | MIT | github.com/Zackriya-Solutions/meeting-minutes |

What fits in 8 GB: during a call, Windows, the browser with Meet or Zoom, WSL with the daemon, and the
recorder are already running, so **no transcription during the call**. After the call, Whisper small
(~0.9 to 1.5 GB) is safe; medium (~2.1 GB) is fine if the browser is closed; large or the turbo Bangla fine-tune
is a "run it overnight with everything else closed" job, and the 1.5B to 2B Bangla fine-tunes are not worth
trying on this laptop.

---

## 1. Meeting notes (replaces Granola)

### Design

```
Windows                                   WSL (daemon)                               Out
zb-recorder.exe                           src/meetings.rs
 mic  ──► me.wav  ─┐                       1 sees done.json in the inbox (watcher.rs)
 loopback ► them.wav┼► meetings\<id>\  ──► 2 Silero VAD + transcribe each track      ─► transcript.md (data dir)
 done.json ────────┘   (C:\ZeroBrain\…)    3 merge by time: "Me:" / "Them:"
                                           4 summarise (router, private engines)      ─► notes in memory
                                           5 action items -> buttons                  ─► Telegram summary,
                                                                                         ⏰ Remind / ✅ Task / Skip
```

1. **Recorder, on Windows, not WSL.** WSL cannot see Windows' audio mix, so a small Rust program built for
   Windows does the capture with `cpal`: one input stream on the default mic, one input stream on the default
   output device (loopback). Each is resampled to 16 kHz mono and written as its own file. Two files give free
   speaker labels: the mic is "Me", the loopback is "Them". This covers Google Meet, Zoom and WhatsApp Desktop
   calls alike, because loopback hears whatever the laptop plays. In-person meetings use the mic only.
   - Start and stop: a tray icon and a hotkey, and `/rec start` / `/rec stop` from Telegram. The daemon can
     start a Windows program through WSL interop, as `llm-router` already calls `powershell.exe` this way
     (see `deploy/llm-router.service`).
   - Storage: `C:\ZeroBrain\meetings\<date>_<time>\` (read from WSL as `/mnt/c/ZeroBrain/meetings`). Audio is
     kept 30 days by default, then deleted; the transcript and notes stay. Nothing goes to a rented server.
   - Safety: a red dot in the tray while recording, a hard stop after 3 hours, and it never starts on its own.
2. **Transcribe after the call, on the laptop.** The daemon runs the whisper.cpp CLI (Linux build in WSL)
   with `--vad` on each track. Model by language:
   - English or mostly English: Whisper `small` (or `base` if the laptop is busy).
   - Bangla, private: BanglaASR (Whisper small fine-tune) converted to ggml, or Shruti-ONNX through
     sherpa-onnx. Which one wins is decided by the 20 clip test, not by the cards.
   - Bangla, best quality: `/rec stop cloud` sends the audio to Gemini 3.5 Transcribe (free, up to 1 hour per
     request, speaker labels). Only when he asks for it on that meeting, because Google may use free tier audio.
   Rough time for a 1 hour English call: on the i7-12700K in faster-whisper's table, small int8 runs about 7.6x
   realtime, so about 8 minutes. His laptop is likely slower; the real figure comes from the test.
3. **Summarise.** One `long` kind job through the existing router (`src/engines.rs`, `engines.json`) with a
   new `private` flag: only engines whose terms say they do not train on the content are allowed (on today's
   table in `docs/ENGINES.md`: Workers AI, which states zero data retention; Z.ai, which says it does not train
   on content; Groq, no retention by default). Free Gemini and OpenRouter free models are skipped unless he
   said `cloud`. The prompt asks for fixed JSON: `title`, `summary` (5 lines), `decisions`, `action_items`
   (`who`, `what`, `due`), `follow_ups`. Code checks the shape and retries once on the next engine, as the
   verifier in `docs/AUTONOMY.md` section 5 already does.
4. **Into memory.** The notes file goes to the memory notes folder (via `src/brain/store.rs`), tagged
   `meeting` and the venture if one is named (`ventures.json`), so later questions ("what did we agree with
   the REHAB people?") find it. The full transcript stays in the data dir and is recalled only on demand
   (`RECALL_ON_DEMAND`). Only the summary, never the raw transcript, syncs to D1 (`src/brain/shared.rs`), so
   `/find` works when the laptop is off.
5. **Telegram.** One message: title, 5-line summary, decisions, then each action item with buttons
   **⏰ Remind** (calls the existing `schedule_job` tool with the due date he confirms), **✅ Task** and
   **Skip**. Items for other people can become a **draft** follow-up email; nothing is sent without his press.

### The "I'm recording" line

Many places require telling, or getting the agreement of, everyone on a call before recording it. The
recorder therefore does two things:

- When recording starts, the daemon sends him this line on Telegram to paste into the call chat or say out
  loud (he can edit it once in settings):
  - English: "Quick note: I'm recording this call so I can take accurate notes. The recording stays on my own
    laptop. Tell me if you'd rather I didn't."
  - Bangla: "একটা কথা: ঠিকমতো নোট রাখার জন্য আমি এই কলটা রেকর্ড করছি। রেকর্ডিং শুধু আমার নিজের ল্যাপটপে থাকবে। আপত্তি থাকলে বলবেন।"
- The meeting's `done.json` records "consent line sent: yes/no". If someone objects, `/rec stop discard`
  deletes the audio at once.

### When the laptop is off

He records on the phone (any recorder app) and sends the file to the bot. The Worker already accepts `voice`,
`audio` and `document` files up to 19 MB (`MAX_VOICE_BYTES` in `edge/src/extras.ts`, set by the Bot API's
20 MB limit). That fits an hour only at about 40 kbit/s or less (our calculation); many phone recorders save at
a higher rate, so for long meetings he sets the recorder app to a low "voice" quality or sends it in parts. Today `enrichSpeech` sends
every such file to Whisper with a 20 second limit, which a long recording will not fit. The change:

- Audio longer than about 2 minutes becomes a cloud work job (`work_jobs` in D1, the cron runs one step per
  tick, as in `docs/AUTONOMY.md` section 6) instead of a voice note.
- Transcribe: Workers AI Whisper for English. For Bangla, ask him once ("Bangla? Send to Gemini for a better
  transcript, Google may use it: Yes / Whisper"). Workers AI's input limits for long audio are not stated on
  its page, so the job splits audio it cannot pass in one call; Gemini takes up to 1 hour per request.
- Summarise with the same JSON prompt on the cloud router, post to Telegram with the same buttons, save the
  summary to D1. When the laptop comes back, the daemon pulls the summary into memory.
- Cost: Workers AI Whisper turbo is $0.000513 per audio minute. At Cloudflare's $0.011 per 1,000 Neurons
  (rate taken from `docs/ENGINES.md`, not re-read today) that is about 47 Neurons a minute, so the free 10,000
  Neurons a day would cover roughly 200 minutes if nothing else used them (our calculation). They are shared with
  the cloud chat engine, so a long meeting day eats the chat budget. Gemini Transcribe's free daily limit is not
  stated.

### Files it would touch or add

New:
- `desk/` (new Windows-only crate, shared with dictation): `desk/Cargo.toml`, `desk/src/audio.rs` (cpal mic
  plus loopback, resample, WAV writer), `desk/src/bin/zb-recorder.rs` (tray, hotkey, folder, `done.json`).
- `src/meetings.rs` (inbox watch, transcribe, merge, summarise, store, notify) and `src/tools/meeting.rs`
  (`/rec`, `/notes` commands and the action item buttons).
- `tests/meetings.rs` with a stub transcriber and a stub engine.

Changed:
- `Cargo.toml` (make it a workspace with `desk` as a member, or keep `desk` as its own project),
  `src/daemon.rs` and `src/telegram.rs` (commands, buttons), `src/watcher.rs` (one more watched folder),
  `src/engines.rs` and `engines.json` (`private` flag), `src/brain/store.rs` / `src/brain/shared.rs`
  (meeting tag, summary sync), `.env.example` (`MEETINGS_DIR`, `WHISPER_CPP_BIN`, `ASR_MODEL_EN`,
  `ASR_MODEL_BN`, `MEETING_AUDIO_DAYS`).
- `edge/src/index.ts`, `edge/src/extras.ts`, `edge/schema.sql` (long audio becomes a meeting job; Gemini
  Transcribe call; a `meetings` table for summaries).

### Risks

- **Echo:** on laptop speakers the mic also hears the other side, so "Me" gets their words too. Use headphones
  for calls; the merge step drops near-duplicate lines.
- **Bangla accuracy is unknown** on his voice until tested. The cloud path is better on paper but not private.
- **RAM:** transcribing during a call would starve the call on 8 GB. Batch after the call only.
- **Protected audio:** Windows does not let loopback capture DRM-protected streams (normal calls are not).
- **Silence and made-up text:** Whisper can invent text on silence; Silero VAD before transcribing is required.
- **Unsigned exe:** SmartScreen and antivirus may warn on a self-built recorder; expect a one-time "Run anyway".
- **Consent:** the line above helps, but the duty to tell people is his. The recorder never starts by itself.
- **Free tier changes:** Gemini Transcribe's free tier and Workers AI's 10,000 Neurons can change.

### Cost

Zero: open-source code and models, Windows' own audio API, the existing Worker free tier, free Gemini only on
request.

---

## 2. Dictation (replaces Wispr Flow)

### Design

```
hold Right Ctrl ─► cpal mic into RAM ─► Silero VAD trims ─► engine ─► text ─► clipboard + Ctrl+V into the active app
                                                          (EN local / BN local / BN cloud)     (old clipboard restored)
```

Everything runs on **Windows**, in the same `desk/` crate as the recorder (`desk/src/bin/zb-dictate.rs`).
WSL is not on this path: its audio goes through an extra layer and would add delay.

- **Hotkey:** hold Right Ctrl to talk (release to stop), or tap Right Ctrl twice to toggle. A second hotkey
  (Right Ctrl + B) flips the language mode English / Bangla; the tray icon shows which.
- **Engines:**
  - English: Moonshine Small Streaming through sherpa-onnx's Rust API (MIT model). Moonshine's own table gives
    165 ms from end of speech to final text on a Linux x86 machine, against 3.4 s for Whisper Small, so this is
    the only option with a published sub-second CPU figure. Parakeet v3 is the second choice (3.7 s for a 10 s
    clip in one blog's test, CPU-only).
  - Bangla, local: Shruti-ONNX (bn) in int8 (about 120 MB, handles English mixed in) first, BanglaASR
    (Whisper small) second. **No Bangla model has a published sub-second CPU number.** Shruti's small size
    (55M parameters) suggests it could be close, but that is a guess until measured. BanglaASR will be around
    the Whisper Small figure, so about 3 seconds for a sentence on a machine like Moonshine's.
  - Bangla, cloud (opt-in): Gemini 3.5 Transcribe Live (free, `bn-BD` listed, streaming; latency not stated;
    Google may use the audio on the free tier). Workers AI Whisper is not worth it for Bangla given the 78.8%
    WER above.
- **Paste:** put the text on the clipboard, send Ctrl+V with `SendInput`, then put the old clipboard back.
  Handy's notes say a fixed delay before restoring can paste old text under load, so restore only after the
  paste is seen to land (or after a longer delay), and offer "type it out" (Unicode `SendInput`) as a fallback
  for apps that block paste. Bangla script pastes fine as Unicode.
- **Optional cleanup:** a "tidy" toggle sends the text to the local small model or a free engine for
  punctuation and filler removal. It adds a round trip, so it is off by default.
- **ZeroBrain link:** a third hotkey (Right Ctrl + Z) sends the spoken text to ZeroBrain as a command instead
  of pasting it (writes to the daemon's inbox, the same way Telegram text arrives), so he can say "remind me
  to call the surveyor at 5" from any app. Words used for dictation are not stored anywhere by default.

### Fastest start with zero build

Handy (MIT) already does the English half on Windows: hold a key, speak, paste, with Parakeet v3 on CPU and
Silero VAD. Installing it is a fair stopgap for English while `zb-dictate` is built. It does not solve Bangla:
its Bangla would be stock Whisper, which is weak and slow on CPU.

### When the laptop is off

Dictation is a laptop feature by nature. On the phone, a Telegram voice note already reaches ZeroBrain and is
typed out by the Worker (with the Bangla weakness noted above); for typing into other phone apps, the phone
keyboard's own voice typing is the free fallback, outside ZeroBrain.

### Files it would touch or add

New: `desk/src/bin/zb-dictate.rs`, `desk/src/paste.rs` (clipboard and `SendInput`), `desk/src/vad.rs`,
`desk/src/asr.rs` (sherpa-onnx engines and the optional cloud call), `desk/dictate.toml` (hotkeys, model paths,
language default). Changed: `src/daemon.rs` only for the "send to ZeroBrain" hotkey (a local inbox file or a
localhost call; the same check as Telegram that it comes from the owner's own machine).

### Risks

- **Speed:** sub-second is likely for English with Moonshine; for Bangla it is unproven on this CPU.
- **Elevated windows:** Windows does not let a normal program send keys into an app run as administrator, so
  dictation will not paste into those.
- **Hold-to-talk needs a low-level keyboard hook**, which some antivirus tools flag; the tap-twice toggle with
  `RegisterHotKey` is the safer default.
- **Mixed Bangla and English** in one sentence is where models break most; Shruti says it handles mixed speech,
  but this is the main thing the test must check.
- **Clipboard:** a race can paste old text (Handy hit this); see the paste notes above.

### Cost

Zero. All models and runtimes are free; the cloud path is the free Gemini tier and only when he turns it on.

---

## Effort and order

| Piece | Effort |
|---|---|
| Recorder (`zb-recorder.exe`: mic plus loopback to two WAV files, tray, hotkey) | 1 day |
| Daemon pipeline (transcribe with whisper.cpp, merge, summarise, memory, Telegram buttons) | 1 to 1.5 days |
| Laptop-off meeting path in the Worker (long audio job, Gemini Transcribe option) | 1 day |
| Dictation, English (`zb-dictate.exe` with Moonshine, paste) | 1 day |
| Dictation, Bangla (Shruti / BanglaASR test, language toggle, cloud opt-in) | 1 day, more if no local model is good enough |
| 20 clip test set and scoring | half a day |

So: meeting notes for English is one full weekend; Bangla quality and the laptop-off path make it two. Dictation
is another weekend. Doing the recorder first gives value soonest, because the phone-to-Telegram path already
gives him rough voice notes today.

## First weekend build list

1. **Test set (Saturday morning).** Record 20 short clips on the laptop mic: 7 English, 7 Bangla, 6 mixed,
   plus one 10 minute real call (with the other person's agreement). Write the true text for each. This is the
   yardstick for every engine choice, in the same spirit as `docs/ARENA.md`.
2. **Score the candidates (Saturday).** On the laptop: whisper.cpp `base` and `small`, BanglaASR, Shruti-ONNX
   (sherpa-onnx), Moonshine Small for English. Record WER, seconds per clip and peak RAM in a table appended to
   this file. Run Gemini Transcribe on the Bangla clips only if he agrees to send those test clips to Google.
3. **`zb-recorder.exe` (Saturday evening).** cpal mic plus loopback, two 16 kHz WAV files, `done.json`, tray
   dot, 3 hour cap. Check with a real Meet call that both tracks have sound.
4. **`src/meetings.rs` (Sunday).** Watch the inbox, VAD plus whisper.cpp per track, merge "Me" / "Them",
   summarise to the JSON shape with the `private` engine list, save notes to memory, post to Telegram with
   ⏰ Remind / ✅ Task / Skip, and the "I'm recording" line on start.
5. **`/rec start|stop|stop cloud|stop discard` (Sunday evening)** through WSL interop, with tests using a stub
   transcriber.

Left for weekend two: the Worker's long-audio meeting job, `zb-dictate.exe`, and the Bangla voice-note fix for
the Worker.

## Sources (read 19 Dec 2026 unless dated)

- github.com/SYSTRAN/faster-whisper (stored copy 27 Oct 2026): CPU benchmark table, MIT.
- github.com/ggml-org/whisper.cpp (stored copy 6 Nov 2026): model memory table, Windows builds, `--vad`, MIT.
- sachachua.com/blog/2026/01/emacs-and-whisper-el-trying-out-different-speech-to-text-backends-and-models/:
  10 s clip timings on i7-8850H, CPU only.
- mintlify.com/moonshine-ai/moonshine/models/benchmarks (date not shown): Moonshine vs Whisper latency table.
- github.com/moonshine-ai/moonshine (stored copy 30 Oct 2026) and moonshine-voice.readthedocs.io: licences,
  languages.
- huggingface.co/nvidia/parakeet-tdt-0.6b-v3: languages, CC-BY-4.0.
- github.com/snakers4/silero-vad (stored copy 11 Nov 2026).
- alphacephei.com/vosk/models (stored copy 19 Dec 2026).
- huggingface.co/mozilla-ai/whisper-large-v3-turbo-bn (stored copy 1 Dec 2026): Bangla WER before and after.
- huggingface.co/BuzzASR/bengali (stored copy 13 Dec 2026).
- huggingface.co/bangla-speech-processing/BanglaASR (stored copy 18 Dec 2026); huggingface.co/arif11/bangla-ASR-v7.
- huggingface.co/udgamlabs/Shruti-ONNX (stored copy 15 Dec 2026).
- huggingface.co/ai4bharat/indicconformer_stt_bn_hybrid_ctc_rnnt_large; pypi.org/project/indic-asr-onnx
  (stored copy 11 Dec 2026).
- k2-fsa.github.io/sherpa/onnx.
- docs.rs/crate/cpal (README 0.18.0; WASAPI `device.rs`, stored copy 19 Dec 2026).
- learn.microsoft.com/en-us/windows/win32/coreaudio/loopback-recording (stored copy 5 Dec 2026).
- developers.cloudflare.com/workers-ai/models/whisper-large-v3-turbo (stored copy 19 Dec 2026).
- ai.google.dev/gemini-api/docs/models/gemini-3.5-transcribe and ai.google.dev/gemini-api/docs/transcribe
  (stored copies 2 Nov 2026); aistudio.google.com/docs/pricing.
- github.com/cjpais/Handy (stored copy 30 Oct 2026).
- github.com/Zackriya-Solutions/meeting-minutes (Meetily, stored copy 28 Oct 2026).
