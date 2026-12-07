# P12-C01 re-audit: corrective round for P12-R07

Scope: `git diff 69d1930d 6e5b0ea8`, which is the corrective commit plus OD-31 (`cdb41b8b`). The tree audited is `claude/new-session-ei5m3p` at `564421d7`. I judged it against:
- the findings in `execution/audits/P12-R07-audit.md` and `P12-R07-spec-validation.md`;
- the claims in `execution/rounds/P12-C01.json`;
- OD-30 and OD-31;
- `plans/P12-plan.md`.

Method: I read the code only, as the owner rule requires. Nothing was built, run or tested. Each finding is marked VERIFIED (traced in code with a file:line) or SUSPECTED. Only VERIFIED findings count toward the verdict.

ax: the ax MCP server and the `ax` CLI were not available in this session (Mode: DEGRADED). As instructed, I wrote no offline events.

**Verdict: PASS.** No VERIFIED P0–P2 remains, and none is introduced. New findings: VERIFIED P5 ×4 (N01, N02 in its logic, N04, N06), SUSPECTED P5 ×2 (N03, N05). No certain compile error.

## Original findings

| id | claimed | status | evidence |
|---|---|---|---|
| R07 compile 1 (`deferred_by_cli`) | re-exported | FIXED | `ax-capability/src/lib.rs:27-32` now re-exports `deferred_by_cli`, `refused_by_cli`, `refused_operation`, `unsupported_operation`, `UNSUPPORTED_OPERATIONS` and the rest. `ax-mcp/src/capabilities.rs:46` uses them. |
| F01 (P2) REST returns the lean projection | Full mode + text | FIXED | See [F01 in detail](#f01-in-detail). |
| F02 HEAD runs writes | HEAD = GET | FIXED | `tools_rest.rs:686-690` (`reads_only`: GET and HEAD) and `:703-715`: a HEAD takes its arguments from the query, ignores the body, and a writing call is 405 before `post_request`. The intelligence route has the same check (`remote/server.rs:449-451`, `:482`). Tests: `tools_rest.rs:1722-1751` and `rest_tools.rs` `a_head_never_runs_a_write`. axum still routes HEAD to the `get` handler, and every other method is axum's own 405. |
| F03 learned-memory tool listed to non-admins while off | gate | FIXED (test gap left) | `remote/server.rs:870-879` and `:3378-3398`: the tool is listed only when `ax_knowledge::config::gate(&project.root).enabled` and a read action is callable. Otherwise it is removed. The call gates are unchanged. The end-to-end test of the entry shape was removed (`tests/remote_admin.rs:271-289`). See [Items left](#items-left). |
| F04 / SV-F04 deferred actions are 403 for non-admins | `unsupported` before the grant check | FIXED (one gap, N01) | See [F04 in detail](#f04-in-detail). |
| F05 `sessionId` aliasing breaks the economics tools | skip declared aliases | FIXED | See [F05 in detail](#f05-in-detail). |
| F06 Idempotency-Key contract | pattern, binding, 409 | FIXED (residual N02, N03) | See [F06 in detail](#f06-in-detail). |
| F07 503 `disabled` retried | docs and seeded text | FIXED | `reference/rest.rs:418-422`: retry a 503 only when `error.code` is `unavailable` or the body has `reindexing`, never `disabled`. `docs/REST.md` Status codes says the same. Test: `the_key_rule_and_the_retry_rule_are_stated`. |
| F08 routing configuration read on every call | mtime/length cache | FIXED | `ax-memory/src/provider/route.rs:199-266`: `load_cached` keys on (machine path, root) and the stamps of both files. A file younger than 3 s, or one whose metadata errors, is read every time. `load` reads exactly these two files (`provider/config.rs:447-458`), so no input is missed. What remains per call is two `stat` calls. |
| F09 `providers` dropped by the lean mode | kept | FIXED | `server.rs:1039-1041` (lean preflight) and `smart_output.rs:141-145` (recall). The value is null while routing is off and is removed by `wrap_call_tool_result_parts` (`server.rs:926-928`), so the output is byte-identical when off. |
| F10 404 before authentication | left, by design | ACCEPTED | R02 decision. `/v1/openapi.json` exposes the same catalog. See [Items left](#items-left). |
| F11 shared current chat per principal | left, noted | ACCEPTED (SUSPECTED P5) | Unchanged. See [Items left](#items-left). |
| F12 / SV-F07 note size | summarised, ceiling 2048 | FIXED | `ax-policy/src/instructions/remote_note.rs:25-27` and `:195-258`: counts per tier, names only tools with per-action grants or a feature, and points to `ax_capabilities`. Tests: `the_note_is_bounded_and_points_to_the_full_list` and `remote/server.rs` `the_remote_instructions_are_bounded` (ceiling + 256 for the project line). By my estimate the note is about 1.5 KB. |
| F13 / OD-31 host does not enforce `transports` | 403 `prohibited` | FIXED | See [F13 in detail](#f13--od-31-in-detail). |
| F14 `dataset_validate` may write | verified read-only | CLOSED | `ax-knowledge/src/service.rs:1425-1450`: the reflections store is opened read-only, `count_orphan_dirs` only counts, and no lock is taken. `readOnlyHint` stands. |
| SV-F01 PARITY.md cell looks like a URL | body argument | FIXED | `capabilities.rs:772-783` and `:870-887`. `docs/PARITY.md:15` and `:33-35` match `parity_markdown()` byte for byte by reading, including the trailing newline. The golden test `parity_matrix.rs:641-655` will confirm this at build. |
| SV-F02 `doctor` deferred to the current step | unsupported | FIXED (side effect N01) | `deferred.rs:124-156`, `capabilities.rs:964-986`; discovery `unsupported` array; docs and seeded text. |
| SV-F03 leading global flags | skipped | FIXED | `ax-cli/src/commands/learned_memory.rs:60-95`. Help and version flags keep clap's answer. A flag that takes a value before `learned-memory` (for example `--project <p>`) still falls through to clap (exit 2). That is harmless. |
| SV-F05 remote discovery uses the host's configuration | warnings dropped | PARTIAL (remainder left) | `capabilities.rs:184-195`: a remote surface gets no host configuration warnings. Per-operation states are still not narrowed to the caller's grants. The `caller` block states them. See [Items left](#items-left). |
| SV-F06 routed recall `may_read_memory: true` | equivalence claimed | NOT RE-VERIFIED | Out of this re-audit's focus. Nothing in the diff changes it. |
| SV-F08 nothing compiled | — | OPEN | Still true: `builds_run: []`. |

### F01 in detail

- `server.rs:952-963`: `structured_mode` returns `Full` for the client name `REST_CLIENT` (`"ax-rest"`) before it looks at `AX_MCP_STRUCTURED`. `tools_rest.rs:75` reuses that constant.
- The engine's client is pinned to `ax-rest` for the call and restored afterwards (`remote/server.rs:2794`, `:2811`, `:2877`).
  - `call_tool_and_wrap` (`server.rs:487-490`) therefore builds the full payload.
  - `strip_for_named_client(REST_CLIENT_NAME)` (`remote/server.rs:2927`) strips nothing.
- `success_body` (`tools_rest.rs:905-926`) returns the full `structuredContent` plus the content text, as `text`, or as `contentText` when the tool has its own different `text`.

MCP clients are unaffected:
- Their mode still comes from their own client name, matched case-insensitively against `ax-rest` only.
- The pin and restore logic is unchanged.
- The only MCP client that could get `Full` is one that names itself `ax-rest`, or one whose engine was left pinned by a panicking mutation task (a pre-existing case, R07 note). Both only get more data of their own call.

Leak check. I compared the Full payload with the Lean payload of each projected tool (`server.rs:1003-1085`). Every other tool already gets `value.clone()` in Lean mode, and `content.text` already went to every remote MCP client. What Full adds:
- `ax_preflight`: `rules`, `skills`, `memories`, `sourceContext` (relative `safe_relative_path` paths) and `retrievalError` (tools.rs:1924-1955, 2423-2424).
- `ax_status`: `text` and `transports`. Transport warnings already mask paths (tools.rs:1257-1281).
- `ax_recall`: full `MemoryMatch` rows (body, tags, files, source, timestamps, `why`). These are reachable anyway through `ax_recall id=`.
- `ax_search`, `ax_node` and the rest: graph entries with source, which are already in the text.
- `ax_skill`, `ax_session` and the rest: `body`, `text`, `inject` and `markdown`, which are already in the text.

None of these fields holds a credential or an absolute host path that I could trace. `ax_budget` returns an absolute `path` (tools.rs:1098, 1172), but Lean already kept it. All of it is exactly what a remote MCP client of an `AX_MCP_FULL=1` host already receives. The one raw string is `retrievalError` (an ICE retrieval error text, sent only with `contextMode`). See N05.

Handle registration (`register_handles`, `remote/server.rs:3556-3600`) reads `/structuredContent/session`, `contextCacheId`, `contextCacheHit` and `id`. I checked the payloads Full newly exposes (preflight, recall, node and the rest). None has a top-level string `session`, or an `id` with the `cc_` prefix, that comes from stored data. A caller therefore cannot register a foreign chat or cache handle through Full mode.

### F04 in detail

`remote/server.rs:2312-2320` calls `refused_operation_reply` (`server.rs:841-854`) after `authorize`, the rate limit (`:2227`) and the slots, but before `client_tool_permitted` and every tier or grant check. It also runs before the engine client pin, so no restore is skipped. The reply is the same `isError` reply the tool gives itself, and REST maps it to 501.

Leak analysis: the answer depends only on the static tool and action pair, and its text is the registry message. That message is already public in the tool description (`tool_schemas.rs:365`), in `ax_capabilities` and in docs/REST.md. It reveals no project state and no learned-memory gate state, takes no lock and writes nothing. An unauthenticated caller never reaches it. Nothing leaks.

Gap: N01 (GET of `doctor`).

### F05 in detail

`remote/server.rs:3235-3250` (`chat_id_keys`) removes from the alias list any alias the tool's own `inputSchema` declares, but always keeps `session`. It is used for validation, de-duplication, promotion and removal (`:3262-3320`, `:2779`).

The only tools that declare an alias are `ax_cost` and `ax_tool_economics` (admin, `sessionId` is a usage filter, tools.rs:929) and the `ax_spec_*` tools. The spec tools are `NotRemote` (ax-capability lib.rs:781-795), so the unvalidated pass-through cannot reach another principal's chat. N06 covers the docs.

### F06 in detail

- Pattern and length: `tools_rest.rs:66-71` and `:319-328`, also in OpenAPI `:1256`, `reference/rest.rs:64-66` and REST.md.
- Request binding: `:330-427` and `:748-769`. The key is bound per project, per hash of the Authorization header, and per key. The fingerprint is a SHA-256 of the tool plus the canonical JSON of the arguments without `operationId`.
- A non-idempotent call without `operationId`: 400, now documented in `reference/rest.rs:318-324` and REST.md.

Hashing review:
- The Authorization header is hashed only to form a map key. It is never compared, logged or returned (a test asserts there is no `Bearer` in the scope). There is no timing channel.
- The input size is bounded by hyper's header limit, and the body by the 128 KiB `DefaultBodyLimit`. `canonical_json` recursion is bounded by serde_json's depth limit of 128.
- Memory is bounded at 4096 entries of roughly 64 + 64 + 128 bytes plus the project id, so under 2 MB.
- The sha2 0.11 call `hex::encode(Sha256::digest(..))` is the same form as `remote/keys.rs:78`, so it compiles.

Residual issues: N02, N03 and N04.

### F13 / OD-31 in detail

The setting is enforced on all three REST paths:
- the generic tool route and the capabilities route, through `post_request`: `remote/server.rs:2198-2204` with `is_rest_call` (`:3005-3014`, keyed on the adapter-set `_meta` client name, which a REST caller cannot change);
- the intelligence route: `:425-433`.

These are all the REST routes that take a project. `/v1/openapi.json` takes no project.
- `rest_permitted` (`:3016-3022`) uses `ax_offline::config::load_transports`, which is cached and fails closed on unreadable metadata.
- The check runs after authentication, so no state leaks to anonymous callers.
- The MCP route is unaffected: only `ax-rest` calls are checked.
- 403 maps to `prohibited` through `PROHIBITED_REFUSALS` (`tools_rest.rs:95-100`).

## New findings

| id | file:line | statement | failure scenario | sev | status | fix |
|---|---|---|---|---|---|---|
| P12-C01-N01 | ax-mcp/src/remote/tools_rest.rs:228-238 (`read_only_call`: a non-action is GET-able only when `capability::deferred(..)` is some) | When `doctor` moved from `DEFERRED_OPERATIONS` to `UNSUPPORTED_OPERATIONS` (SV-F02), `read_only_call` was not updated. A REST `GET` (or `HEAD`) of `ax_learned_memory?action=doctor` now answers 405 `invalid` ("use POST"), not 501 `unsupported`. Before this round it answered 501. REST.md, LEARNED_MEMORY.md and the F04 test comment state "for every caller ... over MCP and REST alike". | An agent probes `GET .../tools/ax_learned_memory?action=doctor`. It gets 405 and retries with POST, where it gets 501. This is a small regression and a docs mismatch. Nothing runs. | P5 | VERIFIED | Use `capability::deferred::refused_operation(cap.id, action).is_some()` in `read_only_call`. Add `doctor` over GET to `a_deferred_learned_memory_action_is_501_unsupported_over_rest`. |
| P12-C01-N02 | tools_rest.rs:748-769 (`conflicts` before `post_request`, `bind` only on a 200 after it) | The key binding is check-then-act and is recorded only on 200. (a) Two concurrent requests with the same key and different bodies both pass `conflicts`. The ledger matches on the id only (R07 F06), so one of them replays the other's result with 200, and its body is dropped silently. That is the case F06(b) was meant to close. (b) If the first call ends 504 `timeout_uncertain` or `running` after its write committed, the key is not bound. A second call with another body then passes, the ledger replays the first write (200), and the key is bound to the second fingerprint. An honest retry of the first body then gets 409. | (a) A client fires two writes in parallel with a reused key. One body is lost without an error. (b) After a timeout, a correct retry of the original request gets 409 `conflict`, although that request is the one stored. | P5 | VERIFIED (logic); (a) SUSPECTED for the ledger's concurrency | Reserve the key atomically before the call (insert-if-absent with the fingerprint), keep it on 200, 504 and `running`, and release it only on a definite refusal before the tool ran. Better still, store the fingerprint with the operation id in the ledger so it survives restarts. |
| P12-C01-N03 | tools_rest.rs:331, 357-368 (one FIFO of 4096 scopes shared by every credential and project) | Any authenticated caller who can write can evict every other caller's bindings by sending 4096 successful keyed writes (`ax_remember` with distinct keys). This is bounded by the rate limit, but the queue is global. | An evicted binding reverts to silent replay of a different body, the pre-F06 behaviour, for other principals. The impact is integrity of their retries only. No data is exposed. | P5 | SUSPECTED | Cap entries per credential scope (for example 256 each), or evict least recently used per credential. |
| P12-C01-N04 | tools_rest.rs:748-760 (the conflict check runs before `post_request`, so before `authorize`) | A request whose scope is bound gets 409 before the bearer is checked. A revoked or expired token that bound a key earlier therefore gets 409 `conflict` instead of 401. | A client whose key was revoked sees 409 and may "fix" the request instead of signing in again. No other caller's state is reachable, because the scope includes the hash of the full Authorization header. | P5 | VERIFIED | Check for a conflict after authentication. For example, have `post_request` return the authenticated principal, or move the check inside `post_request` behind a REST flag. Alternatively, document the order. |
| P12-C01-N05 | ax-mcp/src/server.rs:962 (REST always `Full`); tools.rs:1954 (`retrievalError: err.to_string()`), 1924-1953 | Full mode gives REST every field of the tool value: the raw ICE `retrievalError` string, preflight `rules`, `skills` and `memories` objects with their `properties`, and recall rows with `source`. Lean used to drop these for REST. The REST body also carries the bodies twice, once in `structuredContent` (`inject`, `entries[].source`) and once in `text`. That roughly doubles reply size, and the context-cache stub is the only ceiling. | A REST preflight with `contextMode` hits a retrieval error, and its raw error text reaches the caller. I traced no path or secret in these strings, and an `AX_MCP_FULL=1` host already sends the same to remote MCP clients. Large `ax_explore` or `ax_context` replies cost about twice the bytes over REST. | P5 | SUSPECTED | Map `retrievalError` to a fixed text on the remote surface. Consider dropping `inject` and the duplicated `source` from the REST body when `text` carries them, or document the duplication. |
| P12-C01-N06 | docs/REST.md:79; ax-policy/src/instructions/reference/rest.rs:80-86, 301-310 | The seeded REST text and REST.md still list `sessionId` as a chat alias on every tool. Since F05, a tool that declares `sessionId` (`ax_cost`, `ax_tool_economics`) takes it as its own argument. | An admin agent passes `sessionId` to `ax_cost` meaning its chat and gets a usage filter instead. The impact is cosmetic, and admin only. | P5 | VERIFIED | Add one sentence: "except on a tool whose own arguments include that name (`ax_cost` and `ax_tool_economics` take `sessionId` as a usage filter)". |

### Observation (pre-existing, not introduced by this round)

`ax-mcp/src/smart_output.rs:134-138` (`recall_metadata`) reads `entry["memory"]`. But `MemoryMatch` serialises its row with `#[serde(flatten)]` (`ax-memory/src/types.rs:62-64`), so in default lean MCP mode `ax_recall`'s structured entries carry only `score`, without `id`, `kind`, `files` or `source`. REST is no longer affected (Full mode). Since F09 the lean projection carries `providers` correctly. This is VERIFIED by reading. Fix it in a later round: read `entry` directly, or both shapes. The unit test at `smart_output.rs` uses the nested shape, so it hides the problem.

## Likely compile errors and lint risks

I found no certain compile error. These are the spots I checked:

1. `reference/rest.rs`: the `format!` calls that mix arguments are valid.
   - The invocation text has inline `{GENERIC_TOOL_ROUTE}` and `{OPENAPI_ROUTE}` plus one positional argument (`Prohibited`).
   - The `Idempotency-Key` text has inline `{IDEMPOTENCY_HEADER}` and `{MAX_IDEMPOTENCY_KEY}` (a const in the same file), two positional arguments (the join, then `Conflict`), and the named argument `invalid` used three times after the positional ones.
   - The retry text has the named arguments `unavailable` and `disabled` only.
   - The counts match.
2. `tools_rest.rs`:
   - `PROHIBITED_REFUSALS: [&str; 4]` with a `const` element is valid.
   - `pub const REST_CLIENT_NAME = crate::server::REST_CLIENT` copies a `pub(crate)` const into a `pub` const, which is valid.
   - `Prepared` derives `Debug`, which `unwrap_err` in the tests needs.
   - `Option<&str>` is `Copy`, so `key` can be reused after `apply_idempotency_key`.
3. `remote/server.rs`:
   - `RemoteState` derives only `Clone`, so `IdempotencyKeys` (`Default`, no `Debug`) is fine.
   - `idempotency_keys` is `pub(super)` and is called from the sibling `tools_rest`, which is visible.
   - `input_schema` is now `pub(super)`, which is visible.
   - `is_rest_call` uses `and_then(crate::protocol::client_name)` (`fn(&Value) -> Option<&str>`), which is valid.
4. sha2 0.11: `Sha256::digest(..)` passed to `hex::encode`, the same form as `remote/keys.rs:78`.
5. cfg and slim builds: `rest_permitted` is used by `post_request` in every build and by `intelligence_rest` under the feature, so there is no dead code. `learned_memory_listed` is always used. `ax-knowledge`, `ax-offline`, `sha2` and `hex` are non-optional dependencies of ax-mcp.
6. `ax-policy/src/instructions/remote_note.rs`: `use super::sections` was removed, and no `sections::` use remains. `ActionSpec` is still used (`:161`).
7. Clippy `-D warnings`: low risk. The crate is edition 2021, so `collapsible_if` does not fire on `if let { if .. }`. The new `format!` arguments are expressions, not bare identifiers (`uninlined_format_args`). `config_stamp -> Result<_, ()>` is private, so `result_unit_err` does not apply.
   - SUSPECTED: a newer clippy may suggest `is_none_or` for `!properties.is_some_and(..)` in `chat_id_keys` (`remote/server.rs:3246`). That lint is not on by default as far as I know.
8. Test expectations that depend on the build:
   - The `docs/PARITY.md` golden should match by reading.
   - `the_note_is_bounded_and_points_to_the_full_list` asserts that fewer than a quarter of the registry is named. I estimate under 15 of about 96.

## Items left

All are acceptable for P12.

- **F10, 404 before authentication.** Acceptable. It is an R02 design decision, `/v1/openapi.json` publishes the same catalog without a token, and the only real cost is the 400/415-before-401 ordering. It should be recorded as an owner-accepted item if it has not been already.
- **F11, shared current chat per principal and project.** Acceptable as SUSPECTED P5. It stays within one principal and crosses no permission boundary. The fix (REST never inherits or changes `current_chat`) should be scheduled, and REST.md should say keys are not to be shared between agents.
- **SV-F05a remainder, per-operation states not narrowed to the caller.** Acceptable. The original finding was SUSPECTED P3. The `caller` block states the grants, the host enforces them on every call, and the facts that cannot hold for a remote caller (configuration warnings) are now dropped.
- **F03 test gap.** Acceptable but should be closed. The removed end-to-end check covered the non-admin entry shape: read actions only, `readOnlyHint`, no `ax:admin` scope. That entry is a T7-relevant listing surface. The call gates are unchanged, so this is coverage and not behaviour. Restore it either as a unit test of the `learned_reads` branch of `rewrite_tool_list`, with the gate passed in, or with a fixture that sets learned memory on through `AX_HOME_DIR`.
- **Limitation: bindings are forgotten on restart.** Documented in REST.md. Acceptable with N02's ledger option as the long-term fix.

## Verdict

**PASS.** All P2–P4 findings of P12-R07 are fixed, the P2 F01 included. REST now carries the full result without exposing anything a full-mode remote MCP client does not already get. OD-31 is enforced on every REST route that takes a project, and MCP is unaffected. This round introduces six P5 findings: N01, N04 and N06 VERIFIED; N02 VERIFIED in its logic, with its concurrency part SUSPECTED; N03 and N05 SUSPECTED. SV-F08 stays open: nothing has been compiled. The boundary build has to confirm the compile-risk list and the golden files.
