"""ZeroBrain video editing: learn Claude's Premiere edits once, then repeat them with no AI tokens.

Pieces (docs/inhouse/video-editing.md has the plan):
  mcp_client  talks to the same free premiere-pro-mcp server Claude uses (stdio JSON-RPC)
  traces      reads Claude Code's own logs and pulls out every Premiere tool call Claude made
  recipe      turns one of those traces into a reusable recipe (fixed steps, values linked to earlier results)
  runner      plays a recipe against Premiere on a checkpointed copy of the sequence
  score       compares ZeroBrain's timeline with Claude's finished one, 0 to 100
  teach       the practice loop: run, score, tune the recipe's knobs, keep the best
"""
