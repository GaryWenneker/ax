# SPEC: context breakdown per session (ax-admin Sessions page)

Status: draft, waiting for approval. Tier 2 (normal feature: one read-only
addition to `ax_sessions`, one block in the headless admin).

## Problem

The owner wants, for every session, the kind of overview an agent's own
"Context" panel gives: a total, one stacked bar, and a row per part with its
token count and share. The Sessions page in ax-admin shows notes, turns,
memories and calls, but not how much each of them put into the agent's context.

## What ax knows, and what it does not

Checked against the local usage store on 2026-11-29:

| Source | Has | Linked to an ax session |
|---|---|---|
| `mcp_session_index` | one row per ax call: session id, tool, `original_tokens`, `cache_id`, time | yes (12 770 rows, 920 sessions) |
| `agent_usage_event` | the agent's own input, output and cache tokens per turn | no: it is keyed by the agent's chat id, not the `axs_…` id |
| `ax_activity_event` | CLI commands | token columns are empty |

So ax can show exactly **what ax put into a session's context**, per tool and
per turn. It cannot show the agent's own parts (messages, system prompt, the
agent's built-in tools, free space, the 74% of the window): ax never sees
those, and the agent's token rows are not linked to the ax session.

This spec builds the first. The second is listed under "Not in this spec".

## Scope

Slim ax and the headless admin only:

- `crates/ax-usage/src/session_turns.rs` (shared crate): read the token columns.
- `crates/ax-mcp/src/tools.rs`: `ax_sessions` `get` and `list` answers.
- `crates/ax-admin/web-ui`: `memoryModel.ts`, `pages/memory.tsx`, `styles/shell.css`.
- Docs: the Sessions section of the admin guide and `ax_sessions` in
  `site/src/content/docs/reference/mcp-server.md`.

No file of old ax (`crates/ax-web`, `crates/ax-desktop-client`) is written.
No new table, no migration, no new dependency, no new tool.

## Behavior

### A. Server: `ax_sessions`

Parts group tools. A tool not named here falls in `other`.

| Part id | Label | Tools |
|---|---|---|
| `policy` | Policy | `ax_preflight`, `ax_rules`, `ax_skill`, `ax_guard`, `ax_policy_capture`, `ax_policy_index`, `ax_policy_manage` |
| `code` | Code graph | `ax_explore`, `ax_search`, `ax_node`, `ax_callers`, `ax_callees`, `ax_impact`, `ax_affected`, `ax_context`, `ax_path`, `ax_cycles`, `ax_insights`, `ax_report`, `ax_files`, `ax_api` |
| `memory` | Memory | `ax_recall`, `ax_remember`, `ax_history`, `ax_memory_manage` |
| `session` | Session notes | `ax_session`, `ax_sessions`, `ax_durable`, `ax_stash` |
| `cache` | Cache reads | `ax_expand`, `ax_cache_status` |
| `specs` | Specs | `ax_specs` |
| `other` | Other | everything else |

Rows that are not a tool call (`user_prompt`) are not counted.

