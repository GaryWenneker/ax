# P12 plan: complete MCP, CLI and REST integration (core parity; Learned Memory model operations deferred)

Status: owner questions answered (OD-30): 1 serve the learned-memory actions over the generic REST route; 2 build P12.E now, opt-in and off by default; 3 use the configured project id, with the mapping in P14; 4 discovery only.

Spec: rev 1.1, P12.A–H; §0.1 (discoverability and mappings); §3 (one authoritative definition, the parity list, distinct states, fallback); §6.4 (proposed CLI). Owner decision OD-26: the feasibility gate is `not_measured`, so P09–P11 and the Learned Memory parts of P12 that depend on them are deferred. P12 completes the core parity that can be built without them. It marks learned-specific operations as deferred or unsupported (the last P12 acceptance criterion).

ADRs:
- 001: registry
- 002: error taxonomy
- 003: REST as a thin versioned layer over the MCP dispatch, OpenAPI from the registry
- 004: learned memory is advisory
- 007: machine decides, project restricts
- 008: portable project identity
- 010: audience and managed blocks

Threats:
- T7: a denied operation retried over another transport
- T8: ax-web REST (old ax, not extended)
- T12: offline upload
- T14: credentials in REST instructions
- T15: chat-state writes on the context tier
- T16: learned output reaching guard or policy

Auditors: integration, security, regression, and an independent specification validator (L5 under OD-03).

Input: `1f3c4012` (P08 VERIFIED under OD-26) plus P08-C04. Date 2026-12-07.

## Scope under OD-26

| Step | In this phase | Deferred |
|---|---|---|
| P12.A registry | Per-action metadata for multi-action parity tools; completed native CLI mappings; a parity-operation table for the 15 §3 operations; a new `ax_capabilities` discovery capability; a derived REST route for every remotely served tool; a deferred-operations table; per-capability error codes | Model registry, query and benchmark operations, recorded as deferred only |
| P12.B CLI | `ax capabilities [--json]`, `ax instructions --parity`, native-mapping fixes, documented CLI-only flags | `ax learned-memory models list/activate/rollback` (P09), `query` (P10), `benchmark` (P15), `enable/disable` (P13.A), `doctor` |
| P12.C MCP | `ax_capabilities`; `ax_learned_memory` `train` with `dryRun`; the non-admin remote listing (P06 carry); deferred action names answer `unsupported`; feature gating reported | Learned query and model actions |
| P12.D REST | Generic `/v1/projects/{project}/tools/{tool}` over the remote MCP pipeline, `/v1/projects/{project}/capabilities` and `/v1/openapi.json` generated from the registry; the intelligence route stays as it is | Nothing model-specific |
| P12.E hybrid routing | Owner question 2 | Learned routing, claim verification, router classification (P10) |
| P12.F continuity | Session and chat ids and `Idempotency-Key` → `operationId` on REST; `timeout_uncertain` reconciliation; the resolver knows the new REST route; the resolved transport order is shown in discovery | Learned artifact sync and offline learned state (P14.D/F); the full ADR-008 mapping (owner question 3) |
| P12.G seeding | Regenerated from the contracts for all three transports; the Learned Memory section is generated from the action table; the remote note is generated | Model-lifecycle instructions |
| P12.H validation | Generated parity matrix and golden; MCP-prohibited, REST-only, CLI-unavailable and failure scenarios; generated examples checked against clap, the router and the dispatch; `tools/ax_agent_e2e.py` at the boundary | Learned query and model rows (shown `deferred`) |

## Facts this plan rests on

