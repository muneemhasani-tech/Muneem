# Brain simulation
Offline, deterministic simulation (mock LLM, chars/4 token estimates, placeholder prices) of the personal-ops
architecture in `../BRAIN_ARCHITECTURE.md`. Run: `python3 run_sim.py` (31 invariants; writes `brain/` and `REPORT.md`).
It validates the control logic only — not model quality. Nothing here is wired into the Rust daemon yet.