| # | Given | Then |
|---|---|---|
| A1 | `get` on a session with index rows | The answer has `context`: `{ totalTokens, calls, shortenedCalls, parts: [{ id, label, tokens, calls, tools: [{ tool, tokens, calls }] }] }`. |
| A2 | Same | `totalTokens` equals the sum of `parts[].tokens`; each part's `tokens` equals the sum of its `tools[].tokens`. |
| A3 | Same | Parts are ordered by tokens, largest first; ties by id. Tools inside a part likewise; ties by name. A part with no calls is left out. |
| A4 | A row has a `cache_id` (the reply was shortened and the rest kept in the context cache) | It counts in `shortenedCalls`. Its tokens are the stored `original_tokens`; the text says so (see C4). |
| A5 | `get` on a session with no index rows | `context` is `{ totalTokens: 0, calls: 0, shortenedCalls: 0, parts: [] }`. |
| A6 | `get` | Each turn in `turns` has `contextTokens`: the sum over that turn's calls. The sum over all turns of the session equals `context.totalTokens` when the session has at most 50 turns. |
| A7 | `list` | Each session with index rows has `contextTokens` (same number as `get`'s `totalTokens`). A session without rows has no such field. |
| A8 | `get` text answer | Ends with one line: `Context from ax: N tokens over M calls.` |
| A9 | Index rows of another session | Never counted. |
| A10 | A negative or NULL `original_tokens` | Counted as 0. |

### B. Admin: the Context block on a session

Placed first in the session detail, above Decisions.

| # | Given | Then |
|---|---|---|
| B1 | `context.totalTokens > 0` | A section "Context from ax" with the total (`743.9K`-style, one decimal from 1 000 up, `1.2M` from 1 000 000 up) and the call count. |
| B2 | Same | One stacked bar, a segment per part, width = the part's share of the total. A segment narrower than 2px is drawn 2px wide. |
| B3 | Same | One row per part: color square, label, tokens, share as a percentage with one decimal. Shares are of the ax total, not of the agent's window. |
| B4 | A part row is opened (button, `aria-expanded`) | Its tools are listed: name, tokens, calls. Closed by default. |
| B5 | `shortenedCalls > 0` | One hint line: "N replies were shortened; the full size is counted." |
| B6 | `totalTokens` is 0, or the server sends no `context` (older server) | The section is not rendered. Nothing else on the page changes. |
| B7 | A turn has `contextTokens > 0` | The turn row shows it as a badge (icon `symbol-misc`, e.g. `12.4K`). |
| B8 | A list row has `contextTokens > 0` | The row shows the same badge. |
| B9 | Malformed fields (strings for numbers, missing arrays, unknown part id) | Parsed defensively: bad numbers become 0, an unknown part keeps its server label and gets the `other` color. No throw. |

### C. Look

- C1. Part colors come from theme tokens (`--accent`, `--ok`, `--warn`,
  `--danger`, `--text-dim` and `color-mix` of those). No hardcoded hex.
- C2. Badges follow the outline-badges rule: square, outline, icon first.
- C3. The bar has `role="img"` and an `aria-label` that reads the parts and
  their shares; the rows carry the same numbers as text.
- C4. Row text meets WCAG AA (4.5:1) on the panel in the light and dark theme.

## Must not change

- The existing fields of `ax_sessions` `list` and `get` keep their names, types and order of turns.
- `ax_sessions` stays read-only and admin-only on the remote server.
- Existing `memoryModel`, `session_turns` and `tools.rs` tests stay green unmodified.
- No request beyond the two the page already makes (`list`, `get`).

## Not in this spec

- The agent's whole context window (messages, system prompt, built-in tools,
  free space, percent used). It needs a link from the agent's chat id to the
  `axs_…` session and a per-agent transcript reader. Separate spec if wanted.
- Cost in money per session.
- Changing what is written to `mcp_session_index`.

## Tests (named)

Rust, `crates/ax-usage/src/session_turns.rs` and `crates/ax-mcp/src/tools.rs`:

- `context_parts_sum_to_the_total` (A1, A2)
- `context_parts_and_tools_are_ordered_largest_first` (A3)
- `shortened_replies_are_counted_at_full_size` (A4)
- `session_without_calls_has_an_empty_context` (A5)
- `turn_context_tokens_sum_to_the_session_total` (A6)
- `list_carries_context_tokens_only_for_sessions_with_calls` (A7)
- `context_ignores_other_sessions_prompt_rows_and_bad_numbers` (A9, A10, prompt rows)
- `unknown_tool_lands_in_other` (parts table)

TypeScript, `crates/ax-admin/web-ui/src/memoryModel.test.ts`:

- `sessionContextFrom` reads a full answer (B1, B3)
- `sessionContextFrom` returns null for a missing or zero context (B6)
- `sessionContextFrom` survives malformed fields (B9)
- `tokenLabel` formats 0, 999, 1 000, 743 900, 1 200 000 (B1)
- `contextShares` keeps shares summing to 100.0 ± 0.1 and applies the 2px floor (B2, B3)
- turn and list `contextTokens` are parsed (B7, B8)

## Setup plan

- Isolation: none (work in place on `main`). `crates/ax-mcp/src/tools.rs` has
  uncommitted changes of the owner that a fresh worktree would not contain, so
  a worktree would test a different file than the one the change lands in. No
  commit is made unless the owner asks.
- New dependencies: none.
- Builds (each asked for separately, per the slim-ax-only rule):
  1. `cargo test -p ax-usage -p ax-mcp` for RED/GREEN and the gauntlet.
  2. `npm test`, `npm run typecheck`, `npm run build` in `crates/ax-admin/web-ui`.
  3. The headless `ax` and `ax-admin` binaries, to run on port 58784.
  Build output is removed afterwards and the freed space reported.
- Gauntlet: full Rust tests of both crates, `cargo clippy` on them, web-ui
  tests + typecheck, changed-line coverage where `cargo llvm-cov` is present,
  3 to 5 manual mutants (script kept under `docs/specs/admin-session-context/`),
  one real run against the local admin with a screenshot, review loop.
- Evidence: `docs/specs/admin-session-context/EVIDENCE.md`.
