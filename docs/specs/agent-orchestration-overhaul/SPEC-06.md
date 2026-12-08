# SPEC-06: vendor runtime integration

Master spec: [SPEC.md](SPEC.md) (N16) · Plan: [PLAN-06.md](PLAN-06.md) · Previous: [SPEC-05.md](SPEC-05.md)

Status: **approved by the owner on 2026-12-03** ("Approve SPEC-06 and build"), with the answers Q6-1 "Your machine", Q6-2 "Set not_verified" and Q6-3 "orch_runs is the ledger": V3, V4 and V5 stand as written. Scope: the owner's instruction "do that and continue" (2026-12-03) after phase 05, which follows PLAN-06.

## Audit (base `b0e3f289`)

Of the 8 PLAN-06 rows, 1 is done (07), 4 are partly done (01, 03, 06, 08) and 3 are missing (02, 04, 05).

| # | Gap | Where | Effect |
|---|---|---|---|
| G1 | Two traits, neither complete. `Runtime` (vendor, enforced, command, reported cost) runs a vendor; `VendorAdapter` (id, detect, export, import, validate) is the old D8 trait in part. Capabilities, availability, cancel, output normalization, usage and session continuation are not trait operations. | `exec.rs:75`, `vendor.rs:66` | A new vendor must be written twice, and what it cannot do is not stated anywhere. |
| G2 | Detection has its own `find_on_path` and knows only Claude. The ax-installer catalog (12 CLIs, with binaries) is not used, and it has no version command. `ax-orchestrator` does not depend on `ax-installer`. | `vendor.rs:100`, `ax-installer/src/cli_catalog.rs:89` | `ax vendor detect` finds Claude Code only, although ax already knows how to find 11 more. |
| G3 | The matrix has six states and a `source` per cell, but no schema test. The 6 non-`not_verified` cells (all Claude) have free-text sources ("Observed 2026-11-29: …"), not a link or a recorded run. | `data/vendor-capabilities.json`, `vendor.rs:381` | A cell can claim `supported` with nothing behind it (N16). |
| G4 | No real Claude Code run is recorded. `ClaudeRuntime` reports `tools: true` as enforced, and nothing says it is a claim. It passes `--append-system-prompt-file`, not the plan's `--append-system-prompt`. | `exec.rs:97-147` | The tool restriction is trusted without evidence. |
| G5 | Only the cost is read from Claude Code's JSON. Result text, turns and session id are not parsed. Cost goes to `orch_runs.cost_usd` with `cost_kind = 'reported'`; there is no separate ledger. There are no recorded-output fixtures. | `exec.rs:149`, `runs.rs:862` | A run's answer is the raw JSON, and a session cannot be continued. |
| G6 | The export report misses `grants`, `context`, `vendorOverrides`, `listMode` and `kind`, and names the memory selector `memory`. | `vendor.rs:159-262` | Some properties are dropped silently. |
| G7 | Templates install as policy agents, disabled, with no permissions and no vendor. The machine's `orchestration.defaultRuntime` is not used as their vendor, and no test checks the file on disk. | `templates.rs:132`, `store.rs:912` | The row is nearly met; the owner default is missing. |

## Decisions

| # | Decision |
|---|---|
| V1 | **One trait, `VendorAdapter`.** It has the twelve operations: `detect`, `version`, `capabilities`, `validate`, `import`, `export`, `availability`, `execute` (builds the `CommandSpec`, as `Runtime::command` does now), `cancel` (a default that stops the process group, as now), `normalize_output`, `usage` and `continue_session`. Each returns `Result<…>`; an operation a vendor does not have returns `Error::Unsupported(vendor, operation)`, which exists. `Runtime` goes; `ShellRuntime` (tests and the smoke run) implements the same trait. A constant `OPERATIONS: [&str; 12]` lists them, and a mock adapter that implements none returns `Unsupported` for each (test). |
| V2 | **Detection from the catalog.** `ax-orchestrator` depends on `ax-installer` (no cycle: ax-installer depends on neither). The catalog entry gains `version_args` (for example `["--version"]`), checked against each CLI's documentation before it is filled in; an entry without one reports the binary and no version. `find_on_path` is removed; detection uses `ax_installer::cli_catalog::resolve_cli_path`. A matrix vendor that is not in the catalog reports `not in the catalog`. The installer's own headless command (prompt in argv) is not used for runs: `execute` stays stdin-only (SPEC-05 X6). |
| V3 | **Matrix schema test.** Every cell is `{state, source}` with one of the six states. A `supported` or `partial` cell needs a `source` that is a URL (`https://…`) or a recorded run (`run:<evidence file>#<anchor>`). The test fails otherwise. The 6 Claude cells with free-text sources are set to `not_verified` until a source of that form exists (**Q6-2**). |
| V4 | **Claude Code is verified by a recorded run, not here.** A script, `evidence/record-claude.sh`, runs Claude Code once with each flag (`-p`, `--output-format json`, `--append-system-prompt-file`, `--max-turns`, `--allowedTools`, `--disallowedTools`, `--model`, prompt on stdin) on a fixed prompt with `--max-turns 1`, and saves the redacted output as fixtures. **It costs money and needs the owner's credentials, so the owner runs it on their machine (Q6-1).** Until then, the matrix cells stay `not_verified`, and the run snapshot and `ax vendor capabilities` label the tool restriction `claimed, not verified`. The gate keeps treating it as enforced, so no current run is blocked (a label, not a behaviour change). |
| V5 | **Output normalization.** `normalize_output` turns a vendor's stdout into `{result, costUsd, turns, sessionId}`; every field is optional. For Claude Code it reads the JSON result. The stored `output` becomes the result text when there is one, and the raw stdout stays in the logs. `cost_usd` and `cost_kind = 'reported'` are written as now; turns and session id go to new `orch_runs` columns (`turns`, `vendor_session`, schema step 6). There is no separate ledger: the budget keeps summing `orch_runs` (**Q6-3**). The fixtures are the recorded output of V4; until it exists, the tests use output written from Claude Code's documented JSON shape and say so. |
| V6 | **Export reports everything it drops.** The report names every agent property that is set and that the target file cannot hold, including `grants`, `context`, `vendorOverrides`, `listMode` and `kind`. The memory selector is reported as `memorySelectors: not representable`. A test builds an agent with every property set and checks the report against the list of properties the Claude Code file holds. |
| V7 | **No new vendor.** Every other vendor's cells stay `not_verified`, and `adapter(<other>)` stays `Unsupported`. |
| V8 | **Templates.** `ax agent install <template>` writes `.agents/agents/<id>.md`, disabled, with no permissions. Its vendor is the machine's `orchestration.defaultRuntime` when one is set, else none. A test checks the file on disk. `--global` keeps writing a global agent (SPEC-04 R4), which is not a policy file; the docs say so. |

