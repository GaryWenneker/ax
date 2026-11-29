# Spec: Vault kind filters, kind icons and a calmer list

Status: **approved** by the user on 2026-11-29 ("Approve spec"). Tier 2 (normal feature).

## Request

On the ax-admin Vault page (`/#/memory/vault`) the kinds need more filtering, each
kind needs its own icon, and the list has to look more professional.

## Findings

- The vault in the screenshot holds 374,649 rows. Nearly all of them are records ax
  writes by itself (`graph_diff`, `turn`), so the decisions, fixes and conventions the
  page promises are buried.
- The kind menu is built from four fixed names plus whatever kinds happen to be on the
  first 50 rows. A kind that exists further down cannot be chosen.
- `KIND_ICON` in `crates/ax-admin/web-ui/src/pages/memory.tsx` knows six kinds. Every
  other kind (`graph_diff`, `turn`, `doc`, `bug_fix`, `architecture`, `git`, `policy`,
  `activity`, `file_change`) falls back to the note icon.
- `ax_memory_manage` `list` accepts one exact `kind`. It cannot say "everything except
  the automatic records".
- The row shows an unlabeled confidence bar above the age, raw kind ids
  (`graph_diff`) and a count without thousands separators.

## Interpretation (veto here if wrong)

"More filtering" is read as: the page opens on the memories people and agents chose to
keep, the automatic records are one click away, and the kind menu lists every kind
that exists, with its count.

## Behaviors

### A. Server: scope and kind counts (`ax_memory_manage`, `ax memory list`)

"Automatic kinds" are exactly `ax_memory::RECALL_ONLY_KINDS`
(`turn`, `doc`, `graph_diff`, `activity`, `file_change`).

- A1. `list` with `scope: "kept"` returns only rows whose kind is not automatic;
  `total` counts only those.
- A2. `list` with `scope: "automatic"` returns only rows whose kind is automatic.
- A3. `list` without `scope` (or `scope: "all"`) returns what it returns today.
- A4. `scope` combines with `kind`, `text`, `fromSession` and `enabled` (all must hold).
  `scope: "kept"` with `kind: "turn"` returns zero rows, `total` 0, no error.
- A5. Any other `scope` value, or a non-string, fails with
  `scope must be kept, automatic or all`; nothing is read.
- A6. The `list` result gains `kinds`: `[{ "kind": "decision", "count": 12 }, ...]`,
  sorted by kind. It counts the rows matching `scope`, `text`, `fromSession` and
  `enabled`, and ignores `kind`, so the menu still offers the other kinds while one
  is selected. Kinds with zero rows are absent.
- A7. `ax memory list --scope kept|automatic|all` sends `scope`; clap rejects any other
  value. Without the flag no `scope` is sent.
- A8. The tool's input schema describes `scope` with the enum `kept`, `automatic`, `all`.

### B. Vault page: filtering

- B1. A segmented control "Scope" with `Kept`, `Automatic`, `Everything` sits in the
  filter row. A first visit selects `Kept`.
- B2. A filter stored by the current build (no `scope` field) loads as `Kept` and keeps
  its text, kind and state.
- B3. The kind menu lists `All kinds` plus every kind in `kinds`, each as
  `<Label> (<count>)`, count with thousands separators. Against a server that sends no
  `kinds`, it falls back to today's behavior (four fixed kinds plus those on the first
  page) without counts.
- B4. Changing scope while the selected kind has no rows in the new scope resets the
  kind to `All kinds`.
- B5. The stat shows the total with thousands separators (`374,649`). Its label is
  `kept` on the untouched default view and `matching` once text, kind, state or scope
  differ from the default.
- B6. The empty state names the scope: `No kept memories yet.` /
  `No automatic records yet.`; with text it keeps `No memory mentions "<text>".`

### C. Kind icons and labels

One table in `memoryModel.ts` (`kindInfo(kind)`), used by the list, the detail badge
and the session turn chips:

| Kind | Label | Codicon | Tone |
|---|---|---|---|
| `decision` | Decision | `milestone` | accent |
| `fix`, `bug_fix`, `bug` | Fix | `bug` | info |
| `convention` | Convention | `law` | warn |
| `architecture` | Architecture | `symbol-structure` | accent |
| `lesson` | Lesson | `mortar-board` | ok |
| `policy` | Policy | `shield` | warn |
| `note` | Note | `note` | dim |
| `git` | Git | `git-commit` | dim |
| `turn` | Turn | `comment-discussion` | dim |
| `doc` | Document | `book` | dim |
| `graph_diff` | Graph change | `diff` | dim |
| `activity` | Activity | `pulse` | dim |
| `file_change` | File change | `edit` | dim |
| anything else | the id with `_` as spaces, first letter upper case | `symbol-misc` | dim |

- C1. Each row's icon tile shows the codicon of its kind; its `title` and accessible
  name are the label.
- C2. Tones use theme tokens only (`--accent`, `--info`, `--warn`, `--ok`,
  `--text-dim`); no hex color is added.
- C3. Automatic kinds use the dim tone, so kept memories stand out in `Everything`.

### D. Presentation of a row

