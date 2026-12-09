# Dual-engine build: decisions and state

Phase A of the dual-engine plan (laptop engines, hash memory, router). Owner decisions are dated.

## Decisions
- **2026-12-09: no Oracle VM.** The owner cannot add a card. The always-on part is a Cloudflare Worker (`zerobrain-edge`, free plan): it is the only Telegram receiver, answers simple questions with Gemini (Workers AI as fallback) while the laptop is off, and holds commands/heavy jobs for the laptop. The laptop's zerobrain collects updates from the Worker's Telegram-compatible `getUpdates`. Steps 5-6 (VM) are replaced by this.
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
