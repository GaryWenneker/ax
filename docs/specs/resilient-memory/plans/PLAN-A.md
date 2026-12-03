# AX-PLAN-RESILIENT-MEMORY-A: Repository audit and specification

Spec: AX-SPEC-RESILIENT-MEMORY ([SPEC.md](../SPEC.md)). Depends on: none.
Status: IMPLEMENTED (agent-checked; owner review of SPEC.md pending).
Agent: Claude Code (claude-opus-5-5), ax session `axs_3f59fbb525654661`,
2026-12-03.

| Step | Status | Acceptance | Evidence |
|---|---|---|---|
| A.1 Transport architecture | VERIFIED | AC-A.1.1 to AC-A.1.4 | [AUDIT.md](../AUDIT.md) A.1, with file paths |
| A.2 Persistence models | VERIFIED | AC-A.2.1 to AC-A.2.4 | AUDIT.md A.2 (`store.rs:436` `remember_with_id`, `spec_hierarchy.rs:322`, `turn_lifecycle.rs`) |
| A.3 Synchronization and replication | VERIFIED | AC-A.3.1 to AC-A.3.3 | AUDIT.md A.3 |
| A.4 Editions | VERIFIED | AC-A.4.1 to AC-A.4.4 | AUDIT.md A.4; installed binary reports `ax 2026.1.0 (headless)` |
| A.5 Agent integrations | VERIFIED | AC-A.5.1 to AC-A.5.3 | AUDIT.md A.5 (`crates/ax-policy/src/ide_seed.rs`, templates) |
| A.6 Offline protocol | IMPLEMENTED | AC-A.6.1 to AC-A.6.4 | [SPEC.md](../SPEC.md) sections 3 to 6; awaits owner approval |
| A.7 Baselines | IMPLEMENTED | AC-A.7.1, AC-A.7.2, AC-A.7.3 measured; AC-A.7.4 per crate at first approved build | [BASELINE.md](../BASELINE.md) |
| A.8 Architecture review | IMPLEMENTED | AC-A.8.1 stored in repo and AX registry as draft; AC-A.8.2 decisions in SPEC.md and AUDIT.md "Consequences"; AC-A.8.3 SPEC.md section 9; AC-A.8.4 this table | `ax specs list` shows `ax-spec-resilient-memory` |

Decisions recorded:

1. One new crate `crates/ax-offline` (slim ax), no database of its own.
2. Spool at `.ax/offline/`; `.gitignore` unchanged because `.ax/` is ignored.
3. Import reuses domain operations; dedup is a table in `.ax/ax.db`.
4. UI goes to ax-admin; old ax is not written (rule `slim-ax-only`).