- D1. Line two starts with the kind label, then ` · `, then the summary.
- D2. The right side shows the age only. The unlabeled confidence bar leaves the row;
  the detail pane keeps its `% confident` badge.
- D3. Titles and summaries collapse runs of whitespace to one space before display, so
  a stored line break does not break the row. The stored memory is not changed.
- D4. Rows keep one height (two lines), the selected row keeps highlight plus border,
  and the list still scrolls inside its card.

## Must NOT change

- N1. `list` without `scope` returns byte-identical `memories` and `total` to today.
- N2. `get`, `update`, `set_enabled`, `forget`, grants and scopes
  (`memory:read` / `memory:write`) are untouched.
- N3. Recall and preflight do not change; `RECALL_ONLY_KINDS` keeps its contents.
- N4. Existing tests stay as they are and stay green; the Vault e2e test
  (`e2e/admin.spec.ts`, "Add memory") still passes.
- N5. No new dependency. Codicons are already bundled.
- N6. Text contrast stays within the `wcag-contrast` rule (4.5:1 for the dim tone on
  the panel).
- N7. No per-version notes in docs.

## Known limits

- An ax server older than this change ignores `scope` and sends no `kinds`; the page
  then shows everything under `Kept`. B3 covers the menu; the list is not filtered
  client-side.
- `kinds` adds one `GROUP BY kind` per `list` call. On the 374k-row vault this is
  measured in the evidence run; if it exceeds 150 ms it is computed only for
  `offset: 0`.

## Tests (named)

- `ax-memory`: `list_scope_kept_excludes_automatic_kinds`,
  `list_scope_automatic_keeps_only_automatic_kinds`,
  `list_without_scope_is_unchanged`, `scope_combines_with_other_filters`,
  `kind_counts_ignore_the_kind_filter`.
- `ax-mcp` (`tools.rs`): `memory_list_filter_reads_scope`,
  `memory_list_filter_rejects_unknown_scope`, `memory_list_returns_kind_counts`,
  schema test for A8.
- `ax-cli`: `list_params_sends_scope`.
- `memoryModel.test.ts`: `kindInfo` for every row of table C and the fallback,
  `kindCountsFrom`, `filterFrom` (B2), `formatCount`, `oneLine` (D3),
  `kindAfterScopeChange` (B4), `statLabel` (B5).
- Playwright (`e2e/admin.spec.ts`): default scope is `Kept`; switching to `Automatic`
  shows a `graph_diff` row with the `diff` icon; the kind menu shows counts.

## Setup plan

- Isolation: branch `vault-kind-filters` off `main` in this checkout (a fresh worktree
  has no `node_modules` or `target`, so the gauntlet could not run there).
- Commits: this spec at approval, then one checkpoint per green step. No push, no PR
  unless asked.
- Files added: `docs/specs/vault-kind-filters/{SPEC.md,EVIDENCE.md,verify.sh,mutations.py}`.
- Files changed: `crates/ax-memory/src/store.rs` (+ tests),
  `crates/ax-mcp/src/tools.rs`, `crates/ax-cli/src/commands/memory_manage.rs`
  (+ `main.rs` flag), `crates/ax-admin/web-ui/src/{memoryModel.ts,memoryModel.test.ts,pages/memory.tsx,styles/shell.css}`,
  `crates/ax-admin/web-ui/e2e/admin.spec.ts`, and the docs:
  `site/src/content/docs/reference/mcp-server.md`, `reference/cli.md`,
  `guides/remote-admin.md`, `README.md` if it lists the list flags.
- Dependencies: none.
- Gauntlet: `cargo test -p ax-memory -p ax-mcp -p ax-cli`, `cargo clippy` and
  `cargo fmt --check` on those crates, `npm run typecheck`, `npm test`,
  `npm run test:e2e` in `crates/ax-admin/web-ui`, manual mutants via `mutations.py`
  with a negative control, one real run of the page in the browser, then the review
  loop.

## Revision 1 (2026-11-29, during implementation; found by review round 1)

The behaviors A1-D4 and N1-N7 are unchanged. Three statements of this spec turned
out wrong and are corrected here, not silently:

- **Isolation.** The work was done in a worktree,
  `/Users/gary/io/ax-wt/vault-kind-filters`, not on a branch in the main checkout:
  another session was editing the main checkout (the same `tools.rs`) at the same
  time. The worktree got its own `npm ci` and its own `target-dev`.
- **Browser test.** The Playwright test shows an automatic record of kind `doc`
  (icon `book`), not `graph_diff` (icon `diff`). The sandbox server has no call that
  creates a `graph_diff` row on demand, while `update` accepts `doc`. The
  `graph_diff` icon and label are covered by the unit test of table C.
- **N4, existing tests.** One existing test,
  `list_arguments_use_the_mcp_names_and_leave_out_empty_filters` in
  `crates/ax-cli/src/commands/memory_manage.rs`, builds `ListArgs` with every field
  named, so it needed the line `scope: None,` to compile. Its assertions are
  unchanged. No other existing test was edited.

Additions inside the approved behaviors:

- B3: the kind that is selected stays in the menu with `(0)` when no row has it any
  more, so the menu never shows a value it does not list.
- `README.md` is unchanged: it does not list the `ax memory list` flags.
