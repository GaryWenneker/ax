# P01.C — MCP, CLI and REST capability and parity audit

| Field | Value |
|---|---|
| Spec | AX-SPEC-INTELLIGENCE-001 rev 1.0 |
| Phase / step / round | P01 / P01.C / P01-R01 |
| Role | Integration auditor (read-only on code) |
| Base SHA | a7a5a83ad1fc44992b040e45311fd3044090b6a3 |
| Date | 2026-12-06 |
| Mode | DEGRADED: ax MCP and `ax` CLI not available; evidence from Grep/Glob/Read only. Nothing was built or run. |

Target: SPEC.md section 3 (one authoritative capability definition per operation, with MCP/CLI/REST mappings generated from it; parity for preflight, working context, sessions, turns, memory, rules, skills, specifications, plans, graph, architecture, Learned Memory, discovery, health, sync).

## 1. Summary

- **MCP** is the richest surface: about 95 `ax_*` tools in one hand-written schema file (`crates/ax-mcp/src/tool_schemas.rs`) and one `match` dispatcher (`crates/ax-mcp/src/tools.rs:59` onward), plus about 12 remote-only admin tools defined in `crates/ax-mcp/src/remote/*.rs`. There are two transports: local stdio (with a shared daemon over Unix socket or loopback TCP) and remote Streamable HTTP at `/projects/{project}/mcp`. The dual-era protocol supports `2026-07-28` (modern, stateless) and `2025-11-25`, `2025-06-18` and `2025-03-26` (legacy).
- **CLI** (`crates/ax-cli/src/main.rs:64`) has dedicated subcommands for most areas. It also has a generic bridge, `ax tool <name> --args '<json>'` (`crates/ax-cli/src/commands/tool_cmd.rs:1-9`). That bridge runs the real MCP `tools/call` pipeline in-process, so every MCP tool is reachable from the CLI. This is the closest thing to parity that exists today.
- **REST** has no general agent-facing API. These HTTP surfaces exist, each with a different purpose and its own auth:
  - (a) The ax-web dashboard API under `/api/*`, unversioned. It covers graph, memory, specs, policy rules and skills, and health.
  - (b) Remote MCP control routes: `/health` and `/_ax/host/*`.
  - (c) The ax-admin local backend: `/api/connections`, `/api/remote/tools/{name}`, which is a proxy to remote MCP.
  - (d) The `ax server` replication API under `/v1/projects/{id}/...`. This is the only versioned API.

  None of them exposes preflight, working context, agent sessions, turns or sync as REST.
- **No shared capability registry exists.** Tool name lists are hand-maintained in at least six places: schemas, dispatch, `CORE_TOOLS`, the remote `CONTEXT_TOOLS`/`WRITE_TOOLS`/`ADMIN_TOOLS`, the remote `client_tool_permitted` scope map, and the ax-web `http_scope`. Seeded instructions are hand-authored templates. Parity tests cover only a few cases: CLI vs MCP preflight policy IDs, and tool-list coherence against policy text.
- **Learned Memory is absent.** No `learned_memory`/`LearnedMemory` symbol appears anywhere under `crates/`. The `ax_neural_*` tools (Neural Intelligence) are a separate feature.
- **Offline**: `crates/ax-offline` implements an MCP → CLI → spool chain with event IDs, receipts and dedup. REST is not a transport in that chain. `ax_remember` supports an `operationId` idempotency key that is shared with offline `event_id`.

## 2. MCP inventory

### 2.1 Registration and discovery

- Discovery: `ToolHandler::list_tools` at `crates/ax-mcp/src/tools.rs:26-47`. It always lists `ax_explore`, `ax_preflight` and `ax_policy_capture`. It lists `ax_rules`, `ax_skill` and `ax_guard` only when the project has policy (`:36-40`). It then adds `extra_tools()` and applies the `AX_MCP_TOOLS` filter (`:45`).
- Discovery filter: `crates/ax-mcp/src/tool_filter.rs:16` (`AX_MCP_TOOLS`). `CORE_TOOLS` is at `:28-68` and `GATED_BY_DESIGN` at `:119`. Unlisted tools stay **callable**; only discovery is filtered (`tool_filter.rs:10-11`, `tools.rs:43-44`).
- Dispatch: `ToolHandler::call_tool` at `tools.rs:59` onward. It is one `match name`, and every request is validated first by `request_context::validate` (`tools.rs:60`).
- Schemas: all hand-written `json!` literals in `crates/ax-mcp/src/tool_schemas.rs`, for example `ax_preflight` at `:27`, `ax_remember` at `:555` and `ax_spec_*` at `:772-902`.