- **Registry.** `crates/ax-capability/src/lib.rs` `CAPABILITIES` (:280–680) has 96 entries: 34 `NotRemote`, 13 `RemoteOnly`, 26 with a native CLI mapping. There is no schema reference, per-operation error list or per-action data. P02-C01 F06 (`plans/P02-C01-decisions.md:8`) scheduled these for P12.
- **Parity rule.** `REST_PARITY_REQUIRED` covers only `ax_intelligence` and `ax_learned_memory` (lib.rs:275). `LEARNED_MEMORY_REST_EXCEPTION` (lib.rs:269) defers a dedicated route to P12.
- **Missing native mappings.** `native: None` is set although a clap command exists, for:
  - the graph tools `ax_node`, `ax_callers`, `ax_callees`, `ax_impact`, `ax_context`, `ax_search`;
  - `ax_memory_manage`, `ax_cache_status`, `ax_cost`;
  - the policy tools `ax_rules`, `ax_skill`, `ax_agents`, `ax_guard`, `ax_policy_capture`, `ax_policy_index`;
  - the `ax_spec_*` and `ax_neural_*` tools.
  Every local tool is still reachable through `ax tool <id>`.
- **REST today.**
  - `POST|DELETE /projects/{project}/mcp` (remote/server.rs:333–355).
  - With intelligence, `/v1/projects/{project}/intelligence/{action}` and `/v1/openapi/intelligence.json` (:357–520). These call `ax_intelligence` directly and use their own compatibility table (`remote/intelligence_rest.rs:41–72`).
  - The body limit is 128 KiB.
- **`post_request`** (server.rs:2041–2789) has authorisation, client scope, tier, project lock, timeouts and the offline submitter interleaved with the JSON-RPC replies.
- **Learned-memory listing gap.** `rewrite_tool_list` (server.rs:3119) filters with a null action, which `ax_learned_memory` treats as admin (tools.rs:6207). A non-admin caller with read grants never sees the tool.
- **Remote note.** `remote_instructions` (server.rs:2838–2840) says index and sync are unavailable remotely, but the registry serves `ax_sync` and `ax_index` to admins.
- **Learned memory surfaces.**
  - `ax_learned_memory` has 15 actions; `ax learned-memory` covers the same set.
  - MCP `train` lacks `dryRun`.
  - `--allow-unsupported-hardware` is CLI-only by design.
  - REST is only reachable through the MCP route.
  - None of the §6.4 commands `enable`, `disable`, `models *`, `query`, `benchmark` or `doctor` exist.
- **Provider layer.** `crates/ax-memory/src/provider/` has no production caller; `plans/P02-plan.md:32` said wiring into answers is P10. `ResolvedProject` is built in tests only.
- **Continuity.**
  - `operationId` exists on `ax_remember`, `ax_spec_plan`, `ax_spec_revise` and `ax_spec_amend`.
  - Remote calls normalise five chat-id aliases.
  - `ax-offline::resolve` (resolve.rs:282–286) knows only dedicated REST mappings, and production code does not call it (OD-15).
- **Payload ceilings.** `tools/list` has a default ceiling of 24,500 characters (OD-17).
- **Existing parity tests.** `ax-mcp/tests/instructions_transports.rs` and `ax-cli/tests/{cli_parity_gaps,cli_parity_turn,memory_parity,transport_ids,error_exit_codes}.rs`. There is no generated per-operation matrix.

## Decisions (within the spec and OD-26)

1. **Registry extensions in `ax-capability`, pure data.**
   - `Capability.actions: &[ActionSpec]` holds, per action: name, writes, remote grant, idempotent, CLI path, MCP presence, and a transport-specific exception.
   - `Capability.errors` lists codes beyond the common set.
   - `native` is filled for every clap command with the same purpose, verified by the clap checker.
   - Schema references join `tool_schemas` to registry ids, both directions tested.
2. **The parity set is data.**
   - `PARITY_OPERATIONS` maps the 15 §3 operations × 3 transports to a mapping or an `Exception { reason }`, and replaces `REST_PARITY_REQUIRED`.
   - Explicit turn begin and finish is an exception on MCP and REST: turns open at preflight and are read through `ax_sessions get`.
