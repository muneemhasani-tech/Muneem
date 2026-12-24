# Putting the local models to work: a do-it-yourself plan

Written 2026-12-10. Applies to zerobrain on this laptop. No paid services.

## The idea in one paragraph

People who get real value from small local models do not use them as a cheaper ChatGPT. They give them
**narrow, repetitive, checkable jobs** (sort this, pull these fields out, tag this, find the matching note)
and wrap every job in **code that checks the answer**. A bigger model takes over only when the check fails.
Writing, reasoning and judgement stay with the cloud model (Gemini Flash / Flash-Lite, free), and building
stays with Claude Code. The common name for this is "small model by default, big model as fallback".

## Who does what

| Layer | Runs where | Good at | Never use it for |
|---|---|---|---|
| Rules (code) | laptop | commands, keywords, limits, banned words, dates | anything fuzzy |
| Local small model (Qwen 0.8B–2B) | laptop, `D:\models` via llama-swap | sorting, tagging, field extraction, short summaries, yes/no checks | facts from memory, long writing, legal/tax answers |
| Local embedding model (tiny, CPU) | laptop | finding the right note or past post by meaning | writing anything |
| Gemini Flash-Lite / Flash | cloud, free quota | chat answers, posts, briefs | anything private outside the allowlist |
| Claude Code | laptop | code, files, websites, multi-step work | quick chat |

## Jobs worth moving to the local model (in this order)

1. **Finding the right Data Center section by meaning.** Today it is word overlap. A small local embedding
   model finds "stamp duty" when you ask "what's the govt cut on a flat". No generation, so no made-up
   facts; it only picks which of your notes to show Gemini. Biggest gain for the least risk.
2. **Pulling fields out of listings and leads** (area, size, price, road, facing) into fixed JSON. The
   property scout and lead work produce this text every day. The model's output is forced into a JSON
   shape (llama.cpp grammar / `json_schema`), and code checks every field (price is a number, area is one of
   your markets). Anything that fails the check goes to Gemini.
3. **Private-data scrubber before anything goes to the cloud.** Masks phone numbers, names from the
   owner/deed list and addresses. Code does the obvious patterns; the small model catches the rest.
   Runs before every Gemini call, so private data never leaves the laptop.
4. **Tagging and sorting:** post topics, lead temperature (hot/warm/cold), which venture a message is about.
   A small model next to your rules, not instead of them; where they disagree, ask Gemini.
5. **Night summaries** of the day's log for your morning message. Batch work at night costs nothing and
   nobody waits for it.

Jobs that stay on Gemini: chat answers, the 3 PM posts, visual briefs, anything needing judgement.

## How each job is built (the same recipe every time)

1. **One job per prompt.** Short instruction, 3–5 examples of input → correct output.
2. **Forced output shape.** JSON schema or a fixed list of labels, so the model cannot ramble.
3. **Code check after the model.** Valid JSON, allowed values, numbers in range, nothing private.
4. **Fallback.** Check fails, or the model is loading, or RAM is short → Gemini does it. `llm-router`
   already has the fallback and the RAM check; each job just declares its check.
5. **Log both sides.** Input, local answer, final answer, and who produced it (local or cloud).

## How you know it works (no guessing)

Every job gets its own report card, like the MRA one (`zb-eval`):

- 30–50 real examples with the right answer, kept private in `/home/muneem/zb/data/eval/`.
- Run it on the local model and on Gemini. A job moves to local only when local scores **at least as well
  as Gemini on that card**, and stays there only while it keeps scoring that well.
- Re-run the card after any model, prompt or rule change.

## Making the local model smarter over time

1. **Weeks 1–6: collect.** Every job logs its inputs and the accepted answer. Your corrections on Telegram
   become the most valuable rows. That log is your training data. Nothing to do but keep using it.
2. **When a job has 300–1,000 clean examples:** fine-tune a small model for **that one job** with LoRA on
   free Google Colab (Unsloth notebooks; Qwen 3.5 0.8B or 2B fit the free GPU). Export to GGUF, drop it in
   `D:\models`, add it to llama-swap.
3. **Promote only through the report card.** The tuned model must beat the untuned one and match Gemini on
   that job's card. Otherwise it is not used.

Fine-tuning teaches a format and a habit (always this JSON, always these labels), not facts. Facts keep
coming from your notes (step 1 above).

## Order of work (each step is one Claude Code task)

| Week | Step | Done when |
|---|---|---|
| 1 | Local embedding search for the Data Center | report card stays ≥ 29/31 and finds sections the word match missed |
| 1 | Logging of every model job (input, output, who answered) | log file per day, private |
| 2 | Field extraction for listings/leads with schema + checks + Gemini fallback | extraction card ≥ 90% local, rest falls back |
| 3 | Private-data scrubber in front of every cloud call | test proves phone numbers/names never reach Gemini |
| 4 | Tagging (topics, lead temperature, venture) next to rules | card shows local ≥ Gemini |
| 5 | Night summary job on the local model | morning message built without a cloud call |
| 6+ | First fine-tune for the job with the most logged examples | beats the untuned model on its card |

## Limits of this laptop (be honest about them)

- Ubuntu is capped at 2.5 GB RAM and Windows has little free memory, so only one small model at a time,
  loaded on demand (llama-swap already does this). First answer after loading is slow ("warming up").
- No local model runs while the laptop is off. Local jobs are for when it is on, plus a night batch.
- A 0.8B–2B model will never write a good post or answer a legal question. Do not ask it to.
