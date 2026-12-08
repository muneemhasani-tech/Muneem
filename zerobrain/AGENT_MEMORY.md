# Agent Memory

Shared by the Fast Brain (Rust daemon `zerobrain`) and the Heavy Brain (Claude Code).
Edit `## Persistent Context` freely — both brains treat it as ground truth.

## Persistent Context

- Owner communicates via Telegram; keep result summaries short (a few lines).
- Add durable facts here: repo locations, conventions, preferences, credentials *locations* (never secrets).

## Resonance Order Queue

Task block format (see `CLAUDE.md` for the full protocol):

```markdown
### [TASK-20260101-120000] | Status: PENDING_CLAUDE | Author: TELEGRAM_USER
- **Workspace:** `/abs/path/to/repo`
- **Directive:** What to do.
- **Result:** -
```