## Scenarios (each becomes a test, RED first)

1. **Operations.** `OPERATIONS` has the twelve names, and a mock adapter returns `Unsupported(vendor, op)` for each.
2. **One trait.** `ClaudeCode` and `ShellRuntime` implement `VendorAdapter`; `exec.rs` has no `Runtime` trait. Every phase 05 test still passes.
3. **Detection.** With a fake `claude` and a fake `codex` on `PATH` (each prints a version), `ax vendor detect --json` lists both with their versions, and every other catalog CLI as not found. A matrix vendor not in the catalog says `not in the catalog`.
4. **Schema.** A `supported` cell with no source, or a free-text source, fails the schema test; one with a URL or `run:` source passes.
5. **Claimed tools.** `ax vendor capabilities claude` and a run's snapshot say `tools: claimed, not verified`; a run of an agent with a tool list is not blocked.
6. **Normalization.** From a fixture, the run stores the result text as its output, `cost_usd` with `reported`, `turns` and `vendor_session`; the raw JSON is in the logs. A stdout that is not JSON stores the text as before.
7. **Export report.** An agent with every property set, exported to Claude Code, reports each property the file cannot hold, including `memorySelectors: not representable`, `grants` and `context`.
8. **Templates.** With `orchestration.defaultRuntime = claude`, `ax agent install code-reviewer` writes `.agents/agents/code-reviewer.md`, disabled, `vendor: claude`, no permissions. Without it, no vendor.
9. **Other vendors.** Every non-Claude cell is `not_verified`, and `adapter("cursor")` is `Unsupported`.

## What must not change

- The prompt never reaches argv or the environment (SPEC-05 X6).
- `ax vendor list`, `ax vendor detect --json` and the remote `vendors` action keep their fields; they gain fields and lose none. The admin Vendors page keeps working.
- A run that works today still runs: no gate is tightened in this phase.
- Budgets sum the same `orch_runs` columns.
- The module is off by default and creates no table while off.

## Slices

| Slice | Content | Plan rows |
|---|---|---|
| 06-A | One trait with twelve operations, the mock, `Runtime` removed | 01 |
| 06-B | Catalog detection with version arguments, the new dependency, `find_on_path` removed | 02 |
| 06-C | Matrix schema test, sources of the right form, the claimed-tools label, the recording script | 03, 04 (without the recorded run), 07 |
| 06-D | Output normalization, schema step 6, fixtures | 05 |
| 06-E | The full export report; templates with the default vendor; docs, README, evidence | 06, 08 |

Each slice follows old-coder: RED, GREEN, then the full suites. After 06-E, the review loop runs until a round has no findings.

## Error cases

| Case | Result |
|---|---|
| An adapter lacks an operation | `Unsupported(<vendor>, <operation>)`, never a silent no-op |
| A catalog CLI is found but its version command fails | detected, version `unknown`, with the error in `--json` |
| A matrix vendor is not in the catalog | `not in the catalog` |
| A `supported` cell without a proper source | the schema test fails (build-time) |
| Claude Code stdout is not JSON | the output is stored as text; cost, turns and session are unknown |

## New dependencies

- `ax-orchestrator` → `ax-installer` (a workspace crate; no external crate is added). Checked: `ax-installer` does not depend on `ax-orchestrator`, `ax-mcp` or `ax-cli`.

## Questions for the owner

- **Q6-1 (V4).** The real Claude Code run costs money and needs credentials. Recommended: I write `evidence/record-claude.sh` (one call, `--max-turns 1`, output redacted), and you run it on your machine and send back the fixture file. AOO-06-04 stays open until then. The alternative is a capped run in this container, which needs a key here.
- **Q6-2 (V3).** The 6 Claude cells with free-text "Observed …" sources. Recommended: set them to `not_verified` until V4's recording or a documentation URL backs them. The alternative is to keep them and allow free-text sources, which N16 does not allow.
- **Q6-3 (V5).** The plan says cost goes "to the ledger". There is no separate ledger; the budget sums `orch_runs`. Recommended: keep `orch_runs` as the ledger, with `cost_kind = 'reported'`. The alternative is a new `orch_cost_ledger` table, which phase 11 (budgets) could own instead.