### 2.2 Tool names (local engine; from `tool_schemas.rs` and `tools.rs` dispatch)

| Group | Tools (tool_schemas.rs line) |
|---|---|
| Turn contract / policy | ax_preflight :27, ax_rules :59, ax_policy_capture :73, ax_skill :95, ax_guard :106, ax_policy_manage :250, ax_policy_index :398, ax_seeding :274, ax_agents :296 |
| Graph | ax_explore :8, ax_node :173, ax_search :187, ax_callers :451, ax_callees :452, ax_impact :453, ax_cycles :455, ax_path :465, ax_api :477, ax_graph :502, ax_files :409, ax_context :410, ax_affected :528, ax_diagnostics :530 |
| Architecture | ax_insights :489, ax_report :519 |
| Working context / sessions | ax_session :436 (get/add/update/compact/clear/fork/handoff/end/resume; tools.rs dispatch of fork/handoff/end/resume), ax_sessions :326 (list/get/context/end/resume/doctor/repair), ax_durable :412 |
| Memory | ax_remember :555, ax_recall :637, ax_history :608, ax_memory_manage :304, ax_expand :573, ax_stash :596, ax_cache_status :586 |
| Specs / plans | ax_specs :348, ax_spec_create :772, ax_spec_plan :788, ax_spec_revise :802, ax_spec_amend :814, ax_spec_link :825, ax_spec_select :833, ax_spec_compare :844, ax_spec_tree :853, ax_spec_provenance :860, ax_spec_approve :868, ax_spec_flag :880, ax_spec_review :887, ax_spec_policy :892, ax_spec_compatibility :902 |
| Health / ops | ax_status :188, ax_index :362, ax_sync :372, ax_lsp :377, ax_ship :388, ax_logs :237, ax_settings :226, ax_budget :190, ax_offline :206 |
| Economics | ax_tool_economics :622, ax_optimization_advice :627, ax_cost :632 |
| Neural Intelligence | ax_neural_status :652 … ax_neural_rollback :767 (19 tools) |
| Remote / host-only | ax_access (`access_tool.rs:106`), ax_policy_share (`remote/policy_share.rs:23`), ax_sign_ins (`remote/sign_ins.rs:19`), ax_knowledge_export (`remote/knowledge_export.rs:62`), ax_server (`remote/server.rs:1222`), ax_vault_folders (`remote/vault_folders.rs:27`), ax_plugins (`remote/plugins.rs:23`), ax_policy_review (`remote/policy_review.rs:24`), ax_orchestration (`remote/orchestration.rs:59`), ax_api_keys (`remote/api_keys.rs:56`); ax_replication, ax_policy_pack and ax_login are named in `remote/server.rs:1745-1762` |

There is **no** `ax_turn` tool and no `ax_plan` tool. Turns are opened implicitly by preflight (`engine.turns().on_preflight` at `crates/ax-mcp/src/server.rs:503`) and marked on writes (`server.rs:573`). Turns can be read through `ax_sessions get` (`tools.rs:4207-4216`). Plans are reached through `ax_spec_plan` and `ax_specs`.

### 2.3 Transports

