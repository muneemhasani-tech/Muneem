# Dual-engine build: decisions and state

Phase A of the dual-engine plan (laptop engines, hash memory, router). Owner decisions are dated.

## Decisions
- **2026-12-09: no Oracle VM.** The owner cannot add a card. The always-on part is a Cloudflare Worker (`zerobrain-edge`, free plan, code in `edge/`): it is the only Telegram receiver, answers simple questions with Gemini (Workers AI as fallback) while the laptop is off, and holds commands/heavy jobs for the laptop. The laptop's zerobrain collects updates from the Worker's Telegram-compatible `getUpdates`. Steps 5-6 (VM) are replaced by this.
- **2026-12-09: laptop RAM gate changed.** Route to the laptop's llama-swap only when `reachable AND model_warm AND free_ram_mb >= LAPTOP_MIN_FREE_RAM_MB`, with `LAPTOP_MIN_FREE_RAM_MB = 1024` (was 2500). A warm model's ~1.5 GB is already counted as used, so the gate measures headroom; 1 GB keeps Windows from paging. Boundary tests use 1023 / 1024.
- **2026-12-09: Gemini stays the primary writer for MRA posts and chat;** local models are the fallback and run background jobs.
- **Self-improvement (Step 7) is Phase 2**, after the bot is live on the edge.

## Gate 2 (laptop, 2026-12-09)
- `D:\models\models.lock`: pinned revisions; GGUF and LFM3 tokenizer SHA-256 match Hugging Face LFS hashes; llama-swap zip matches its published checksums.
- LFM3 tool calls verified with its built-in template (`--jinja`): valid `<tool_call>` block, parsed by llama-server into an OpenAI `tool_calls` entry.
- i7-8550U, CPU, 4 threads, llama.cpp b13099: Qwen2.5-1.5B Q4_K_M pp512 51.7 / tg128 11.9 tok/s; LFM3-1.7B Q4_K_M pp512 39.1 / tg128 11.6 tok/s.
- llama-swap v280 (`D:\models\llama-swap.yaml`): ttl 300, exclusive group (one model resident), `-c 8192`; status endpoint `/running`.

## Hash memory (Step 3)
- Blocks: `<memory dir>/blocks/<sha256_12>.md`, exact chunk text (the file's SHA-256 starts with its name).
- Index: `<memory dir>/manifest.json`, written only under an exclusive lock on `manifest.json.lock` and replaced by atomic rename.
- Token counts use the real `tokenizer.json` of both local models; a block's count is the larger of the two.
- Chunker: split on `##`/`###` headers, then blank lines, then sentences (tagged `split_part: n|N`); every block <= 150 tokens; concatenating all blocks in order reproduces the source byte for byte.
- Budget: 600 tokens quick / 1500 deep. Eviction order: pending first, then fewer hits, then earlier manifest position. Split parts of one paragraph are kept or dropped together.
- Archive, never delete: blocks with fewer than 3 hits and no hit in 90 days move to `blocks/archived/`.

## Router (Step 4)
`llm-router` (`src/router/`, binary `src/bin/llm-router.rs`) is an OpenAI-compatible endpoint on `127.0.0.1:8080` for local and background jobs. zerobrain keeps calling Gemini directly for MRA posts and chat (decision above); the router decides between the laptop's llama-swap and a cloud fallback.

- **Where it runs:** in Ubuntu, next to zerobrain. WSL on Windows 10 uses NAT and the Windows firewall blocks WSL from reaching Windows ports, so the laptop upstream is reached with Windows' own `curl.exe` through WSL interop (`LAPTOP_TRANSPORT=wincurl`); llama-swap stays bound to `127.0.0.1:8081`, with no firewall change. Elsewhere `LAPTOP_TRANSPORT=http`.
- **RAM probe:** `ZEROBRAIN_FAKE_FREE_RAM_MB` if set (`env_override`; a bad value stops the router), otherwise the OS (`os_sysinfo`): under WSL, Windows' available physical memory via `powershell.exe` (the model loads on Windows, not in the 3.8 GB WSL VM), elsewhere `/proc/meminfo` MemAvailable. Cached 5 s. A failed probe counts as 0 MB.
- **`llama-swap.lock`** (`D:\models\llama-swap.lock`): exactly `{"status_endpoint","llama_swap_version","written_at"}`; the endpoint was read from llama-swap v280's README (`/running` lists running models with `state`). Missing, malformed, extra keys or a non-RFC3339 time: the router refuses to start with an explicit error.
- **Model state** from the status endpoint: `ready` = warm, `starting` = loading, absent or `stopping`/`shutdown`/`stopped` = cold (observed: Qwen goes `starting` → `ready` in about 8 s).
- **Every route needs `Authorization: Bearer <ROUTER_KEY>`**, `/health` and `/metrics` included; wrong or missing key = 401.

| Laptop status endpoint | Free RAM | Model | Result |
|---|---|---|---|
| unreachable | any | any | fallback |
| reachable | < 1024 MB | any | fallback |
| reachable | >= 1024 MB | warm | laptop (llama-swap) |
| reachable | >= 1024 MB | loading | 503, `Retry-After: 60` |
| reachable | >= 2500 MB | cold | start loading it, 503, `Retry-After: 60` |
| reachable | 1024-2499 MB | cold | fallback (loading ~1.1 GB with < 2.5 GB free would page) |

- Constants: `LAPTOP_MIN_FREE_RAM_MB = 1024`, `WARMUP_MIN_FREE_RAM_MB = 2500`, `COLD_START_RETRY_AFTER_SECS = 60`.
- Fallback = `FALLBACK_BASE_URL` (OpenAI-compatible; Gemini in production, a mock in tests), with the model replaced by `FALLBACK_MODEL`. A laptop transport error also falls back. No fallback configured = 502 with the reason.
- Responses carry `X-Router-Route: laptop|fallback`. `/metrics`: model states (cold/warm/loading), queue depth (requests in flight), last error, last successful route, RAM probe source, counters.

## Gate 4 (laptop, 2026-12-09)
- All Gate 4 curls run against the real llama-swap through `wincurl`, with the mock fallback on :8799: 401 without or with a wrong token; `/health` and `/metrics`; cold model + 2500 MB override → 503 `Retry-After: 60` and llama-swap goes `starting` → `ready` in about 9 s; warm + 2500 and warm + 1024 → `X-Router-Route: laptop` (real Qwen reply); 1023 → mock fallback; missing or malformed lock → explicit error, exit 1.
- Real probe on this laptop: 1233 MB available with no model loaded, and under 1024 MB once Qwen is resident, so with today's open apps the router sends work to the fallback. A first probe through `Get-CimInstance` timed out while Windows was paging; it now uses GlobalMemoryStatusEx (0.8 s).
