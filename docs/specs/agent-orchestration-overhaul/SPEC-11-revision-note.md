# SPEC-11 revision note (draft)

**Draft, not approved.** The approved SPEC-11 and the master [SPEC.md](SPEC.md) stay the agreement until the owner approves this note.

Spec: [SPEC-11.md](SPEC-11.md) · Evidence: [EVIDENCE-11.md](EVIDENCE-11.md)

This note records the N14 decision, as U9 asks: "The N14 decision is recorded as a spec revision." Slice 11-F adds the other phase 11 deviations from EVIDENCE-11 to this note.

| # | Revision | Where | Why | Question |
|---|---|---|---|---|
| R1 (N14, C2, Q11-7) | Master N14 changes from "Run state stays in `.ax/ax.db` unless phase 12 measures contention" to "Run state stays in `.ax/ax.db`: phase 11 measured contention below the threshold". The threshold stays: p95 claim or heartbeat latency over 250 ms, or any lease lost, while `ax sync` runs. Phase 12 measures again (C3), and a crossing there reopens the move to `.ax/orchestration.db`. | [SPEC.md](SPEC.md) N14; [evidence/11/measurements.md](evidence/11/measurements.md) | Three 120 s runs with two busy slots beside `ax sync`: p95 claim at most 4.77 ms, p95 heartbeat at most 6.90 ms, no lease lost, no busy error in the orchestrator (debug build, Linux container). | Approve keeping run state in `.ax/ax.db`? |