- **Local stdio**: JSON-RPC over stdio (`crates/ax-mcp/src/transport.rs:1`). There is a shared daemon over a named pipe or Unix socket with a loopback TCP fallback (`daemon.rs:1`). The TCP fallback binds `127.0.0.1:0` and requires a random token written to the daemon info file (`daemon.rs:131`, `:145-156`, `:605-608`). The project is fixed per server. `projectPath` must resolve to the same project, otherwise the call is refused (`request_context.rs:8-21`). Session/epoch/window IDs must be 1..128 safe characters (`request_context.rs:22-33`).
- **Remote Streamable HTTP**: the router is at `crates/ax-mcp/src/remote/server.rs:346-365`.
  - `POST`/`DELETE /projects/{project}/mcp` (`:356-359`), with a 128 KiB body limit (`:360`).
  - `GET /health` (`:352`).
  - `/.well-known/oauth-protected-resource` (`:353`).
  - `POST /_ax/host/status` and `/_ax/host/stop`, which need a local control bearer (`:354-355`, `:366-398`).
  - The optional built-in OAuth server: `/oauth/register|authorize|token|revoke|requests/{nonce}` and metadata (`remote/oauth.rs:405-418`).
  - Legacy sessions use the `Mcp-Session-Id` header (`:2743`, `:2759`). Modern requests must send a matching `MCP-Protocol-Version` header (`:2630-2631`).
  - Limits: 4 concurrent requests per principal (`:30`), 600 modern requests per minute (`:39`), a 120 s tool timeout and a 570 s admin timeout (`:114-117`).
- **Protocol versions**: the table is in `crates/ax-remote-client/src/mcp_versions.rs:28` (`2026-07-28` modern, then legacy). `LEGACY_VERSIONS = ["2025-11-25","2025-06-18","2025-03-26"]` (`:53`) and `LATEST_LEGACY` is `:56`. It is re-exported by `crates/ax-mcp/src/protocol.rs:12-14`. The unsupported-version error is -32022 (`protocol.rs:25`). Context: `specs/2026-12-04-mcp-dual-era/SPEC.md`.

## 3. CLI inventory

- Entry point: `enum Commands` at `crates/ax-cli/src/main.rs:64`. These are the parts relevant to parity:
  - Status (`:163`, `--json`), Index (`:134`), Sync (`:145`), Query (`:170`), Explore (`:181`)
  - Remember (`:187`; `--operation-id` at `:219-222`), Recall (`:227`), History (`:272`), Memory (`:300`), Node (`:306`)
  - The `spec-*` family (`:310-356`, all take a JSON `body`), Context (`:380`), Preflight (`:382-402`; `--json`, `--session`, `--known-context`, `--prompt-stdin`)
  - **Tool** (`:403`), Session (`:405`), Sessions (`:410`), Specs (`:415`, list/get/plan/save/import/approve per `:1590-1622`), Settings (`:420`), Durable (`:425`), Turn (`:430`, begin/event/checkpoint/finish per `commands/turn_cmd.rs`), Cache (`:435`), Doctor (`:440`)
  - Callers, Callees and Impact (`:459-465`), Cycles, Path and Api (`:467-481`), Insights (`:489`), Report (`:509`), Offline (`:693`), Mcp (`:753`, remote init/register/serve/key/login/status/logout/proxy per `:1235-1361`), Neural (`:764`), Server (`:831`, init/run/discover/enroll/sync/apply/status per `:945-1017`)
  - Policy (`:842`; `PolicyCommands` at `:2024-2208` includes index, match, rules, skills, agents, skill, guard, capture, sync, enable/disable, history, restore), Skills/Rules seeding items (`:115-122`), Skill catalog (`:847`).
