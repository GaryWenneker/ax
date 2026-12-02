# PLAN-08: structured agent editor

Spec: [SPEC.md](SPEC.md) · Previous: [PLAN-07](PLAN-07.md) · Next: [PLAN-09](PLAN-09.md)

Plan id in ax: `aoo-plan-08`. Depends on: PLAN-04 (canonical agent model), PLAN-06 (vendor readiness), PLAN-07.

Scope: the owner's phase 08 instruction. It includes the save-concurrency and prompt rows of the former interfaces plan.

A box is ticked only with the evidence named in `EVIDENCE-08.md`.

## Requirements

- [ ] **AOO-08-01** Sectioned editor: General, Instructions, Context, Skills and rules, Specifications and plans, Vendor and model, Permissions, Execution, Scheduling, Budget, Version history, Advanced.
  - *Acceptance:* Component tests per section; a browser story edits each section and saves.
- [ ] **AOO-08-02** Context selection: pick skills, rules, specs, plans and memory sources, with search, filters, inheritance indicators and an effective-context preview. Nothing is injected by default.
  - *Acceptance:* The saved agent lists exactly the chosen selectors, and the preview equals what a run receives (backend test).
- [ ] **AOO-08-03** Vendor and model choice from runtime readiness (installed, authenticated, verified). Unavailable options are shown as unavailable.
  - *Acceptance:* A model test against a readiness fixture.
- [ ] **AOO-08-04** Permissions and execution with restrictive defaults; effective permissions with whether each control can be enforced on the chosen runtime.
  - *Acceptance:* A model test plus a browser check of the "cannot be enforced" marking.
- [ ] **AOO-08-05** Templates: searchable, with preview, install, duplicate and customize.
  - *Acceptance:* A browser story.
- [ ] **AOO-08-06** JSON and YAML source editing as advanced mode, kept in sync with the structured form without losing unknown fields.
  - *Acceptance:* A round-trip property test (form, then source, then form) that keeps unknown keys.
- [ ] **AOO-08-07** Optimistic concurrency: saves send `basedOn`; a create with an existing id gets `exists`; a stale save gets `conflict` (former AOO-08-03).
  - *Acceptance:* Backend tests and an editor conflict panel test.
- [ ] **AOO-08-08** Run dialog: prompt, resolved context preview, effective permissions, estimated or bounded cost, runtime readiness, limits; validation before start; the resulting run state is shown.
  - *Acceptance:* A browser story that starts a run with a fake runtime.