3. **Deferred operations are records, not tools.** `DEFERRED_OPERATIONS` lists:
   - models list/activate/rollback (P09);
   - query (P10);
   - benchmark (P15);
   - enable/disable (P13.A, ADR-007);
   - doctor (use status and hardware).
   Each entry carries its reason. These actions answer `unsupported` (CLI exit 3, HTTP 501) and name the deferral. No clap subcommand, schema value or route is added for them.
4. **REST is an adapter over the remote MCP pipeline (ADR-003).**
   - `POST /v1/projects/{project}/tools/{tool}` (and `GET` for read-only tools and actions) builds a stateless `tools/call` and runs `post_request` with the caller's own bearer. Tier, scope, lock, rate, timeout and submitter checks are therefore identical.
   - Replies map as follows:
     - success → 200 with `structuredContent` or `{text}`;
     - `isError` → `{error:{code,message}}` with `ErrorCode::http_status`;
     - transport refusals pass through.
   - Also added:
     - `GET /v1/projects/{project}/capabilities`;
     - `GET /v1/openapi.json`, generated from the registry and `tool_schemas`;
     - `rest_route(cap)`, derived from the registry.
   - The route is in every build, slim included. NotRemote tools answer 404 `unsupported`.
5. **Discovery (`ax_capabilities`).**
   - It is unlisted, so the `tools/list` size is unchanged; Context tier, scope `context:read`; native `ax capabilities`.
   - Per capability and action it reports:
     - the tier, scope, idempotency and errors;
     - the mappings and exceptions per transport;
     - the state: available, disabled, unsupported, deferred, unavailable(reason) or prohibited;
     - the resolved transport order.
   - Over remote it adds a `caller` block with the caller's grants.
6. **Parity fixes.**
   - MCP `train` gets `dryRun`.
   - `--allow-unsupported-hardware` stays CLI-only, as an `ActionSpec.exception`.
   - The remote listing shows `ax_learned_memory` to a caller who may read it; admin actions stay refused (T7).
   - New `ax instructions --parity [--json]`.
7. **Hybrid routing (P12.E), subject to owner question 2.**
   - Opt-in and default off: `ax_recall` and preflight retrieval run through the P02 executor over `hybrid → lexical`, with a timeout and breaker, and fall back to today's path on any error.
   - An optional additive `providers` field is added. With routing off, output is byte-identical (golden test).
   - `learned` is never routed, and no model starts (T16).
8. **Continuity (P12.F).**
   - REST uses the MCP argument names.
   - `Idempotency-Key` → `operationId` where the schema has one; a conflict is 400 `invalid`.
   - 504 `timeout_uncertain` is reconciled before any retry.
   - `ax_offline import` over REST goes through the T12 gate.
   - `resolve` uses `rest_route`.
9. **Seeding (P12.G).**
   - `reference/rest.rs` names the generic route, the capabilities endpoint, `openapi.json`, `Idempotency-Key` and the status tables.
   - The Learned Memory MCP and CLI sections are rendered from `ActionSpec` and `DEFERRED_OPERATIONS`, with the P08-C04 gating kept: learned memory on → base section; training enabled → training section.
   - `remote_instructions` is generated from the registry tiers.
   - Docs: `docs/REST.md`, `docs/INSTRUCTIONS.md`, `docs/LEARNED_MEMORY.md`.
   - Managed-block versions are bumped.

## Owner questions

1. Is a dedicated REST mapping of the existing P06–P08 `ax_learned_memory` actions a "Learned Memory part" deferred by OD-26?
   - Recommended: no. They involve no model, and the generic route covers them, so `LEARNED_MEMORY_REST_EXCEPTION` is retired.
2. P12.E: wire the non-learned provider executor into recall and preflight now (decision 7, opt-in, default off), or defer P12.E to P10 as `plans/P02-plan.md:32` said?
3. ADR-008: for P12, is the host's configured project id enough, with the verified replication-id ↔ checkout mapping left in P14.D/F?
4. OD-15: is "discovery reports the resolved transport order; agents switch" enough, or must ax's own CLI fall back automatically?