- **Generic bridge**: `ax tool --list` returns MCP `tools/list` as JSON with `--json` (`commands/tool_cmd.rs:33-50`). `ax tool <name> --args|--args-stdin` sends a real `tools/call` through `ax_mcp::server::handle_request` and logs it with transport `cli`. The session comes from `--session`, then `AX_SESSION`, then the current CLI session (`tool_cmd.rs:1-9`, `:43-53`). `ax tool ax_preflight` also opens a CLI turn (`tool_cmd.rs:56-75`).
- **JSON output**: `--json` exists on about 91 subcommands or flags (`grep -c "json: bool" main.rs`), including status, query, explore, remember, recall, history, preflight and tool. Coverage is per-command and hand-coded.
- **Exit codes**: 0 on success. Any `Err` prints `err_line` and exits 1 (`main.rs:3650-3655`). Commands can set a deferred status (`commands/mod.rs:106-113`, `main.rs:3656-3659`): `ax mcp` uses 2 (`commands/mcp.rs:44`); offline and policy use 1 (`commands/offline.rs:286`, `commands/policy.rs:532`). `ax tool` maps an MCP `isError` reply to exit 1 (`tool_cmd.rs` around `:94-106`). No other exit-code scheme is documented, and there is no code that separates unauthorised, unavailable and invalid (see F203).
- **Executable discovery**: `crates/ax-installer/src/ax_command.rs:1-7` sets the order written into agent configs and hooks: `AX_BIN` (absolute) → first `ax` on PATH → the running binary (unless it is a build output) → well-known locations → `.cmd` shim → bare `ax`. Well-known locations (`:211-238`):
  - Unix: `~/.local/bin/ax`, `~/.cargo/bin/ax`, `/opt/homebrew/bin/ax`, `/usr/local/bin/ax`.
  - Windows: `$AX_SLIM_INSTALL_DIR/bin/ax.exe`, `%LOCALAPPDATA%/ax-slim/bin/ax.exe`, `~/.cargo/bin/ax.exe`.

  A related check is at `crates/ax-installer/src/cli_catalog.rs:329`, `:382`.

## 4. REST inventory

| Surface | Base / binding | Routes (evidence) | Versioning | Auth | Pagination |
|---|---|---|---|---|---|
| ax-web dashboard API | Same origin as `ax web`/desktop; host guard outermost (`ax-web/src/workspace_state.rs:226-229`) | Composition at `workspace_state.rs:147-229`. Graph router at `:491-516`: `/api/stats`, `/version`, `/nodes`, `/node/{id}`, `/graph[/recent|/as-of|/stream|/export]`, `/insights`, `/files`, `/search`, `/source`, `/unresolved*`. Memory at `memory.rs:15-30`: `GET/POST /api/memory`, `/recall`, `/review`, `/health`, `/{id}/…`. Specs at `specs.rs:13-34`: list, with-plan, plan-revision, approve, tree, provenance, … Policy at `policy.rs:69-112`: `/rules`, `/skills`, `/match`, `/capture`, `/reindex`, `/pack/*`, `/review/*`, `/settings`. Neural at `neural.rs:10`: `/status`. Ops at `mcp_ops.rs:21`: `/api/ops/mcp-health`, `/mcp-reload`. Also `/api/access`, `/api/web-auth`, `/api/workspace`, `/api/agent`, `/api/ship`, `/api/usage`, `/api/remote-mcp`, … | **None**: no `/v1`, and `/api/version` reports the build only | `web_auth::gate` (`web_auth.rs:1463-1510`). Login is opt-in, so APIs are unauthenticated until an Owner enables it (`:1493-1497`). `Bearer axc_…` client credentials bypass the browser session (`:1471-1480`) and are scoped by `share_auth::http_scope` (`share_auth.rs:386-411`) | Ad hoc, for example memory list `limit` (max 500) and `offset` (`memory.rs:181-195`) |
| Remote MCP control | Configured `public_url` (`remote/server.rs:396`) | `/health`, `/.well-known/oauth-protected-resource`, `/_ax/host/status`, `/_ax/host/stop`, `/oauth/*` | n/a | Control bearer (`server.rs:366-375`) / OAuth | n/a |
| ax-admin backend | Binds `127.0.0.1:{port}` only (`ax-admin/src/server.rs:162-173`) | `/api/connections*`, `/api/login*`, `/api/discover*`, `/api/remote/info`, **`POST /api/remote/tools/{name}`**, which proxies to remote MCP `tools/call` (`server.rs:287-320`, `:1155-1200`) | None | Local guard middleware (`server.rs:318`; details UNVERIFIED) plus the remote MCP token held server-side | n/a |
| `ax server` replication | `crates/ax-cli/src/server_http.rs` | `/health`, `/v1/enrollment`, `/v1/projects/{id}/snapshot`, `/v1/projects/{id}/exchange`, `/v1/projects/{id}/chunks/{hash}`, `/managed/status`, `/managed/stop` | **`/v1`** | Bearer (`server_http.rs:56`), `authorize_control` (`:66`), `authorize_project` (`:176`) | Chunked by hash |

