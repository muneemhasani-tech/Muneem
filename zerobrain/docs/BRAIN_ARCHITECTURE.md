# Brain architecture (token · memory · context)

## Layers (top = always loaded, bottom = on demand)
| layer | path | loaded | budget (tok) | writer |
|---|---|---|---|---|
| identity | core/identity.md | always (stable prefix) | 250 | owner only |
| policies | core/policies.md | always (stable prefix) | 300 | owner only |
| capabilities | core/capabilities.json | always (stable prefix) | 350 | owner only |
| skill index | skills/*/meta.json | always (stable prefix) | 400 | agent via proposal |
| skills | skills/<n>/SKILL.md | only if triggered | 1500 | owner-approved promotion |
| semantic memory | memory/semantic/** | top-k retrieved | 800 | agent (promoted facts) |
| episodic | memory/episodic/YYYY/MM/DD.jsonl | last day(s) | 400 | agent (append-only) |
| working | memory/working | current task | 800 | agent |
| agents digest | agents/*/status.json | on request | 450 | venture agents (report only) |
| task | — | per call | 600 | owner |
Caps: Fast brain 6,000 tokens/call; Heavy brain 40,000.

## Rules
- Stable prefix first, volatile last → prompt-cache friendly.
- Compaction: day → summary (important events kept) → week → archive (cold, never loaded); durable facts promoted to semantic.
- Routing: Fast (free) by default; Heavy only for coding/long reasoning, daily cap 150k tokens, excess is deferred, not run.
- Broker: every action is auto / approve / forbidden. Approvals bind to sha256 of exact payload. Untrusted content (email, web, agent output) may only yield drafts/notes.
- Skills: teach → propose (skills/_proposed) → policy lint → held-out eval → owner approve → version bump + CHANGELOG; prior version in skills/_archive for rollback.
- Secrets live outside brain/ and are never in any context section; the daemon (not the model) holds credentials.
