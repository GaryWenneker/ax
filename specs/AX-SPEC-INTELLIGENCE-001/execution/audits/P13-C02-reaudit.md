# P13-C02 re-audit: corrective rounds P13-C01 and P13-C02 for P13-R10

Scope: `git diff ef2d7b67 HEAD`. This covers C01 (`1bc79931`), C02 (`ef39a5bd`) and the record-only commits OD-36 (`3510a7af`) and `bf922381`. The tree audited is `claude/new-session-ei5m3p` at **bf922381** (`Record P13-C01 and C02`). I judged it against:
- the findings in `execution/audits/P13-R10-audit.md` and `P13-R10-spec-validation.md`;
- the claims in `execution/rounds/P13-C01.json` and `P13-C02.json`;
- OD-35 and OD-36 in `OWNER-DECISIONS.md`.

Method: I read the code only, as the owner rule requires. Nothing was built, run or tested. Each finding is marked VERIFIED (traced in code with a file:line) or SUSPECTED. Only VERIFIED findings count toward the verdict. Nothing under `crates/ax-web` or `crates/ax-desktop-client` was read for this audit or changed by the rounds.

ax: the ax MCP server and the `ax` CLI were not available in this session (Mode: DEGRADED). As instructed, I wrote no offline events.

**Verdict: PASS.** Every finding C01 claims is fixed and has a test. C02 implements OD-36 as decided. No VERIFIED P0–P2 remains, and none is introduced. New findings: VERIFIED P5 ×2 (N01, N02) and SUSPECTED P5 ×1 (N03). I found no certain compile error.

## Original findings

