# PLAN-10: visual workflow designer

Spec: [SPEC.md](SPEC.md) · Previous: [PLAN-09](PLAN-09.md) · Next: [PLAN-11](PLAN-11.md)

Plan id in ax: `aoo-plan-10`. Depends on: PLAN-03, PLAN-05, PLAN-07.

Scope: the owner's phase 10 instruction.

A box is ticked only with the evidence named in `EVIDENCE-10.md`.

## Requirements

- [x] **AOO-10-01** Graph editor: drag and drop, zoom and pan, connect, select, automatic layout, dependency view, node configuration panels. Any new dependency is justified in SPEC-10.
  - *Acceptance:* A browser story; layout model tests.
- [x] **AOO-10-02** Node types with executable semantics only: agent, approval and wait, plus condition and trigger nodes only once the backend executes them.
  - *Acceptance:* Engine tests per node type.
- [x] **AOO-10-03** Data flow: workflow inputs, structured step outputs validated against a schema, input and output mappings, conditional branches and parallel paths. No control flow reads agent prose.
  - *Acceptance:* Engine tests.
- [x] **AOO-10-04** Validation on the graph: references, required configuration, connectivity, cycles, permissions and budgets, with errors shown on the node. JSON and YAML source stay in sync.
  - *Acceptance:* Model and backend tests.
- [x] **AOO-10-05** Live execution on the graph: queued, running, completed, failed, blocked, skipped and approval-required states, with cancel, approve and retry.
  - *Acceptance:* A browser story with a fake runtime.
- [x] **AOO-10-06** Website Maintainer reference workflow, run end to end with controlled runtimes and no external deployment.
  - *Acceptance:* Evidence of the run.
- [x] **AOO-10-07** Restart recovery of a workflow run.
  - *Acceptance:* An integration test that stops the service mid-workflow.
