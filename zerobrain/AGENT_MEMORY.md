# Agent Memory

Shared by the Fast Brain (Rust daemon `zerobrain`) and the Heavy Brain (Claude Code).
Edit `## Persistent Context` freely — both brains treat it as ground truth.

**Claude Code, when you do a `PENDING_CLAUDE` task here** (the full protocol is `CLAUDE.md` in the zerobrain repo):
- Work only in the block's `Workspace`, one task at a time.
- Change that block's status to `Status: COMPLETED`, or `Status: FAILED` with the reason. These are the only final words the daemon accepts (never `DONE`).
- Write `- **Result:**` for a phone screen: at most 6 lines, outcome first, no secrets or long logs.
- Edit only that block's lines; never rewrite or reformat the rest of this file.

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

