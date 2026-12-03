# PLAN-06: vendor runtime integration

Spec: [SPEC.md](SPEC.md) (N16) · Previous: [PLAN-05](PLAN-05.md) · Next: [PLAN-07](PLAN-07.md)

Plan id in ax: `aoo-plan-06`. Depends on: PLAN-04, PLAN-05.

Numbering: the owner's phase 06, "Vendor Runtime Integration". It is the former PLAN-09.

## Requirements

- [x] **AOO-06-01** One adapter trait with the twelve operations of old D8: detect, version, capabilities, validate, import, export, availability, execute, cancel, normalize output, usage, continue session. The separate `Runtime` trait is merged into it. Unsupported operations return `Unsupported(reason)`.
  - *Acceptance:* a compile-time test lists the operations, and a mock adapter returns `Unsupported` for each.
  - *Verified:* `vendor::tests::the_adapter_has_twelve_operations_and_a_bare_one_supports_none` lists the twelve operations and a bare adapter returns `Unsupported` for each ([EVIDENCE-06](EVIDENCE-06.md), 06-A).
- [ ] **AOO-06-02** Vendor detection reuses the `ax-installer` target catalog. `vendor::find_on_path` and the private list are removed.
  - *Acceptance:* `ax vendor detect --json` equals the catalog's CLI targets with versions.
  - *Open:* built with two deviations from the acceptance (EVIDENCE-06 D6-1: Claude Code is looked up on PATH as its runs start it, not through the catalog; D6-2: Codex is listed without a version, as no version command is documented). The owner decides whether this meets the row.
- [x] **AOO-06-03** The capability matrix keeps the six states, and each `supported` cell needs a `source` (documentation URL or recorded run id), checked by a schema test.
  - *Acceptance:* the schema test fails when a `supported` cell has no source.
  - *Verified:* `tests/vendor_claims.rs` fails a `supported` cell without a source, free text as a source, and a vendor-level claim no cell backs (EVIDENCE-06, 06-C).
- [ ] **AOO-06-04** The Claude Code runtime flags (`-p`, `--output-format json`, `--append-system-prompt`, `--max-turns`, `--allowedTools`, `--disallowedTools`, `--model`, stdin prompt) are verified by one recorded real run on the owner's machine, and the matrix cells link it.
  - *Acceptance:* an `EVIDENCE-09.md` row with the run id. Until then the cells stay `not_verified`, and `enforced.tools` is reported as `claimed, not verified`.
  - *Open:* waits for the owner's run of `evidence/record-claude.sh --yes` (Q6-1). The cells are `not_verified` and the tool restriction is labelled `claimed, not verified`. The evidence file is EVIDENCE-06, not EVIDENCE-09 (the plans were renumbered).
- [ ] **AOO-06-05** Claude Code output normalization parses the JSON result: result text, cost, turns, session id. Cost goes to the ledger with kind `reported`.
  - *Acceptance:* fixtures of recorded output.
  - *Open:* normalization is built and tested (EVIDENCE-06, 06-D), but the fixtures are written from the documented JSON shape, not recorded. Ticked once the owner's recorded run replaces them.
- [x] **AOO-06-06** Compatibility report: export lists every agent property the target cannot hold. Nothing is dropped silently.
  - *Acceptance:* an agent with a memory selector exported to Claude Code reports `memorySelectors: not representable`.
  - *Verified:* `tests/export_report.rs` reports `memorySelectors: not representable` and every other property the file cannot hold, including another vendor (EVIDENCE-06, 06-E and review round 1).
- [x] **AOO-06-07** Further vendors are added one per slice, each only after its format is verified. This phase adds none unless the owner names one.
  - *Acceptance:* the matrix rows for the other vendors stay `not_verified`.
  - *Verified:* no vendor was added; all 24 matrix vendors are `not_verified` in every cell and in `configuration`/`runtime` (checked 2026-12-03).
- [x] **AOO-06-08** The fifteen templates are installable as **policy agents**: disabled, with no permissions, and no vendor unless the owner sets a default.
  - *Acceptance:* `ax agent install code-reviewer` creates `.agents/agents/code-reviewer.md`, disabled.
  - *Verified:* with the slim build, `ax agent install code-reviewer` in an initialized project wrote `.agents/agents/code-reviewer.md` with `enabled: false`, `vendor: claude` (the machine default) and no permissions; after `ax settings set orchestration.defaultRuntime=` the install wrote no `vendor` (EVIDENCE-06, 06-E).
