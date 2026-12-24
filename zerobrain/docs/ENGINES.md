# Free engines for ZeroBrain

Read on 19 Dec 2026, from each provider's own pages (some came back as the fetch tool's stored copy, dated
in the Source column). Only free use is listed. "Not stated" means the provider's page gave no number; the
value in `engines.json` is then the old value or a careful guess, marked *(guess)*, and the router's quota
counter will correct us after the first 429.

Every engine below speaks the OpenAI chat format over HTTPS (Workers AI goes through the `AI` binding), so the
Rust daemon and the Worker can both call it.

## The table

| id | model | free per day | per minute | context | tools | vision | best for | key | get the key | data use | source (read) |
|---|---|---|---|---|---|---|---|---|---|---|---|
| gemini-flash-lite | `gemini-3.5-flash-lite` | 500 req: Google's page does not state it; 500 is from a user post on Google's forum *(unofficial)* | not stated; 15 kept *(guess)* | 1,048,576 | yes | yes | chat, lookup, Bangla, long text, checking | `LLM_API_KEY` | aistudio.google.com, Get API key | free tier: "used to improve our products: Yes" | ai.google.dev/gemini-api/docs/models/gemini-3.5-flash-lite (2 Nov 2026); aistudio.google.com/docs/pricing (19 Dec 2026); discuss.ai.google.dev/t/…/180609 (26 Oct 2026) |
| gemini-flash | `gemini-3.8-flash` (was `gemini-3.5-flash`, which Google's model list no longer shows; 3.8 is "recommended for new projects") | 20 req: same forum post, not Google's page *(unofficial)* | not stated; 10 kept *(guess)* | 1,048,576 | yes | yes | plan, write, code, long | `LLM_API_KEY` | same key | same as above | ai.google.dev/gemini-api/docs/models/gemini-3.8-flash (2 Nov 2026); aistudio.google.com/docs/models (27 Oct 2026); aistudio.google.com/docs/pricing |
| gemma | `gemma-4-31b-it` | not stated; 100 *(guess)* | not stated; 10 *(guess)* | 256K | yes | yes | pictures, writing, chat; its own quota apart from Gemini | `LLM_API_KEY` | same key | free tier content used to improve Google products | ai.google.dev/gemma/docs/core/gemma_on_gemini_api (16 Nov 2026); ai.google.dev/gemma/docs/core/model_card_4; aistudio.google.com/docs/pricing ("Gemma 4: Free of charge") |
| glm-flash | `glm-4.7-flash` | not stated (Z.ai shows limits only in its console); 1000 kept *(guess)* | not stated; 10 kept *(guess)* | 200K | yes (Workers AI's page for the same model says multi-turn tool calling; Z.ai's page lists Function Call for the GLM-4.7 series, not Flash by name) | no | code, plan | `BACKUP_LLM_API_KEY` | z.ai, API keys | "We will not train models on End User Content except to the extent necessary to prevent abuse"; processed in Singapore | docs.z.ai/guides/overview/pricing ("GLM-4.7-Flash: Free"); docs.z.ai/guides/llm/glm-4.7; docs.z.ai/legal-agreement/privacy-policy (19 Dec 2026) |
| workers-ai-llama | `@cf/zai-org/glm-4.7-flash` (switched from Llama 3.3 70B) | 10,000 Neurons a day, shared by all Workers AI calls; about 400 calls *(our estimate: 1,500 in + 400 out tokens ≈ 23 Neurons a call)* | 300 (default for models that don't need Workers Paid) | 131,072 | yes | no | chat, checking, code, laptop-off fallback with no key | none (binding) | already on his Cloudflare account | page says "Zero data retention: Yes" | developers.cloudflare.com/workers-ai/platform/pricing (19 Dec 2026); …/platform/limits (19 Dec 2026); …/models/glm-4.7-flash (16 Dec 2026) |
| groq-gpt-oss | `openai/gpt-oss-120b` | 100 req, 200K tokens | 10 req, 8K tokens | 131,072 | yes | no | code, plan, fast checking | `GROQ_API_KEY` | console.groq.com, API Keys | no retention by default (logs up to 30 days only for abuse or troubleshooting, can opt out); the page does not say whether it trains | console.groq.com/docs/rate-limits (18 Dec 2026); …/docs/model/openai/gpt-oss-120b; …/docs/your-data (18 Dec 2026) |
| groq-qwen | `qwen/qwen3.8-27b` (preview: Groq may drop it at short notice) | 100 req, 200K tokens | 10 req, 8K tokens | 131,072 | yes | no | chat, writing, lookups | `GROQ_API_KEY` | same key, own quota | same as above | console.groq.com/docs/models; …/docs/tool-use/overview (19 Dec 2026) |
| openrouter-free | `openrouter/free` (picks a free model at random, filtered for tools and pictures when the request needs them) | 50 req (1,000 once $10 of credit is bought; failed calls count) | 20 | 200,000 | yes (router filters) | yes (router filters) | spare chat and pictures when others are used up | `OPENROUTER_API_KEY` | openrouter.ai, Keys | OpenRouter doesn't log by default, but free models' own providers may log; e.g. NVIDIA's free models: "Your use is logged … to improve NVIDIA products" | openrouter.ai/pricing (19 Dec 2026); openrouter.ai/openrouter/free (18 Dec 2026); openrouter.ai/docs/quickstart |

Notes on the numbers:

- **Google** no longer prints free-tier numbers on its rate-limit page; it says to look in AI Studio. Limits
  count per project and per model (so Gemma, Flash and Flash-Lite each have their own), and the daily count
  resets at midnight Pacific time. Free-tier prompts are used to improve Google's products, so don't send
  anything private you wouldn't want reviewed.
- **Groq**'s rate-limit page heads its table "Free Plan Limits" and also calls the numbers "the base limits for
  the Developer plan". Read them as the most the free plan gives; check console.groq.com/settings/limits once the
  key exists.
- **Workers AI**: the old Llama 3.3 70B cost about 205,000 Neurons per million output tokens, so the free
  10,000 Neurons ran out after roughly 80 short replies, and the catalog no longer lists tool calling for it.
  GLM-4.7-Flash costs about 36,400, has a 131K context and tool calling, and does not need Workers Paid.
  Because it is the same model as `glm-flash`, don't let one check the other's answers; the router should pick a
  verifier from another family (Gemini or Groq). If a different family is wanted on Workers AI,
  `@cf/google/gemma-4-26b-a4b-it` is also cheap (27,273 Neurons per M output) but its page does not say it
  takes tools.

## Looked at and left out

| provider | why not |
|---|---|
| Cerebras | Its free rate limits look generous (qwen-3.8-27b at 300 a minute), but the pricing page says the trial is a one-time $5 credit that needs a card and ends after 30 days. Not free for good. |
| GitHub Models | GitHub's billing page: "As of July 30, 2026, GitHub Models has been fully retired." |
| Mistral | The pricing page lists only pay-as-you-go for the API; the help page mentions a "free mode … intended for evaluation and prototyping" with no numbers. Too unclear to rely on. |
| Cohere | Trial key is free but capped at 1,000 calls a month, and Cohere's FAQ says trial keys are for testing and proofs of concept, not production. |
| NVIDIA build.nvidia.com | A fixed pot of credits (1,000 per developer forum posts) at 40 a minute, and its free endpoints log use to improve NVIDIA products. Not a lasting free tier. |
| SambaNova | Free tier needs no card, but the rate-limit page gives no numbers and no model list. |

## What to set up, in order

1. **Groq key (`GROQ_API_KEY`)** — biggest gain for one free key: two strong models with separate daily
   quotas (200 calls a day together), very fast replies, tool calling, and no data kept by default. It gives
   the router a second family for checking answers.
2. **Z.ai key (`BACKUP_LLM_API_KEY`)** — already wired in; GLM-4.7-Flash is free, good at code and plans, and
   Z.ai says it doesn't train on API content.
3. **Gemini key (`LLM_API_KEY`)** — if not set yet. One key opens three engines (Flash-Lite, Flash, Gemma),
   the only ones here that read pictures besides OpenRouter, and the best for Bangla and very long text. Keep in
   mind free prompts are used by Google.
4. **OpenRouter key (`OPENROUTER_API_KEY`)** — last; only 50 calls a day and the model changes from call to
   call, so it's a spare for when the others are used up.
5. **Workers AI** needs no key; it's already on the Cloudflare account and answers when the laptop is off.
