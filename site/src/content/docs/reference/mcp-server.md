---
title: MCP Server
description: The tools ax exposes to AI agents over MCP.
---

For authenticated context access from ChatGPT or another IDE through your existing tunnel, see [Remote MCP and browser login](/guides/remote-mcp/). That guide covers browser OAuth, dynamic local ports, project grants and the stdio bridge. Remote transport uses the [Smart Output](/guides/smart-output/) contract.


ax runs as a [Model Context Protocol](https://modelcontextprotocol.io/) server. Agents configured by `ax install` launch it automatically — you don't start it by hand:

```bash
ax serve --mcp
```

**Protocol versions.** The server speaks MCP **2026-07-28** (stateless) and the legacy **2025-11-25**, **2025-06-18** and **2025-03-26** versions. 2025-06-18 and 2025-03-26 are removed after 2027-07-28.

- **Legacy clients** start with `initialize`, which never negotiates 2026-07-28, and keep working as before.
- **Stateless clients** send `io.modelcontextprotocol/protocolVersion` in each request's `params._meta` and skip the handshake. They can call `server/discover` to get the supported versions, capabilities and instructions. Their results carry `resultType`. `notifications/message` log lines go only to requests that name `io.modelcontextprotocol/logLevel`.
- **An unsupported stateless version** gets error `-32022`, with the supported versions in `error.data.supported`.

When a `.ax/` index exists, the agent gets the tools below. In a workspace with **no** index, the server announces itself inactive and lists **no** graph tools — the agent works normally with its built-in tools, and indexing stays your decision.

When `.agents/` is indexed, policy tools are listed automatically. See [Policy Engine](/guides/policy-engine/).

## Default catalog: the graph read surface

![ax neural export --help](/screenshots/cli-help-neural-export.png)

By default the server lists the **turn contract**, the **whole graph read surface**, the memory tools and `ax_tool`, which reaches every tool that is not listed:

| Group | Tools |
|---|---|
| Turn contract | `ax_preflight`, `ax_policy_capture`, and (when policy exists) `ax_rules` / `ax_skill` / `ax_guard` |
| Graph reads | `ax_explore`, `ax_search`, `ax_node`, `ax_callers`, `ax_callees`, `ax_impact`, `ax_path`, `ax_cycles`, `ax_api`, `ax_context`, `ax_affected`, `ax_insights`, `ax_report`, `ax_status`, `ax_sync`, `ax_expand`, `ax_stash` |
| Memory and this chat | `ax_session`, `ax_durable`, `ax_remember`, `ax_recall`, `ax_history`, `ax_project_memory`, `ax_artifact` |
| Every other tool | `ax_tool`: any tool that is not listed, by name (see [`ax_tool`](#any-tool-by-name-ax_tool)) |

The tools below are not in `tools/list`. Each runs by its own name, and through `ax_tool` for a client that only calls listed tools. `AX_MCP_TOOLS` lists them (see [Opt-in tools](#opt-in-tools)):

| Group | Tools |
|---|---|
| Specifications | `ax_spec_create`, `ax_spec_plan`, `ax_spec_revise`, `ax_spec_amend`, `ax_spec_link`, `ax_spec_select`, `ax_spec_compare`, `ax_spec_tree`, `ax_spec_provenance`, `ax_spec_approve`, `ax_spec_flag`, `ax_spec_review`, `ax_spec_policy`, `ax_spec_compatibility` |
| Model use and advice | `ax_cache_status` (context-cache and file-token-cache counts, no bodies), `ax_tool_economics` and `ax_cost` (`usage`: this month's model calls, tokens and cost per model from the agent sessions recorded on this machine; `import`: the transcript folders that use was read from; `savings`: what graph answers saved this project this month; `report`: one session of the Pi adapter; `action: "limits"`: plan limits according to Claude, recorded by `ax statusline`), `ax_optimization_advice` (stored read-guard and runtime advice plus call-log advice). All figures are estimates |
| Neural (required) | `ax_neural_status`, `ax_neural_search`, `ax_neural_rank`, `ax_neural_predict`, `ax_neural_explain`, `ax_neural_model_list`, `ax_neural_model_status`, `ax_neural_benchmark`. CLI twins are `ax neural …`. Memory embeddings stay `hash-v1`. `ax_neural_search` ranks stored vectors only with a semantic embedding backend; the built-in `cpu-blake3` backend is a text hash, so search answers with the `hash-v1` fallback and a `reason`. Context ranking, prediction, and graph suggestions run in process and do not call a language model. `neural.enabled: false` does not turn the layer off. Every preflight is ranked; `contextBudget.neural` lists the duplicates dropped and their tokens, and the budget counts it. With `neural.prediction.enabled`, preflight adds an optional `neural:predicted` block. |

`ax_explore` remains the one call that usually answers a whole question: give it a natural-language question or a bag of symbol and file names and it returns the **verbatim, line-numbered source** of the relevant symbols grouped by file, plus call paths and a blast-radius summary. Reach for the narrower tools when you already know exactly what you want.

The specification tools use the same camelCase JSON as `POST /api/specs/...`. `ax_spec_flag` reads or sets `hierarchy_v2`, which defaults off. `ax_spec_approve` is called as an agent and is refused. A person approves with `ax spec-approve` in an interactive terminal. `ax_spec_review` lists finished plans that are waiting for a parent spec. `ax_spec_policy` links a spec or plan to one policy revision and stores the hash, not the rule body. `ax_spec_compatibility` records that a plan selection was checked after its spec changed. The CLI equivalents are in [CLI](/reference/cli/#specifications-and-plans).

**Why the default is no longer minimal.** Earlier versions listed six tools and left the rest callable-but-unlisted. That created a contradiction: ax's own CRITICAL rules tell agents to call `ax_search` before `Grep` and `ax_sync` after edits, while `tools/list` said those tools did not exist. Agents that trusted the catalog fell back to filesystem sweeps — the behaviour the rules exist to prevent. The full audit is in `docs/audits/2026-08-19-preflight-graph-only/`.

The cost is a larger `tools/list` payload on every turn, which we accepted deliberately. A coherence test (`crates/ax-mcp/src/tool_filter.rs`) now fails the build if a rule names a tool that is neither advertised nor explicitly gated, so the catalog and the policy cannot drift apart again.

`ax_files` stays unlisted on purpose: graph queries supersede it. It remains callable.

`ax_files` with `action: "exclusions"` reports what the index scan leaves out, read-only. It returns `builtin` (folder names always skipped at any depth; every other name starting with a dot is skipped too), `dotDirsIndexed` (dot folders that are indexed anyway), `configured` (each `exclude` pattern with its `source`: `ax.json` key `exclude`, or `~/.ax/config.json` key `index.exclude`; both lists are combined), `gitignore` (`enabled` only inside a git repository, `gitRoot`, and `files`: the `.gitignore` and `.ignore` files in the project root and its parents up to the git root, `.git/info/exclude` and the default global git ignore file, each with `path`, `kind`, its patterns and `truncated` after 200 patterns), and a `note`. It returns no file contents beyond those patterns. `.gitignore` files in subfolders also apply but are not listed. Remotely it needs the admin grant, like the rest of `ax_files`.

`ax_files` with `action: "table"` returns every indexed file in one structured answer, for a page that shows the whole list. `dirs` and `languages` name each folder and language once; each entry of `rows` is `[dir, name, language, size, nodeCount, modifiedAt, indexedAt, contentHash]`, where `dir` and `language` are positions in those two lists and `contentHash` is the first 16 characters. `errors` holds the parser problems of a file under its row position. The text is a one-line count, so the answer is not moved to the context cache and a client reads it in one call. ax-admin's Files page uses it; a project of 11,000 files is about 1 MB instead of 3.5 MB read back in pages of 12,000 characters.

`ax_neural_feedback`, `ax_neural_graph`, `ax_neural_share`, `ax_neural_register`, `ax_neural_evaluate`, `ax_neural_promote`, and `ax_neural_rollback` stay callable and unlisted. They write feedback, suggestions, evaluations, or model rows. Feedback is refused while `neural.learning.feedback_collection` is off, and graph returns nothing while `neural.graph.enabled` is off. The share packet is never sent; it lists models only with `neural.distribution.enabled` and outcome counts only with `share_learning_data`. Registering does not promote. Promotion requires `explicit: true` and accepts only the installed ONNX model, which ax measures itself during the promote (see [`ax neural`](/reference/cli/#ax-neural)). The training export has no MCP tool; it is `ax neural export --out <file>`.

## Opt-in tools

![ax node --help](/screenshots/cli-help-node.png)

These mutate the index, spawn language servers, or run the quality gate, so they stay out of the default catalog. They remain fully functional via `tools/call` — the allowlist controls discovery, not access — and `ax_tool` runs each of them for a client that only calls listed tools.

List them with the `AX_MCP_TOOLS` environment variable: a comma-separated allowlist of short names (or full `ax_*` names), `all` for everything, or `lean` for the default list in a shorter form. `lean` combines with names. The setting is each client's own: set it in the `env` of that client's ax MCP server entry. One daemon serves every MCP client of a project, and each client gets the catalog its own entry asks for, whichever client started the daemon.

```bash
AX_MCP_TOOLS=ship,lsp
# or
AX_MCP_TOOLS=all
# or the default list in fewer characters
AX_MCP_TOOLS=lean
AX_MCP_TOOLS=lean,ship
```

`lean` lists the same tools as the default. Eight of them (`ax_preflight`, `ax_guard`, `ax_session`, `ax_durable`, `ax_remember`, `ax_recall`, `ax_history`, `ax_artifact`) get a shorter description and only the arguments of their ordinary use; each ends with `More arguments: ax_tool.` The tools take every argument as before, and `ax_tool` with `schema: true` or `ax tool <name> --schema` returns the full definition. The default list is 21,233 characters and the lean list 13,967, counted by `crates/ax-mcp/tests/catalog_payload_size.rs`. It is opt-in: whether agents make as many graph calls with it has not been measured on real sessions. A remote MCP server always lists the full definitions.

:::note[The rule and the list agree]
The `prefer-mcp-ops` rule tells agents to use `ax_index`, `ax_lsp`, `ax_ship`, and `ax_policy_index` instead of shelling out to the CLI. They stay out of `tools/list` (`GATED_BY_DESIGN` in `tool_filter.rs`), and an agent that only calls listed tools runs them through `ax_tool`, for example `ax_tool({ "name": "ax_index", "arguments": { "force": true } })`. The rule says so itself, and so does every other seeded text that names a tool outside the default list: the bootstrap file of each agent, the `AGENTS.md` block, the `policy-lives-in-ax` rule, and the `startup`, `subagents` and `capture` skills. A test in `tool_catalog.rs` reads every seeded template and fails when one names such a tool without naming `ax_tool`.
:::

Each read tool also has a CLI equivalent (`ax node` / `query` / `callers` / `callees` / `impact` / `files` / `status`) for scripts and non-MCP harnesses.

### Any tool by name (`ax_tool`)

![ax_tool lists the tools that are not in tools/list and returns the arguments of one](/screenshots/cli-tool-by-name.png)

`ax_tool` is in every catalog and takes three forms. Without `name` it lists the tools that `tools/list` leaves out, one line each. With `name` and `schema: true` it returns that tool's description and every argument, the text `ax tool <name> --schema` prints. With `name` and `arguments` it runs the tool. A short name works as in the CLI (`cost`, `neural-status`), and `session` or `projectPath` sent next to `name` reach the tool.

```json
ax_tool({})
ax_tool({ "name": "ax_cost", "schema": true })
ax_tool({ "name": "ax_cost", "arguments": { "action": "limits" } })
```

A tool run this way is that tool's own call: the same checks, the same reply, and its own name in the call log. `ax_tool` does not run itself and knows only tools ax has. A remote MCP server neither lists nor accepts it, because there a caller's rights are decided by the name of the tool it calls; call the tool by its own name.

## Operational tools (v4+)

![ax offline resolve --help](/screenshots/cli-help-offline-resolve.png)

Opt-in per the section above (e.g. `AX_MCP_TOOLS=all` or `lsp,ship`), and run through `ax_tool` without it. Mirror high-value CLI session ops — agents never need to shell out for these:

| Tool | Purpose |
|---|---|
| `ax_index` | Re-index; optional `force: true` re-extracts every file and then drops files that are gone, without emptying the graph first, so a failed run keeps the previous graph (default behaves like `ax_sync`) |
| `ax_lsp` | `action: "status"` lists language servers; `action: "enrich"` resolves Exact edges (`limit` optional) — same as `ax lsp status\|enrich` |
| `ax_ship` | Quality-gate pipeline: `mode: "evaluate"` (default) or `"ci"`. Returns the ship report JSON. For `ci`, MCP `isError` is set when the gate fails — **never** exits the MCP process |
| `ax_policy_index` | Re-index / import rules and skills from `.agents/` (`force` optional). `action: "shared"` lists the agents, skills and rules in the clients' folders with git author, format, read-only reason and conflicts (see [Shared by colleagues](/guides/shared-by-colleagues/)) |
| `ax_diagnostics` | Correlate editor/linter diagnostics with the graph |
| `ax_policy_manage` | Manage this project's own rules, skills and agents (see [Managing rules and skills](#managing-rules-and-skills-ax_policy_manage) and [Agents](#agents-ax_agents)) |
| `ax_seeding` | Which optional bundled skills and rules the project uses: list, plan, apply, export, import (see [Optional skills and rules](#optional-skills-and-rules-ax_seeding)) |
| `ax_agents` | The project's agent definitions: list them without bodies, or load one with its body (see [Agents](#agents-ax_agents)) |
| `ax_memory_manage` | Browse, edit, switch off and forget this project's memories (see [Managing memories](#managing-memories-ax_memory_manage)) |
| `ax_delivery` | What a finished turn delivered, as it was stored: `manifest` (base and final commit, final tree, every artifact with its sha256), `artifact` (the original bytes by `role` and `index`; `encoding: base64` for bytes that are not text) and `replay` (rebuild and verify the tree in `destination`). Name the session with `fromSession`. Remote MCP offers `manifest` and `artifact` with the admin grant; `replay` is local. CLI: [`ax delivery`](/reference/cli/#ax-delivery-manifestartifactreplay) |
| `ax_sessions` | The agents' sessions in this project: working context, memories and activity (see [Sessions](#sessions-ax_sessions)) |
| `ax_specs` | The project's specs and plans: list, read revisions, save a draft, approve (see [Specs](#specs-ax_specs)) |
| `ax_offline` | The offline event spool: `status` (counts, storage, snapshot age, the last import's metrics and the triggers in force), `list` (with `filter`: exact `projectId`, `agent`, `sessionId`, `turnId`, `specId`, `planId`, `stepId`, `eventType`, `receiptStatus`), `inspect`, `validate`, `conflicts`, `doctor`, `clients` (the last state each uploading client reported; one that never uploaded is not listed, so its state is unknown), `settings`, `sync`, `import` (events a client uploads, with an optional `client` report of its own counts, answered with their receipts), `retry`, `resolve` (`retry` or `dismiss`), `prune` and `configure` (`values`: offline keys to set in the project's `ax.json`, `null` removes one; nothing is written when one value is wrong). Same operations as `ax offline`; applying a destructive event stays CLI-only (`ax offline resolve ID --apply --yes`). Opt-in locally with `AX_MCP_TOOLS=offline`. Remotely, a credential with the write grant may call `status` and `import` (an OAuth client needs `memory:write`); every other action needs the admin grant |
| `ax_logs` | Read-only MCP call log of this project, newest first (a call made with `AX_NO_RECORD=1` in its environment is not in it, see [A run that records nothing](/guides/cli-only/#a-run-that-records-nothing); the response size is counted in characters, not bytes): time, tool, transport, outcome, duration, response size and the savings estimate (`savingsEligible`, `tokensSaved`, `counterfactualFiles`, `counterfactualTokens`, `counterfactualExactFiles`; `replicaOrigin` for a row copied from another machine) and `sessionId`, the session the call belongs to, when ax knows it. A page carries numbers only: no arguments or result bodies. `internal: true` marks a call an ax part made itself (any call from ax-admin, and the upkeep tools `ax_sync`, `ax_index`, `ax_offline`, `ax_policy_index`, `ax_lsp` and `ax_cache_status`): it is listed with 0 tokens sent and no savings, and counts in no token, cost or savings total. `callId` returns that one call as `call`, with `requestPreview` (the arguments, or the command line of a CLI call) and `responsePreview` (the start of the answer), each masked for secrets and cut to 4 KB; calls logged before ax kept them have no `requestPreview`. Every row also carries `prompt` (the user prompt the call carries: preflight `prompt`, answer `question`, turn begin; read from the kept request for older rows), `originCallId` and `originPrompt` (a follow-up: a `modelJob` preflight or an `ax_expand`, and the prompt of the call it continues), `followUps` (ids of later calls that continue this one), `noiseRatio` (0 to 1: the share of a preflight reply with no relation to the prompt) and `responseKeptChars` (characters of the answer the log kept; `responseChars` is what the agent got). A page also returns `noise` (`average` and `calls`: the average noise of the preflight calls under the same `tool` and `fromSession` filter) and `previewMaxBytes` (4096). `limit` (default 100, maximum 500), `before` (the previous page's `nextBefore`, or a call id that pins a list: only older calls), `offset` (skip that many calls; the page then also returns `offset` and `total`, the number of calls that match, so a client can draw one scrollbar over all of them and read any window), `outcome` (`all`, `failed` or `saving`, filtered by the server), `tool` (only that tool) and `fromSession` (only the calls of that session, an id from `ax_sessions`) are optional. `quality` returns preflight quality instead of a page (see [Preflight quality](/guides/remote-admin/#preflight-quality)): with `offset`/`limit` (and `before`, `since`, Unix ms, default 30 days) a window of scored `ax_preflight` calls with `total`, each with `relevance`, `noise`, `missingRatio`, `items`, `usedItems`, `noiseChars`, `duplicateChars`, `missing`, `missingTokens`, `tokens`, `durationMs`, `agent` and `partial`; with `trend` (`day` or `week`, `byAgent`) the averages per slice and `overall`; with `callId` one call with `injected` (each item used or unused, how and by which call, duplicate) and `missingFetches`; with `items: true` (and `since`, `until`, `agent`, `kind`) one entry per rule and skill over the period: `deliveredBody`, `deliveredPointer`, `scored`, `used`, `opened`, `missed`, `chars`, `useRate`, `lastSeen`, `agents` and `how`, so a caller needs one call instead of one per preflight. A hook's `ax turn begin --agent …` preflight is left out of every quality figure |
| `ax_settings` | Read or change the project settings an admin manages. `action: "get"` (default) returns every value with its schema (type, allowed values, default, group). `action: "set"` with `values` changes only the keys it names. One invalid value fails the whole call and nothing is written. Keys: `ui.verbose_mcp`, `context.budgetTokens`, `ui.timezone`, `reviews.commentLanguage`, `ship.target_branch`, `quality_gate.tests.runner`, `quality_gate.index_mode`, `remote.provider` and `remote.azure_devops.org`, `.project`, `.repo_id`, `.token_env`, `ship.web_port` and the read-only `ship.git_roots`, `policy.sync`, `policy.requireReview`, `policy.storage` (`files` or `database`) and `policy.agentsDir`, the chat style `history.actions` (`off`, `commands` or `edits`: whether ax keeps the commands and edits of a turn from the agent's transcript; off by default), `chat.emoji` (`moments`, `off` or `free`) and `chat.emojiMoments` (moment to one emoji; `null` resets it, see [Emoji in agent answers](/guides/emoji-moments/)), the Neural Intelligence switches (group `neural`, kept in the project's `ax.json` and read by the same code that enforces them): `neural.learning.feedback_collection`, `neural.prediction.enabled`, `neural.prediction.minimum_confidence` (0 to 1), `neural.graph.enabled` and `neural.semantic.enabled`, and the optional module Agent orchestration (group `modules`): the machine keys `orchestration.enabled`, `.autoStart`, `.maxConcurrency`, `.defaultRuntime`, `.defaultTimeoutSecs`, `.defaultMaxTurns`, `.defaultMaxCostUsd`, `.monthlyLimitUsd`, written to `~/.ax/config.json`, and the project restrictions `orchestration.project.enabled` and `.project.maxConcurrency`. Each schema row has a `scope` (`machine` or `project`), and the answer's `status.modules.orchestration` is the state that is enforced (`enabled`, `reason`, `maxConcurrency`, `notes`). A process started by an agent run (`AX_RUN_ID`) cannot change `orchestration.*`. Saving another `policy.agentsDir` moves the rules folder on the server: the name is one folder name (never `.ax` or `.git`), a folder that already exists is refused, and when the move fails no other value of that call is saved. The token setting holds the name of an environment variable, never the token. `ship.web_port` (1 to 65535) is refused while a program listens on the current port on that machine. Over remote MCP the answer also holds `status.remote`: the server's public address, the project and its address, how people sign in, and whether replication can run there; never a key, a key hash or a path. |
| `ax_access` | Remote MCP only. Manage who may use this Ax machine: members and roles, client applications and scopes, client tokens, and replication nodes (see [Access](#access-ax_access)) |
| `ax_api_keys` | Remote MCP only. The API keys of the server for the project of the connection: list, create, change grants, remove (see [API keys](#api-keys-ax_api_keys)) |
| `ax_replication` | Remote MCP only. Set this Ax up as a replication Primary or Replica for the project of the connection (see [Replication setup](#replication-setup-ax_replication)) |
| `ax_knowledge_export` | Remote MCP only. The Open Knowledge Format bundle of the project of the connection: status, export, validate (see [Knowledge export](#knowledge-export-ax_knowledge_export)) |
| `ax_vault_folders` | Remote MCP only. The vault folders of the project of the connection: list, add, sync, switch importing, remove (see [Vault folders](#vault-folders-ax_vault_folders)) |
| `ax_plugins` | Remote MCP only. The extractor plugins of the project of the connection: list them with what each runs, and trust or untrust one (see [Plugins](#plugins-ax_plugins)) |
| `ax_policy_review` | Remote MCP only. The rules and skills received from a replication Primary or a policy pack that wait for a decision: list, show, approve, reject (see [Policy review](#policy-review-ax_policy_review)) |
| `ax_global_policy` | Remote MCP only. The rules and skills of the global level, which apply to every project of the machine: changed by an owner or an appointed global policy manager (see [Global policy](#global-policy-ax_global_policy)) |
| `ax_policy_pack` | Remote MCP only. The policy pack of the project (export, import) and zip packages of rules and skills (create, preview, compare, restore) (see [Policy pack](#policy-pack-ax_policy_pack)) |
| `ax_policy_share` | Remote MCP only. Sharing policy through OneDrive or a git repository: settings, sync, and the Microsoft sign-in of the server (see [Policy sharing](#policy-sharing-ax_policy_share)) |
| `ax_login` | Remote MCP only. Who is signed in to the Command Center of that machine: sessions and passkeys, and ending them (see [Sign-ins](#sign-ins-of-the-command-center-ax_login)) |
| `ax_sign_ins` | Remote MCP only, on a server with the built-in sign-in. The browser sign-ins for the project of the connection: `id`, `clientName`, `scope`, `status`, `expires`, `revoked` and `redirectUri` per request, with `count`, `pending` and `signInUrl` (the address a client signs in at). `action: "approve"` or `"deny"` decides a waiting request by `id`; `"revoke"` ends an approved one; `"remove"` deletes a revoked, denied or expired one. For an API key or external subject with the admin grant; each decision writes an audit row |
| `ax_server` | Remote MCP only. The server process itself: whether it can be stopped from here, and stop it (see [Stop the server](#stop-the-server-ax_server)) |
| `ax_orchestration` | Remote MCP only, admin grant. Agents, schedules, workflows, runs, events, vendors and workers of the project of the connection, chosen with `action`. Read actions: `module` (whether the optional module is on, and its settings; opens no database), `overview` (each figure a named field; `running`, `queued` (pending, queued and retrying), `waitingForApproval` and `blocked` are SQL counts over every run, while `recentFailures`, `successRate` and the cost count the latest runs only, and `window` says how many and names those fields in `fields`; `blocked` counts runs whose last change says `blocked: …`; `health` is the health model `health` gives; `waitingForApproval` includes the workflow nodes in `workflowApprovals`; `readiness` holds the module, whether the service runs, and the runtimes found, checked at most once a minute), `health` (the one health model, also printed by `ax worker health --json`: `ready` and `blockers`, one sentence per part that does not hold; `module`; `service` from the service lease: `state` (`running`, `expired`, `none`, or `not read` with the module off), `owner`, `host`, `fencing`, `heartbeatAt`, `heartbeatAgeMs`, `slots` and `busy`; `components`: per component the lease holder reported (`scheduler`, `events`, `workflows`, `maintenance`, `workers`) `lastOkAt`, `ageMs`, `consecutiveFailures`, `restarts` and `lastError`; `runtimes`: `ready`, `checkedAt` and `found`, the runtime detection reused for a minute; `database`: `schemaVersion`, `expectedVersion`, `busyErrors` (SQLITE_BUSY errors this server process met since it started), `walBytes` (the size of the `-wal` file) and `incident` (the last integrity incident, without its path); `runs`: `queueDepth`, `pending`, `queued`, `retrying`, `active`, `waitingForApproval` and `blocked`, SQL counts over every run; `killSwitch`; `sources`, where each part comes from; with the module off only the module is read), `audit` (the audit trail, newest first, up to `limit`, redacted as stored), `agents` (with `knownCostUsd`, `runsWithUnknownCost` (runs with an attempt that ended without a known cost) and `cost`, from the budget ledger over every attempt, the figures `limits` gives in `agents`; `cost` is the known cost and the runs of unknown cost in words: `$1.50`, `unknown (2 runs)` or `$1.50 + 2 unknown`, never `$0.00` for an unknown cost), `agent`, `agentHistory`, `schedules` (each with `lastFire` `{at, outcome, reason, runId, notFiring}`, the last fire attempt since the schedule was last changed or resumed: `started`, `skipped`, `refused`, `missed`, `cooldown`, `rate_limited` or `expired` (a debounced fire that came due more than `maxAgeSecs` after its quiet period ended); `notFiring` is set for a `refused` one only, the sentence the admin shows with what to do, such as *Not firing: agent `helper` is disabled — enable it or pause this schedule*, and the answer's text adds it per schedule; and `description`: the trigger, overlap and missed policies, clock changes and the `startAt`/`endAt` window in words, with all of it as `text`; and `nextFire` `{at, overdue}`, the planned next fire read at now: the first time `scheduleNext` lists, so a stored `nextRunAt` more than 90 seconds late that the missed policy skips is not it, and `overdue: true` marks a passed time the scheduler still fires; `null` when no fire time is left (a `once` that fired, a cron or interval whose next time would fall after its `endAt`, also while that end is still ahead), when it cannot be worked out, and for event, startup and manual triggers; for a paused schedule the time it would fire if resumed now (a `once` whose time passed and that never fired is that time with `overdue: true`, as resuming fires it at once); the stored `nextRunAt` stays as it was; and `nextFireError`, why the next fire cannot be worked out (a stored zone or cron expression that no longer parses, saved before a check that refuses it now), or `null`: the list still loads, such a schedule is never finished, and the answer's text adds *<id>: next fire cannot be worked out: <error>*), `scheduleShow` (`id`: one schedule with its `lastFire`, `description`, `nextFire` and `nextFireError`; the text gives its state (*finished: no fire time left* for an enabled `once`, cron or interval schedule with `nextFire: null` and no `nextFireError`; *active; next fire cannot be worked out: <error>* when it cannot be planned), the planned next fire on the schedule's clock with the overdue note when it passed, the last fire on the schedule's clock with its zone, and for a refused one the `notFiring` sentence, as `ax schedule show` prints them), `scheduleNext` (`id`, `count` 1 to 100, default 10: `times` in milliseconds, and `entries` with `at`, `atUtc`, `local` (the time on the schedule's clock with its offset and zone) and `overdue`, and `overdue`, how many of them are; for an active schedule the times start from the stored next fire time, the one the scheduler fires and `scheduleUpcoming` lists, so an interval does not move with the time it is read; a stored time that passed without a fire (ax or the scheduler was not running, or the kill switch was on) and that the missed policy still fires comes first with `overdue: true` (a `once` schedule's time always, the last passed time with `runOnce`, up to `catchUpLimit` with `catchUp`, none with `skip` or `reschedule`; a time less than 90 seconds late is listed and fires whatever the policy), and the text says so: *N fire times; K overdue: passed without a fire, fired on the scheduler's next pass once it runs*; a paused schedule's first time is the one resuming it now would store (a `once` whose time passed and that never fired is that time, `overdue: true`, and the text says *N fire times; K overdue: passed without a fire; it fires when the schedule is resumed*; any other schedule counts from now) and the times after it follow, as `ax schedule next` does and as `nextFire` reads it), `scheduleUpcoming` (`from` and `to` in milliseconds, default now to 7 days later, at most 366 days, each from 0 to the year 9999; a `from` in the past starts at now, so no time before now is listed, not even a cron's clock time that already passed; `to` still ends the window; `ids` to narrow: the fire times of every enabled `cron`, `interval` and `once` schedule in the window, ordered by time, at most 500, without overdue times (a late interval or once lists the times `scheduleNext` gives after its overdue ones), with `capped` when more fall in it, and `unplanned: [{scheduleId, error}]` naming each enabled schedule whose fire times cannot be worked out (empty when there is none; the others are still listed, and the text adds *; <id>: its next fire time cannot be worked out: <error>* for each); each entry has `scheduleId`, `agent`, `workflow` (set instead of `agent`, which is then empty, when the schedule starts a workflow), `at`, `atUtc`, `local`, `timezone`, `offset`, `dstShift` (its offset differs from that schedule's previous entry) and `trigger`, `overlap` and `missed` in words), `schedulePreview` (`body`: a schedule that is not stored, or a draft of a stored one, with the checks of a save except the version check: the body, its target (the workflow exists and has no required input without a default, or the agent exists) and, for a stored id, the refusal to switch it between `agent` and `workflow`; nothing is stored; `{valid, times}` with up to 60 fire times in milliseconds; the checks are the ones `ax schedule preview` makes, whose `--json` also gives `entries` and `description`), `scheduleHistory` (`id`, `limit`: `{id, runs, workflowRuns, lastFire}`, the schedule's agent runs and the workflow runs it started, each newest first, up to `limit` and read by the schedule's id, so another schedule of the same workflow does not push them out, and its `lastFire`, the shape `ax schedule history --json` gives), `runs` (filtered by the server before `limit`, newest first: `id`: only that agent's; `state`: one run state; `trigger`: the trigger kind; `vendor`; `from` and `to`: the creation time in milliseconds, `to` excluded; `query`: text in the run's id, agent or reason, without wildcards; `event`: only the agent runs that event started (a workflow run it started is named in `event`'s row); `correlation`: only that correlation id; `cursor`: the `nextCursor` of the page before, passed as it came; `offset`: skip that many runs instead, and also answer `total`, the number of runs that match, for one scrollbar over all of them; answers `runs` and `nextCursor`, `null` on the last page), `run` (the run with `events`, `blockingReason` (why it is blocked or waits, else `null`), `snapshot` (`{hash, manifestId}` or `null`) and `logs`; `afterSeq`: only the log lines after that sequence number; `limit`: at most that many lines, with `logsMore: true` when more follow), `runReplay` (`id`, `mode` `original` (default) or `latest`, optional `vendor`: starts a replay of a finished run with its sealed context, without push or deployment permission; needs the right to start runs and is audited as `run.replay`; the context is reproduced, the output may differ), `runSnapshot` (the sealed context manifest of a run, with its id and hash, as `ax run snapshot` prints it), `workflows`, `workflowShow` (`id`: the stored workflow with its `version`, `unknownKeys` (keys of the stored body ax does not know, left out of `workflow`) and `problems` (what `workflowValidate` finds in it now, such as an agent disabled since), as `ax workflow show --json`), `workflowHistory` (`id`: its `revisions`, oldest first, each `{version, workflow, actor, createdAt}`), `workflowValidate` (`body`: `{valid, order, problems}`; every problem at once, each `{node?, edge? {from, to}, field, message}`: references, required settings (an agent node's `prompt` is not empty) and bounds, connectivity, cycles, mappings and guards, unknown keys with their path, and for each agent node whether its agent exists, is enabled and not a template, its runtime is ready, it holds the grants a run needs, and the node does not widen its limits; a verdict, not an error; nothing is stored), `workflowTemplates` (the built-in workflows, `sign-off` and `website-maintainer`, each with the `agents` it runs and the `schedules` it installs), `workflowRuns`, `workflowRun`, `events` (`type`, `outcome`, `correlation`, `fromRun` (the run that caused the event) and `limit`, applied by the server; `correlation` and `fromRun` take an id or its first 8 or more characters, as the admin shows ids, and a shorter value is refused; newest first, each with `sourceLabel` (`external: <source>` for an event from outside), `outcomeCounts` per outcome and `outcomeSummary`, such as *2 schedules: 1 started, 1 cooldown*), `event` (`id`: the event with its redacted payload and `rows`, one per schedule: each stored outcome with `reason` and `runId`, `agent`, and `workflow` (set instead of `agent`, which is then `null`, when the row's run is a workflow run, or for a row without a run when the schedule starts a workflow; its `runId` is then a workflow run's id, and the reason of a `started` row names it, as `ax event show` prints it; a row with a run takes `agent` or `workflow` from that run, so a schedule changed or deleted since does not relabel it), and each listening schedule without one as `paused`, `waiting`, `not_matched` or `none`, with `recorded: false`), `eventTypes` (the eight types ax records, each with what records it and `reserved: true`, and the rule for `custom.<name>`), `vendors` (the matrix, the detection, and `readiness` per vendor: `installed`, `runtime` (ax has a runtime for it here), `runnable` (both), `matrixRuntime` and `verified`, and `authentication: "not checked"`: ax runs no sign-in probe and gives no model catalog), `workers` (`isolation`: a Git worktree per run that may write files in a Git repository, none elsewhere), `limits` (the orchestration limits of the budget settings, `orchestrationLimits` in the project's `ax.json` and, for `installation`, in `~/.ax/config.json`: `limits`, each with `scope` (`project`, `agent`, `schedule`, `workflow`, `vendor` or `installation`), `target` (the agent, schedule, workflow or vendor id, else `null`), `period` (`day`, `week` (ISO) or `month` (calendar), in UTC), `maxRuns`, `maxCostUsd`, `perRunDefaultUsd` and `source` (the file, or the setting of an older build it was read from); every limit that applies to a run binds it and a refusal names the narrowest one; `source` (`settings`, `none`, or `unreadable`: an entry that cannot be read, every run then needs approval and none can be approved), `errors` (`[{file, raw, error}]`) with `raw` and `error` of the first, `usage`: each limit with `key` (`maxRuns`, `maxCostUsd`, or `budget.maxCostUsd` for the per-run cap), `label`, `scope`, `target`, `period`, `periodStart`, `periodEnd`, `kind` (`hard`: checked before the run with a reservation; `estimate`: the per-run `budget.maxCostUsd`, checked after the run against the reported cost), `unit`, `limit`, `used`, `remaining` and `reservedUsd` (the part of `used` that attempts reserved without a reported cost), and `agents`: the cost per agent over every attempt in the budget ledger, with `knownCostUsd`, `runsWithUnknownCost` and `cost` in words; the text gives the same as `ax run budget`; while the module is on, the first `limits` or `limitsSet` moves the limits an older build stored into the settings once; the report has no top-level `maxRunsPerDay`, `maxCostPerDayUsd` and `maxCostPer30DaysUsd`), `agentPreview` (`id`, `body` (a definition) or `item` (`{frontmatter, body}`, the policy agent as `ax_policy_manage` saves it; with `overrides: global` it is previewed as the global agent with the item in place of this project's stored override, and an item without it that has a global agent's id is refused, as its save is), optional `vendor` (without it, the vendor and the overrides a run would use) and `prompt`: the merged agent with `origins`, every layer that sets each field; `context`, built by the function a run uses and redacted as a run's is, or `built: false` with the error; `controls`, each restriction with `enforced` for the vendor, its `claim` and whether the agent holds its `granted` grant (push and deployment without their grant are switched off first, as a run does); `cost.boundUsd`, the reservation the queue would make (`cost.from`: `agent`, `limit <name> (<period>)` for the `perRunDefaultUsd` of the most specific limit that applies, or `machine default`), and `cost.cap: "post-hoc"` when the agent sets `budget.maxCostUsd`; `unenforced`, what the runtime does not enforce while the agent runs, with `cost cap (post-hoc)` for that cap; `limits` with `maxTurns` and `timeoutSecs` as a run gets them, and `maxTurnsFrom` / `timeoutFrom` (`agent` or `machine default`); `readiness` with `blockers` (among them a vendor whose command is not found on PATH: not installed here), which for a draft of a stored agent say whether it has changes that are not saved, and `unaccepted`, the controls a run would be refused on (restricted, not enforced, not granted) unless `runStart` takes `acceptUnenforced`; runs nothing), `agentValidate` (`body` or `item`, not both: the checks of a save, for `item` exactly the ones its `ax_policy_manage` save makes; a `body` of a global agent is refused, since global agents are changed on the machine with `ax agent …`; `valid: false` with the `problem`, an unknown key named with its section; nothing is stored), `contextOptions` (the rules, skills, specs, plans and memory tags with counts that an agent can select). Change actions: `agentSave`, `agentClone` (`id`, `newId`: a new, disabled copy; a taken id is refused with `exists: …`; the answer's `clonedFrom` names the copied `id@version`, which a project agent's policy file does not keep afterwards; a copy of a project agent keeps the keys ax does not know), `agentRestore` (`id`, `version`, `basedOn`: that version written as a new revision, for a project agent its whole policy file with the keys ax does not know, keeping the switch and review status; refused with `conflict: …` when another version is stored, also when the restored version equals it), `templateInstall` (`id` of a template from `templates`, optional `newId`: installed as a new, disabled agent under that id; an empty or non-text `newId` is refused), `agentEnable`, `agentDisable`, `agentMigrate` (`state`: `dryRun` needs read access; `run` and `rollback` need author access and are audited), `scheduleSave` (an event trigger is checked: its type, filter rows and limits; an error names the field; `workflow` instead of `agent` makes the schedule start that workflow, refused when it does not exist or has a required input without a default; a change of a stored schedule between `agent` and `workflow` is refused with *schedule `id` starts workflow `w`; a save cannot change it to start an agent. Create a new schedule with another id for an agent instead*, and the other way round), `scheduleDuplicate` (`id`, `newId`: a copy with every other field, stored paused at version 1; refused with `exists: …` when `newId` is taken), `scheduleDelete`, `schedulePause`, `scheduleResume`, `scheduleTrigger` (`requestId`, up to 128 characters: the same id again returns the first run; without it, triggers within one 2-second window are one run; a workflow schedule returns the workflow run), `eventEmit` (`type`, `payload` (default `{}`), `source` (default `mcp`; 1 to 64 of A-Z, a-z, 0-9 and `. _ : @ / -`; shown as `external: <source>`), `key` (a second event with it is the first one; it never matches an event ax records itself): records a `custom.<name>` event from outside ax, as `ax event emit` does; `run.*`, `git.*`, `spec.*`, `plan.*` and `memory.*` are reserved for ax and refused, and any other type is refused because no trigger can name it), `runStart` (audited as `run.start` with the caller; `vendor`: run with that vendor, refused before anything is stored when ax has no runtime for it; `acceptUnenforced: true`: run although the runtime does not enforce a restriction, an operator decision that is audited as `run.accept_unenforced`; when that audit cannot be written the run is cancelled and the answer is an error that says so), `runCancel`, `runApprove` (the budget is checked again: an approval that would pass a limit makes the run `budget_exceeded`, and one under a cost limit with nothing to reserve, or under limits that cannot be parsed, is refused with what to set), `runRetry` (refused for the run of a workflow node: retry the node instead; the budget is checked again as for `runApprove`, a retry that fits reserves a new ledger row, and the retry is audited as `run.retry`; every budget refusal, here, at the start, at an automatic requeue or at an approval, is audited as `run.budget_refused` with the reason, and an automatic requeue as `run.requeue`), `killSwitch`, `limitsSet` (`body`: one scoped limit `{scope, target?, period, maxRuns?, maxCostUsd?, perRunDefaultUsd?}`, at least one amount and each above 0, stored in place of the limit with the same scope, target and period (`perRunDefaultUsd` is what a run reserves under it when its agent sets no `budget.maxCostUsd`); `{scope, target?, period, remove: true}` removes one, refused with *no <scope> limit per <period> is set* when there is none; `{scope, clear: true}` removes every limit of the scope and the entries that cannot be read; a body without `scope` (`maxRunsPerDay`, `maxCostPerDayUsd`, `maxCostPerMonthUsd` or its old name `maxCostPer30DaysUsd`, `perRunDefaultUsd`) replaces the project's day and month limits, the older form; an unknown scope, a missing or extra target and an amount of 0 or less are refused in words; answers with the `limits` report; author access, audited as `budget.set`, `budget.remove` or `budget.clear`), `workflowSave` (refused with every problem `workflowValidate` finds, unknown keys with their path among them; the body may hold `layout: {nodeId: {x, y}}`, stored and versioned with the workflow and ignored by the engine; optional `id`: the stored workflow an edit starts from, and a body with another id is refused before anything is stored), `workflowRestore` (`id`, `version`, `basedOn`: that revision written as a new version, checked as a save), `workflowTemplateInstall` (`id` of a template from `workflowTemplates`, optional `newId`: the workflow and the template's schedules, stored paused and renamed after `newId`, listed in the answer's `schedules`; refused while an agent the template runs does not exist, naming the agent templates to install, and with `exists: …` when the workflow or a schedule id is taken, before anything is stored), `workflowDelete` (refused while a run of the workflow is active, naming the run, or while a schedule starts it, naming the schedule; finished runs stay), `workflowStart` (`id`, `input`: the text of `{{input}}` (`prompt` is its older name and still read; both at once are refused), `inputs`: an object with the values of the workflow's declared inputs; a missing required input, a wrong type or an undeclared input refuses the start, naming the input), `workflowApprove`, `workflowReject` (`id`, `node`, `reason`: the waiting approval node fails with the reason; a reason over 2000 characters is refused), `workflowRetry` (`id`, `node`: a new attempt of a failed, blocked or cancelled node; its skipped or cancelled dependants and the workflow run go on; refused while the run of the node's previous attempt, or of a dependant it would open again, is still stopping), `workflowCancel`. `workflowSave` takes the workflow body described in the [guide](/guides/agent-orchestration/#workflows): declared `inputs`, an agent node's `output.schema`, mappings, guards, node options and approval timeouts. `workflowRun` shows each node's validated `output`, its `liveState` (`queued`, `approval-required`, or the node's state, among them `blocked` with its reason), `attempt` and `retriesUsed`. `agentSave`, `scheduleSave` and `workflowSave` take `create: true` (refused with `exists: …` when the id is taken) or `basedOn` (the stored version the change starts from; refused with `conflict: …` when another version is stored, also when another save lands at the same time). The orchestration service inside the same server executes the runs; `workers` and `overview` report whether it runs (`host: running | absent`). While the module is off, only reading and stopping are accepted, on what is stored, and nothing is created. Every action except `module` reads `.agents/agents` in after the module gate and the argument check. When that fails, the answer, an error answer too, carries a `warning` and ends its text with it; the agents it shows are the ones indexed before |

`ax_sync` is **not** in this list — it is advertised by default, because `prefer-mcp-ops` requires agents to call it after edits rather than running `ax sync` in a shell.

```json
ax_sync({})
ax_index({ "force": true })
ax_lsp({ "action": "enrich", "limit": 200 })
ax_ship({ "mode": "ci" })
ax_policy_index({ "force": true })
ax_logs({ "limit": 50, "tool": "ax_explore" })
ax_logs({ "fromSession": "axs_4f2a9c" })
ax_logs({ "callId": 4182 })
ax_logs({ "quality": { "trend": "week", "byAgent": true } })
ax_policy_manage({ "action": "set_enabled", "kind": "skill", "id": "review-loop", "enabled": false })
ax_memory_manage({ "action": "list", "text": "cache" })
ax_sessions({ "action": "list" })
ax_settings({})
ax_settings({ "action": "set", "values": { "ship.target_branch": "main", "reviews.commentLanguage": "nl" } })
```

### Management tools over remote MCP

![ax mcp remote init without flags writes .ax/remote-mcp.json and prints the key once and the serve command](/screenshots/cli-remote-init-defaults.png)

The remote MCP server offers context tools by default. A credential with the admin grant is additionally offered `ax_sync`, `ax_index`, `ax_policy_index`, `ax_files`, `ax_cost`, `ax_tool_economics`, `ax_budget`, `ax_offline`, `ax_optimization_advice`, `ax_logs`, `ax_policy_manage`, `ax_seeding`, `ax_sessions`, `ax_specs`, `ax_settings`, `ax_delivery` (`manifest` and `artifact`), `ax_neural_status`, `ax_neural_search`, `ax_neural_rank`, `ax_neural_predict`, `ax_neural_explain`, `ax_neural_model_list`, `ax_neural_model_status` (the neural tools that only read), `ax_access`, `ax_api_keys`, `ax_knowledge_export`, `ax_plugins`, `ax_vault_folders`, `ax_server`, `ax_policy_review`, `ax_policy_pack`, `ax_policy_share`, `ax_login` and `ax_global_policy`, whatever `AX_MCP_TOOLS` is set to. A server with the built-in sign-in also offers it `ax_sign_ins`. An `ax` built with replication (headless ax and the full ax) also offers `ax_replication`. Every credential is offered `ax_memory_manage` with `list` and `get`; its other actions need the write grant, as `ax_remember` does. They act on the project of the connection only; a call cannot name another project path. Remotely `ax_policy_index` accepts `action: "index"`, `"history"` (what was removed from and restored to this project) and `"restore"` (writes one removed bundled rule or skill of this project back; never a rule of the machine's global policy, and the answer names no path), and `"shared"` (the agents, skills and rules colleagues share through the repository; it only reads). One index-changing call (`ax_sync`, `ax_index`, `ax_policy_index` except `action: "history"` and `"shared"`, `ax_policy_manage` except `action: "get"` and `"pending"`, `ax_seeding` with `apply` or a non-dry-run `import`, `ax_specs` with `save`, `approve` or `import`, and `ax_budget` with `action: "set"`) runs per project at a time; a second one waits for it, and other calls to that project get HTTP 503 with `Retry-After` until it is done. The server answers after at most 570 seconds with HTTP 504 and `"running": true` while the run itself continues to its end, and accepts four index-changing calls at once (HTTP 429 beyond that). `ax_ship`, `ax_lsp` and `ax_diagnostics` stay unavailable remotely. See [Admin access](/guides/remote-mcp/#admin-access) and the [ax-admin guide](/guides/remote-admin/). A credential with the admin grant is also offered `ax_orchestration`.

A monitoring client marks its requests with the header `x-ax-event-source: observer` (`ax-admin` always does). The server then writes no call log row, session index entry, transcript note, telemetry or verbose trace line for that client's read-only calls. A call that changes something, or a tool or action the server does not know as read-only, is recorded as usual, so the header cannot hide a change. Security audit rows do not depend on it. See [Admin access](/guides/remote-mcp/#admin-access) and the [ax-admin guide](/guides/remote-admin/).

A read that ax-admin makes with an admin-grant credential (the client names itself `ax-admin` in `clientInfo`, and the tool, or the action of `ax_policy_manage`, `ax_specs`, `ax_budget`, `ax_policy_index` or `ax_memory_manage`, only reads) is not recorded either, even without the header. Its changes, and the calls of any other client with the same credential, are recorded as before. `ax_orchestration` calls are not recorded as MCP calls; its changes go to the orchestration audit trail.

## Policy tools

![ax stop-hook --help](/screenshots/cli-help-stop-hook.png)

When the project has indexed rules or skills (from `.agents/`, or the older `.ax/policy/`), the server also exposes:

| Tool | Purpose |
|---|---|
| `ax_preflight` | Turn-start: matched rules + skills + `inject` (always-apply rules and always-apply skills always complete; contextual rules/skills may be omitted with an `ax_skill` / `ax_rules` hint) + auto-injected `<ax_index>` snapshot. `prompt` is optional (empty session-start calls are valid). `files` may be a string or an array. `branch` names the git branch you work on when that is not the one checked out where ax runs (a worktree, a session over the remote server): a new chat then gets the handoff of that feature, and the turn is bound to the spec that branch carries. Policy match failures return a degraded payload, never MCP `isError`. Session policy refresh skips Cursor-native `.agents` files so they do not fail the tool with `validation_failed`. When `.ax/offline/` holds events, preflight imports up to 25 of them first and adds `offline` with the counts (see [Offline events](/guides/memory/#offline-events)). With a prompt, a relevance gate sends only what concerns the prompt and files: unrelated CRITICAL rules as one-line `<ax_policy_refs>`, the rest named in `<ax_left_out>`, approved specs and their Vault decisions in `<ax_earlier>`; the reply carries `noise`, `blocks` and `relevance`. Every reply ends with `<ax_ctx id=…>`: pass it back as `ctx` in the same context window to get references for bodies already held; without it (subagent, after compaction) bodies come in full. `used` lists the blocks of the last preflight the agent used (feedback). See [Relevance gate](/guides/policy-engine/#relevance-gate-and-bodies-once-per-context). CLI: `ax preflight --ctx`, `--used`, `--eval <fixtures>`. |
| `ax_rules` | List all rules or match against a prompt |
| `ax_skill` | Load the full markdown body of a skill by name (`~/.ax/global.db` wins over project `ax.db`). Without `name`: list every skill as `{ skills: [{ name, description, scope, enabled, alwaysApply, priority, tags, status, group, level? }] }`, metadata only, no bodies. With `name` the answer is unchanged |
| `ax_guard` | Block or warn before writes that violate CRITICAL rules. Built-in checks: UTF-8 BOM/encoding, secrets paths. **Generic gate:** any CRITICAL rule can opt in without code changes by adding a `guard: forbid-path: "<glob>"`, `guard: forbid-content: "<substring or /regex/>"` (scoped by that rule's `globs` when it has any), `guard: require-content: "<substring or /regex/>"` (scoped by that rule's `globs`), or `guard: require-skill: "<name>"` (skill must be approved and `alwaysApply`) line to its body. |

Agents should **not** read `.agents/` files when these tools are available — policy is indexed locally and returned in MCP responses.

**Cursor:** call `ax_preflight` at turn start (MCP pull only — no prompt-hook).

**Claude Code:** prompt-hook may auto-inject `<ax_policy>…</ax_policy>` before the model sees the prompt, in addition to MCP tools. It also adds the project's history: `<ax_recovery>` with the first prompt after the chat's context was compacted (what ax kept of the chat, once; see [Agent hooks](/guides/agent-hooks/)), `where_you_left_off` with the first prompt of a chat, `earlier_work` when kept turns of the last weeks are about the prompt, `subject_history` when the prompt names a subject older sessions worked on, `asked_before` when the person asked something in another chat that reads like the prompt, and the work of a period the prompt asks about (see [Project intelligence](/guides/project-intelligence/)). A prompt that only answers the turn before it ("ja") is matched on the question that turn closed with. A `Stop`/`SubagentStop` hook (`ax stop-hook`) also runs a lightweight post-flight check on turn end — see [Turn-end post-flight (Claude Code)](#turn-end-post-flight-claude-code) below.

Call `ax_guard` with the target file path before editing project files. See [Policy Engine](/guides/policy-engine/) for flow diagrams and delivery channels.

**Not policy:** `ax_context` builds code-graph task context. Use `ax_preflight` for rules and skills.

`ax_policy_capture` with `action: "save"` decides where the rule file goes itself. It refuses a `frontmatter.source` the caller sets or changes (an existing rule keeps the external source it already has), and a `frontmatter.id` that is empty, longer than 128 characters, has leading or trailing spaces, or contains `/`, `\` or `..`. Locally and over remote MCP alike, a save can therefore only write inside the project's policy folder.

A save also takes a skill or an agent (T-011): pass `kind: "skill"` with `skill: { frontmatter, body }`, or `kind: "agent"` with `agent: { frontmatter, body }` (`item` works for both). `frontmatter.scope` picks where it goes: `project` (the default; `.agents/skills`, `.agents/agents`), `private_user` (your personal `~/.ax/private_policy`) or, for a skill, `company`. An agent is project or `private_user`. The answer names the IDE copies ax generated (`exports`). New rules, skills and agents are made here or in AX Admin, never as files in an IDE folder: the machine rule `policy-lives-in-ax`, seeded on every install and init, says so. Over remote MCP a capture saves project rules only; a skill or agent goes through `ax_policy_manage`.

```json
ax_policy_capture({ "action": "save", "kind": "agent", "agent": { "frontmatter": { "name": "my-reviewer", "description": "Reviews my changes.", "scope": "private_user" }, "body": "You review ..." } })
ax_policy_capture({ "action": "save", "kind": "skill", "skill": { "frontmatter": { "name": "release-notes", "description": "Write release notes." }, "body": "Steps ..." } })
```

Without a project (a chat without a workspace, a server started outside every `.ax` folder) `ax_preflight` does not fail: it returns the company and personal rules and skills that match the prompt and the memories of the default project (`ax history default-project`), with `noProject: true` and an inject that starts with `<ax_no_project>`. A remote server always serves a project and never answers this way.

### Optional skills and rules: `ax_seeding`

![ax configure --help](/screenshots/cli-help-configure.png)

The same service as [`ax configure`](/reference/cli/#ax-configure-path) and the ax-admin **Settings → Skills & rules** page. See [Optional skills and rules](/guides/skills-and-rules/).

| Action | What it does |
|---|---|
| `list` (default) | Every bundled item: `key`, `kind`, `id`, `description`, `category`, `requires`, `requiredBy`, `recommended`, `state` (`enabled`, `disabled`, `available`), `modified`, `missing`, `conflict`, `new`; plus `profile` and counts. `kind` narrows it |
| `plan` | What a request would change (`activate`, `deactivate`, `addedDependencies`, `cascaded`, `blocked`, `enabledAfter`). Changes nothing |
| `apply` | Carry the request out: write or remove files, re-index. A blocked plan changes nothing |
| `export` | The selection as JSON (`format: "ax-seeding"`) |
| `import` | Plan (`dryRun: true`) or apply an exported `selection`. Ids this ax does not bundle are returned in `unknown` |

A request is `profile` (`clean`, `recommended`, `full`, `custom`, `existing`) or `select` (exact ids), then `enable` / `disable` ids, `enableAll` / `disableAll` (`rule`, `skill`, `all`), `withDeps` and `cascade`. `scope: "machine"` acts on this machine's `~/.ax`; the remote server refuses it.

```json
ax_seeding({ "action": "plan", "profile": "recommended" })
ax_seeding({ "action": "apply", "enable": ["tdd"], "disable": ["utf8-no-bom"], "withDeps": true })
ax_seeding({ "action": "list", "kind": "skill" })
```

`list`, `plan`, `export` and a dry-run `import` only read. Remotely `ax_seeding` is an admin tool: reading needs `share:read`, `apply` and `import` need `share:write`.

### Managing rules and skills: `ax_policy_manage`

![ax policy --help](/screenshots/cli-help-policy.png)

Reads and changes this project's own rules and skills through the same policy store as the Command Center. Each write updates the policy index at once, so the next `ax_rules`, `ax_skill` and `ax_preflight` see the change. Opt-in locally (`AX_MCP_TOOLS=all` or `policy_manage`); over remote MCP only for a credential with the admin grant.

| `action` | Arguments | Result |
|---|---|---|
| `get` | `kind` (`rule` or `skill`), `id` | `item`: `frontmatter`, `body`, `raw` |
| `save` | `kind`, `item: { frontmatter, body }` | Creates or replaces the item; `item` is the saved version |
| `set_enabled` | `kind`, `id`, `enabled` | A disabled rule or skill is no longer matched by preflight |
| `delete` | `kind`, `id` | Removes the item and its file, if it has one |
| `pending` | optional `kind` | `items`: what waits for approval, each with `kind`, `id`, `origin` (`queue`: a pack import in `.ax/policy/pending/`; `inPlace`: an item stored with `status: pending`) and `path`; `invalid`: queued files that cannot be read. Only reads |
| `approve` | `kind`, `id` | A queued item moves into active policy; an item pending in place gets `status: approved` where it is stored |
| `reject` | `kind`, `id` | A queued item is dropped; an item pending in place gets `status: rejected` and is kept |

Every answer has `ok`, `kind` and `id` in `structuredContent`. Refused:

- a `frontmatter.scope` other than `project` (absent means project), and any change to an existing item whose scope is not project (company, private, workspace), unless the call is remote and its credential may change global policy (see below);
- a save that names another scope than the one the stored item has: an item is never moved between scopes;
- a `rootId` (top level or in the frontmatter), an item that lives in a configured policy root, and a `source` the caller sets;
- an id that is empty, longer than 128 characters, has leading or trailing spaces, or contains `/`, `\` or `..`;
- remotely: a credential without the admin grant (the tool is not listed and a call gets HTTP 403), and `projectPath` like every remote tool.

Remotely, a credential that may change global policy (the admin grant, which counts as an owner of [global policy](/guides/global-policy/)) can change rules and skills of the `company`, `workspace`, `private_user` and `private_project` scopes as well: `save` with that `frontmatter.scope` creates the item there, and `save`, `set_enabled` and `delete` on a stored item act in the scope it has. `ax_global_policy` with `action: "describe"` lists those scopes in `policyScopes` (empty for a caller that may not). Each such change writes a row to the security audit log (`policy_scope.rule_saved`, `policy_scope.rule_enabled`, `policy_scope.rule_disabled`, `policy_scope.rule_deleted`, and the same with `skill`), with the caller, the scope and the project, and never the text. Agents stay project scope. A local call (stdio) is not given this right.

```json
ax_skill({})
ax_policy_manage({ "action": "get", "kind": "rule", "id": "english-only" })
ax_policy_manage({ "action": "save", "kind": "skill", "item": { "frontmatter": { "name": "release-notes", "description": "Write release notes", "triggers": ["release notes"] }, "body": "# Release notes\n..." } })
ax_policy_manage({ "action": "delete", "kind": "skill", "id": "release-notes" })
ax_policy_manage({ "action": "pending" })
ax_policy_manage({ "action": "approve", "kind": "skill", "id": "release-notes" })
```

`approve` and `reject` of an item pending in place follow the scope rules above: a local call decides project items only, and the CLI (`ax policy review approve`) decides every scope.

### Agents: `ax_agents`

![ax policy import --help](/screenshots/cli-help-policy-import.png)

An agent definition is the third kind of policy, next to rules and skills. It is a file `.agents/agents/<name>.md` with frontmatter in the format Claude Code uses (`name`, `description`, `tools`, `model`, `maxTurns`), the fields every policy item has (`enabled`, `status`, `scope`) and a body with the agent's instructions. Frontmatter keys Ax does not know are kept as they are. Agents are project scope only, and `ax_preflight` does not inject them: the IDE loads an agent from its own folder.

`ax_agents` only reads. Over remote MCP it is offered to every credential, as `ax_skill` is.

| Call | Result |
|---|---|
| `ax_agents({})` | `agents`: every agent as `{ name, description, model, tools, maxTurns, enabled, status, scope, export }`, no bodies. `unmanaged`: files in `.claude/agents/` that no agent is named after and that could be imported, as `{ name, path }`. `found`: agent files on this computer that policy does not hold, as `{ source, sourceLabel, path, name, declaredName, description, state, reason }` (see below). `problems`: policy files Ax could not use, as `{ path, reason }`, with paths inside the project |
| `ax_agents({ "name": "spec-validator" })` | That agent with its `body`. An unknown name answers `agent not found: <name>` |
| `ax_agents({ "name": "my-reviewer", "scope": "private_user" })` | Your personal agent with its `body` |

`private` lists your personal agents (`~/.ax/private_policy/agents/<name>.md`, scope `private_user`) as `{ name, description, model, tools, maxTurns, enabled, status, scope, path, exports, shadows }`. They are yours in every project and never part of a project or its repository. `shadows: true` says the project has an agent of the same name; that project row then has `shadowedBy: "private_user"`. `exports` lists the copies ax generates from it, as `{ host, path, state, reason }`: a personal agent with `exportTo: [copilot]` (the default for a new one when `~/.copilot` exists) is written to `~/.copilot/agents/<name>.agent.md`, marked as generated; `state` is `unchanged`, `stale`, `missing` or `conflict` (a hand-written file is in the way, and ax leaves it). ax never writes a personal agent into the project's `.github/agents`. A project agent with `exportTo: [copilot]` is written to `.github/agents/<name>.agent.md`.

`found` names the agent files Ax sees outside policy. Ax looks in `.claude/agents/` of the project (subfolders up to four deep), in `~/.claude/agents/` and `~/.copilot/agents/` (GitHub Copilot, your personal agents) of the user the server runs as (shown as `~/…`), and in `.cursor/agents/`, `.github/agents/`, `.codex/agents/`, `.gemini/agents/`, `.opencode/agents/`, `.kiro/agents/` and `.qwen/agents/` of the project. Only `.md` files are read, and no symbolic link is followed.

| Field | Meaning |
|---|---|
| `source` | `project`, `user`, or the client: `cursor`, `copilot`, `codex`, `gemini`, `opencode`, `kiro`, `qwen` |
| `path` | The file, inside the project or as `~/.claude/agents/…` |
| `name` | The name the agent gets: the file's `name` (or the file name) in lower case, with every other character than `a-z` and `0-9` turned into `-` |
| `declaredName` | The name the file gives, when it differs from `name` |
| `state` | `new`: can be imported. `conflict`: policy has another agent of this name. `unreadable`: cannot be imported, `reason` says why |

A file is left out when policy has an agent of that name with the same text, or an agent that was imported from that file before (`importedFrom`).

`export` says what the copy in the IDE folder is:

| `export.state` | Meaning |
|---|---|
| `written` | `.claude/agents/<name>.md` was written by Ax and still has the content Ax wrote |
| `none` | There is no such file. `reason` says so when the project has no `.claude` folder; Ax never creates that folder |
| `conflict` | A file with that name is there that Ax did not write, or that was changed since. Ax leaves it alone; `path` and `reason` name it |

Agents are changed with `ax_policy_manage` and `kind: "agent"`:

| `action` | Arguments | Result |
|---|---|---|
| `get` | `id` | `item`: `frontmatter`, `body`, `raw`; `export`; and `version`, the stored version of that text (send it as `basedOn` with the next save) |
| `save` | `item: { frontmatter, body }`; optional `create: true` (a new agent only, refused with `exists: …` when the id is taken) or `basedOn` (the version read, refused with `conflict: …` when another is stored) | Creates or replaces `.agents/agents/<name>.md`, and gives the `version` it wrote. An enabled agent is also written to `.claude/agents/<name>.md` when that file is absent or was written by Ax |
| `set_enabled` | `id`, `enabled` | A disabled agent keeps its policy file with `enabled: false`; the IDE file Ax wrote is removed |
| `delete` | `id` | Removes the agent, its policy file and the IDE file Ax wrote. A file that was changed outside Ax, or cannot be removed, stays; `policyFileLeft` and the text name it |
| `import` | `id` | Makes an agent from the unmanaged file `.claude/agents/<id>.md`. The file is not changed; Ax owns it from then on. A name that is already in policy is refused |
| `import` | `source`, `path` (both from `ax_agents` `found`); optional `name`, `replace: true` | Makes an agent from a found file. A file outside the project's `.claude/agents/` is copied and stays; a file inside it moves to `.claude/agents/<name>.md` (a file already there, readable as it is, is not changed). A name that is already in policy is refused with `exists: …` unless `name` gives another one or `replace` is true, which stores the file as a new version of that agent. A `path` the listing does not name is refused |

With `scope: "private_user"` (or `frontmatter.scope: "private_user"` in `item`) `get`, `save`, `set_enabled` and `delete` work on your personal agent instead. An `import` of a found file from a personal folder (`source` `copilot-user`, your `~/.copilot/agents`, or `user`, your `~/.claude/agents`) makes a personal agent too, unless `scope: "project"` is given: the file is backed up under `~/.ax/backups/host-import/` and becomes the copy ax generates. Every change of a personal agent but `get` needs the global policy capability, as a change of a personal rule or skill does (AX Admin with an owner or manager key); on the computer itself use `ax_policy_capture` or `ax policy import --from-host copilot --user`. A delete keeps a backup and removes the generated copies.

`ax_policy_manage` with `action: "import_host"` (no `kind`) is `ax policy import --from-host`: `host` (`copilot` or `claude`), optional `user: true` (your personal folders into your personal policy; needs the global policy capability) and `dryRun: true`. It answers `{ host, level, dryRun, imported, conflicts, exports }` and re-indexes the project.

```json
ax_policy_manage({ "action": "import_host", "host": "copilot", "dryRun": true })
```

Refused: a `name` that is not 1 to 64 characters of `a-z`, `0-9` and `-`; a missing `description`; a `maxTurns` that is not a positive whole number; a `scope` other than `project`; a `rootId`; a save over a policy file that was changed outside Ax and cannot be read as this agent. Ax never reads or writes through a symbolic link in `.claude/agents/` or `.agents/agents/`. A save whose IDE file is a conflict, or cannot be written, still saves the agent and says which path it left alone.

```json
ax_agents({})
ax_policy_manage({ "action": "save", "kind": "agent", "item": { "frontmatter": { "name": "spec-validator", "description": "Validates implementation against specifications.", "tools": "Read, Grep, Glob", "model": "sonnet", "maxTurns": 30 }, "body": "You are ..." } })
ax_policy_manage({ "action": "import", "kind": "agent", "id": "website-maintainer" })
ax_policy_manage({ "action": "set_enabled", "kind": "agent", "id": "spec-validator", "enabled": false })
ax_policy_manage({ "action": "save", "kind": "agent", "basedOn": 3, "item": { ... } })
ax_policy_manage({ "action": "set_enabled", "kind": "agent", "scope": "private_user", "id": "my-reviewer", "enabled": false })
```

An agent save runs the same checks as `ax agent` and `ax_orchestration`: orchestration keys must be valid, references must exist, and the agent may not widen what its parent or the global agent allows. Remotely the tool needs the project admin grant; adding a grant is checked as that credential, and a change of grants is audited under its name. `create: true` is refused with `exists: …` also for the id of a stored agent whose file cannot be read. `import` checks the file the same way. `basedOn` is the version you read; a save is refused with a version conflict when the agent has moved on. `create: true` saves a new agent only, and is refused with `exists: …` when the id is taken, also by a project agent an older build stored that is not migrated yet (not together with `basedOn`). `create` and `basedOn` are refused on any other action or kind, so a caller never believes a check was made that was not. With orchestration off, `ax_orchestration` still lists and reads agents (`agents`, `agent`, `agentHistory`), because they are policy agents.

### Managing memories: `ax_memory_manage`

![ax memory --help](/screenshots/cli-help-memory.png)

Lists and changes this project's memories through the same vault as `ax_remember` and `ax_recall`. A change shows in the next `ax_recall` and `ax_preflight`. Opt-in locally (`AX_MCP_TOOLS=all` or `memory_manage`). Over remote MCP every credential may `list`, `get` and `cleanup`, since `ax_recall` already returns any memory of the project; `update`, `set_enabled` and `forget` need the write grant (an OAuth client needs `memory:read`, or `memory:write` for the changes).

| `action` | Arguments | Result |
|---|---|---|
| `list` | `limit` (default 50, maximum 100), `offset`, and the optional filters `kind`, `scope` (`kept`, `automatic` or `all`), `text` (case-insensitive, in title, body or tags), `fromSession` (memories stored in that session), `enabled` (`true` or `false`) | `{ total, memories: [...], kinds: [{ kind, count }] }`, newest change first, without bodies |
| `get` | `id` | `{ memory: { ..., body, tokens } }`; `tokens` is `{ total, title, body, tags, files }`, what the memory puts into an agent's context each time it is recalled |
| `cleanup` | `idleDays` (default 180, 0 to 36500), `limit` (default 50, maximum 500), and the filters of `list` | `{ idleDays, considered, suggestions: [{ id, title, memoryKind, createdMs, uses, lastUsedMs, idleDays, weight }] }`: the memories no search, recall or pre-flight returned for `idleDays`, longest idle first. A suggestion only; nothing is removed (see [Clean up what nobody uses](/guides/memory/#clean-up-what-nobody-uses)) |
| `update` | `id` and at least one of `title`, `body`, `tags` (replace the old tags), `kind` | `{ ok, memory: { ..., body } }` |
| `set_enabled` | `id`, `enabled` | `{ ok, memoryId, enabled }`; a memory that is off is not recalled |
| `forget` | `id` | `{ ok, memoryId, forgotten }`; the memory, its cues, links and vectors are removed, and a tombstone keeps a sync or restore from bringing it back |

A memory row has `id`, `kind`, `title`, `summary` (the body as one line of at most 200 characters), `tags`, `files`, `confidence`, `source`, `enabled`, `tier`, `sessionId` (only when the memory was stored in a known session), `createdAt` and `updatedAt` (Unix milliseconds). The filter is named `fromSession` because `session` is the caller's own chat id on every ax call.

`scope` separates what was kept on purpose from what ax records by itself. `automatic` is the kinds `turn`, `doc`, `graph_diff`, `activity` and `file_change`, the same kinds preflight never injects. `kept` is every other kind. `all`, or no `scope`, is both. `kinds` counts the matches per kind, sorted by kind. It follows `scope`, `text`, `fromSession` and `enabled` and ignores `kind`, so it still names the other kinds while one is selected; a kind without matches is absent.

Refused: a `scope` other than `kept`, `automatic` or `all`; an `id` that is empty, longer than 128 characters, has leading or trailing spaces, or contains `/`, `\` or `..`; a session id with characters other than letters, digits, `-`, `_`, `.` and `:`; a `kind` (update) outside `decision`, `bug_fix`, `architecture`, `convention`, `note`, `git`, `turn`, `doc`, `policy`; a title over 300 characters, an empty body, more than 50 tags or a tag over 100 characters. Remotely, a change without the write grant answers `isError` with an `insufficient_scope` challenge, and the tool list shows only `list` and `get` to that credential.

```json
ax_memory_manage({ "action": "list", "kind": "decision", "enabled": true, "limit": 20 })
ax_memory_manage({ "action": "list", "scope": "kept" })
ax_memory_manage({ "action": "get", "id": "8f0c2a4e-1b2c-4d5e-9f00-aabbccddeeff" })
ax_memory_manage({ "action": "update", "id": "8f0c2a4e-1b2c-4d5e-9f00-aabbccddeeff", "title": "Use WAL mode", "tags": ["sqlite"] })
ax_memory_manage({ "action": "cleanup", "idleDays": 365, "scope": "kept" })
ax_memory_manage({ "action": "forget", "id": "8f0c2a4e-1b2c-4d5e-9f00-aabbccddeeff" })
```

### Knowledge export: `ax_knowledge_export`

![Settings > Knowledge export](/screenshots/ax-admin-page-system-settings-section-knowledge-export.png)

Remote MCP only, for a credential with the admin grant. It writes and checks the Open Knowledge Format (OKF) bundle of the project of the connection.

| Action | Result |
|---|---|
| `status` (default) | `outDir` (the export folder from the project's `ax.json`, relative to the project), `enabled`, `usable` (false when the folder is not inside the project, with `problem`), `bundle` (a bundle is there) and `written` (milliseconds since 1970, or null) |
| `export` | Writes the bundle to that folder. Returns `exported`, `byKind` and `outDir` |
| `validate` | Checks the bundle. Returns `ok`, `missingIndex`, `pages`, `danglingLinks` (at most 200) and `danglingLinkCount` |
| `publish` | Copies the bundle into the wiki remote of the project with git on the server: clone or update, commit, push. Optional `dry_run: true` says what would be copied and changes nothing; `no_push: true` commits in the server's clone without pushing. Returns `filesCopied`, `committed`, `pushed`, `dryRun` and `subdir` |

- A call takes `action`, and for `publish` the two switches. The folder and the wiki remote come from the project's `ax.json` (`okf.outDir`, `okf.azdoWiki`) and cannot be named in a call.
- One export runs at a time per project; a second one is refused. An export runs to its end on the server when the request is cancelled.
- No answer holds an absolute path of the server machine.
- An export, and every call refused for a missing grant, is written to the audit table with who asked and `via: remote-mcp`.
- `publish` pushes with the git credentials of the server process. It is refused while `okf.azdoWiki.enabled` is false or no remote is set. `status` says whether publishing is set up (`wiki.enabled`, `wiki.remote`) and never shows the remote's address; an error of git has that address removed as well.
- A publish is written to the audit table (`knowledge.published`, with whether it was pushed); a dry run is not.

```json
ax_knowledge_export({})
ax_knowledge_export({ "action": "export" })
ax_knowledge_export({ "action": "validate" })
```

### Plugins: `ax_plugins`

![ax plugins --help](/screenshots/cli-help-plugins.png)

Remote MCP only, for a credential with the admin grant.

| Action | Arguments | Result |
|---|---|---|
| `list` (default) | | `plugins`: per plugin `name`, `extensions`, `mode` (`process` or `wasm`), `runs` (the command with its arguments, or the module file) and `trusted`; plus `count` and `trustedCount` |
| `trust` | `name` | The plugin may run from now on |
| `untrust` | `name` | The plugin may not run |

- **What trusting means.** A trusted process plugin is a program the server starts, with the rights of the server process, for every matching file at the next index run. `runs` shows what that program is before you trust it.
- Trust is bound to the plugin's files: when any of them changes, the plugin is untrusted until somebody trusts it again. It is recorded in the trust store of the server machine, the one `ax plugins trust` writes.
- Every `trust` and `untrust` is written to the audit table with the plugin's name, what it runs and who asked; a call refused for a missing grant is recorded too.

```json
ax_plugins({})
ax_plugins({ "action": "trust", "name": "proto" })
ax_plugins({ "action": "untrust", "name": "proto" })
```

### Policy review: `ax_policy_review`

![ax policy review --help](/screenshots/cli-help-policy-review.png)

Remote MCP only, for a credential with the admin grant. Rules and skills that a Replica received from its Primary, or that came from a policy pack, wait in a queue. They reach agents only after somebody approves them.

| Action | Arguments | Result |
|---|---|---|
| `list` (default) | | `items`: per waiting item `kind`, `id`, `scope`, `origin`, `effect` (`new`, `duplicate` or `replacement`) and `changedFields`; `invalid`: staged files that are not a valid rule or skill, with the reason |
| `show` | `id`, optional `kind` | One item with `incomingContent` (the received text) and `currentContent` (the active text, or null) |
| `approve` | `id`, optional `kind`, `expected_incoming`, and `expected_current` when something is active | Makes the received version active |
| `reject` | `id`, optional `kind`, `expected_incoming` | Removes the received version; the active one stays |

- **A decision names the text it was taken on.** `expected_incoming` is required: pass `incomingContent` as `show` returned it. `approve` of a replacement also needs `expected_current`. When the staged item or the active version changed since it was shown, the call is refused with "Policy changed since inspection" and nothing changes.
- `kind` is needed only when a rule and a skill share an id.
- No answer holds the path of a staged file.
- Every decision is written to the audit table with the kind, the id, the effect and who decided, never the text. A call refused for a missing grant is recorded too.

```json
ax_policy_review({})
ax_policy_review({ "action": "show", "id": "launch-rule" })
ax_policy_review({ "action": "approve", "id": "launch-rule", "expected_incoming": "<incomingContent from show>" })
```

### Global policy: `ax_global_policy`

![ax global --help](/screenshots/cli-help-global.png)

Remote MCP only. It is offered to a credential with the project admin grant, to a client token (`axc_…`) that carries `admin:global-policy`, and, to read, to a client token with `admin:team`, `admin:clients` or `admin:nodes`. Every other credential reads global rules and skills through `ax_rules` and `ax_skill`. It is about the machine, not the project of the connection: the rules and skills of the global level reach every project there. See the [Global rules and skills guide](/guides/global-policy/).

| Action | Arguments | Who | Result |
|---|---|---|---|
| `describe` (default) | | whoever is offered the tool | `can` (`read`, `manage`, `appoint`), the `caller`, and the `reason` when it may not change anything |
| `list` | optional `kind` | whoever is offered the tool | `items`: per rule or skill `kind`, `id`, `frontmatter`, `version`, `changedMs`, `copies` and a `problem` when the stored row does not read as one |
| `get` | `kind`, `id` | whoever is offered the tool | `item` (`frontmatter`, `body`, `raw`), `version`, `copies` |
| `save` | `kind`, `item` (`frontmatter`, `body`), optional `expected_version` | owner or manager | Creates or replaces it; `change` is `created`, `updated` or `unchanged` |
| `delete` | `kind`, `id`, optional `expected_version` | owner or manager | Removes every global copy of that name and returns the list |
| `managers.list` | | whoever is offered the tool | `owners`, `managers`, and for an owner the `candidates` that could be appointed |
| `managers.grant`, `managers.revoke` | `member_id` | owner | Appoints or revokes a manager and returns the list |

- **Who is an owner or a manager.** A credential with the project admin grant has an owner's rights. A client token (`axc_…`) needs the scope `admin:global-policy`; only a client of an owner or of an appointed manager can carry it, and it stops counting the moment the appointment is revoked. A client token with only another admin scope reads.
- **`expected_version`** is the `version` that `get` returned (`0` for a new item). A save or delete of another version is refused with "changed since it was read" and changes nothing.
- A global item is not a file: `source`, `rootId` and `storage` are refused in the frontmatter, and `scope` is set to `company`. A new item is filed under the machine; an existing one is updated where agents read it.
- Only an active member who is not read-only can be appointed. An owner needs no appointment.
- Every change is written to the audit table with who made it, never the text. A refused call is recorded as `authorization.denied`.

```json
ax_global_policy({})
ax_global_policy({ "action": "get", "kind": "rule", "id": "no-secrets" })
ax_global_policy({ "action": "save", "kind": "rule", "expected_version": 3, "item": { "frontmatter": { "id": "no-secrets", "level": "CRITICAL", "alwaysApply": true }, "body": "Never commit a secret." } })
ax_global_policy({ "action": "managers.grant", "member_id": "ann" })
```

### Policy pack: `ax_policy_pack`

![ax policy pack --help](/screenshots/cli-help-policy-pack.png)

Remote MCP only, for a credential with the admin grant.

| Action | Arguments | Result |
|---|---|---|
| `status` (default) | | The pack folder (relative to the project), what is in it, and how many shared rules and skills the project has |
| `export` | | Writes the shared rules and skills to the pack folder |
| `import` | optional `force` | Reads the pack folder into the project. Items that differ from active ones wait for [review](#policy-review-ax_policy_review); with `force: true` they are overwritten |
| `package_create` | `name`, optional `description`, `rule_ids`, `skill_names` | A zip of the named rules and skills: `filename`, `bytes`, `zip_base64` |
| `package_preview` | `zip_base64` | What the package holds and how each item compares with the project |
| `package_diff` | `zip_base64`, `kind`, `id` | The difference for one item |
| `package_restore` | `zip_base64`, `decisions` | Writes the items into the project. `decisions` maps `rule:<id>` or `skill:<name>` to `"overwrite"` or `"skip"` |

- A package is sent inside the call as base64, so the request limit of the server (128 KiB) bounds an upload to about 88 kB of zip. A created package comes back in the answer, up to the package limit of 8 MB.
- No answer holds an absolute path. Every export, import, creation and restore is written to the audit table with who asked; never the text of a rule or skill.

### Policy sharing: `ax_policy_share`

![ax policy share --help](/screenshots/cli-help-policy-share.png)

Remote MCP only, for a credential with the admin grant.

| Action | Arguments | Result |
|---|---|---|
| `status` (default) | | `config` (the share settings, never a token), `sync` (the last sync) and `microsoft` (the sign-in state of the server) |
| `set_config` | `config` | Saves the settings. A token in `config.github.token` is stored in the credential store of the server; `clearToken: true` removes it |
| `sync` | optional `direction`: `pull` (default), `push` or `both` | Runs a sync now |
| `ms_start` | | Begins a Microsoft device sign-in: the code to type and the address to open |
| `ms_poll` | | Whether that sign-in finished |
| `ms_set_client` | `client_id` | Saves the Microsoft application id |
| `ms_sign_out` | | Removes the stored Microsoft sign-in |

- The Microsoft sign-in belongs to the server machine and is used for every project on it. In the Command Center only the browser on the machine may change it; over remote MCP the admin grant may.
- No answer holds a token, the device code the server polls with, or an absolute path. Every change is written to the audit table with who asked.

### Sign-ins of the Command Center: `ax_login`

![Settings > Command Center sign-ins](/screenshots/ax-admin-page-system-settings-section-command-center-sign-ins.png)

Remote MCP only, for a credential with the admin grant.

| Action | Arguments | Result |
|---|---|---|
| `status` (default) | | The members, the sessions that have not ended (member, created, last used, end) and the passkeys (label, member, created, last used) |
| `revoke_session` | `id` | Ends one session |
| `revoke_member_sessions` | `member_id` | Ends every session of one member |
| `revoke_passkey` | `id` | Removes one passkey |

- A passkey that is the last way an active owner can sign in is not removed; the call says so and changes nothing.
- A passkey cannot be added here: it is bound to the address of the Command Center. A member's password is set in the Command Center too.
- No answer holds a session token, a password hash or key material. Every change is written to the audit table (`web_auth.session_revoked`, `web_auth.sessions_revoked`, `web_auth.passkey_revoked`); a refused call as `web_auth.remote_denied`.

```json
ax_login({})
ax_login({ "action": "revoke_member_sessions", "member_id": "…" })
```

### Stop the server: `ax_server`

![ax server --help](/screenshots/cli-help-server.png)

Remote MCP only, for a credential with the admin grant.

| Action | Arguments | Result |
|---|---|---|
| `status` (default) | | `canStop` and `projects` (how many projects the server serves) |
| `stop` | `confirm: true` | The server shuts down. Without `confirm: true` the call explains what would happen and stops nothing |

- It stops the whole server process: every project it serves, for every connected client. Running index operations finish first, as on SIGTERM.
- **It cannot be started again through this connection.** Somebody at the machine, or its service manager, starts it.
- A server that was killed can be started again at once. The new process sees that the one that held the publisher's claim no longer runs and takes the claim over; before, every start in the first 45 seconds answered `Publisher is already running`. A claim whose process still runs keeps refusing a second server.
- The stop is written to the audit table (`server.stopped`) before the shutdown begins.

```json
ax_server({})
ax_server({ "action": "stop", "confirm": true })
```

### Vault folders: `ax_vault_folders`

![Settings > Vault folders](/screenshots/ax-admin-page-system-settings-section-vault-folders.png)

Remote MCP only, for a credential with the admin grant. A vault folder is a folder of the server machine that the project lists, and optionally imports into memory. The list is the one the Command Center keeps in `.ax/vault-folders.json`.

| Action | Arguments | Result |
|---|---|---|
| `list` (default) | | `folders`: per folder `name`, `path`, `index` and `exists` |
| `add` | `name`, `path`, optional `index` | Adds the folder. With `index: true` it is imported at once and `report` holds the counts |
| `sync` | `name` | Imports the folder again: `report` with `added`, `updated`, `removed`, `skipped`. Refused while importing is off |
| `set_index` | `name`, `index` | Switches importing. On imports the folder; off deletes the memories that came from it (`removedMemories`) |
| `remove` | `name` | Takes the folder off the list and deletes its memories. The folder on disk is not touched |

- **What importing means.** Every text file in an imported folder becomes a memory of the project, in the archive: agents find it with `ax_recall` and `depth: "archive"`; it is never injected by preflight.
- **Any folder the server can read.** `path` is any absolute path of an existing folder on the server machine. A credential with the admin grant can therefore make Ax read a folder outside the project and read its text files back through recall. Give the admin grant only to people who may read that machine. A client token never holds the grant.
- A name is 1 to 32 letters, digits, spaces, `-` or `_`, used once; at most 64 folders.
- One change runs at a time per project; a second one is refused. A change runs to its end when the request is cancelled.
- Every `add`, `sync`, `set_index` and `remove` is written to the audit table with who asked and `via: remote-mcp`; an `add` and a `remove` also record the path. A call refused for a missing grant is recorded as well.

```json
ax_vault_folders({})
ax_vault_folders({ "action": "add", "name": "Team notes", "path": "/srv/notes", "index": true })
ax_vault_folders({ "action": "sync", "name": "Team notes" })
ax_vault_folders({ "action": "remove", "name": "Team notes" })
```

### Replication setup: `ax_replication`

![ax web --help](/screenshots/cli-help-web.png)

`ax_replication` sets the Ax on the server machine up as a replication Primary or Replica for **the project of the connection**, and starts, stops and removes that service. It runs the same setup as **Settings → Replication** in the Command Center, and both control the same service: one started here shows as running there and can be stopped there, and the other way round.

It exists only on a remote MCP server that can run the service: headless ax or the full ax, started from the `ax` executable. A headless build made without the `replication` feature does not list it.

It is offered to a credential with the project admin grant, and to a client token (`axc_…`) that carries `admin:nodes`.

| `action` | Arguments | Result |
|---|---|---|
| `status` (default) | | `settings` (role, cluster, node and project id, Primary address, port, advertised address; `null` when not set up), `running`, `active_replicas`, `sync`, `runtime_error`, the counts of memories, rules and skills, and `can` (what this credential may do) |
| `interfaces` | | The private network interfaces of the machine |
| `discover` | `cluster_id` (optional) | Primaries that answer on the machine's local network within about 12 seconds. Finding one grants no trust |
| `start` | `role` (`primary` or `replica`), `port` (1024 or higher; `0` or absent picks a free one), `advertise`, `cluster_id`, `project_id`; for a replica also `primary_url` and `token` | Saves the settings and starts the service. A new Primary's generated credential is in `credential.token`, **once** |
| `stop` | | Stops the service. Settings and credential are kept, and it is not started again automatically |
| `credential` | | `credential.token`: the replication credential of this node |
| `remove` | | Stops the service and deletes its settings and stored credential. The project's own data stays |

Rules the server enforces:

- **`credential`, and `start` with `role: "replica"`, need the admin grant.** A client token with only `admin:nodes` gets the other actions, including `start` as a Primary; a credential generated for it is not returned (`credential_withheld: true`) and can be read with an admin credential.
- The checks of the Command Center apply unchanged: an advertised address must be a private interface of that machine with the service port, a Primary address must be an allowed origin, a replica enrolls at the Primary before anything is saved, a running service must be stopped before it is set up differently, and an occupied port is refused without touching what runs there.
- One change at a time. While the Command Center or another call changes replication, a change is refused with "Replication is being changed by another Ax process; retry shortly".
- `start`, `stop` and `remove` run to their end on the server also when the request is cancelled or times out.
- A credential is only in `credential.token` of that one answer, never in the text part, a later answer, the call log or the audit. The Primary's credential given to `start` is never returned. The local control credential is never returned.
- `start`, `stop`, `remove`, `credential` and every refusal for a missing admin grant are written to the audit table with who did it.
- When the remote MCP server starts, it starts the saved and enabled replication service of each of its projects again, as `ax web` does.

```text
ax_replication({})
ax_replication({ "action": "start", "role": "primary" })
ax_replication({ "action": "start", "role": "replica", "primary_url": "https://ax.example.com", "token": "<the Primary's credential>" })
ax_replication({ "action": "credential" })
ax_replication({ "action": "stop" })
```

### API keys: `ax_api_keys`

![ax api --help](/screenshots/cli-help-api.png)

`ax_api_keys` manages the `api_keys` of the remote MCP server's configuration file, for **the project of the connection**. It exists only on the remote MCP server.

It is offered to a credential with the project admin grant, and to a client token (`axc_…`) that carries `admin:clients`.

| `action` | Arguments | Result |
|---|---|---|
| `list` (default) | | `keys`: `id`, `projects`, `write`, `admin`, `editable`, `current` (the key of this connection). Also `project`, `writable` and `can` (the caller's own `write` and `admin`). Never a hash |
| `create` | `id` (letters, digits, `-`, `_`; at most 64), `write`, `admin` (both default `false`) | The list, plus `key`: the new key (`axk_` and 64 hex characters), **once** |
| `set_grants` | `id`, `write`, `admin` (both required) | The list |
| `remove` | `id` | The list |

Rules the server enforces:

- The server makes the key from 256 random bits and stores only its SHA-256. No later call returns it.
- A new key is for the project of the connection only. A key that also covers another project is listed with `editable: false` and cannot be changed or removed from here; keys of other projects are not listed.
- `admin` requires `write`.
- Nobody hands out or touches more than they hold: giving `write` needs write access, giving `admin` needs the admin grant, and a key that holds a grant the caller lacks cannot be changed or removed. A client token never holds the admin grant.
- The caller cannot remove the key it is connected with, or take its admin grant.
- A change is written to the configuration file first (a temporary file, then a rename) and then applied to the running server. Open sessions stay open; a removed key is refused on its next request, and a changed grant applies to the key's next request. If the file cannot be saved, nothing changes.
- Only `api_keys` is rewritten; every other field and value of the file stays as it is. A file that no longer loads is not rewritten. A key added to the file by hand since the server started is kept, and is taken into use by the next change.
- A server that was not started with `serve --config` answers `list` with `writable: false` and refuses changes.
- At most 200 keys.
- Every change and every refusal by one of these rules is written to the audit table with the key id, the grants and who did it; never the key or its hash.

```text
ax_api_keys({})
ax_api_keys({ "action": "create", "id": "ci-runner", "write": true })
ax_api_keys({ "action": "set_grants", "id": "ci-runner", "write": true, "admin": false })
ax_api_keys({ "action": "remove", "id": "ci-runner" })
```

### Access: `ax_access`

![Add connection with Browser sign-in: client ID, write and admin access](/screenshots/ax-admin-detail-browser-sign-in-form.png)

`ax_access` manages the access database of the machine (`~/.ax/global.db`): it applies to **every project on that host**, not only to the project of the connection. It exists only on the remote MCP server.

It is offered to a credential with the project admin grant, and to a client token (`axc_…`) that carries at least one of `admin:team`, `admin:clients` or `admin:nodes`. A client token gets only the areas its scopes name, and no other admin tool.

| Area | Actions | Client scope |
|---|---|---|
| | `describe` (default): what this credential may manage, and the role, scope and client type catalog | any of the three |
| Members | `members.list`, `members.add`, `members.set_roles`, `members.set_status`, `members.remove` | `admin:team` |
| Clients | `clients.list`, `clients.add`, `clients.set_scopes`, `clients.revoke` | `admin:clients` |
| Tokens | `tokens.issue`, `tokens.rotate`, `tokens.revoke`, `tokens.remove` | `admin:clients` |
| Nodes | `nodes.list`, `nodes.block`, `nodes.allow_reenrollment`, `nodes.remove` | `admin:nodes` |

Rules the server enforces:

- A token is returned once, by `tokens.issue` or `tokens.rotate`. No later call returns it; lists show its first characters.
- The last active owner cannot be disabled, removed or lose the owner role.
- Only an owner, or a credential with the project admin grant, gives the owner role or changes an owner, an owner's clients or their tokens. A client token of another role never does. `describe` says so in `caller.owner`.
- `tokens.remove` deletes a token that is already revoked; an active token is refused and must be revoked first. The audit table keeps the record.
- Client scopes cannot exceed what the member's role allows.
- A client token cannot disable or remove its own member, and cannot revoke, or rotate the tokens of, the client it is connected with.
- Every change and every refusal for a missing scope is written to the audit table, with the member and client of a token, or the key id or subject of another credential.

```text
ax_access({})
ax_access({ "action": "members.add", "display_name": "Ada", "roles": ["member"] })
ax_access({ "action": "clients.add", "member_id": "<member id>", "display_name": "Ada's laptop", "client_type": "cli", "scopes": ["context:read", "memory:read"] })
ax_access({ "action": "tokens.issue", "client_id": "<client id>" })
ax_access({ "action": "tokens.revoke", "id": "<token id>" })
```

### Sessions: `ax_sessions`

![ax sessions --help](/screenshots/cli-help-sessions.png)

Lists the sessions of this project, opens one, ends or resumes one, and checks or repairs the session registry. Every session is registered when it starts: `ax session start`, the first `ax_preflight` or `ax_session` call of an MCP chat, or `ax turn begin`. A session an agent wrote as [offline events](/guides/offline-memory/#what-a-session-and-its-turns-become) is registered when ax imports them, with `source: offline`, its turns and the times of the events. It stays listed after it is completed and is never pruned; sessions known only from older records are listed too, with `registered: false`, until `repair` registers them. Opt-in locally (`AX_MCP_TOOLS=all` or `sessions`); over remote MCP only for a credential with the admin grant, because another connection's notes are private to it. Only sessions of the connection's own project are listed, never those of another project in the same usage store.

| `action` | Arguments | Result |
|---|---|---|
| `list` (default) | `limit` (default 50, maximum 100), `offset`; filters `status` (`active`, `completed`, `interrupted`, `abandoned`), `agent`, `source`, `spec`, `plan`, `since` and `createdBefore` (Unix milliseconds), and `text` (words that must all be in the id, objective, title, agent or source; `total` counts the matches) | `{ total, sessions: [{ id, status, source, origin, registered, title?, createdAt, completedAt?, objective, updatedAt, counts: { facts, decisions, openQuestions, files, symbols }, memories, agent?, model?, calls?, lastActivityAt?, turns?, turnSource, specIds?, planIds?, warnings?, contextTokens? }] }`, by last activity |
| `get` | `id`, `limit` (turns on a page, default 50, maximum 500), `offset` (turns to skip from the newest) | `{ session: { id, objective, facts, files, symbols, decisions, openQuestions, updatedAt, agent?, model?, turnCount? }, memories: [memory rows], calls: [{ tool, at, ok, durationMs? }], turns: [{ id, number, startedAt, endedAt?, summary?, status, calls, tools: [{ tool, count }], memories: [{ id, kind, title }], contextTokens? }], context: { totalTokens, calls, shortenedCalls, parts: [{ id, label, tokens, calls, tools: [{ tool, tokens, calls }] }] } }` |
| `end` / `resume` | `id` | Marks the session `completed` or `active` again. Idempotent; notes, turns and memories stay |
| `doctor` | none | `{ findings: [{ kind, severity, sessionId, turnId?, detail, action? }], actions, … }`: what the registry misses compared with older records. Writes nothing |
| `repair` | `dryRun`, `closeStale`, `dropDangling` (all optional) | Backs up this project's registry rows, registers missing sessions and turns with their original times, and checks again (`remaining`). `dryRun: true` only lists the changes. `closeStale: true` also marks CLI turns open for more than 6 hours `failed` (`interrupted-turn`, action `failStaleTurn`); `dropDangling: true` also clears a finished turn's reference to a memory that is gone from the vault (`turn-memory-missing`, action `dropDanglingMemory`) |
| `delete` | `id` | Removes the session and its turns from the registry and leaves a tombstone: `list`, `get`, `doctor`, `repair`, the history imports and the chat's next call skip the id from then on. Call log and memories stay. `{ deleted: true, registered }` (`registered: false` when only the tombstone was written) |
| `undelete` | `id` | Removes the tombstone, so the session can be registered and repaired again. `{ undeleted }` |
| `context` | `id`, `until` (optional, Unix milliseconds) | `{ context, until }`: the same `context` as `get`, counted only over the calls up to and including the second of `until`, for example a call's `at` from `ax_logs`; without `until`, over the whole session. ax-admin's Call log shows it for an open call |

A `list` row and `get`'s `session` carry `openLink` and `openIde` when the chat can be opened in the IDE it ran in: a GitHub Copilot chat of the VS Code Agents window (it ran in `~/.copilot/chats/<chat id>`) opens with `vscode://agents/agent-host-session/ahp-session/<chat id>`. Other agents (Claude Code, Cursor, Codex, Gemini, the VS Code Copilot Chat panel) have no documented link that opens one chat, so their sessions have no `openLink`. AX Admin shows it as an open icon beside the session badge.

`turns` lists the session's turns, newest first, 50 on a page (`turns` in `list` and `turnCount` in `get` count all of them). `session` says which page it is: `turnsShown`, `turnOffset`, `turnsMore` and, when there are earlier turns, `nextTurnOffset` to pass as `offset`. For a registered session they come from the registry (`turnSource: "registry"`): each has its sequence `number`, `turnId`, `state` (`open`, `finished`, `failed`, or `interrupted` for a turn that never ended while the session went on with a later one), `startedAt`, `endedAt` and the turn memory it left. Otherwise (`turnSource: "derived"`) a session that ran its turns through the CLI gets them from its `ax turn begin` and `ax turn finish` events instead: each has `source: "cli"`, the start of its prompt as `summary`, `status` `active` until it is finished, and `failed: true` when `ax turn fail` ended it; its turn memory carries the session ID, so it is among the session's `memories`. MCP turns come from the session's MCP call index: a turn starts at a prompt the prompt hook recorded, or at an `ax_preflight` once the current turn already ran one. `summary` is the one-line prompt summary the hook stored (at most 120 characters, never the full prompt) and is left out when there is none. `status` is `active` for the newest turn while it had a call in the last 10 minutes, otherwise `finished`; an active turn has no `endedAt`. A turn's `memories` are the session's memories created between its start and the next turn's start.

`context` is what ax put into the session's context: the tokens of every ax reply in the session's MCP call index (its newest 5000 rows), grouped into parts. The parts are `policy` (`ax_preflight`, `ax_rules`, `ax_skill`, `ax_guard`, `ax_policy_capture`, `ax_policy_index`, `ax_policy_manage`), `code` (`ax_explore`, `ax_search`, `ax_node`, `ax_callers`, `ax_callees`, `ax_impact`, `ax_affected`, `ax_context`, `ax_path`, `ax_cycles`, `ax_insights`, `ax_report`, `ax_files`, `ax_api`), `memory` (`ax_recall`, `ax_remember`, `ax_history`, `ax_memory_manage`), `session` (`ax_session`, `ax_sessions`, `ax_durable`, `ax_stash`), `cache` (`ax_expand`, `ax_cache_status`), `specs` (`ax_specs`) and `other` (every other tool). Parts and the tools inside a part are ordered by tokens, largest first; a part without calls is left out, and `totalTokens` is the sum of the parts. A reply that was shortened into the context cache counts at its full size and adds one to `shortenedCalls`. Prompt rows are not counted. A session without calls has `totalTokens` 0 and no parts. `contextTokens` on a turn is the same count for that turn's calls, and on a `list` row for the whole session; it is left out when the turn added nothing or the session has no calls. The numbers are ax's share only: the agent's own messages, system prompt and tools are not known to ax. The text answer of `get` ends with `Context from ax: N tokens over M calls.`

`memories` counts the memories stored in that session. `agent` and `model` come from the agent session log, `calls`, `lastActivityAt` and the `calls` list from the activity log (turn and hook events of this project, latest 50), each only where the session id is the same; a field that is not known is left out. Times are Unix milliseconds. An unknown id answers `session not found in this project` with a hint to run `doctor`. `warnings` names what needs a look: an unregistered session, a turn open for more than 6 hours, or a session that `repair` recovered.

```json
ax_sessions({ "action": "list", "limit": 20 })
ax_sessions({ "action": "list", "status": "completed", "source": "cli" })
ax_sessions({ "action": "repair", "dryRun": true })
ax_sessions({ "action": "repair", "closeStale": true, "dropDangling": true, "dryRun": true })
ax_sessions({ "action": "delete", "id": "probe-session-1" })
ax_sessions({ "action": "undelete", "id": "probe-session-1" })
ax_sessions({ "action": "get", "id": "axs_0123456789abcdef" })
ax_sessions({ "action": "context", "id": "axs_0123456789abcdef", "until": 1764491487000 })
```

### Specs: `ax_specs`

![ax specs](/screenshots/cli-run-specs.png)

The specs and plans registered in this project's database, for a person to read, edit and approve. It lists only what the project already holds; it never scans plan folders outside the project (the Command Center does that when it imports plans locally). Over remote MCP it is offered to a credential with the admin grant only; `save`, `approve` and `import` need `share:write` for an OAuth client, the reads `share:read`.

| `action` | Arguments | Result |
|---|---|---|
| `list` (default) | | `{ specs: [{ id, title, path, kind, approvedVersion, latestVersion, latestStatus, latestSource, revisionCount, updatedAt, plans: [{ id, title, latestVersion, latestStatus }] }] }`, newest first |
| `get` | `id` | `{ id, revisions: [{ version, status, source, body, hash, basedOn, createdAt }] }` |
| `plan` | `id` (a plan id) | The plan's revisions, in the same shape |
| `save` | `id`, `basedOn`, `body` | A new draft revision: `{ ok, version, status, hash }`. It is not approved until someone approves it |
| `approve` | `id`, `version` | Approves that revision as a person: `{ ok, version, status, decision }`. Agents build against it from their next turn. The approval is also written as a Vault memory of kind `decision` (`decision` is its id), so recall, history and preflight find it by topic |
| `decisions` | `apply` (default `false`) | Every approved spec under `docs/specs/<id>/SPEC.md` as a Vault decision (approval date, approver and words from the status line, goal, files, topic triggers); a changed spec updates its memory. A dry run unless `apply: true`: `{ created, updated, unchanged, specs: [{ spec, outcome, memory, approvedOn, approver, words, triggers }] }` |
| `import` | | Registers the finished plans in the project's own agent plan folders (`.claude/plans`, `.cursor/plans`, `.codex/plans`, `.gemini/plans`, `.kiro/plans`): `{ ok, imported }`. Nothing is approved |

```json
ax_specs({ "action": "get", "id": "ax-admin-pillars" })
ax_specs({ "action": "approve", "id": "ax-admin-pillars", "version": 4 })
```

### Turn-end post-flight (Claude Code)

![ax install --help](/screenshots/cli-help-install.png)

`ax install` wires two more Claude Code hooks alongside the existing `UserPromptSubmit` prompt-hook: `Stop` and `SubagentStop`, both running `ax stop-hook`. The ax path in every hook command uses forward slashes, including on Windows, so Git Bash does not treat `\` as an escape and fail with "command not found". On turn end it scans the working-tree files inside the ax project that changed since the last commit (`git status --porcelain -z --untracked-files=all`, so new files in new folders and non-ASCII names are included and a project in a repository subfolder works; at most 40 files per turn, and the block reason counts any left out) through the same `ax_guard` checks described above, and — only on a CRITICAL violation — returns `{"decision": "block", "reason": "…"}` so Claude fixes the issue before actually finishing. It always honors `stop_hook_active` to avoid looping, and no-ops entirely when there's no `.ax/policy/` or the project isn't indexed. Disable with `AX_NO_STOP_HOOK=1`.

### Diagnostics bridge: `ax_diagnostics`

![ax bridge read: the next unread message and its receipt](/screenshots/cli-bridge-read.png)

ax has no way to read editor/LSP state itself. `ax_diagnostics` closes that gap from the agent side: pass in diagnostics you already gathered (Cursor's Problems panel / `ReadLints`, `tsc`, `ruff`, `eslint`, …) and get back graph-correlated context — which files intersect CRITICAL-guarded paths, and which tests `ax_affected` says are impacted by those same files. Always listed, regardless of whether policy is indexed (the guard/test correlation just degrades to empty).

```json
ax_diagnostics({ "diagnostics": [{ "path": "src/lib.rs", "line": 42, "severity": "error", "message": "…", "source": "rustc" }] })
```

## Memory tools

![ax remember --help](/screenshots/cli-help-remember.png)

The [memory vault](/guides/memory/) adds three tools, and [project memory](/guides/project-memory/) a fourth:

| Tool | Purpose |
|---|---|
| `ax_remember` | Store a durable memory with `triggers` (CLI: `ax remember --trigger`). The reply includes `suggested_triggers`. Confirm a candidate with `action=confirm` and `id` (CLI: `ax remember --confirm`). `action=useful` or `action=wrong` records feedback on a memory; `action=purge` deletes it permanently, so the remote catalog marks the tool destructive. `topic` adds the title of a decision as a dated line to that [project memory](/guides/project-memory/) note (CLI: `ax remember --topic`). |
| `ax_recall` | Exact `cue` before free-text `query` (CLI: `ax recall --cue`). `id` returns the body and its cues. `depth=archive` searches old memory and is not injected (CLI: `--depth archive`). `depth=backup` searches `.ax/backups/memory/` snapshots and is not injected (CLI: `--depth backup`). Each match carries `sessionId` and `turnId` when the memory has them; `fromSession` with `turn` lists one turn's memories without a query. `countText` answers `count`: how many stored memories hold that exact text. `since` and `until` take a date or a period in words, such as `vorige week`. `all: true` with `kind` returns every memory of that kind, unranked and without the limit of 25, with `count` (CLI: `ax recall --kind decision --all`). |
| `ax_history` | What did I do when. `query` takes a period, a file, a symbol or a topic, or a topic with a period in it. `since` and `until` take a date (`YYYY-MM-DD`) or a period in English or Dutch (`yesterday`, `vorige week`, `last month`, `a month ago`, `twee weken geleden`, `in oktober`, `27 november`, `last Monday`, `since Monday`, `last 3 days`; the whole list is under [`ax history`](/reference/cli/#periods)); a period alone gives every chat and commit of that period per day. Filters, combinable with period and topic: `agent` (only that agent's chats), `folder` (chats and commits of folders whose path holds the text), `commit` (that commit and the turns that made it), `fromSession` (that session), `allProjects` (every project and folder on this machine; without it the answer holds this project only). A period with more requests than `limit` (500 by default, 2000 at most) gives the newest and answers `more: true` with `nextCursor`; the same call with `cursor` gives the page before it, and the pages hold every request exactly once. `conversations: true` searches the requests and answers of every session instead (`kind`; reply `hits`). `limit`, `depth=archive` (demoted turns, graph diffs and logs; CLI: `ax history --depth archive`) `id` (one turn in full), `first: true` (only `firstMs`, when the history starts: the first recorded turn in any project or the first commit of this one, so a client can size one scrollbar over all of it) and `format: "json"` (the text is the answer's JSON, so a long answer kept in the context cache reads back as data through `ax_expand`). A turn without a commit of its own lists `commitsAfter`: the commits that followed it and touch its files. See [What did I do when?](/guides/memory/#what-did-i-do-when). `action: "sources"` counts the chats of every agent on this machine, `action: "import"` with `vendor` (`all`, or a comma list of `claude`, `codex`, `cursor-cli`, `cursor-ide`, `copilot-cli`, `vscode-copilot`, `gemini`, `opencode`, `antigravity`, `kiro`, `continue`, `zed`, `hermes`, `jetbrains`; `dryRun`, `since`, `project`) imports them and answers with the report or a `jobId`, and `action: "import_status"` (`jobId`; `offset` and `limit` for a range of the chats) follows it: see [Import agent chats](/guides/import-chats/). The import report gives each agent's `lastImportMs` and `agentTurnsMarked` (Copilot hook turns the transcript does not have, marked `origin = agent`), and `autoLastMs` and `autoEveryMs` of the automatic import. `action: "import"` with `path`, or `dataBase64` with the file's bytes, imports a claude.ai export (`project`, `dryRun`), `action: "unassigned"` lists imported conversations that name no project, `action: "assign"` moves one (`id`: its uuid; `project`) and `action: "drop"` removes one (`id`). `action: "default_project"` shows where chats that name no project go; `path` sets it (an ax project) and `clear: true` unsets it; over remote MCP it can only be read, because it is a setting of the machine. `action: "coverage"` gives per agent the chats in History (`imported`), parked (`parked`) and `lastImportMs`, with `parkedTotal`, `defaultProject` and `warning`. See [Import agent chats](/guides/import-chats/#a-default-project-for-chats-without-one). See [`ax history import`](/reference/cli/#ax-history-import) |
| `ax_artifact` | Versioned documents in `.ax/artifacts/<slug>/`. `action`: `list`, `search`, `get`, `attachment`, `create`, `update` (a new version), `diff`, `restore` or `delete`; with `slug`, `title`, `kind`, `topic`, `body`, `note`, `version`, `from`, `to`, `query`, `limit` and `offset`. `attachments` on `create`/`update` is `[{path, name?}]` (a file on this machine) or `[{name, dataBase64}]`; a same name replaces, `removeAttachments` drops names, and an update with only attachment changes keeps the text. `get` lists the version's attachments; `attachment` (`name`, `version`, `base64: true` for the bytes, at most 5 MB inline) returns one with its sha256 and stored path. An attachment is at most 25 MiB, a version 200 MiB. `delete` keeps files ax did not write and returns them as `kept`. On a remote server `create`, `update`, `restore` and `delete` need memory write access, and attachments must be sent as `dataBase64`: a `path` is refused. See [Project intelligence](/guides/project-intelligence/) |
| `ax_track` | The [work tracker](/guides/work-tracker/): typed, append-only snapshots and events of pull requests (`pr:<repo>/<id>`) and work items (`wi:<project>/<id>`). `action`: `get` (`key`, `maxAgeMin`: the snapshot, its age, `stale` and the newest own actions), `history` (`key`, `types`, `limit`), `list` (`kind`, `status`, `own`, `waitingOfficeHours`, `olderThanMin`, `limit`), `put` (`key`, `snapshot`, `fetchedUtc`: a write that changes no field stores nothing, a changed field one typed event) or `event` (`key`, `type`, `data`: an own action such as `review_request_sent`). Comment text and secrets are refused. Events carry the session and turn that wrote them and show in `ax_history`; preflight shows one `<ax_tracker>` line with the age when the prompt names a tracked id. Listed with `AX_MCP_TOOLS=track` (always callable). On a remote server `put` and `event` need memory write access |
| `ax_bridge` | The [agent bridge](/guides/bridge/): messages and tasks between agents, validated and stored append-only in `usage.db`. `action`: `send` (`to`, `type`, `thread`, `payload`, `priority`, `inReplyTo`, `requiresApproval`, `references`, `attachments` `[{file, description}]`), `inbox` (`limit`), `read` (`message`: id or `#seq`, default the first unread; writes your receipt), `ack` (`messages`, `all`, `note`), `thread` (`thread`), `tasks`, `findings`, `export` (`target`: `.zip` or a new folder, `since`, `thread`), `import` (`source`: a v1 bridge root, mailbox folder or zip), `push` or `pull` (with your ax remote server: `remote` URL, `keyEnv` naming the variable with an API key; see [push and pull](/guides/bridge/#two-machines-push-and-pull)). A message sent in a chat carries its ax session; an accepted task becomes a durable task there. The calling agent is the client's `clientInfo.name`, mapped through `ax_agent` in the imported `agents.json` (else `AX_AGENT`). `approval.grant`, `approval.deny` and `task.move` are refused: only AX Admin writes approvals. Preflight shows an `<ax_inbox>` block when the caller has unread messages. Same answers as `ax bridge --json`. Listed with `AX_MCP_TOOLS=bridge` (always callable); not offered by the remote server |
| `ax_bridge_admin` | Remote server only, admin grant: the [Agent bridge page](/admin/activity-bridge/) of AX Admin. `action`: `overview` (threads, tasks, findings, newest messages, decisions, pending approvals), `thread` (`thread`), `approve` (`message`: request id, `#seq` or task id; `note`), `deny` (`message`, `reason`) or `move` (`task`, `state`, `reason`). Approvals and moves are written as the signed-in principal with the time, count as the user's word, are never changed afterwards, and are audited (`bridge.decision`) |
| `ax_bridge_remote` | Remote server only: the server side of `ax bridge push` / `pull`. `push` (`messages`, `receipts`) and `put_file` need the write grant; `pull` (`sinceSeq`, `sinceReceipt`) and `get_file` the context grant. Stored with origin `remote`, idempotent by message id and by message and agent |
| `ax_intel` | Project intelligence in `.ax/intel/`. `action`: `overview`, `topic`, `turns`, `earlier_work` (the section `ax_preflight` adds for `prompt`), `resume` (`branch`, `prompt`, `limit`: where work in the project was left, the section a new chat gets once, with the feature the branch or the prompt tells first; with `sessionId` the last turns of that one session in full), `features` (`limit`: what each feature took, counted from the kept turns), `feature` (`name`: one feature in full, with its checks by exit status when `history.actions` is on), `how` (`tool`, `limit`: how a tool was run in this project, from the kept commands), `fix` (`query`, `limit`: failures with that error that were followed by the same check passing), `restore` (`path`, `limit`: the text agents replaced in a file in the last 30 days; it shows and never writes), `subject` (`prompt`: what every kept turn and recorded chat holds on the subject the prompt names, the sessions and chats that worked on it, however long ago, first the ones that asked something like the prompt; preflight gives it as `subject_history`), `asked` (`prompt`: what the person asked before in other chats that reads like the prompt, each request with how it ended, the less alike ones with the request only; preflight gives it as the section `asked_before`), `estimate` (`prompt`, `limit`: what the features most like a plan took), `rebuild_prepare` (`name`, `dir`, `worktrees`) and `rebuild_score` (`dir`): the rebuild test, never for a remote caller, `proposals` (`status`, `origin`), `scan_sessions` (`vendor`, `dryRun`, `force`, `importTurns`: durable facts from every agent's session-state folders and Codex's memory database become pending proposals, read only and deduplicated; ax runs it itself every 6 hours), `propose`, `accept`, `dismiss`, `edit`, `dedupe`, `promote` (add durable lines to the topic notes, each with its source; ax runs it after every turn) or `import_host` (`from: "vscode-copilot"`, optional `dir`, `dryRun`: the files of the VS Code Copilot memory tool become pending proposals; the files are only read). On a remote server `propose`, `accept`, `dismiss`, `edit`, `dedupe`, `promote`, `scan_sessions` and `import_host` need memory write access; `import_host` also needs the admin grant and never takes `dir`. See [Project intelligence](/guides/project-intelligence/) |
| `ax_project_memory` | The project memory in `.ax/memory/`: a short index (`MEMORY.md`) and one Markdown note per topic. `action`: `list`, `get`, `preflight`, `set`, `append` or `delete`; with `topic`, `body`, `description` and `prompt`. `preflight` shows the block `ax_preflight` adds for that prompt. On a remote server the write actions (`set`, `append`, `delete`) need memory write access. See [Project memory](/guides/project-memory/) |

`ax_answer` writes a short Markdown answer with ax's local [answer model](/guides/semantic-search/#answers): `action` `start` (`question`, optional `history` and `memories`, which ax finds when left out, and `earlierTurns`: the earlier turns of a chat a follow-up belongs to, `[{role, text}]` oldest first, of which the last six are used; the `code` action takes it too) returns a `job` at once, or `{"available":false}` without a model; `poll` returns `text`, `reaction`, `done`, `tokens` and `tokensPerSec`; `cancel`, `jobs` (running model jobs) and `choose` (`wait` or `skip` for a preflight model step) complete it. A read grant is enough over remote MCP. The model never replaces the agent.

**Answer model in `ax_preflight`.** With an answer model on, preflight asks it for search terms in both languages and recalls the memories they find too (`<ax_model_context terms="…">`, `modelContext` in the reply). Preflight waits 250 ms for it (`modelWaitMs`, 0 to 7000, per call; `ax model preflight --budget` for the default). When the step is not done by then, the reply holds no rules yet, only `<ax_model_pending job="pf_…">` with the full instruction and `modelPending: {job, elapsedMs, stillRunning, maxWaitMs}`. The agent tells the user in one line that ax is still searching and that they can say skip, then calls `ax_preflight` with `{"modelJob":"pf_…","choice":"wait"}` (blocks up to 7 s; call again while `stillRunning` is true) or `"choice":"skip"` (the standard preflight now). The step keeps running until it is done, skipped (by the agent or in AX Admin), or a new preflight in the same chat starts. A follow-up call is not counted as a new turn. Without a model, with the step off (`ax model preflight off`), or with an empty prompt, preflight is unchanged. The step runs only where the model is loaded already; preflight never loads it. When the client declared `capabilities.elicitation` at `initialize`, the stdio server (also through the daemon) does not send the pending reply: it keeps the call open, asks the user with `elicitation/create` (`choice`: `wait` = Wait, `skip` = Go on without it), and waits for the model itself. When the model finishes first it sends `notifications/cancelled` for that question and answers the call with the full preflight; "Go on without it", decline or cancel answers it with the standard preflight. The remote HTTP server answers with JSON only, so its clients get the pending reply.

`ax_preflight` also adds an `<ax_turn_history>` block with up to 3 past agent turns related to the open files or the prompt, and an `<ax_history_hint>` when the prompt asks when something changed. Each turn names its chat (`Chat: <session id>`), and so does each line of `<ax_recent_work>` (this project's latest requests in other chats), so `ax_history` with `fromSession` reads that chat without searching again. When 10 or more agent chats wait under Unassigned it adds an optional `<ax_history_parked>` note that says how to assign them or set a default project.

`ax_preflight` also recalls memories relevant to the prompt and injects the top matches automatically, so agents rarely need to call `ax_recall` by hand. It also injects an `<ax_index>` block with node/edge counts and **document inventory by extension** (markdown, office, PDF, other opaque types), sent again only when it changes — agents do not need a separate `ax_status` call to see what docs are indexed.

Git hooks run `ax capture-git --quiet` on every commit — commit messages with real context become `kind: git` memories without agent action. Agents should still call `ax_remember` for durable decisions that commit messages do not capture.

Responses larger than ~3k tokens carry a one-line `[ax] token budget` hint suggesting a narrower query or lower depth, nudging agents to keep context small.

## Context cache

![ax savings hook --help](/screenshots/cli-help-savings-hook.png)

When a tool reply is at least `AX_CONTEXT_CACHE_TOKENS` (default 3000) the full text is stored in the project's `.ax/history.db` (`~/.ax/usage.db` outside an ax project) and the model sees a short stub with an id. Call `ax_expand` to read it back. `offset` and `limit` are character indexes (default limit 8000, max 12000).

Graph reads (`ax_explore`, `ax_node`, `ax_search`, `ax_callers`, `ax_callees`, `ax_impact`, `ax_path`, `ax_cycles`, `ax_api`, `ax_context`, `ax_affected`, `ax_insights`, `ax_report`) are different, because a graph answer replaces file reads. They stay inline up to `AX_GRAPH_INLINE_TOKENS` (default 12000). A reply whose text is a JSON document never gets the note about files waiting to be indexed, so it stays valid JSON. Each `ax_expand` page reports `chars` (the characters of the stored reply in that page; any footer comes after them) and `total`. Above that, the reply keeps whole lines up to the budget and ends with an `[ax context cache]` footer that gives the id and the exact `ax_expand` offset where it stopped. The agent never gets a bare stub for graph output.

`ax_preflight`, `ax_guard`, `ax_policy_capture`, `ax_rules`, `ax_skill`, and `ax_cache_status` are never stubbed. Set `AX_CONTEXT_CACHE_TOKENS=0` or `AX_CONTEXT_CACHE=off` to disable. Rows expire after 7 days. This store is not the memory vault.

`ax_cache_status` returns the context-cache counts (enabled, threshold, live rows, stored tokens, expired rows, and the current session's ledger when a session id is known) and the in-process file-token cache (entries, capacity, hits, misses, evictions). It never returns a stored body, a path, or file bytes. Call it at any time. In the always-on project log, the two lines are written to the project log and the Logging page joins lines that share `group=` with one node color and a rail. A stored oversized reply writes a third line, `event=store`, with the cache id and token counts only.

`ax_stash` stores any text you pass (a chat slice or a result from another tool) and returns only the id. While the cache is on, every successful ax MCP call, each Claude prompt-hook prompt, and each Cursor `beforeSubmitPrompt` is added to a session index. `ax_preflight` lists the current session first (about 1,500 tokens, no bodies) and one ledger line: row count, tokens stored, and tokens that stayed inline. Rows marked `inline` were sent whole in the original reply and are not stored a second time; only replies that were replaced by a stub count as stored. Index rows older than the cache lifetime (7 days) are removed. On stop, ax stashes oversized tool results from the active Cursor or Claude transcript when that text is not already cached. Matching memories still arrive through the existing recall inject. Read a stored body with `ax_expand`. Install the Cursor hook with `ax savings hook install`.

```json
ax_stash({ "text": "the bulky tool result", "label": "other-mcp" })
ax_expand({ "id": "cc_0123456789abcdef", "offset": 0, "limit": 8000 })
```

### Conversation cache

![ax session --help](/screenshots/cli-help-session.png)

Within one agent conversation, ax answers a repeated read-only graph call (`ax_explore`, `ax_search`, `ax_node`, `ax_callers`, `ax_callees`, `ax_impact`, `ax_path`, `ax_affected`, `ax_context`) with a short reference instead of the full answer again:

```text
[ax cache hit] tool=ax_node id=cc_f0ae299dd7eef47c turn=2 original_tokens=1840
Same call already answered in this conversation; cited files unchanged. Use the earlier answer, ax_expand id "cc_f0ae299dd7eef47c" to see it again, or fresh: true to rerun.
```

- **Same call** means the same conversation, project, tool, and arguments. Argument order and whitespace do not matter.
- **Freshness** is checked on every lookup. Each entry records the files its answer cites, with the content hash on disk and the indexed `content_hash`, plus a fingerprint of the whole index. If a cited file was edited or deleted, or any file was re-indexed (a new caller can live in a file the answer never cited), the call runs again. Answers that cite no file are never cached.
- **Cost of the check:** the index fingerprint is one row of the project database, a counter that every write to the indexed file list bumps in the same transaction (index, sync, removals, replication). The fingerprint is taken before the tool runs, so a sync that lands while it runs makes the stored answer look older than the index, never newer. Indexed hashes are then read only for the files an answer cites, so a lookup, a preflight and an `ax_session` call no longer load every indexed file.
- **`fresh: true`** on any of these tools skips the cache for that call.
- **Preflight** adds an `<ax_session_context>` block (about 1,500 tokens at most) listing what this conversation already asked, with cited files and ids, so the agent can reuse it before searching again. Each entry is listed once per MCP session.
- **Not cached**: replies of 200 tokens or less (a reference would not save anything), and replies citing more than 64 files.
- **Conversation id:** every `ax_preflight` reply names the chat in `<ax_chat session=axs_… graph=…>`. The agent passes that `session` back to `ax_preflight` and to the graph tools for the rest of the chat. The id is resolved in this order:
  1. the `session` argument;
  2. the Cursor window binding in `~/.ax/cursor-sessions/` that `ax session-hook` wrote for this project and the call's `window_id` in the last 10 minutes (one file per window, so two windows never share a binding);
  3. the session last used on the same MCP connection (one Cursor window).
  
  A preflight with none of these starts a new chat with a new id. A forgotten id therefore costs a cold start, never another chat's answers. A usable id is 1 to 128 ASCII letters, digits, or `-_.:`; any other value is ignored, as if no id was given. `graph=` is the index fingerprint (16 hex characters); it changes whenever any indexed file changes. After an upgrade to this scheme it changes once, so working-context notes written before it show `stale=true` until the next `compact`.
- **Size**: at most `AX_REUSE_CACHE_BYTES` (default 2 MB) of answers per conversation; the oldest go first. `AX_CONTEXT_CACHE=off` disables this too.
- **Savings** are logged per hit (`tokensAvoided` = original answer tokens minus the reference) and appear in the savings report.

### Working context

![A call scored from the agent's transcript, with the files it read and the items it used](/screenshots/ax-admin-detail-preflight-scored.png)

The conversation cache reuses raw graph replies. It does not remember what the agent concluded. `ax_session` stores that smaller snapshot for the same conversation and project:

```text
ax_session({ "action": "add", "objective": "Refactor authentication", "facts": ["JWT validation is in JwtValidator"], "files": ["src/Auth/JwtValidator.cs"] })
ax_session({ "action": "compact", "objective": "Understand authentication", "facts": ["JWT validation is in JwtValidator"], "files": ["src/Auth/JwtValidator.cs"], "symbols": ["JwtValidator"], "decisions": ["Do not change ClaimsMapper"], "open_questions": ["Where are refresh tokens generated?"] })
```

- **`get`** (the default) returns the snapshot. **`add`** appends unique entries. **`update`** replaces only the sections you send. **`compact`** replaces the whole snapshot and requires every section; you write the shorter text, ax does not call a model. **`clear`** deletes it; the session itself stays registered. **`end`** marks the session completed and **`resume`** makes it active again; both keep the notes. **`fork`** copies the notes to a new `axs_` id and replies `<ax_session_fork parent=… child=…>`. **`handoff`** stores the note you send (the same fields as `compact`) as a new session and replies `<ax_session_handoff parent=… child=…>`. The old session stays readable. Neither action copies the graph cache, and neither resets the parent's quiet-turn count. Fork of a chat with no notes returns `nothing to fork`.
- **Caps:** 12 entries per section, 200 characters per entry, 300 for the objective, and 800 tokens for the rendered block. A write that would pass a cap is rejected and the stored snapshot stays as it was.
- **Identity:** the block names a 16-hex content hash. The same text always has the same hash.
- **Stale, not deleted:** each write records the index fingerprint. If the index changes, preflight still shows the notes and sets `stale=true`. `add` and `update` keep stale notes stale: adding an item or replacing some sections does not confirm the older items. An `update` that replaces every section refreshes the fingerprint, and `compact` refreshes it even when the text is unchanged, which is how the agent confirms the notes against the current index.
- **Preflight** appends `<ax_working_context>` inside `<ax_section name="session">` when the snapshot is non-empty. An empty conversation does not get the hint. Pass the hash you already have as `known_context`; if the notes are unchanged and not stale, preflight sends one line, `<ax_working_context hash=… unchanged/>`, instead of the whole block. After the IDE summarizes the chat the agent no longer has the hash, so the full block comes back. A host that caches a request prefix can keep that section when the bytes do not change. Ax emits the tags and does not call the provider, so it does not measure cached input tokens.
- **Nudge:** after 5 turns without an `ax_session` write, or when the notes are stale, preflight adds `<ax_session_nudge>` inside `<ax_section name="nudge">` asking for `compact`. The turn count lives in daemon memory. Fork and handoff do not reset it.
- **Bounds:** at most 200 snapshots per project; the least recently written goes first. A snapshot not written for 30 days is deleted on the next write. If the index cannot be read, `add`, `update`, and `compact` are rejected ("index unavailable") instead of storing notes that could never be marked stale. Each write loads and saves the notes in one transaction, so parallel writes to the same chat keep every item. A stored section that cannot be decoded is read as empty, and `clear` always removes the row.
- **Not stored here:** full tool bodies. Those stay in the conversation cache and the oversized-reply cache. `ax_context` is unchanged: it still builds a one-shot task context from the graph.
- **Off:** `AX_CONTEXT_CACHE=off` (or `0`) makes `ax_session` fail and preflight omit the block.
- **A turn the agent keeps itself:** `ax_session` `action: "turn"` with `prompt` and `outcome` keeps one finished turn of the chat, the same record `ax turn begin` and `ax turn finish` make. It is for an agent without an IDE hook and without a shell (a session over the remote server). Pass `branch`, `files` and `commits` of your own work and `elsewhere: true` when you did not work in the checkout ax runs in (always so over the remote server, where the call needs memory write access), and `spec`, `plan` and `step` when you know them. See [A turn the agent keeps itself](/guides/project-intelligence/#a-turn-the-agent-keeps-itself).

### Durable transcript

![ax history today --limit 1 shows one request and the line with the cursor of the earlier page](/screenshots/cli-history-pages.png)

`ax_durable` stores the conversation itself in the same usage database. It follows the same `session` id.

- **`append`** writes a `user`, `assistant`, `tool`, or `system` entry. Once a transcript exists, later tool calls in that chat are appended as `tool` entries (the first 160 characters of the reply).
- **`read`** returns one page of the working view: the newest 50 entries by default. Pass `limit` (at most 500) and `offset` (entries to skip from the start of the view) to page; the opening tag shows `total` and `offset`. **`search`** finds text in entries that compaction has hidden, including the parent up to a fork point, ignoring case, at most 50 hits.
- **Format:** each entry starts with a `#<id> <kind>` line; its body follows with every line indented by two spaces, and `<ax_durable` inside a body is written as `&lt;ax_durable`, so a body cannot pose as another entry or end the block.
- **`compact`** stores the summary you write. `read` drops entries before that summary, or before `first_kept` when you pass it; `first_kept` must be an entry this conversation can see, otherwise the call fails. In a fork, compaction also hides the entries inherited from the parent. Ax does not call a model to write it.
- **Size:** an `append` body, a `compact` summary and a `handoff` note may be at most 8,000 bytes. A longer one is rejected with an error and nothing is stored; split it into several entries. An automatic `tool` entry that would be longer is cut and ends with `[cut from N bytes]`.
- **`fork`** opens a new id that reads the parent through the entry you pass as `at` and copies JSON documents. It does not copy entries. **`handoff`** opens a new id whose first entry is the note. The parent transcript stays.
- **`doc_put` / `doc_get`** store one JSON document per kind.
- **Tasks:** `task_start`, `task_checkpoint`, `task_resume`, `task_finish`. `task_resume` returns the last checkpoint after the database is reopened. A finished task returns `task is finished`.
- **`hook`** registers a name. When that event runs (`append`, `compact`, `fork`, `handoff`, `tool`), a `hook` entry is written.
- **Retention:** entries are kept until you delete them. `durable_days` and `durable_max_bytes` under `[retention]` in `.ax/ship.toml` delete this project's older entries (see [History retention](/guides/command-center/#history-retention-retention)).
- Bodies are capped at 8000 bytes. This is not a second agent loop: generation, automatic summarization, and tool replay stay with the host that calls the model.

## Lean responses (token savings)

![ax savings](/screenshots/cli-run-savings.png)

Every `tools/call` reply is `{ content: [{ type: "text", text }], structuredContent?, isError }`. The `content.text` block is what strict clients and Cursor feed the model; `structuredContent` is machine-readable metadata for clients that consume it.

By default ax uses **[Smart Output](/guides/smart-output/)**. Agent-facing bodies live in `content.text`; audited text tools project `structuredContent` down to metadata. Machine-first tools retain their existing contracts:

| Tool | `content.text` | Lean `structuredContent` |
|---|---|---|
| `ax_explore` | Numbered source + caller/callee spine | `query`, `summary`, `blastRadius`, compact `entries` (name/file/lines/score) — no source or neighbor duplication |
| `ax_preflight` | Project-scoped Markdown, complete required rules, required working context and budget-selected memory/history/index blocks; directive proposal and questions visible in text | existing counts/action fields + `project`, `session`, `contextBudget`, `policyFreshness`, `timings` (milliseconds per preflight stage and in total); no rule/skill/memory bodies |
| `ax_status` | Markdown status summary + doc breakdown | `stats`, `lastIndexedAt`, `pendingFiles`, `initDue` (set when the installed ax asks for an `ax init` in this project: `lastVersion`, `version`), `policy`, `performance` (latency percentiles per tool, per preflight stage and for engine queueing, and repeated-warning counts for this server process) — no `text` duplication |
| `ax_context` | Markdown task context | `query`, `summary`, `stats`, `relatedFiles` — no `subgraph`/`codeBlocks` duplication |
| `ax_skill` | Skill body | metadata envelope (no `body`, `text` or `inject`) |
| `ax_recall` | Ranked IDs and summaries; `id` retrieves full content | IDs, kind, score, files and source, without memory bodies |
| `ax_expand` / `ax_stash` | Scoped expansion or storage receipt | ID and pagination/receipt fields, without `text` |
| `ax_session` / `ax_durable` / `ax_history` / `ax_report` | Snapshot, targeted history or report | Available non-text fields, without repeated body |
| `ax_node` | Full numbered source (default up to 400 lines / 24000 chars per match, 3 matches) + direct callers and callees. `mode: "signature"` returns path, lines, and the declaration only. An exact qualified name or node id returns only that symbol. In a project with `history.actions` set to `edits`, each symbol ends with the turns whose edits wrote lines it still holds | omitted (text is authoritative) |
| `ax_search` / `ax_callers` / `ax_callees` / `ax_impact` / `ax_files` / `ax_affected` | Compact one-line-per-symbol list | omitted (text is authoritative) |
| `ax_files` with `action: "table"` | One-line count | the table (`dirs`, `languages`, `rows`, `errors`) |

Savings measurement (`ax savings`) always runs against the full pre-projection payload, so the leaner wire format never distorts the numbers.

Some clients, Claude Code among them, hand the model `structuredContent` in place of `content.text` when a reply has both. With the lean payload the model would see counts and never the rule bodies, skill bodies, memories or numbered source, so a client whose `initialize` name contains `claude` gets text-only replies: no `structuredContent` on any tool. The session id, cache ids and directive questions are in the text. `AX_MCP_STRUCTURED=off` forces this for any client and `AX_MCP_STRUCTURED=lean` turns it off. The remote server applies the same rule after it has recorded the chat and cache ids it issued.

Set `AX_MCP_FULL=1` to restore raw `structuredContent` for inline results (for clients that read only structured data). Existing oversized-reply stubs still return cache metadata. It does not bypass project isolation; legacy unscoped handles must be recreated. See [migration and compatibility](/guides/smart-output/#compatibility-and-release).

### Verbose MCP logging (Cursor Output)

To watch what each tool receives, how preflight enrichment builds the inject block, and what ax sends back on the wire — without changing agent-facing payloads — follow the full guide: **[MCP Logging & Quality](/guides/mcp-quality/)**. Short version:

1. Logging is always enabled. Confirm that the MCP server is connected with the intended project path.
2. Reconnect / restart the ax MCP server in Cursor.
3. Read today's `<project>/.ax/mcp-verbose-YYYY-MM-DD.log` for the project the agent is connected to. A new file starts each day and earlier days stay on disk. Lines are marked **Inbound** (what a tool received), **Outbound** (what ax sent back) or **Internal**.
4. For a remote Ax, the **Logging** page of [ax-admin](/guides/remote-admin/) lists the MCP calls that environment handled: time, tool, result, duration and size. It needs the admin grant.

![ax-admin — the MCP call log of an environment](/screenshots/ax-admin-logging.png)

5. Score the session with `ax mcp audit`: correlation, enrichment, tool mix and findings, saved to `.ax/audit/latest.json`. Install `ax savings hook install` for `session=` tags.
6. In Cursor, optionally also use **View → Output → ax / MCP Logs**.

The full ax, which is no longer released, also has a live Logging page and a Quality slide-out in its Command Center; see [MCP Logging & Quality](/guides/mcp-quality/).

MCP lines are prefixed with `[ax-mcp]`. From **ax 8.4.4**, matching CLI graph/policy/memory commands write the same `inbound tool=` / `outbound tool=` bodies with an `[ax]` brand into the same daily file, so Logging is not MCP-only. Lines never append debug text to `content.text` or `structuredContent`. When a Cursor session id is known, lines also include `session=<uuid>` so `ax mcp audit --session <uuid>` can filter the verbose log.

`ax_guard` accepts the documented `path` + `operation` shape and common aliases (`paths[]`, `file`, `action=edit|write|delete`) so agents do not burn retries on `path required` validation errors. When no `content` is passed, `ax_guard` and `ax_diagnostics` read the file for content rules only when the path names a regular file inside the project (relative, or absolute under the project root) of at most 2 MB that does not leave the project through `..` or a symbolic link. Any other path is checked by path alone.

### Response budget environment variables

![ax node: a symbol with its source, callers and callees](/screenshots/cli-node.png)

| Variable | Default | Purpose |
|---|---|---|
| `AX_MCP_FULL` | unset | `1`/`true`/`yes` restores full `structuredContent` on every tool |
| `AX_MCP_STRUCTURED` | unset | `off` sends text-only replies (no `structuredContent`) to every client; `lean` sends the lean payload to every client. Unset: a client whose `initialize` name contains `claude` gets text-only replies, every other client the lean payload. `AX_MCP_FULL` wins over both |
| `AX_MCP_VERBOSE` | unset | Legacy compatibility flag; current MCP delivery writes project traces and stderr regardless of this value |
| `AX_EXPLORE_MAX_LINES` | 40 | Max source lines per `ax_explore` snippet |
| `AX_EXPLORE_MAX_SOURCE_CHARS` | 2000 | Max source characters per `ax_explore` snippet |
| `AX_CONTEXT_MAX_BLOCKS` | 6 | Max code blocks in an `ax_context` response |
| `AX_CONTEXT_MAX_BLOCK_CHARS` | 1200 | Max characters per `ax_context` code block |

Explicit tool params (`maxLinesPerSnippet`, `maxSourceChars`) still override the env defaults per call.

Caller-supplied sizes have upper bounds; a larger value is lowered to the bound. `ax_explore` and `ax_node` take at most `limit` 50, `depth` 6, `maxLinesPerSnippet` 2000 and `maxSourceChars` 200000. `ax_cycles` and `ax_api` return at most 500 rows. `ax_search` takes `limit` (default 20, at most 100); `ax_callers`, `ax_callees` and `ax_impact` take `depth` (default 3, at most 6).

## Architecture tools

![ax report](/screenshots/cli-run-report.png)

For whole-graph understanding — subsystems, hot spots, and unexpected coupling — two tools sit on top of the graph analysis engine. See [Architecture Insights](/guides/architecture-insights/).

| Tool | Purpose |
|---|---|
| `ax_insights` | Leiden **communities** (subsystems), **god nodes** (most-connected concepts), **surprising connections**, and **suggestedQuestions** (same templates as `ax report`). Params: `resolution`, `godLimit`, `surprisingLimit`, `communityLimit` (only the N largest communities; `numCommunities` still counts all, and `communitiesTruncated` is set when the list was cut). |
| `ax_graph` | The force-directed graph the admin's Architecture map draws: the top nodes by degree with their Leiden community and the semantic edges between them. `action`: `slice` (default; `limit` 1–3000, default 600; `origin` for a replicated system; `recompute` to recompute communities first), `as_of` (`at`, unix ms: nodes valid then, from graph history), `recent` (`since`, unix ms: nodes created since, at most 200), `domain` (the `.ax/domain-graph.json` overlay), `export` (`format`: json, dot, graphml, gexf, cypher, mermaid or plantuml; returns `filename`, `contentType` and `content`), `node` (`id`: the node, up to 50 callers and callees, and its source from the source store). Read only; listed for the remote server's context grant. |
| `ax_report` | Full Markdown architecture report (god nodes, communities, surprising links, dead code, unresolved refs, suggested questions). Returns `{ markdown }`. Param: `resolution`. |

Every edge also carries a **confidence** tag — `extracted` (read straight from the AST), `inferred` (resolved by a heuristic/name-matching pass), or `ambiguous` (one of several candidate targets was picked) — surfaced in `ax_node` / `ax_callers` / `ax_callees` output. Markdown docs (`.md`/`.mdx`) are indexed as `Doc` nodes with full parsing; PDF, Office, and other opaque formats appear as `Doc` nodes (presence only, no content extraction). Counts by extension are auto-injected via `ax_preflight` and available in `ax status --json` as `stats.docsByExtension`.

## Source store: snippets come from the graph

![ax sync --help](/screenshots/cli-help-sync.png)

Every snippet an agent sees — `ax_explore` source blocks, `ax_context` code blocks — is served from the **source store** in `ax.db` (`file_contents`, schema v17), never read from your working tree at query time.

This is what makes a graph query answerable *from the graph*: its cost and its answer do not depend on a filesystem sweep, and freshness becomes checkable instead of assumed.

**Freshness is verified, not assumed.** Stored text carries the content hash it had at index time. Every read compares that against `files.content_hash`:

| Outcome | What you get |
|---|---|
| Hashes match | The snippet, verified current |
| Hashes differ | One bounded, scoped re-index of just those files, then a retry. If the index is busy, you get the stored text prefixed with `(source stale: … run ax_sync to refresh)` |
| No stored text | `(source not stored: … run ax index to backfill the source store)` |
| Over the size cap | `(source not stored: … exceeds the N byte source-store cap)` |

There is deliberately **no disk fallback**. A fallback would hide the one failure mode you need to see, and would make the guarantee unverifiable. A stale or missing snippet is always labelled as such.

**Size cap.** Files above 1 MB store no text; override with `AX_SOURCE_STORE_MAX_BYTES` (clamped to 64 KiB–64 MiB). Oversized files get the explicit over-cap marker.

**What gets stored.** Only files a parser claims — the same admission test the index scan uses. Snippets are served for graph nodes, and only a parsed file has any, so storing anything else costs space no read could ever use. This matters because `ax_sync`'s watcher reports raw paths: during a `cargo build` it sees every `.o` and `.rmeta` written under the build directory. On this repo the store is **3.8 MB of text over 499 files**; storing everything the watcher reported instead cost 91 MB.

`ax sync` also drops stored text that no indexed file claims, so a database written by an earlier build recovers on the next sync without a full re-index.

**Snippets show the indexed state.** A snippet reflects what the graph knows, which is the point: the line numbers a query reports and the text it shows come from the same index and always agree. Edit a file without syncing and its snippet keeps showing the last indexed text — the pre-store behaviour was to read the new text while still reporting the old line numbers, which silently misaligned the two. `ax_status` reports files pending sync; `ax_sync` closes the gap.

**Backfilling after upgrade.** A database indexed before v17 has file rows but no stored source, so snippets would report "not stored". `ax sync` backfills unchanged files without re-parsing them, and `ax index` rebuilds the store outright. Until coverage is complete, `ax_status` and the auto-injected `<ax_index>` preflight block say so:

```
Source store: 0/499 files — snippets for the rest report "source not stored"; run ax_index (or ax_sync) to backfill
```

Coverage counts the files that can own a snippet — parsed, under the cap — not every row in `files`. This repo indexes 3,839 file rows and only 500 of them are code; the rest are SVG assets and build output no parser claims, and that count keeps rising during a `cargo build`. Measuring against those would report a gap that no re-index can ever close.

**Not covered.** Index-time scanning walks the tree — that is how the graph gets built. The source viewer in the Command Center of the full ax also reads files directly: it shows a human the file's *current* content, which is a different job from answering a graph query.

Enforcement lives in `crates/ax-context/tests/no_query_time_disk_reads.rs`, a fail-closed gate over the query-path modules, plus the CRITICAL `graph-only-query-path` policy rule that makes `ax_guard` block a write reintroducing a disk read. Rerun every layer with `.\scripts\gauntlet-graph-only.ps1`.

## Shared daemon (multi-client)

![ax daemon restart --help](/screenshots/cli-help-daemon-restart.png)

`ax serve --mcp` prefers a **per-project daemon**: the IDE process is a thin stdio proxy; one daemon owns `.ax/ax.db`. That lets several IDEs share one writer.

The daemon listens on a Unix socket (`.ax/daemon.sock`; when that path is too long, one in `$XDG_RUNTIME_DIR` on Linux or the temp directory otherwise) or, on Windows, a named pipe. Only when no socket can be bound does it listen on TCP `127.0.0.1` instead. A TCP daemon writes a random token to `.ax/daemon.json`, which is readable by its owner only, and every TCP client must send that token as its first line; any other first line (an HTTP request from a web page, for example) closes the connection before anything is answered or run. A failed accept, for example when the process runs out of file descriptors, is logged and retried; it never starts a second daemon in the same process.

All connected clients share the daemon's engine. It runs one request at a time and is released before the answer is written, so a client that stops reading its answers does not hold up the others. A client that has not taken an answer within 60 seconds is disconnected; its proxy reconnects.

When the daemon stops (an upgrade replaced its binary, it was restarted, it crashed), each proxy reconnects to the next daemon, or starts one, on the same stdio connection. Requests that were in flight get the JSON-RPC error `-32000` `ax daemon restarted; retry the call`; requests sent during the reconnect are delivered in order. A proxy on a newer `ax` build restarts an older daemon on its own binary; an older proxy attaches to a newer daemon. See [`ax daemon`](/reference/cli/#ax-daemon-path-statusstoprestart).

If the daemon cannot start when the client first connects, each client falls back to an **embedded** engine — concurrent writers then produce `database is locked` and agents enter **DEGRADED**. Recover with `ax daemon restart`, then restart MCP servers in the IDE. See [Troubleshooting](/troubleshooting/#mcp-hits-database-is-locked--agents-go-degraded).

## How agents should use it

![ax policy sync --help](/screenshots/cli-help-policy-sync.png)

ax *is* the pre-built search index. For "how does X work?", architecture, a flow ("how does X reach Y"), or where-is-X questions — and while editing code — an agent should answer with `ax_explore` and stop, typically with **zero file reads**, rather than re-deriving the answer with `grep` + `Read`. A direct ax answer is one to a few calls; a grep/read exploration is dozens.

**Prefer MCP ops over shell CLI.** When the ax MCP server is connected, agents must call `ax_sync`, `ax_index`, `ax_lsp`, `ax_ship`, `ax_policy_index`, `ax_remember` / `ax_recall` instead of running the matching `ax …` commands in a terminal. Shell CLI is reserved for `Mode: CLI` (MCP unreachable; the CLI gives full functionality, so this is not DEGRADED) or ops with no MCP tool (`install`, and in the full ax `upgrade`, `web`, `share`, `ship --watch`). IDE bootstrap files (`AGENTS.md`, `.cursor/rules/ax.mdc`, …) and the CRITICAL `prefer-mcp-ops` policy rule encode the same mapping. Both also say how a tool outside the default list is reached: through `ax_tool`, or by its own name where the client allows that.

The MCP server delivers this guidance to the main agent automatically, in the MCP `initialize` response (`server_instructions`). Because subagents and non-MCP harnesses never see that response, the installer also writes a short marker-fenced section into each agent's instructions file. Re-sync with `ax policy sync --fix` after upgrading ax.

## Project identity and context recovery

![ax notes lists the project memory notes and previews the preflight block for a prompt](/screenshots/cli-notes.png)

All tool calls validate `projectPath` (or `project_path`) against the server's
canonical initialized project before reading or writing state. Start a separate
server for another project. Explicit `session`, `context_epoch` and `window_id`
identifiers must be 1–128 ASCII letters, digits or `-_.:`. Private `__ax` transport
fields are ignored when supplied by clients.

The durable session and model context have separate lifetimes. Pass
`context_reset: true` to `ax_preflight` after compaction, or change `context_epoch`.
Required policy and working notes are resent; graph answers are retrieved afresh.
Where the agent's hook reported the compaction, the first preflight after it also
returns `<ax_recovery>`: the request the chat was on, what is open and its last turns.
Reconnects are cold even if an explicit epoch is repeated. Cursor hook continuity
requires a matching canonical project, window and recent timestamp. A legacy
unbound marker is diagnostic only.

`context.budgetTokens` in `ax.json` applies to the final text plus structured
metadata. Complete required blocks survive a budget smaller than their minimum;
`contextBudget` reports `requestedBudget`, `requiredMinimum`, `finalTokens`,
`overBudget`, and included/omitted block IDs. Optional blocks are never truncated
or acknowledged when omitted. The token count uses `o200k_base` when available,
and reports an estimate otherwise. It is not a provider billing measurement.

`policySources` identifies delivered policy scope, origin, source path and body
hash. Unchanged provenance is acknowledged within the context epoch; resets resend
it and metadata changes invalidate its acknowledgement. Call `ax_policy_index` with `action: "audit"` for the read-only inventory,
disk/database differences and items needing origin review. This audit chooses no
winning revision and does not share or delete imported content. Database mode
bootstraps an empty database, then preserves its authority; file-owned overrides
continue to refresh. Explicit import/index remains an intentional operation.

### Local budget advice

![ax budget reset --help](/screenshots/cli-help-budget-reset.png)

`ax_budget({})` (or `action: "check"`) returns the local budget decision (`allow`, `warn` or `deny`), the stored `settings` (`enabled`, `monthly`, `currency`, `usdPerEur`, `workingDays`, thresholds) and the month-to-date figures in `month` (`spentUsd`, `projectedUsd`, `budgetUsd`, `remainingUsd`, `usagePercent`, working days, `fxKnown`). A `deny` result advises the requesting integration; Ax does not intercept or block a provider API call.

`ax_budget({ action: "set", monthly, currency, usdPerEur, workingDays, enabled })` stores the budget in the project's `ax.json`, which overrides `~/.ax/config.json` for that project; other keys in the file stay. Give at least one field. `monthly` and `usdPerEur` must be positive numbers, `currency` is `USD` or `EUR`, `workingDays` a whole number from 1 to 23. Saving switches the budget on unless `enabled: false`, which switches it off and keeps the amount. The CLI equivalent is `ax budget set --project`. Remotely `ax_budget` needs the admin grant, and `set` counts as a change.

`ax_budget({ action: "reset" })` restarts budget counting from now. It stores `budget.resetAt` (Unix milliseconds) in the project's `ax.json` and changes no other key and no usage row. From then on `month.spentUsd`, `usagePercent`, `remainingUsd`, `projectedUsd` and the decision count only spend at or after that moment; `month.resetAt` gives the moment and `month.spentBeforeResetUsd` what is no longer counted. `settings.resetAt` is the stored value. `ax_budget({ action: "reset", undo: true })` removes it and succeeds when there is nothing to remove. A reset from before the current month is ignored. Both count as a change and need the admin grant. The CLI equivalent is `ax budget reset --project`.

### Model use and savings advice

![ax statusline --help](/screenshots/cli-help-statusline.png)

`ax_cost({"action": "limits", "range": "30d"})` returns the plan limits according to Claude, recorded by [`ax statusline`](/reference/cli/#ax-statusline): `current` (per window: `window`, `label`, `usedPercentage`, `resetsAt`, `capturedAt`, `model`, `resetPassed`), `history` (per window, `at` and `usedPercentage` of every reading in the range), `resets` (per window, the reset times that passed in the range), `compare` (`from`/`to` of Claude's current week, or the last 7 days with `basis: "last-7-days"` before the first reading; `claude`; `ax` with `calls`, `input`, `output`, `cacheRead`, `cacheWrite`, `tokens` and `tokensWithoutCacheRead` from the Claude Code transcripts in that window; `statuslineSessions` and `sessionsWithoutTranscript`), `threads` (`total`, `count`, `top` with `sessionId`, `title`, `titleSource`, `tokens`, `calls`, `share`, and `otherThreads`/`otherTokens`) and `statusline` (`state`: `ax`, `not-set`, `other`, `opted-out`). `range` is `24h`, `7d`, `30d` (default), `90d` or `all`. CLI: `ax costs limits`.

`ax_cost({})` and `ax_tool_economics({})` return two things. `usage` is this month's model use from the agent sessions recorded on this machine, the same data as `ax costs month`: `events`, `pricedEvents`, `unpricedEvents`, `sessionsMerged`, `currency`, `cost` (display currency), `costUsd`, `tokens` (`input`, `output`, `cacheRead`, `cacheWrite`; a count is `null` when no event carried it), `models` (`model`, `cost`, `unpricedEvents`) and `agents` (`agent`, `cost`). A budget reset does not change it. When the usage database cannot be read, `usage` is `null` and `usageError` gives the reason. `report` is one session of the Pi adapter (`sessionId` selects it), unchanged.

The call reads the agent transcripts first when the last read is more than 5 minutes old, and waits at most 4 seconds for that. `import` says what happened: `state` (`done`, `running` when the read is still going, `failed` with `error`), `at` (when the last read finished, Unix milliseconds, or `null`) and `sources`, one row per transcript folder with `agent` (`claude` or `cursor`), `dir`, `exists`, `transcripts` (files found) and `imported` (new or changed ones stored). `ax_cost({"import": true})` reads them now and waits up to 120 seconds; from ax-admin that call is recorded as an operation. Claude Code transcripts are read from `CLAUDE_CONFIG_DIR/projects` when that variable is set, else from `~/.claude/projects`.

`savings` is what graph answers saved this project this month, from its call log: `calls`, `graphCalls`, `callsWithSavings`, `cliCalls`, `tokensSaved`, `withoutAxTokens` and `sentTokens` (graph calls only), `costSavedUsd` (the saved tokens at the input price of `referenceModel`) and `topTools` (the three most called tools). When the call log cannot be read, `savings` is `null` and `savingsError` gives the reason.

`ax_optimization_advice({})` returns `report.items`, most avoidable tokens first. Each item has `label` (the tool that was called), `alternative`, `calls`, `tokens`, `estimated_reduction_percent`, `source` (`read-guard`, `agent-runtime` or `call-log`), `rule`, `advice` (one sentence), `avoidable_tokens` and `measured` (false when no size was recorded, so the token figures say nothing). `report.total_estimated_avoidable_tokens` is the sum. Call-log advice covers the last 30 days of this project: `large-answer` for successful answers over 2,000 tokens and `failed-calls` for a tool with three or more failed calls. When the call log cannot be read the stored advice is still returned and `callLogError` gives the reason. Configure thresholds and inspect assumptions in the [budget guide](/guides/budget/).