None of these provides REST for preflight, working context, agent sessions or turns, sync/index, or rules/skills *delivery* (as opposed to policy file management). `/api/web-auth/sessions` (`web_auth.rs:1581`) holds browser login sessions, not agent sessions.

## 5. Auth model

- **Local stdio MCP and CLI**: no authentication. Trust comes from OS user and process boundaries plus the daemon TCP token (`daemon.rs:605-608`). The project boundary is enforced by `request_context::validate`.
- **Remote MCP**: OAuth/API-key scopes `ax:context`, `ax:write` and `ax:admin` (`remote/auth.rs:25-27`). `Principal::permits`, `can_write` and `can_admin` require both a scope and a per-project grant: the OAuth subject must be in the project's `subjects`, `write_subjects` or `admin_subjects`, or the API key's `projects`, `write` or `admin` must allow it (`auth.rs:29-63`). API keys are compared by SHA-256 in constant time. JWTs must be RS256 with a `kid` and pass iss/aud/exp/nbf/sub checks, with no `jku`/`x5u` (`auth.rs:154-229`). Tool tiers:
  - `CONTEXT_TOOLS` (`remote/server.rs:41-70`)
  - `WRITE_TOOLS = [ax_remember]` (`:71`)
  - `ADMIN_TOOLS` (`:83-101`)
  - `ADMIN_MUTATING_TOOLS` (`:105-113`)
- **Second remote layer**: client principals with fine-grained scopes such as `preflight:read`, `memory:read`, `memory:write` and `share:write`, checked by `client_tool_permitted` (`remote/server.rs:1730-1770`). The same scope vocabulary is reused by ax-web `axc_` credentials (`ax-web/src/share_auth.rs:134`, `:386-411`).
- **Chat ID normalisation (remote)**: `session`, `sessionId`, `conversation`, `conversationId` and `chatId` are accepted, but at most one may be sent, and it is rewritten to `session` (`remote/server.rs:74-80`).

## 6. Shared-definition status

- **No single capability definition exists.** Each operation is re-declared by hand in:
  1. the MCP schema in `tool_schemas.rs`
  2. the dispatch arm in `tools.rs`
  3. local discovery tiering (`tool_filter.rs:28-68`, `:119`)
  4. remote tiering (`remote/server.rs:41-113`)
  5. the remote client-scope map (`remote/server.rs:1730+`)
  6. the ax-web REST handler and `http_scope`
  7. a clap subcommand in `ax-cli/src/main.rs`
  8. seeded instruction text in `crates/ax-policy/templates/**` and `crates/ax-policy/src/ide_seed.rs`, for example `templates/ide/claude/ax.md` and `templates/skills/startup/SKILL.md`
- **Partial mitigations**:
  - `ax tool` reuses the MCP pipeline, so CLI parity is automatic for any tool. Discovery is via `ax tool --list`.
  - Many CLI commands state "same engine as ax_X MCP" (`main.rs:381`, `:404`, `:409`, `:414`, `:419`, `:424`), which suggests shared engines in `ax_usage` and friends.
  - The coherence test in `tool_filter.rs` (tests from `:203`) checks that every tool named in policy text is classified.
- **Parity tests found**:
  - `crates/ax-cli/tests/cli_parity_gaps.rs:197-199` `cli_and_mcp_preflight_share_matched_policy_ids`
  - the same file has session isolation and turn crash recovery (`:95`, `:157`)
  - instruction-sync parity check `crates/ax-policy/src/seed.rs:872`
  - `ax-mcp/tests/one_registry.rs` covers the agent registry across orchestration and policy interfaces, not the capability registry

  No MCP ↔ REST or CLI ↔ REST parity test was found.

## 7. Parity matrix

Legend: ✔ exists (cited); ◐ partial; ✘ none found; "tool" means reachable via the generic `ax tool <name>`.