(P08-SV-F05 was settled by the owner and implemented in P08-C04: training text appears only when training is enabled.)

## Rounds

| Round | Steps | Owner files | Content |
|---|---|---|---|
| P12-R01 | A | `crates/ax-capability/src/lib.rs`, new `crates/ax-capability/src/{actions,parity,deferred}.rs` | Decisions 1–3, the `ax_capabilities` entry, `rest_route`, unit tests. Merged first; it fixes the API that R02–R05 read |
| P12-R02 | D, F (REST) | new `crates/ax-mcp/src/remote/tools_rest.rs`; `remote/mod.rs`; `remote/server.rs` (router, adapter, `caller` block, learned listing, `remote_instructions` call site) | Decisions 4, 5 (remote), 6 (listing), 8 (`Idempotency-Key`, statuses) |
| P12-R03 | B, C | new `crates/ax-mcp/src/capabilities.rs`; `tools.rs` (the `ax_capabilities` arm, `train` dryRun, deferred `unsupported`, `error_code_for`); `tool_schemas.rs`; `tool_filter.rs`; new `crates/ax-cli/src/commands/capabilities_cmd.rs`; `instructions_cmd.rs` (`--parity`); `main.rs` (clap entries only) | Decisions 3, 5, 6 |
| P12-R04 | E, F (core) | new `crates/ax-memory/src/provider/route.rs`; `provider/mod.rs`; `tools.rs` (the recall and preflight call sites only); `crates/ax-offline/src/resolve.rs` | Decisions 7 and 8, as decided after owner questions 2 and 3 |
| P12-R05 | G | `crates/ax-policy/src/instructions/{reference/{mod,mcp,cli,rest}.rs,sections.rs,workflow.rs,bootstrap.rs}`; new `instructions/remote_note.rs`; `docs/{REST,INSTRUCTIONS,LEARNED_MEMORY}.md` | Decision 9 |
| P12-R06 | H | new `crates/ax-mcp/tests/{rest_tools,parity_matrix}.rs`; extend `instructions_transports.rs`, `remote_admin.rs`, `learned_memory_training_tool.rs`; new `crates/ax-cli/tests/{capabilities_cli,parity_cli}.rs`; `docs/PARITY.md` (generated golden) | Matrix, equivalence, refusal-equivalence (T7), REST-only and MCP-prohibited, idempotency replay, session continuity, deferred actions, learned listing, OpenAPI per feature set, routing golden and fallback, seeded examples, `tools/list` ceiling |
| P12-R07 | audit | — | Integration, security, regression and specification audit (L5 under OD-03) |
| boundary | — | — | fmt; clippy with and without intelligence on ax-capability, ax-offline, ax-memory, ax-policy, ax-knowledge, ax-training, ax-mcp and ax-cli; their tests; the slim and default checks; one `tools/ax_agent_e2e.py` run. Needs the owner's yes |

R02–R05 run in parallel after R01. Their files are disjoint, except that `tools.rs` is shared by R03 and R04 in separate functions. Nothing in `crates/ax-web`, `crates/ax-desktop-client` or `.github/workflows` is touched. No model is downloaded, trained or activated.

## Acceptance mapping

| P12 criterion | Plan |
|---|---|
| Equivalent supported operations across transports | Decisions 1, 2, 4, 6; R06 matrix and equivalence tests |
| Exceptions discoverable and justified | Decisions 2, 3, 5 |
| No fabricated commands | Decision 3; R06 clap, router and dispatch checks |
| MCP optional | Decision 4; R06 MCP-prohibited and REST-only scenarios |
| Same permission rules | Decisions 4 and 6; R06 refusal equivalence (T7) |
| Session continuity | Decision 8 |
| No model startup when disabled | Decisions 3 and 7 |
| Preflight compatible | Decision 7: byte-identical when off |
| Each new feature includes seeded instructions | Decision 9 |
| Feasibility failed: core parity complete, learned-specific operations deferred/unsupported | Scope table, decision 3, owner question 1 |
