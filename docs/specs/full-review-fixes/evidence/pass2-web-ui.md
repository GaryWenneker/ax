# Full review fixes, pass 2: Command Center UI (web-ui)

Branch `fix/review2-web-ui`, started from `fix/review2-web-server` (already merged into
`main`), with `origin/main` merged in at `13e0c4f3`.

| Id | State | Tests | RED seen |
|---|---|---|---|
| web-ui-014 | fixed | `e2e/share-token-write-only.spec.ts` (6 tests); `src/lib/shareSettings.test.ts` "share API token (write-only)" (3 tests) | yes |
| web-ui-046 | fixed | `src/lib/e2eBackends.test.ts` (5 tests); the full mocked suite through the new default config (136 tests) | yes |
| web-ui-047 | not_a_defect (fixed on main) | `src/lib/chunkReload.test.ts` (from ceb98c00) | n/a |
| web-ui-048 | not_a_defect (fixed on main) | `src/lib/routes.test.ts` legacyEditRedirect tests (from 10c7d876) | n/a |
| web-ui-065 | partly fixed (see below for what is left) | `src/lib/policyDoc.test.ts` (3 tests); `e2e/policy-workspace-save.spec.ts` (3 tests); `src/lib/itemLinks.test.ts`; `src/lib/traceKindBadge.test.ts` (label and filter-option tests); `e2e/logging-layout.spec.ts` "the filter sheet lists kinds with counts and filters by kind, tool and search" | yes (policyDoc, traceKindLabel, traceFilterOptions) |
| web-ui-100 | fixed | ax-usage `builtin_catalog_rows_use_the_savings_default_rates`, `builtin_catalog_rows_follow_a_user_override`, `only_the_openrouter_catalog_gets_the_builtin_rows`, `merging_builtin_rows_keeps_a_catalog_row_with_the_same_id`; `src/lib/pricesUi.test.ts` P5 tests | yes |

## web-ui-014: write-only share API token

Owner decision: the field shows "Token set" with Replace and Clear and uses the server
API from `fix/review2-web-server` (GET returns `github.tokenSet` / `tokenUnreadable`, PUT
takes `token` and `clearToken`).

- RED: the new spec failed 6 of 6 on the old card (an always-visible password field with
  a "Token set (type to replace)" placeholder and a "Remove token" button).
- A second defect turned up while going GREEN: `persist()` applied the server reply only
  when the shown config was the request object itself. A token request is built from the
  shown config, so after Clear (and after a first token) the card kept the old
  `tokenSet`. Two tests failed on that until `persist()` took the config the request was
  built from (`base`).
- The typed token now lives only in the field's own state. Save token (or Enter) sends
  it; blur-saves of Repository URL, Branch and Subpath never carry it (checked in the
  spec), and Cancel keeps the stored token.
- Docs: `site/src/content/docs/guides/policy-sharing.md`.
- Screenshots at 1280 and 390 px checked by eye. No new colours (wcag-contrast).

## web-ui-046: e2e backends and a self-started server

- RED: `src/lib/e2eBackends.test.ts` failed (no `e2e/backends.ts`), then failed on the
  CI check while `ci.yml` still kept its own spec list.
- Classification: the 22 specs outside the old CI list were run against a Vite server
  with no backend (desktop-chrome). None passed in full (each needs `ax web` data), so
  they are `live`. The 36 CI specs and the two new specs are `mocked`.
- `npm run test:e2e -- --project=desktop-chrome` with no env: Playwright started Vite on
  5190 with API calls sent to a closed port, 136 passed (2.7 min).
  `AX_E2E_BACKEND=live --list` lists 149 tests in 22 files; a bad value stops with a
  clear error.
- CI's mocked step now runs the default set; `command-center-auth.yml` sets
  `AX_WEB_URL` so it keeps using its own server.
- Docs: "Run the browser tests" on `site/src/content/docs/guides/command-center.md`.

## web-ui-047 and web-ui-048

Both no longer hold on current code:

- 047: `src/App.tsx` loads every page with `React.lazy` under `Suspense`
  (ceb98c00, "Fix web-ui-103"), and no other module imports `./pages/*` statically.
- 048: `legacyEditRedirect` in `src/lib/routes.ts` returns
  `{ ...route, page, ruleEditMode: false, skillEditMode: false }`, so origin and
  projectId survive; App.tsx uses it (10c7d876).

## web-ui-065: duplicated components

- Fixed: the rule and skill inline workspaces share `hooks/usePolicyDoc.ts` (load,
  restore reload, dirty tracking, save) over `lib/policyDoc.ts`. RED seen on
  `policyDoc.test.ts` (missing module). `e2e/policy-workspace-save.spec.ts` passes on
  the old and the new components (characterization), as do `policy-comma-values`,
  `policy-property-name`, `policy-restore-diff-race`, `policy-graph-unsaved` and
  `specs-unsaved` (18 tests).
- Done in pass 1: the hook/agent badge bug (973da4f8) and the shared mouse drag hook
  (ffc2a65a).
- Fixed: the Logging filter sheet is now `components/McpTraceFilters.tsx`. Its options
  come from `traceFilterOptions()` and the kind labels from `traceKindLabel()`, both in
  `lib/mcpTrace.ts` next to the badges. RED seen: `traceKindLabel is not a function` and
  `traceFilterOptions is not a function`. The new logging-layout test for the sheet passes
  on the code before and after the move. McpTraceLive.tsx goes from 1863 to about 1715
  lines.
- Not done in this pass (no product decision involved, so this is open work, not an
  owner deferral): the rest of the McpTraceLive split (a data hook for stream, history
  and paths, plus the list and the inspector), a shared Properties form for the two
  workspaces (their rows differ in order and content), and pointer, touch and keyboard
  resizing for the drag handles. The last one is a behaviour change. The trace stream
  and history paths need mocked specs before they can be moved safely.
- Seen while testing, not caused by this branch: on `mobile-chrome`,
  `logging-layout.spec.ts` "inspector ... label the selected tool" fails on the code
  before these changes too. CI runs desktop-chrome only.

## web-ui-100: built-in Cursor prices

- RED: the ax-usage tests failed to compile (`builtin_rate`,
  `builtin_catalog_rows_with`, `merge_builtin_catalog_rows` missing); the UI test failed
  on the missing `builtinHistoryPoint` export.
- `GET /api/usage/pricing` (OpenRouter catalog, the default) now adds the Cursor rows
  OpenRouter lacks, priced through `price_for_model_with_source`: source `builtin`, or
  `user` with a pricing.toml override. `CURATED_CURSOR_MODELS` and `mergeCatalog` are
  removed from the UI.
- Built-in rows keep an empty `date`, because built-in rates ship with ax and have no
  snapshot date.
- Docs: `guides/command-center.md` (Prices row) and `reference/web-api.md`.

## Commands run

- `npm test` (web-ui): 885 passed.
- `npx tsc --noEmit -p .` and `npm run build`: clean (dist restored afterwards).
- `npm run test:e2e -- --project=desktop-chrome` (default mocked set, self-started Vite): 137 passed (2.7 min) on the final commit.
- `cargo test -p ax-usage`: 537 passed, 1 ignored, plus the other binaries.
- `cargo test -p ax-web`: all 45 test binaries passed (193 lib tests).
- `cargo clippy -p ax-usage -p ax-web --all-targets -- -D warnings`: clean.
- `cargo fmt --check -p ax-usage -p ax-web`: clean.

## Review rounds

| Round | Findings |
|---|---|
| 1 | 0 |