| Operation | MCP tool | CLI command | REST endpoint | Notes / gap |
|---|---|---|---|---|
| Preflight | ✔ `ax_preflight` (schemas :27) | ✔ `ax preflight --json` (main.rs:382) and tool | ✘ | `POST /api/policy/match` (policy.rs:98) matches policy only, it is not preflight. Remote MCP is a context tier. |
| Working context | ✔ `ax_session` (:436) | ✔ `ax session start/get/add/update/compact/fork/handoff/resume/end` (session_cmd.rs:178-262) | ✘ | |
| Sessions (registry) | ✔ `ax_sessions` (:326), admin-only remotely (server.rs:96) | ✔ `ax sessions` (main.rs:410) | ✘ | Web-auth sessions are a different concept |
| Turns | ◐ implicit via preflight (server.rs:503); read via `ax_sessions get` | ✔ `ax turn begin/event/checkpoint/finish` (main.rs:430) | ✘ | **No explicit MCP turn begin/finish**; turn IDs not returned as a first-class MCP result (F205) |
| Store memory | ✔ `ax_remember` (+`operationId`, :568) | ✔ `ax remember --operation-id` (main.rs:187, :219) | ◐ `POST /api/memory` (memory.rs:18) | REST idempotency not verified (UNVERIFIED) |
| Recall memory | ✔ `ax_recall` (:637), `ax_history` (:608) | ✔ `ax recall`, `ax history` (:227, :272) | ◐ `GET /api/memory/recall` (memory.rs:19) | REST semantics vs MCP recall not compared (UNVERIFIED) |
| Rules | ✔ `ax_rules` (:59; gated when no policy) | ✔ `ax policy rules`, `ax rules` (seeding) (main.rs:2074, :120) | ◐ `/api/policy/rules` CRUD (policy.rs:72-79) | REST is management, not turn delivery |
| Skills | ✔ `ax_skill` (:95) | ✔ `ax policy skill/skills`, `ax skills`, `ax skill` catalog (main.rs:2080-2092, :115, :847) | ◐ `/api/policy/skills` (policy.rs:84-91) | Three CLI nouns for skills |
| Specifications | ✔ `ax_specs`, `ax_spec_*` (:348, :772-902) | ✔ `ax specs`, `ax spec-*` (main.rs:310-356, :415) | ✔ `/api/specs/*` (specs.rs:13-34) | Best covered across all three; route names differ from tool names |
| Plans | ✔ `ax_spec_plan/select/compare/tree/provenance` | ✔ `ax spec-plan`, `ax specs plan` (main.rs:313, :1601) | ✔ `/api/specs/with-plan`, `/plan-revision`, `/plan-selection`, … | No dedicated plan-step lifecycle operation anywhere (offline has `PlanStep*` events only) |
| Graph | ✔ explore/search/node/callers/callees/impact/path/cycles/api/graph/context/affected | ✔ explore/query/node/callers/callees/impact/path/cycles/api/context/affected | ◐ `/api/nodes`, `/api/node/{id}`, `/api/graph`, `/api/search`, `/api/source` (workspace_state.rs:494-511) | No REST for callers/impact/path/explore |
| Architecture | ✔ `ax_insights`, `ax_report` | ✔ `ax insights`, `ax report` (main.rs:489, :509) | ◐ `/api/insights` | No REST report |
| Learned Memory | ✘ | ✘ | ✘ | **Confirmed absent**: no `learned_memory`/`LearnedMemory` symbol in `crates/`. `ax_neural_*` tools are separate. |
| Discovery | ✔ `tools/list` filtered by `AX_MCP_TOOLS` | ✔ `ax tool --list --json`; clap `--help` | ✘ | No REST endpoint or version discovery. `/api/version` is build info. No capability metadata (permission, availability) on any transport. |
| Health / status | ✔ `ax_status` (:188), `ax_neural_status` | ✔ `ax status --json`, `ax doctor` (main.rs:163, :440) | ◐ remote `/health`; ax-web `/api/ops/mcp-health`, `/api/memory/health`, `/api/neural/status`, `/api/stats`; replication `/health` | Many health endpoints, none equivalent to `ax_status` |
| Sync | ✔ `ax_sync` (:372), admin-only remotely | ✔ `ax sync` (main.rs:145) | ✘ | Only policy reindex (`POST /api/policy/reindex`) and replication `/v1/.../exchange` |

