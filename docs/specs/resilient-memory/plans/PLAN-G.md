# AX-PLAN-RESILIENT-MEMORY-G: UI, admin and observability (ax-admin)

Spec: AX-SPEC-RESILIENT-MEMORY ([SPEC.md](../SPEC.md), sections 2, 5.5 and
9). Depends on: Phase D, E, F. Status: see the table. Draft; capture is not
approval. The UI is built in ax-admin (rule `slim-ax-only`), not in the
Command Center.

Code:
- `crates/ax-offline/src/metrics.rs`: `sync-state.json`, `fold`, `record`,
  rate-limited `LogLine`.
- `crates/ax-offline/src/clients.rs`: `ClientReport`, `parse_report`,
  `client_id`, `record`, `list` (`RECENT` / `LAST_KNOWN`).
- `crates/ax-offline/src/ops.rs`: `ListFilter`, `list_filtered`; listing rows
  carry project, agent, session, turn, spec, plan and step.
- `crates/ax-offline/src/config.rs`: `save_project`, `project_section`,
  `user_keys`, one range table (`KEYS`).
- `crates/ax-usage/src/offline.rs`: `sync` records metrics and logs through
  `record_run`; `status_json` adds `sync`, `snapshotAgeSeconds`, `triggers`;
  `settings_json`; `import_submitted_from` keeps the client report.
- `crates/ax-mcp/src/offline_tool.rs`: `list` filter, `clients`, `settings`,
  `configure`, `import` with `client`; schema, read-only and remote
  permission lists updated.
- `crates/ax-cli/src/commands/offline.rs`: list filters, `clients`, `config`,
  the client report on upload, the last import in `status`.
- `crates/ax-admin/web-ui/src/offlineModel.ts`, `pages/offline.tsx`,
  `pages.ts`, `pages/index.tsx`, `styles/pages/environment.css`: the
  Offline & recovery page.
- `crates/ax-admin/web-ui/e2e/offline.spec.ts`: the browser story.

Test command:
`CARGO_TARGET_DIR=target-offline cargo test -p ax-offline -p ax-db -p ax-memory -p ax-usage --offline --no-fail-fast`,
`cargo test -p ax-mcp --lib`,
`cargo check -p ax-cli --no-default-features --features "minimal-grammars mimalloc replication"`,
then delete `target-offline`. Web UI: `npm test` and `tsc --noEmit` in
`crates/ax-admin/web-ui`. Browser story:
`AX_E2E_PLAYWRIGHT_ARGS="e2e/offline.spec.ts" tools/ax-admin-e2e.sh AX AX_ADMIN`.

| Step | Status | Evidence |
|---|---|---|
| G.1 Offline & Recovery design | TESTED | A System page of the Persistent Memory pillar in ax-admin, Pro mode, shown when the server lists `ax_offline` (admin). Existing cards, badges, tables, stat strip and selected-row style; phone-width rules. Test `G.1: Offline & recovery is a System page…` (pages.test.ts) |
| G.2 Recovery dashboard | TESTED | State card (counts, oldest pending, storage bar, snapshot age, project, transport), Imports card (last try, last success, duration, outcome, trigger, failures in a row, triggers). Tests `G.2: …` (offlineModel.test.ts, 3), `an_import_leaves_its_metrics_for_the_status` |
| G.3 Event inspection | TESTED | Folder tabs, nine filters, rows to detail (reason in words, receipt, payload or "withheld"). Tests `a_filter_narrows_the_listing_to_matching_events`, `a_list_filter_refuses_unknown_keys_and_skips_empty_ones`, `G.3: listings, filters and one event` |
| G.4 Recovery controls | TESTED | Sync now and prune ask first; validate; export diagnostics (redacted). Same engine as the CLI. Tests `G.4 and G.5: …`, `G.7: exported diagnostics never carry payloads or credentials` |
| G.5 Conflict management | TESTED | Retry and dismiss with a note from the detail; a delete shows the CLI apply command only; Decisions (audit trail) and Doctor cards. Phase F tests plus `G.4 and G.5: …` |
| G.6 Remote client visibility | TESTED | `client` report on upload, kept per client, `RECENT`/`LAST_KNOWN` with age, UNKNOWN for what was not reported and for clients never heard from; totals with an unknown part are UNKNOWN. Tests `clients::tests` (2), `an_upload_keeps_the_clients_own_counts_as_last_known`, `G.6: …` |
| G.7 Logging and settings | TESTED | Failures logged at 1, 2, 4, 8… repeats and on change, recovery once; settings card and `configure` with checked ranges. Tests `metrics::tests` (2), `config::tests::saving_checks_every_value_and_keeps_other_keys`, `the_save_ranges_load_without_clamping`, `settings_show_what_the_project_sets_and_a_save_takes_effect`, `G.7: …` |
| G.8 UI tests | TESTED | Model and navigation unit tests run (web UI 501 of 501). `e2e/offline.spec.ts` (4 browser tests: navigation and no-spool state, sync, conflict decision and filters, settings, diagnostics) ran on built ax and ax-admin: **4 of 4**, alone and in the full suite. Fixed on the way: the Clients card errored without a spool, a conflict's reason (kept in its receipt) was not shown, the Decisions card did not refresh after an action, and filter controls had option text in their accessible name |

## Actual results, 2026-12-03

Web UI, no build: `tsc --noEmit` clean; `npm test` **501 passed, 0 failed**
(8 new offline model tests, 1 new page test). `tsc -p tsconfig.tools.json`
reports two errors in `seedingModel.test.ts` that were there before; none in
the new files.

Rust, with the owner's approval of the local test build:
**1094 tests passed, 0 failed, 4 ignored (existing)** across `ax-offline`,
`ax-db`, `ax-memory` and `ax-usage` (75 suites), including the 7 new unit
tests in `metrics`, `clients`, `config` and `ops` and the 3 tests of
`ax-usage/tests/offline_observability.rs`. `ax-mcp --lib`: **461 passed,
0 failed** (one new `offline_tool` test). Slim `ax-cli` compile check: clean
apart from existing warnings. `target-offline` (8.0 GB) was deleted. Not run:
`e2e/offline.spec.ts`, the `ax-mcp` integration tests, `cargo clippy`, and
`ax-admin` through cargo (its `build.rs` runs `npm ci`); no binary was built
or installed, so nothing was tried in a running ax-admin.
