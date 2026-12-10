# SPEC: Usage page shows model use and savings without a shell command

Status: **draft, not approved** (autonomous run on the owner's standing instruction; reviewed after the fact). Tier 2.

## What is wrong today

Reported 2026-12-10 from a Windows laptop that runs ax 2026.6.0 and AX Admin.

1. **Tokens and cost stay empty.** The card says "No model use recorded this month". Agent transcripts are imported only by `ax costs`, `ax savings import` and the old dashboard. `ax_cost`, which the Usage page calls, never imports. A machine where only AX Admin is used records nothing, and the page does not say where it looked.
2. **Savings read 0 with no reason.** All 57 calls of the session were `ax_preflight` over the CLI. Savings are counted for graph answers only. The figure is correct, but the page does not say why it is 0 or what would change it.
3. **No value in money.** The page shows saved tokens, never what they are worth.

## Behaviour

### A. Transcript import behind `ax_cost`

| # | Given | When | Then |
|---|---|---|---|
| A1 | a Claude Code transcript with usage this month under the transcript folder, never imported | `refresh_agent_logs(force=false)` then `month_usage` | the session is stored and `usage.events` is 1 or more, with no CLI command run |
| A2 | an import that finished less than 5 minutes ago | `refresh_agent_logs(force=false)` | no new import runs; the earlier result is returned with the same `at` |
| A3 | same | `refresh_agent_logs(force=true)` | a new import runs |
| A4 | a transcript folder that does not exist | import | its source row has `exists: false`, `transcripts: 0`, `imported: 0`; the import still succeeds |
| A5 | a folder with 2 transcripts, 1 already imported and unchanged | import | the source row has `transcripts: 2`, `imported: 1` |
| A6 | `CLAUDE_CONFIG_DIR` set to a folder | import | Claude Code transcripts are read from `<that folder>/projects`, not from `<home>/.claude/projects` |
| A7 | any | `ax_cost` / `ax_tool_economics` | the result has `import`: `state` (`done`, `running` or `failed`), `at` (Unix ms or null), `sources [{agent, dir, exists, transcripts, imported}]`, `error` (string or absent). `usage` and `report` keep their fields |
| A8 | — | `ax_cost {"import": true}` | forces an import and waits for it (up to 120 s) before answering |
| A9 | the import fails | `ax_cost` | `import.state` is `failed` with `error`; `usage` and `report` are still returned |

### B. Measured savings for this project

| # | Given | When | Then |
|---|---|---|---|
| B1 | this month, this project: 2 successful graph calls that saved 700 and 300 tokens, 3 `ax_preflight` calls over the CLI, 1 call of another project that saved 5,000 | `ax_cost` | `savings`: `period: "month_to_date"`, `calls: 5`, `graphCalls: 2`, `callsWithSavings: 2`, `cliCalls: 3`, `tokensSaved: 1000`, `withoutAxTokens` and `sentTokens` (graph calls only), `costSavedUsd` = 1000 tokens at the reference model's input price, `referenceModel`, `topTools [{tool, calls}]` (at most 3, most calls first) |
| B2 | no calls this month | `ax_cost` | `savings.calls` is 0 and every figure is 0 |
| B3 | the call log cannot be read | `ax_cost` | `savings` is null, `savingsError` has the reason, the rest is returned |
| B4 | text output | `ax_cost` | ends with one line: saved tokens, their worth, graph calls of all calls |

### C. Usage page (admin UI)

| # | Then |
|---|---|
| C1 | The savings tiles show a seventh figure: what this month's saved tokens are worth, with the reference model in the hint. Absent when the server sends no `savings` |
| C2 | When this month has calls but no graph call, the "Savings detail" card says so in words: how many calls, which tools they were, that savings are counted when the agent asks the graph (`ax_explore`, `ax_node`, `ax_search`, `ax_context` or their CLI twins) instead of reading files, and that `ax_preflight` alone saves nothing |
| C3 | The empty "Tokens and cost" card lists every transcript folder it looked in: agent, path, found or not, transcripts read, sessions stored; and the time of the last import |
| C4 | The "Tokens and cost" card has an **Import now** button (when the server knows `import`). It calls `ax_cost {"import": true}`, shows progress, then the fresh figures |
| C5 | While `import.state` is `running` the card says the import is running and reloads |

## Must not change

- N1 Existing fields of `ax_cost`, `ax_tool_economics`, `ax savings import` and `/api/savings/import` keep name, type and meaning. New fields are additions.
- N2 What counts as a saving does not change. `ax_preflight` stays not eligible.
- N3 An `ax_cost` call is not held up by a long import: without `import: true` it waits at most 4 seconds and answers with `state: "running"`.
- N4 A failed or missing transcript folder never fails `ax_cost`.
- N5 No new dependency, Rust or npm. Existing tests are not edited to pass.
- N6 An older admin UI keeps working against the new server, and the new UI against an older server (no `import`, no `savings`).

## Known limits

- Transcripts of Claude Code and Cursor only. Other agents (GitHub Copilot, Codex) are not imported; the folder list makes that visible.
- Model spend is per machine, not per project. Savings in `savings` are per project.
- The savings figure is an estimate against reading whole files, as before.

## Setup plan

- **Isolation:** worktree `/Users/gary/io/ax-wt/admin-savings`, branch `feat/admin-savings`, own build directory.
- **Dependencies:** none added.
- **Files:** `crates/ax-usage/src/savings.rs`, new `crates/ax-usage/src/transcript_import.rs`, `lib.rs`; `crates/ax-mcp/src/tools.rs`, `tool_schemas.rs`; `crates/ax-admin/web-ui/src/usageModel.ts`, `usageModel.test.ts`, `pages/usage.tsx`, `components/usageCards.tsx`, usage styles; docs under `site/src/content/docs/` with fresh screenshots; `EVIDENCE.md` here.
- **Gauntlet:** `cargo test -p ax-usage -p ax-mcp`, `cargo clippy -D warnings`, `cargo fmt --check`; web-ui `npm test`, typecheck, lint; hand mutants on the new logic; one real run of `ax_cost` and of the page in a browser.

## Revisions

The spec is append-only. Where the work differs from the text above, and why.

- **R1, C1.** The savings tiles are a fixed row of six and follow the chosen period; a month figure does not belong in it. What the saved tokens are worth is shown in the "Savings detail" card under "This month, this project", with tokens saved, graph calls of all calls and calls over the CLI. The reference model is in the hint and the line below.
- **R2, A8.** `ax-admin` marks its reads as an observer, and observer reads stay out of the call log. `ax_cost {"import": true}` is an operation the caller starts, so it is not a read-only call and is recorded once. Without `import: true` the call stays a read.
- **R3, C2.** The reason for zero savings is a banner right under the tiles ("No savings this month. …"), where the zero is read, and not only in the detail card.
- **R4, C1 to C5.** The Usage grid gives the tools table two rows and the cost card the full height, and the page becomes a scrolling page below a window height of 960px (was 760px). The cost card with the folder list did not fit on one laptop screen.
- **R5, A1.** The `ax_cost` description is shorter than first written, and `ax_tool_economics` keeps its old description: the default tool catalog has a ceiling of 24,000 characters (`catalog_payload_size`). Both tools return the same result.
- **R6, docs.** The docs screenshot story writes one sample Claude Code transcript into its sandbox home, so the cost card and the folder list are shown with figures.