## 8. Offline and idempotency

- `crates/ax-offline` defines an immutable JSON event protocol in `<project>/.ax/offline/pending/` (`ax-offline/src/lib.rs:1-10`; spec at `docs/specs/resilient-memory/SPEC.md`).
- Transport order is fixed to **MCP → CLI → Spool** (`ax-offline/src/transport.rs:11-36`). **REST is not a transport in the chain.** The order is not configurable per project or environment in this enum, though some config exists in `ax-offline/src/config.rs` (UNVERIFIED whether it reorders).
- Failure classes: Unavailable, MissingExecutable, UnsupportedOperation, IncompatibleVersion, Busy, **Ambiguous** ("may have committed"), PolicyDenied, Unauthorized, … (`transport.rs:40-60`). Refusals stop the chain, and ambiguous writes are not retried under a new identity (`transport.rs:5-8`). This matches the SPEC section 3 rule "never circumvent a denied operation by switching transport".
- Event types include Memory*, Decision, Lesson, Session*, Turn*, Spec*, Plan*/PlanStep*, Context* and TestResult (`ax-offline/src/model.rs:155-180`).
- Import dedup works through `Importer::applied(event_id)` and `AppliedRecord`. `ONLINE_CONTENT_HASH` marks a record already written online (`engine.rs:29`, `:83`). The spool refuses the same `event_id` with different content (`spool.rs:111-112`).
- The MCP surface is `ax_offline` (status/list/inspect/validate/conflicts/doctor/clients/settings/sync/import/retry/resolve/prune/configure; `tool_schemas.rs:206-222`) and the CLI surface is `ax offline` (main.rs:693). "Applying a destructive event is CLI-only" (`tool_schemas.rs:207`), which is a documented exception.
- Idempotency online: only `ax_remember` takes `operationId`/`operation_id`, which is also the memory ID and the offline `event_id` (`tool_schemas.rs:568`; `tools.rs:2344-2345`). The CLI equivalent is `--operation-id`. **No other write tool takes an idempotency key** (F206).
- Session and turn IDs across transports:
  - MCP: the `session` argument is advertised by `<ax_chat session=…>` in preflight output (`tools.rs:2024`). Remote normalises aliases (`remote/server.rs:74-80`).
  - CLI: `--session`, then `AX_SESSION` (`ax-usage/src/cli_session.rs:9`, `:200`), then the bound CLI session. `ax tool` injects it into arguments (`tool_cmd.rs:43-53`).
  - REST: no session parameter observed.
  - Turn IDs exist (`ax-usage/src/continuity.rs:145` `ax_turn_id`) but are only explicit on the CLI.

## 9. Findings