| id | claimed | status | evidence |
|---|---|---|---|
| R10-F01 (P3) cross-project test panics at `initialize` | test posts `initialize` itself | FIXED | `tests/p13_admin_log.rs:230-243`: the beta key on alpha goes through `common::post` with `initialize_request`. It asserts 403 and no `mcp-session-id`. The REST check that follows is unchanged. Line 172 still uses the `call` helper with the beta key on beta, which is correct. |
| R10-F02 (P4) `surfaces[].issues` leaks server paths | remote redaction | FIXED | `tools.rs:4728` passes `remote` to `instruction_check_value`. `:4782-4791` maps each issue through `issue_shown` (`:4811-4817`). For a remote caller, an issue containing "outside the project" becomes `OUTSIDE_SHOWN` (`:4820`), which is the same text `kept_entry_shown` uses. The only issue that names a path is the `outside_check` reason (`ax-policy/src/ide_seed.rs:1777-1783`). The other issues come from content checks (`:576-594`, `:1761-1764`, `:1805-1830`) and name no path. The `fixed` entries are relative (`ide_seed.rs:409-426`). Test: `tests/p13_remote_redaction.rs` `remote_seeding_names_no_server_path_and_logs_no_dry_run` (unix): AGENTS.md is a symlink outside the project; it runs instructions, a dry-run repair and a repair, and checks that neither the outside directory nor the root (as given and canonical) appears anywhere. |
| R10-F03 (P4) project admin flips machine-wide switches | OD-36 | FIXED | See [OD-36 in detail](#od-36-in-detail). |
| R10-F04 (P4) no scheduler without `orchestration` | not in scope | OPEN (carried M01) | Unchanged. `P13-C01.json` `not_changed` names it. |
| R10-F05 (P5) `unrecorded` reads the client name before the pin | not in scope | OPEN (carried M02) | Unchanged. |
| R10-F06 (P5) `ax_admin` registers no chat | not in scope | OPEN (tracked as N07) | Unchanged. |
| Build note: settings_tool tests need `orchestration` | module gated | FIXED | `settings_tool.rs:1627-1628` `#[cfg(all(test, feature = "orchestration"))] mod tests`, and the helper `settings_with_global` at `:320-321` has the same gate. Nothing outside the module uses the helper. `orchestration` is a default feature (`ax-mcp/Cargo.toml` `[features] default`), so m6–m13 run in the default test build. No non-test item is used only by the gated module: `SET_ON_SERVER`, `MACHINE_WIDE_*` and `remote_machine_wide_refusal` are `pub`. |
| Build note: Windows `resolve_state_file` | unchanged | ACCEPTED | `cfg!(..)` in an expression compiles on every target with no unused binding. |
| SV-F01 (P3) `repair` ignores `dryRun` and is logged as a dry run | dry run answers as `instructions` | FIXED | `tools.rs:4701-4706`: with `dryRun: true`, `seeding_instructions(root, false)` runs (no write), and the answer gets `dryRun: true` and `action: "instructions"` with no `fixed`. `remote/server.rs:2173-2181` `seeding_writes`: a dry-run repair is a read. So it needs no write scope, takes no mutation slot (`admin_call_mutates` `:2135`) and has no audited write (`audited_admin_write` `:2191`). `admin_tool.rs:54`, `:325-331`: a dry run of import, remove_internal or repair has no row, and no row is ever marked `dryRun`. `apply` ignores `dryRun`, writes, and is logged as an ordinary write. Tests: `tools.rs` `seeding_instructions_reports_each_surface` (no file written, same surfaces), `admin_tool.rs:856-879`, the client-scope and registry-tier test rows (`remote/server.rs:4544-4545`, `:4567`, `:5186-5187`), and the e2e test in `p13_remote_redaction.rs` (no `seeding.repair` row after the dry run; exactly one, not marked dry, after the repair). The schema text was updated (`tool_schemas.rs:360`), and so was the `ax-capability/src/actions.rs:254-262` doc. |
| SV-F02 (P4) `admin_audit` swallows failures | server log | FIXED | `remote/server.rs:1287-1328`: path, open and insert are one `async` block of `anyhow::Result<()>`. Its tail expression (`access::audit(..) -> anyhow::Result<()>`, `ax-global-db/src/access.rs:1383-1391`) fixes the block type, so every `?` converts. A failure goes to `tracing::warn!`, and the admin call still succeeds. Test `audit_failure_tests` (`:5604-5649`), checked against the tracing 0.1 trait: the seven required methods (`enabled`, `new_span`, `record`, `record_follows_from`, `event`, `enter`, `exit`) are implemented with the right signatures. `span::Id::from_u64(1)` is non-zero. `with_default` needs `Send + Sync + 'static`, and `Arc<AtomicUsize>` satisfies that. Creating the scoped `Dispatch` rebuilds callsite interest, so the event is not lost to a cached `never`. |
| SV-F03 (P4) cancel flow has no passing test | not in scope | OPEN | Unchanged. |
| SV-F04 (P4) admin log scope narrower than the wording | documented | FIXED | `docs/LEARNED_MEMORY.md` "Admin log": the **Scope** paragraph names the four namespaces and lists what is not in the log. It also gives the seeding dry-run rule. This matches `ADMIN_LOG_SUBJECTS`. |
| SV-F05 (P3) remote `get` shows the trainer argv, folder and models | remote redaction | FIXED | `settings_tool.rs:335-352`: for `Origin::Remote`, `hide_server_paths` (`:399-416`) replaces each set `SERVER_PATH_ROWS` value with `SET_ON_SERVER`, and an unset value stays `""`. This covers `get` and the answer of a `set`. The rows stay strings, so their `text` and `string` kinds and the TS `readOnlyText` are unchanged. The other places that could show a path were checked: the `status.modules.learnedMemory` reasons are static texts (`ax-training/src/config.rs:445-454`), the trainer parse warnings name no value (`:180-230`), and the train dry-run plan is already stripped remotely (`tools.rs:7639-7660`). Tests: `m13_a_remote_answer_hides_the_trainer_and_model_paths` and `p13_remote_redaction.rs` `remote_settings_show_only_whether_the_trainer_is_set`. The CLI still shows the values. The local MCP server shows them too, as decided (`decided.redaction_scope`). |
| SV-F06..F08 | not in scope | OPEN | Unchanged. SV-F08 (nothing compiled) remains true: `builds_run: []` in both round records. |

### OD-36 in detail

OD-36 asks for the following. Each requirement is listed with where it is met.

1. **The three switches are writable only from `Origin::Cli`.**
   - `settings_tool.rs:113` defines `MACHINE_WIDE_SWITCHES = [LM_LAYER, LM_LEARNED, LM_TRAINING]`, which are `memoryProviders.enabled`, `memoryProviders.providers.learned` and `learnedMemory.training.enabled` (`:57-59`).
   - In `learned_refusal` (`:561-577`), the agent-run check comes first. Then, at `:567-570`, any origin other than `Cli` that names a switch is refused with `"<key>: machine-wide; change it with `ax settings set` on the server"`.
   - `set` (`:579-597`) runs the refusal over every learned key before it takes the write lock or reads a file. A switch named next to an allowed key therefore refuses the whole set, and nothing is written. Test: m12, the end of the project-row block.
2. **Read-only with the reason for remote and local MCP.**
   - `settings_with` (`:335-352`) calls `lock_machine_wide_switches` (`:358-372`) for every origin other than `Cli`.
   - That function sets `readOnly: true` and `readOnlyReason` on the three schema rows, in `get` and in the answer of a `set`.
   - The project rows are not marked. Test: m12 asserts both origins, the three switches and the two project rows.
3. **A remote set is refused with 403 over MCP and 403 `prohibited` over REST, with the same message.**
   - `remote/server.rs:2946-2959` is inside the `admin_tool_permitted` branch, after the `ax_policy_index` check and before `audited`, the mutation slot and the tool. It returns `error(403, remote_machine_wide_refusal(args))`, and `error` writes `{"error": message}` (`:683-685`).
   - The message is `"Machine-wide settings are read-only remotely: <key> is machine-wide; change it with `ax settings set` on the server"` (`settings_tool.rs:391-394`).
   - REST goes through the same `post_request`. `tools_rest.rs:102-109` adds `REMOTE_MACHINE_WIDE_REFUSAL` to `PROHIBITED_REFUSALS`, and `transport_code` (`:847-856`) matches it with `starts_with`. The REST answer is therefore 403 `prohibited` with the same message.
   - Callers without the admin grant are still refused earlier through `tool_permitted`, with 403 `unauthorised`. That is unchanged and correct.
   - Tests: `tools_rest.rs:1445-1451` and `tests/p13_admin_settings.rs:197-233`. The second compares the MCP `error` and the REST `error.message` with the same `remote_machine_wide_refusal(..)`.
4. **A `settings.denied` row is left, and nothing is written.**
   - `audit_denied_admin_write` runs before the return. For `ax_settings` with `action: "set"`, `audited_admin_write` (`:2188-2190`) is true, and `denied_entry` (`admin_tool.rs:368-375`) writes `settings.denied` with the project and the action only.
   - The tool never runs, so no file is touched.
   - Test: `p13_admin_settings.rs`. It expects at least 3 new denied rows (1 MCP and 2 REST), with no keys in them. It also checks that the machine file is unchanged.
5. **Project restriction rows stay writable remotely.**
   - For `Origin::Remote` and a non-switch learned key, `learned_refusal` returns `None` (`:571-572`).
   - `remote_machine_wide_refusal` is `None` when no switch is named.
   - Tests: m12 (`changed` = both project rows, only `ax.json` written, then lifted again) and `p13_admin_settings.rs:275-328` (a `settings.set` row with only `memoryProviders.project.learned`, the reason "learned memory is off for this project", and the machine file untouched).
6. **Agent runs are refused.**
   - `in_run` is checked first in `learned_refusal`, whatever the origin.
   - m11 still covers a run over the CLI and a run over Remote. Its expectation was adjusted at `:3326-3331`, and it agrees with the code: outside a run, a switch names `MACHINE_WIDE_REASON`, and a project row from LocalMcp keeps the local-MCP text.

Defence in depth: the tool refuses a remote switch on its own as well, so a path that reaches `ax_settings` without the name check (none found) would still be refused. It would not leave a `denied` row, which is acceptable.

The UI follows the server. `settingsModel.ts:133` keeps `readOnlyReason` only on a read-only row and only when it is non-empty after trimming. `readOnlyReason()` (`:286-299`) returns the server reason as a sentence. `pages/settings.tsx` already disables read-only switches (`:84-86`), shows the `read-only` badge and the `rowNotes`, and `changedKeys` skips read-only rows. The `ax-admin` proxy maps the upstream 403 to `McpError::Forbidden` with the server's `error` text (`ax-admin/src/mcp.rs:303-312`), and from there to 422 `forbidden` (`server.rs:186-198`). That matches `ax-admin/tests/learned_memory.rs`.

### `docs/PARITY.md` golden

`deferred.rs:77` `ENABLE_DISABLE_REASON` matches the text after `P13.A, ` on `docs/PARITY.md:30-31` exactly. I checked with a literal `grep -F` of the constant's value, which gave 2 matches. The line format is unchanged, so `parity_matrix.rs:641-655` should pass. No other generated file or test fixture holds the old text. The one remaining copy of the old wording is a hand-written doc row (N01).

## New findings

| id | file:line | statement | failure scenario | sev | status | fix |
|---|---|---|---|---|---|---|
| P13-C02-N01 | docs/REST.md:195 | The deferred-operations table still says "the machine configuration and AX Admin switch learned memory on, not an agent call (ADR-007)". C02 updated `ENABLE_DISABLE_REASON`, PARITY.md and LEARNED_MEMORY.md:271, but not this row. | A REST reader is told that AX Admin can switch learned memory on, and the server then refuses with 403 `prohibited`. Documentation only. | P5 | VERIFIED | Use the LEARNED_MEMORY.md wording: "`ax settings set` on the machine switches learned memory on (OD-36), not an agent call (ADR-007)". |
| P13-C02-N02 | ax-mcp/src/settings_tool.rs:564 (agent-run refusal: "a person changes them with `ax settings set` or in AX Admin"); ax-cli/src/commands/settings_cmd.rs:4-5 (module doc: "the CLI and the remote admin grant are the only origins that may switch learned memory and training (P13)") | Two texts still describe the OD-35 rule. The agent-run refusal covers the machine-wide switches too, which AX Admin can no longer change. The CLI module doc says the remote admin grant may switch learned memory. | An agent run told "or in AX Admin" sends the person to a page where the row is read-only. Wording only. The behaviour is correct. | P5 | VERIFIED | Line 564: "a person changes them with `ax settings set` on the machine, or a project restriction in AX Admin". settings_cmd.rs: "only the CLI changes the machine-wide switches (OD-36); the remote admin grant sets the project restrictions". |
| P13-C02-N03 | ax-mcp/src/settings_tool.rs:96-104 (`MACHINE_KEYS`: `orchestration.enabled`, `autoStart`, `maxConcurrency`, `defaultRuntime`, `defaultTimeoutSecs`, `defaultMaxTurns`, `defaultMaxCostUsd`, `monthlyLimitUsd` in `~/.ax/config.json`), 590-592 (only `in_run` refuses them), remote/server.rs:2946-2959 (the OD-36 check names the three learned switches only) | The orchestration machine keys have the same cross-project shape as F03. A project-admin grant can still change them for every project on the host, and the row lands only in the acting project's log. OD-36 deliberately covers the learned switches only, and the AX Admin "Optional modules" section says a machine setting applies to every project (`settingsModel.ts:101`). So this is likely by design of the orchestration spec. It is pre-existing and is not a regression of these rounds. | Project A's admin raises `orchestration.monthlyLimitUsd` or switches `orchestration.enabled` on, which changes project B. B's admin log shows nothing. | P5 | SUSPECTED (by design elsewhere) | Owner decision: either extend OD-36's rule to `MACHINE_KEYS` as a whole (the same `lock`/refusal code with a wider list), or record that the orchestration machine keys stay remotely writable and why. |

### Observations (not rated)

- `SWITCH_ON_HINT` is shown whenever learned memory or training is off (`settingsModel.ts:262`), including when this project restricted itself while the machine has them on. The text is still true ("from here this project can only switch them off"), but in that case the useful advice is to lift the project row. This is cosmetic.
- The local MCP server still shows the trainer values. That is decided (`P13-C01.json` `decided.redaction_scope`), and the local stdio server runs as the machine's user.
- `p13_admin_settings.rs` writes the machine file mid-test, as the earlier version wrote it through the admin grant. The second test of the binary reads only a key the first never sets, so the shared-file race is the same as before.

## Likely compile errors and lint risks

I found no certain compile error. I checked the following:
1. `settings_tool.rs`
   - `MACHINE_WIDE_SWITCHES.contains(&key)` with `key: &str` (`:368`, `:568`) and `.find(|key| MACHINE_WIDE_SWITCHES.contains(key))` with `key: &&str` (`:384`) both type-check against `[&str; 3]`.
   - `machine_wide_key(&Value) -> Option<&str>` uses lifetime elision, which is valid.
   - In `settings_with`, `?` on both arms is followed by `return Err` in the third arm, which is valid.
   - In the tests, `json!({ key: value })` with a `&str` variable key goes through `Into<String>`. The `json!` value `secret_dir` (a `PathBuf`) is `Serialize`. `lock_of` returns `(Value, Value)`.
2. `remote/server.rs`
   - The `async` block in `admin_audit` has its error type fixed by its tail expression.
   - Discarding the `bool` from `audit_failure_reported` raises no lint, because it is not `#[must_use]`.
   - `tracing` and `anyhow` are normal dependencies of ax-mcp (`Cargo.toml:40`, `:49`). No compile-time `max_level` feature is set in the workspace, so the WARN event reaches the test subscriber.
3. `tools_rest.rs`
   - `PROHIBITED_REFUSALS: [&str; 5]` takes a `pub const` from another module, which is valid.
   - In the test row, an `Option<String>` inside `json!` serialises as a string.
4. Feature gates
   - None of the new non-test code in `settings_tool.rs`, `remote/server.rs`, `tools.rs` or `admin_tool.rs` uses a cfg-gated item, so builds with and without `orchestration` and `intelligence` see the same code.
   - `settings_with`, `Machine.origin` and `Origin` exist in both `orchestration` cfgs.
   - Integration tests `p13_remote_redaction.rs` and `p13_admin_settings.rs` use only public items: `common` has `#![allow(dead_code)]`, and `forms` is `cfg(unix)` like its only caller.
5. Clippy `-D warnings`: low risk.
   - There is no `async { x.await }` (`redundant_async_block`).
   - The new `format!` calls use inline arguments.
   - `needless_pass_by_value` on `audit_failure_reported` is a pedantic lint and is not enabled.
6. TS (`strict`, `exactOptionalPropertyTypes`, `noUncheckedIndexedAccess`)
   - `def.readOnlyReason` is assigned only a `string`, never `undefined`.
   - `sentence` is a hoisted function declaration.
   - In the test, `LEARNED_ANSWER.schema.map` runs over an array of a union element type, and `SWITCHES.includes(d.key)` takes a `string`.
   - `notes[0] ?? ''` handles indexed access.
   - The e2e spec already imports `type Page` and runs `mode: 'serial'`, so the Admin-log test can rely on the earlier project-row test.
7. Test expectations versus code
   - m11's adjusted `why` and m12's exact refusal string match `learned_refusal`.
   - In m12, `changed` (in `SCHEMA` order) is `[LM_PROJECT_LEARNED, LM_PROJECT_TRAINING]` (`:1507-1508`).
   - In the banner test, `SWITCH_ON_HINT` comes after the layer line and before the warnings, and `odd.lines[2]` is still the layer line.
   - `rowNotes` for the layer row is `[reason, recall note]`.
   - `ax-admin` expects 422 `forbidden`, which is what `From<McpError>` produces.

## Verdict

**PASS.** C01 closes R10 F01, F02, SV-F01, SV-F02, SV-F04 and SV-F05, and fixes the settings_tool test gating, each with tests. C02 implements OD-36 exactly:
- the three switches are writable only from the CLI;
- they are read-only with the reason for remote and local MCP;
- a remote set gets the same 403 message over MCP and REST (`prohibited` over REST), leaves a `settings.denied` row and writes nothing;
- the project rows stay writable remotely;
- agent runs are refused.

The PARITY golden matches `ENABLE_DISABLE_REASON`. These rounds add two P5 wording findings (N01, N02, VERIFIED) and one P5 scope note (N03, SUSPECTED). F04, F05, F06, SV-F03 and SV-F06..F08 stay open as before, and SV-F08 still holds: nothing has been compiled, so the boundary build has to confirm the compile-risk list and the goldens.
