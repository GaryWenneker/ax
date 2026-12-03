# AX-PLAN-RESILIENT-MEMORY-C: Agent fallback integration

Spec: AX-SPEC-RESILIENT-MEMORY ([SPEC.md](../SPEC.md)). Depends on: Phase B. Status: NOT_STARTED. Draft; capture is not approval.

| Step | What | Status | Evidence |
|---|---|---|---|
| C.1 Shared transport-selection semantics | MCP primary, CLI secondary, offline spool tertiary, explicit UNPERSISTED remains possible | NOT_STARTED | |
| C.2 Transport failure classification | unavailable, missing executable, unsupported operation; policy and authorization failures never fall back | NOT_STARTED | |
| C.3 Generated agent instructions | extend crates/ax-policy/templates (ide/claude, cursor, cline, continue, AGENTS.md, degraded-continue rule) with the offline procedure, folder, example, security rules; preserve user edits | NOT_STARTED | |
| C.4 Agent identity and context | sessions, turns, chat ids, spec/plan/step ids carried into events | NOT_STARTED | |
| C.5 Transport-independent operation identity | the event id is the operation id across MCP, CLI and spool; ambiguous outcomes reconciled | NOT_STARTED | |
| C.6 Retry and availability | bounded attempts, no repeated failures per turn, recovery detection, organizational restrictions | NOT_STARTED | |
| C.7 Status reporting | CONNECTED, DEGRADED, OFFLINE, RECOVERING, UNPERSISTED, BLOCKED | NOT_STARTED | |
| C.8 Validate integrations | MCP-only, CLI-only, fully offline, filesystem-only agents | NOT_STARTED | |

Acceptance criteria are the AC ids of the same step in [REQUEST.md](../REQUEST.md) section 13.