| ID | Path | Description | Severity | Confidence | Blocking? |
|---|---|---|---|---|---|
| P01-F201 | `crates/ax-mcp/src/tool_schemas.rs`, `tools.rs:59+`, `tool_filter.rs:28-119`, `remote/server.rs:41-113,1730+`, `ax-web/src/share_auth.rs:386`, `ax-cli/src/main.rs:64+` | No authoritative capability definition. Schema, dispatch, discovery tier, remote permission tier, client scope and CLI flags are maintained separately (6+ lists). Violates SPEC section 3 "one authoritative capability definition". | P1 | High | Yes for P02/P12 (the registry must be built) |
| P01-F202 | `crates/ax-web/src/workspace_state.rs:147-229`; `ax-admin/src/server.rs:287-320` | No agent-facing REST API. Preflight, working context, sessions, turns, sync and discovery have no REST mapping. Existing `/api/*` is an unversioned dashboard API. ax-admin's `/api/remote/tools/{name}` is a loopback-only MCP proxy. | P1 | High | Yes for P12.D |
| P01-F203 | `crates/ax-cli/src/main.rs:3650-3659`; `commands/mod.rs:106-113`; `commands/tool_cmd.rs:~94-106` | The CLI exit codes are only 0, 1 and 2 (ad hoc). Errors are not split into unsupported, disabled, unavailable, unauthenticated, unauthorised and prohibited, which SPEC section 3 requires. `ax tool` collapses every `isError` to 1. | P2 | High | No (P04/P12) |
| P01-F204 | `crates/ax-web/src/web_auth.rs:1493-1497` | ax-web REST is unauthenticated until an Owner enables login (opt-in). Combined with the host guard this is local-first by design, but it does not meet "administrative access remains permission-controlled on every transport" when exposed. | P2 | Medium (exposure depends on bind/host config, UNVERIFIED) | No; input to the P01 security auditor |
| P01-F205 | `crates/ax-mcp/src/server.rs:503,573`; `ax-cli/src/main.rs:430` | Turn lifecycle asymmetry. The CLI has explicit `ax turn begin/event/checkpoint/finish`. MCP has only an implicit turn per preflight and read-only turn listing via `ax_sessions`. REST has nothing. | P2 | High | No |
| P01-F206 | `crates/ax-mcp/src/tool_schemas.rs:568`; `tools.rs:2344` | The idempotency key (`operationId`) exists only for `ax_remember`. Other writes (spec/plan saves, session updates, policy capture, budget/settings) have no stable operation ID, so a timed-out write cannot be reconciled as SPEC section 3 requires. | P2 | Medium (other tools not exhaustively read) | No |
| P01-F207 | `crates/ax-offline/src/transport.rs:11-36` | The fallback chain is a fixed MCP → CLI → Spool. REST is absent, and project/environment-configurable preference is not evident. | P3 | Medium | No |
| P01-F208 | `crates/ax-mcp/src/tool_filter.rs:10-11`; `tools.rs:43-44` | Discovery is not the same as authorisation locally: unlisted tools stay callable. Remote enforces tiers. Capability metadata (permission, availability, feature flag) is not exposed on `tools/list`, so agents cannot discover disabled or prohibited states. | P3 | High | No |
| P01-F209 | `crates/ax-policy/templates/**`, `src/ide_seed.rs`, `src/seed.rs:872` | Seeded MCP/CLI instructions are hand-authored text and are not generated from contracts. The only parity check is instruction-sync. Overlaps with P01.D. | P2 | High | No |
| P01-F210 | `crates/ax-cli/tests/cli_parity_gaps.rs:197`; `ax-mcp/src/tool_filter.rs:203+` | Parity tests cover only preflight policy IDs (CLI vs MCP) and tool-name coherence. There are no MCP ↔ REST tests and no per-operation parity suite. | P2 | High | No |
| P01-F211 | (absence) `crates/**` | Learned Memory has no implementation on any transport. This is expected at P01 and must be reported as unavailable rather than fabricated. | P4 | High | No |
| P01-F212 | `crates/ax-mcp/src/remote/server.rs:41-101` vs `tool_filter.rs:28-68` | Local and remote tool tiers diverge. `ax_sessions`, `ax_specs` and `ax_sync` are admin-only remotely but core or default locally. `ax_neural_*` (except status) and `ax_spec_*` are not in remote `CONTEXT_TOOLS` at all. Spec tools are likely unreachable remotely except through `ax_specs` (UNVERIFIED for the call path). | P3 | Medium | No |

## 10. Unverified items

- Whether remote MCP rejects `ax_spec_*`, `ax_memory_manage`, `ax_neural_*` and the other unlisted tools at call time, or only hides them. `client_tool_permitted` and the context/write/admin call path were only partly read (`remote/server.rs:652`, `:1639`, `:2945-2962`).
- The ax-admin `guard` middleware semantics (`ax-admin/src/server.rs:318`) were not read.
- ax-web bind address and default port, and whether `AllowedHosts::from_environment` restricts to loopback by default (`workspace_state.rs:226-229`).
- Whether `POST /api/memory` honours an idempotency or operation ID.
- Whether `/api/memory/recall` uses the same ranking engine as `ax_recall`.
- The `ax-offline/src/config.rs` options for transport ordering.
- The exact count of tools in `tools/list` under default settings (depends on `extra_tools()` and `AX_MCP_TOOLS`). Not executed.
- The JSON output shapes of `ax session` and `ax turn` (about 44 and 48 `json` references respectively) were not inspected in detail.
