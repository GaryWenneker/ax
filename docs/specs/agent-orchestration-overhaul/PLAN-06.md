# PLAN-06: vendor runtime integration

Spec: [SPEC.md](SPEC.md) (N16) · Previous: [PLAN-05](PLAN-05.md) · Next: [PLAN-07](PLAN-07.md)

Plan id in ax: `aoo-plan-06`. Depends on: PLAN-04, PLAN-05.

Numbering: the owner's phase 06, "Vendor Runtime Integration". It is the former PLAN-09.

## Requirements

- [ ] **AOO-06-01** One adapter trait with the twelve operations of old D8: detect, version, capabilities, validate, import, export, availability, execute, cancel, normalize output, usage, continue session. The separate `Runtime` trait is merged into it. Unsupported operations return `Unsupported(reason)`.
  - *Acceptance:* a compile-time test lists the operations, and a mock adapter returns `Unsupported` for each.
- [ ] **AOO-06-02** Vendor detection reuses the `ax-installer` target catalog. `vendor::find_on_path` and the private list are removed.
  - *Acceptance:* `ax vendor detect --json` equals the catalog's CLI targets with versions.
- [ ] **AOO-06-03** The capability matrix keeps the six states, and each `supported` cell needs a `source` (documentation URL or recorded run id), checked by a schema test.
  - *Acceptance:* the schema test fails when a `supported` cell has no source.
- [ ] **AOO-06-04** The Claude Code runtime flags (`-p`, `--output-format json`, `--append-system-prompt`, `--max-turns`, `--allowedTools`, `--disallowedTools`, `--model`, stdin prompt) are verified by one recorded real run on the owner's machine, and the matrix cells link it.
  - *Acceptance:* an `EVIDENCE-09.md` row with the run id. Until then the cells stay `not_verified`, and `enforced.tools` is reported as `claimed, not verified`.
- [ ] **AOO-06-05** Claude Code output normalization parses the JSON result: result text, cost, turns, session id. Cost goes to the ledger with kind `reported`.
  - *Acceptance:* fixtures of recorded output.
- [ ] **AOO-06-06** Compatibility report: export lists every agent property the target cannot hold. Nothing is dropped silently.
  - *Acceptance:* an agent with a memory selector exported to Claude Code reports `memorySelectors: not representable`.
- [ ] **AOO-06-07** Further vendors are added one per slice, each only after its format is verified. This phase adds none unless the owner names one.
  - *Acceptance:* the matrix rows for the other vendors stay `not_verified`.
- [ ] **AOO-06-08** The fifteen templates are installable as **policy agents**: disabled, with no permissions, and no vendor unless the owner sets a default.
  - *Acceptance:* `ax agent install code-reviewer` creates `.agents/agents/code-reviewer.md`, disabled.
