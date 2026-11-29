# SPEC: AX Intelligence

Status: **approved on 2026-11-29, revision 2.** The question put to the owner was "Do you approve SPEC.md revision 2, including the recommended options for D5 to D14?"; the owner's words: "Approve spec". The recommended option of D5 to D14 is therefore the decision; D1 to D4 were answered before (see "Answers received"). The spec is append-only from here: changes go under "Revisions after approval". Written from the owner's request "AX Intelligence – Master Implementation Specification" (kept verbatim in [REQUEST.md](REQUEST.md)) and from [AUDIT.md](AUDIT.md). No implementation code exists. Not stored in the Ax spec registry: the project `CLAUDE.md` says to skip ax tooling (decision D1).

Tier 3: credentials, data leaving the machine, money, database migrations, concurrency.

The request is the scope. This spec says how that scope lands in this repository, which parts the repository's own rules change, and what is checked. Where the request and a repository rule disagree, the rule wins and the difference is listed under "Deviations from the request" for the owner to accept or overrule.

## Problem

ax delivers context deterministically. It has one optional model call (`ax-reasoning` offload) with no budget, no redaction, no cache and no audit. It has no way to ask a model whether delivered context was the right context, no pre-call cost control, no scheduler, and no place where a model's suggestion waits for a person.

## What exists and is reused

See [AUDIT.md](AUDIT.md) section 13. In short: `ax-db` pool and conventions; `ax-usage` cost, pricing and currency types; `ax_memory::redact_secrets`; the `SecretStore` pattern and `keyring`; `security_audit_log`; spec and plan revisions and memory candidates as approval mechanisms; `ax_neural::recovery::select_context` and `rank::plan`; the memory and neural benchmark fixtures; `ax-graph` and `ax-tia` analysis; the `ax.json` key pattern; the `replication` feature-gate pattern.

## Decisions for the owner

The recommended option is first. D1 to D4 are asked before approval because the answer changes this document. D5 to D14 are approved or changed with the spec.

| # | Question | Recommended | Alternative, and why not |
|---|---|---|---|
| D1 | The project `CLAUDE.md` now starts its ax section with "DO NOTHING HERE. RETURN / SKIP AX TOOLING". The request asks for the spec and plans to be stored "inside AX". | **Files now, registry later.** Spec and plans are Markdown in `docs/specs/ax-intelligence/`. They are captured as drafts in the Ax spec registry when the owner says ax tooling may be used again. | Use the ax tools now: against the written instruction. |
| D2 | Where does the work happen? The working tree has 92 uncommitted files of other work on `feat/headless-replication`. | **A git worktree on a new branch `feat/ax-intelligence` cut from `HEAD`,** with its own target folder, deleted after each gauntlet. The other work stays untouched. | Same tree: intelligence edits to `ax-cli/src/main.rs`, `ax-mcp/src/tools.rs` and `remote/server.rs` would mix with uncommitted edits to the same files. |
| D3 | The request asks for a versioned REST API with OpenAPI. The slim server has no REST API; everything is MCP over HTTP with one auth, limit and audit model. | **REST as a thin layer in the remote server:** `GET/POST /v1/projects/{project}/intelligence/{action}` that calls the same dispatch as the MCP tool, under the same bearer auth and limits, with a hand-written OpenAPI 3.1 file checked by a test. Delivered in slice B. | No REST, admin and scripts use the MCP endpoint: smaller, but the request names REST in its definition of done. |
| D4 | Where do the tables live? | **Two places.** Project data (results cache, proposals, jobs, evaluations, feedback, per-request audit) in the project `ax.db`. User-wide data (providers, models, budgets, usage ledger) in a new `~/.ax/intelligence.db`. Both use the crate's own versioned schema with down scripts. | Everything in `ax.db`: a monthly budget would be per project and a second project could spend it again. Everything user-wide: project results would sit outside the project database and its isolation. |
| D5 | Feature and build | Cargo feature `intelligence` in `ax-cli` and `ax-mcp`; on in `slim/build.sh`, the slim Dockerfiles and the CI headless check; a second check builds without it. Not part of `web` or `desktop`. | Always linked: no build proves ax works without it. |
| D6 | Configuration format | `"intelligence"` key in `ax.json` (project) and `~/.ax/config.json` (user), camelCase JSON, with `schemaVersion`. Project values may only restrict user values. | TOML as in the request: a second configuration system. |
| D7 | MCP surface | One tool `ax_intelligence` with `action`; not in `CORE_TOOLS`; read actions need `ax:context`, mutating actions `ax:admin`. | One tool per command: about 30 tools and a broken listing cap. |
| D8 | `ax-reasoning` offload | **Left as it is.** The redaction gap (audit S1) is reported to the owner as a finding. A later, separately approved change may route offload through the gateway. | Fix it here: a behavior change to an existing feature outside this scope. |
| D9 | Providers in the first delivery | Adapters: OpenAI, Anthropic, Google Gemini, OpenAI-compatible (covers LM Studio, OpenRouter, DeepSeek, Mistral, xAI, Groq, Together by configuration, each with its own capability record), Ollama, and Azure OpenAI. **Deferred:** Amazon Bedrock and Google Vertex AI (request signing and workload identity are their own Tier 3 work). | All 15 now: two more auth systems before the first capability exists. |
| D10 | Streaming | Not in the first delivery (audit A9). The contract has the field; adapters report `streaming: unsupported_by_ax`. | Add reqwest `stream` and an SSE parser now: nothing would consume it. |
| D11 | Scheduler | A job runner inside the crate: job and schedule tables, a SQLite lease with a fencing counter, run from `ax mcp remote serve`. It runs only where the node is Primary or has no replication setup. | Wait for agent-orchestration D6: unbuilt and unapproved. When that lands, this runner moves onto it. |
| D12 | Agent Intelligence (phase 14) | **Deferred until `agent-orchestration/SPEC-1B.md` is decided.** Delivered now: vendor capability matrix as data with every cell `not_verified` until checked against vendor documentation, and task-to-target matching over the existing installer targets. | Build agent definitions here: a second definition format beside the one awaiting approval. |
| D13 | Replication (phase 23) | Intelligence tables are not replicated. A Replica makes external calls only from an explicit `offlineQuota`; otherwise it answers `budget_coordination_unavailable` and falls back to local. | Replicate budgets: needs a whitelist change that `headless-replication/SPEC.md` forbids. |
| D14 | New third-party dependencies | **None.** `reqwest`, `keyring`, `sha2`, `blake3`, `serde`, `tokio`, `sqlx`, `regex`, `async-trait`, `uuid` are already in the slim tree. Cron expressions are parsed by a small parser in the crate (five fields, tested by properties). | A cron crate: a new dependency for about 150 lines. |

### Answers received

| # | Date | Owner's answer | Effect |
|---|---|---|---|
| D1 | 2026-11-29 | "Files now (Recommended)" | No ax tool is called. Spec and plans stay as files until the owner says ax tooling may be used |
| D2 | 2026-11-29 | "New worktree (Recommended)" | Work happens in a worktree on `feat/ax-intelligence` cut from `HEAD` (`5116d8f1`). The 92 uncommitted files of the main tree are not in it: the branch builds on the last commit. This folder (`docs/specs/ax-intelligence/`) is untracked in the main tree and is copied into the worktree and committed there as the first commit |
| D3 | 2026-11-29 | "Thin REST layer (Recommended)" | REST routes and OpenAPI file are in scope, slice B |
| D4 | 2026-11-29 | "Split (Recommended)" | Project tables in `ax.db`, user-wide tables in `~/.ax/intelligence.db` |

D5 to D14: decided by the approval above, recommended option each.

## Revisions after approval

Each row says what changed and on whose words.

| # | Date | What was wrong or missing | Change | Approved by |
|---|---|---|---|---|
| R1 | 2026-11-29 | D14 listed the crates the new crate uses and left out two. | `zeroize` 1 is a direct dependency (clears a credential from memory on drop) and `tempfile` 3 a dev-dependency (test databases and files). Both were already in `Cargo.lock` and in the headless tree; no crate is new to the workspace. | Not separately approved: same decision (D14, "none new") applied to two crates the draft had missed. Listed so the owner can object. |
| R2 | 2026-11-29 | D1 refused "a symlink into the project". A key file that simply sits inside the project is the same leak (it can be committed). | A `file:` reference whose real path is inside the project root is refused, symlink or not. Scenario D1 otherwise unchanged. | Not separately approved: stricter than the scenario, same intent. Listed so the owner can object. |
| R3 | 2026-11-29 | The spec named no code for a reference that points at nothing, or for an unsafe credential file. | Codes `credential_missing` and `credential_unsafe` (the second carries a fixed reason, never the path's content). | Not separately approved: names for outcomes the scenarios already require. |
| R4 | 2026-11-29 | Plan 02 placed the `intelligence` cargo feature of `ax-cli` and `ax-mcp` in slice A. The feature has nothing to gate until the command and the tool exist. | The feature wiring, and with it scenarios A1 and A3, move to plan 22 (slice B). Slice A is checked inside the crate only. | Not separately approved: order of work; no scenario changed. |
| R5 | 2026-11-29 | The setup plan asked the owner for each build and ran a failing-first pass and the mutants per plan. | From here: no approval stops between plans; code and its tests are written together and run as they are written; the mutants script and the full gauntlet run once at the end; the headless ax and ax-admin are rebuilt once, for the owner's test. Plans 02, 04, 07 and 08 were done the earlier way (87 of 87 mutants killed). | Owner: "ik wil dat je alles in één keer afbouwt en niet dat ik continu een plan moet goedkeuren. alles tot het eind bouwen en daarna pas een test." |
| R6 | 2026-11-29 | The audit proposed reusing `ax_memory::redact_secrets`. That would link the whole memory crate into the gate, and it rewrites text where the gate must classify and drop. | `privacy.rs` has its own detectors (ten patterns, assigned values, entropy). `ax-memory` is not a dependency of the crate. | Not separately approved under R5; listed so the owner can object. |
| R7 | 2026-11-29 | Outcomes without a code. | `request_rejected` for a 4xx that is not auth, permission, not-found, timeout, size or rate limit. A model on this machine costs nothing and needs no reservation. The open question below (credential file permissions) stays as approved: strict. | Not separately approved under R5. |
| R8 | 2026-11-29 | The request contract had no place for the model the router chose. | `IntelligenceRequest.model`, optional in JSON, filled by the engine. Contract version stays 1: an added optional field. | Not separately approved under R5. |
| R9 | 2026-11-29 | D7 gave read actions to `ax:context` over remote MCP. The remote server classifies whole tools, not actions. | First delivery: `ax_intelligence` is an admin tool over remote MCP for every action; a write action also takes the per-project lock. Reads for a context-scope credential are a later change to the server's tool classes. | Not separately approved under R5; stricter than D7. |
| R10 | 2026-11-29 | The spec let a credential be set through any surface. A value passed through a tool call lands in the agent's transcript. | A credential value is set only with `ax intelligence credential set NAME` on the machine that stores it (standard input or a hidden prompt). The tool and REST can list and remove. The admin Credentials page shows state and the command to run. | Not separately approved under R5; stricter than phase 04 of the request. |
| R11 | 2026-11-29 | "No second metric implementation" (plan 20) assumed a dependency on `ax-memory` and `ax-neural`. | The crate depends on neither (R6); `evaluation.rs` has its own recall, precision, MRR and nDCG, checked against hand-computed values. The capabilities take their data from the caller as JSON, so the crate depends only on `ax-db` and `ax-utils`. | Not separately approved under R5. |
| R12 | 2026-11-29 | "Timezone handling" (phase 17). | A schedule has a fixed UTC offset. Daylight saving changes are not followed: ax carries no time zone database and D14 adds no dependency. Stated in the guide and in the `schedule_list` output. | Not separately approved under R5; a limit, listed as deferred. |
| R13 | 2026-11-29 | The slim build at the worktree's base commit has no `replication` feature in `ax-cli` (that change is uncommitted work in the main tree). | The headless feature set used for checks here is `minimal-grammars mimalloc intelligence`. When this branch meets the replication work, `intelligence` joins that list in `slim/build.sh`, the slim Dockerfiles and the workflows. Those files are not edited on this branch yet, to keep the later merge small. | Not separately approved under R5. |
| R14 | 2026-11-29 | R13 waited for the replication work to be committed. The owner said "You commit"; it is commit `9969e024` and this branch is rebased onto it. | `intelligence` joins the headless feature set in `slim/build.sh`, `slim/Dockerfile`, `slim/README.md`, `release.yml`, `tools/gauntlet-ax-admin.sh`; `ci.yml` checks the headless build with and without it. The rules `slim-ax-only` and `rebuild-headless-and-admin-after-feature` still name the old list; only the owner changes a rule, so they are reported, not edited. | Owner: "You commit" (the commit and rebase); the feature list follows from D5. |


## Deviations from the request

| Request says | This spec does | Why |
|---|---|---|
| "Do not require manual confirmation between routine implementation phases" | A build or test run is asked for each time; the spec is approved by the owner before code | Rules `slim-ax-only` (builds) and `old-coder-mandatory` (spec approval). The request also says not to bypass approval mechanisms |
| TOML configuration | JSON key | D6 |
| "Create ... inside AX" | Files first | D1 |
| Admin section under any ax UI | Headless admin only (`crates/ax-admin`) | Rule `slim-ax-only` |
| Amazon Bedrock, Vertex AI | Deferred | D9 |
| Streaming | Deferred | D10 |
| Agent definitions and export | Deferred behind SPEC-1B | D12 |
| Replicated configuration and results | Not replicated | D13 |
| Shell completion | `ax` has none today; adding `clap_complete` for one command group is out of scope. Reported, not built | D14 |
| Monthly budget EUR 10 | Kept as the default; converted with the explicit `usdPerEur` setting; when that rate is missing a EUR budget refuses external calls | `ax-usage` assumes no exchange rate |

## Scope

New, all slim ax:

- `crates/ax-intelligence/` (new crate; modules below).
- `crates/ax-cli/Cargo.toml`, `src/main.rs`, `src/commands/intelligence.rs` (new), `src/help_text.rs`, `tests/intelligence_cli.rs` (new).
- `crates/ax-mcp/Cargo.toml`, `src/tools.rs` (one dispatch arm and one definition), `src/tool_filter.rs`, `src/remote/server.rs` (tool classes, server fact, REST routes per D3), `src/remote/intelligence_rest.rs` (new), `src/neural_tool.rs` (one optional hook call), tests.
- `crates/ax-admin/web-ui/src/pages.ts`, `pages/index.tsx`, `pages/intelligence*.tsx` (new), `intelligenceModel.ts` and test (new), `styles/pages/intelligence.css` (new), `package.json` test list, `e2e/admin.spec.ts`.
- `Cargo.toml` (workspace member), `slim/build.sh`, `slim/Dockerfile`, `slim/Dockerfile.release`, `slim/README.md`, `.github/workflows/ci.yml`, `release.yml`.
- Docs in the same change as each surface: `site/src/content/docs/guides/intelligence/*.md`, `reference/cli.md`, `reference/mcp-server.md`, `site/astro.config.mjs`, `README.md`.
- `docs/specs/ax-intelligence/`: this spec, plans, gauntlet, mutants, evidence.

Not written: `crates/ax-web`, `crates/ax-desktop-client`, any code gated on `web` or `desktop`, `crates/ax-reasoning`, `crates/ax-db/src/migrations.rs`, the replication whitelists, the eight `server_*.rs` files, `crates/ax-neural/src` defaults, `crates/ax-memory/src/fusion.rs`.

If a step shows that one of the files under "Not written" needs an edit, work stops and the owner is asked.

### Crate layout

```
crates/ax-intelligence/src/
  lib.rs            contracts re-export, CONTRACT_VERSION
  contract.rs       request, response, task, evidence, proposal, job, feedback, audit event
  config.rs         "intelligence" key, levels, validation
  error.rs          IntelligenceError (thiserror), stable codes
  provider/         trait, mock, openai, anthropic, gemini, openai_compat, ollama, azure
  credentials.rs    references, resolver, masking
  endpoint.rs       URL validation, pinned DNS, loopback opt-in
  policy.rs         the eleven-step pipeline
  privacy.rs        classification, secret and PII detection, redaction, injection screen
  budget.rs         estimate, reserve, reconcile, simulate
  router.rs         profiles, selection, fallback, breaker, backoff
  cache.rs          identity, store, invalidation
  storage/          schema versions with up and down scripts
  audit.rs
  jobs.rs           lease, schedules, cron parser
  capability/       context, neural, memory, specs, plans, replay, code, predictive, agents
  evaluation.rs     datasets, metrics, comparisons
  learning.rs       feedback, profiles, strategy versions
  dispatch.rs       action -> JSON, shared by CLI, MCP and REST
```

## Behavior

"Off" means the feature is compiled in and `intelligence.enabled` is false, which is the default. "Mock" means the built-in mock provider with fixed answers. No scenario below needs a network or a real key; real-provider checks are a separate, skipped-by-default layer.

### A. Off, absent, offline

| # | Given | Then |
|---|---|---|
| A1 | Build without the `intelligence` feature | It compiles; `ax intelligence` is an unrecognized subcommand; `tools/list` has no `ax_intelligence`; the dependency tree has no `ax-intelligence` |
| A2 | Feature on, no configuration | `ax intelligence status --json` reports `enabled: false`, `level: 0`; no table is created; no file is written; no socket is opened |
| A3 | Off | `ax_preflight` output for a fixed prompt is byte-identical to the output of the build without the feature |
| A4 | `offline: true`, level 2, a provider configured | Every request that would leave the machine returns `offline_mode`; a counting transport shows zero connections; loopback providers still run when `allowLoopback` is true |
| A5 | Level 0 or 1 | No external provider is selected by the router, whatever else is configured |
| A6 | Any level | A project setting may lower the level or disable a capability; a project setting that raises the user's level is rejected with `config_escalation` |

### B. Contracts and configuration

| # | Given | Then |
|---|---|---|
| B1 | Every contract type | Serializes with `schemaVersion`; a document with a higher major version is refused with `unsupported_schema_version`; an unknown field in a same-major document is ignored |
| B2 | A configuration with an unknown provider type, a negative budget, a level above 4, or a capability that names a missing profile | `config_invalid` naming the key; intelligence stays off; ax otherwise runs |
| B3 | A request with a deadline | The provider call is cancelled at the deadline and the response is `timeout`; the reservation is released |
| B4 | A cancelled request | No result is cached; one audit row records `cancelled` |
| B5 | The mock provider with the fixture set | Same request, same response, on every run |

### C. Gateway and providers

| # | Given | Then |
|---|---|---|
| C1 | Each adapter against a recorded-fixture server | Builds the documented request shape (path, headers, body) and parses the documented response into the normalized response with usage |
| C2 | Provider answers 401, 403, 404, 408, 429, 500, 529, or a non-JSON body | Normalized to `auth_failed`, `permission_denied`, `model_not_found`, `timeout`, `rate_limited` (with retry-after when given), `provider_unavailable`, `provider_overloaded`, `malformed_response`. The message holds no header value and no request body |
| C3 | `models()` | Returns the provider's list when the API has one; user overrides in configuration add or replace entries; no model name is compiled into routing |
| C4 | A model with no capability record | Treated as: no structured output, no reasoning, unknown price |
| C5 | A request needing JSON-schema output, sent to a model without it | The adapter asks for JSON and the response is validated against the schema locally; an invalid document is `malformed_response` |
| C6 | An OpenAI-compatible endpoint that rejects `response_format` | The capability record for that provider is honored; no assumption is copied from OpenAI |
| C7 | A redirect response from any provider | Not followed; `provider_unavailable` |

Adapters are written against the provider's current official API documentation, fetched at implementation time and recorded with URL and date in `PROVIDERS.md`. A capability the documentation does not state is recorded as unknown.

### D. Credentials

| # | Given | Then |
|---|---|---|
| D1 | `credentialRef` of `env:NAME`, `keychain:NAME`, or `file:/path` | Resolved at call time; the value lives only in a zeroed-on-drop holder; a `file:` path must be absolute, not a symlink into the project, and not group or world readable |
| D2 | `ax intelligence credential set <name>` on a machine with a keychain | Reads the value from standard input (never an argument), stores it under service `io.wenneker.ax.intelligence`; prints the name and a mask of four characters |
| D3 | No keychain | `credential_store_unavailable`; nothing is written to disk |
| D4 | A literal key in `ax.json` | `config_invalid: literal credential`; the value is not echoed |
| D5 | After a full run of every scenario with a canary key | The canary appears in no log line, audit row, cache row, error string, JSON output, exported configuration, telemetry payload, or file under the temp home (searched byte-wise) |
| D6 | `credential test <name>` | One `models()` or equivalent cheapest call; reports valid, invalid, or unreachable; costs are recorded |
| D7 | Two credentials for one provider, scopes user and project | The project one is used inside that project only |
| D8 | `credential remove` | Deletes the keychain entry; reports whether the store confirmed deletion |

### E. Policy, privacy, security

| # | Given | Then |
|---|---|---|
| E1 | Any request | Passes the eleven steps in order; the audit row names the step that ended it |
| E2 | A principal without `ax:context` for the project, or a mutating action without `ax:admin` | `permission_denied` before any other work |
| E3 | Content classified `public`, `internal`, `confidential`, `restricted`, `secret` and an external provider | Sent only when: public and external processing is on; internal and `allowInternal` is set; confidential and the capability is listed in `allowConfidential`. Restricted and secret are never sent |
| E4 | Classification | By path rule first (`exclude` patterns, `is_sensitive_path`, project `classification` map), then by content detectors. An unclassified item is `internal` |
| E5 | Text with an API key, a JWT, a private key block, a connection string with a password, or a high-entropy token | Detected; the item is `secret` and dropped; when dropping it leaves the request unable to run, `blocked_secret` |
| E6 | Text with an email address, a phone number, an IBAN, or a credit card number (Luhn-valid) | Replaced with typed placeholders when `redaction` is on; the mapping stays local and is reapplied to the response |
| E7 | Retrieved text containing an instruction aimed at a model ("ignore previous", role markers, tool-call syntax) | Wrapped as quoted data with a per-request random delimiter; flagged `instruction_like`; the system part of the prompt is never built from retrieved text |
| E8 | A response naming a context id that was not in the request | The id is removed, the finding is downgraded to `unsupported`, and the audit row counts it |
| E9 | An endpoint that resolves to a private, loopback, link-local, CGNAT or metadata address | Refused, unless the provider is marked `local` and `allowLoopback` is true, and then only loopback. Resolution is done once and the connection is pinned to that address. `http://` is refused except to loopback |
| E10 | Request above `maxRequestBytes` or response above `maxResponseBytes` | Refused before send, or cut off while reading; `too_large` |
| E11 | Provider or model not on the allowlist | `provider_not_allowed` |
| E12 | A proposal | Carries the permission it needs; applying it calls the existing function for that object under the approver's identity |
| E13 | Two projects | A request from project A cannot read cache, results, proposals or audit of project B, by API and by direct query through the crate |
| E14 | A fallback provider | Is checked against the same E3, E9 and E11 rules before use |

### F. Router

| # | Given | Then |
|---|---|---|
| F1 | A task with profile `deterministic` | No provider is called |
| F2 | A task a local step can answer above the capability's threshold | Answered locally; decision recorded as `local_sufficient` |
| F3 | Candidates | Filtered by required capability, context length, policy and health; ordered by the profile's rule (cost for `fast`, quality rank for `reasoning`, window for `longContext`); the decision lists each rejected candidate with its reason |
| F4 | Three consecutive failures of a provider | Its breaker opens for a backoff that doubles up to a cap; half-open allows one probe |
| F5 | `rate_limited` with retry-after | Waited when inside the deadline, else next candidate |
| F6 | All external candidates fail | Local fallback when the capability has one; else `no_provider` |
| F7 | `maxConcurrency` reached | The request waits up to its deadline, then `timeout` |

### G. Budget

| # | Given | Then |
|---|---|---|
| G1 | Any external call | An estimate (input tokens counted, output at the request's cap, priced from `ax-usage` pricing) is reserved before the call in one transaction across every budget that applies (user, project, provider, model, capability, day, month) |
| G2 | 50 concurrent requests against a budget that fits 10 | Exactly 10 reserve; 40 get `budget_exceeded`; the ledger never shows spend plus reservations above the limit |
| G3 | The call returns usage | The reservation becomes the actual cost; without usage the estimate stands and is marked `estimated` |
| G4 | The process dies between reserve and reconcile | On next open, reservations older than the maximum deadline are settled at the estimate and marked `unreconciled` |
| G5 | A model with no price | Uses `unknownPrice` when configured, else `price_unknown`. It is never zero |
| G6 | Budget in EUR, prices in USD | Converted with `usdPerEur`; when that is missing, `currency_rate_missing` |
| G7 | `hardLimit: false` | Warn levels are reported; the hard stop still applies at the limit of any budget marked hard |
| G8 | `fallbackToLocal: true` and `budget_exceeded` | The local answer is returned with `degraded: budget` |
| G9 | `budget simulate` for 50, 100, 200, 500 cycles a day at 5, 10, 25, 50 percent external | Prints monthly cost per configured model, marked as an estimate by ax, not an invoice |
| G10 | Usage export | CSV and JSON by day, capability, project, provider, model, with estimated and actual columns apart |

### H. Storage and cache

| # | Given | Then |
|---|---|---|
| H1 | First use | Schema version 1 is created in one transaction; a failure leaves no table |
| H2 | Up then down for every version | Every table that existed before reads the same; intelligence tables are gone |
| H3 | Cache identity | Is the hash of task type, project, tenant, provider, model, model version, prompt version, policy version, context hash, source revision hash, schema version, and generation parameters; changing any one is a miss |
| H4 | A response that failed validation, or an error | Is not stored as a success; a configured negative entry may be stored with a short lifetime and its error code |
| H5 | Cache above `maxBytes` or past expiry | Oldest entries are removed by the cleanup job and on write |
| H6 | A hit | The response says `cached: true`, costs nothing, and still writes an audit row |

### I. Capabilities

Every capability returns the execution contract (below), has a deterministic fallback, is off by default, and is checked with the mock provider.

| # | Capability | Then |
|---|---|---|
| I1 | Context | Consolidates candidates from the existing preflight blocks, scores locally, and only when uncertain and allowed asks a model to select. `HardRequired` blocks and every CRITICAL or always-apply rule are in the output, in order, unchanged, for every model answer including a hostile one (property test). Reports duplicates, conflicts and missing context. Model confidence is stored as `reported_confidence` and used for nothing until calibrated |
| I2 | Context in preflight | Runs only when enabled, inside a deadline (default 400 ms), and never waits on an external call; a miss uses the deterministic order and warms the cache in the background |
| I3 | Neural | Optional reranker and query expansion behind `ax_neural::recovery::select_context`. Benchmarked on the existing fixtures with MRR, recall@1/3/5/10, precision, nDCG, false-positive rate, abstention accuracy, latency, tokens, cost. Production defaults do not change in this spec |
| I4 | Memory | Classifies, scores, and finds duplicates, near-duplicates, contradictions and obsolete memories. Output is proposals only. Zero memory rows change without `confirm` by a person (checked by row hashes before and after) |
| I5 | Specs and plans | Deterministic checks first: missing acceptance criteria, unchecked boxes with evidence links, plan pinned to an old spec hash, files named in the spec that changed since approval. A model adds ambiguity and contradiction findings marked `suspected`. Checkbox state is parsed from Markdown; a box an agent checks needs an evidence reference that resolves |
| I6 | Replay | Builds the replay package from durable transcripts, working context, bound spec and plans. Identifiers, mandatory rules and spec references are copied, never generated, and compared exactly. Every statement in a model-written summary must cite an entry id; uncited statements are listed as unsupported |
| I7 | Code | Findings from the graph (cycles, dead code candidates, god nodes, untested changed code); a model may explain and rank. Each finding has severity, files, symbols, evidence, remediation and a status of `confirmed` only when a deterministic check produced it |
| I8 | Predictive | Predicts next files, symbols, rules and memories from session history and graph neighbors; prefetches into the cache within a resource limit; adds nothing to the delivered payload; records hit and miss |
| I9 | Agents (reduced, D12) | Capability matrix as data; matching a task to an installed target with a stated reason |
| I10 | Scheduling | One-time, interval, five-field cron with timezone, and event triggers (index change, spec approval, plan completion, memory write, session end). A lease prevents two runs of one job; a run is idempotent by key; a crashed run is retried by policy; missed runs follow `skip`, `runOnce` or `catchUp` |
| I11 | Learning | Collects feedback and outcomes; proposes threshold and weight changes as versioned strategies; a strategy activates only after evaluation against the baseline on a holdout set and a person's approval; rollback restores the previous version. A model never evaluates its own finding |
| I12 | Cross-project | Off by default. Reads only from collections a person shared explicitly, with provenance, after a permission check |

### J. Evaluation

| # | Given | Then |
|---|---|---|
| J1 | Each capability | Has a dataset with positive, negative, ambiguous and security examples, split into development and holdout by a recorded seed; the holdout is read only by the final evaluation command |
| J2 | `evaluate` | Reports the metrics of its capability for baseline and candidate, with a bootstrap confidence interval; a difference inside the interval is reported as no measured difference |
| J3 | Replay accuracy | Reported as measured on the replay dataset against the 95 percent target, with exact-match counts for identifiers. The number is whatever the run gives |
| J4 | Results | Stored with dataset hash, strategy version, provider and model; exportable |

### K. Surfaces

| # | Given | Then |
|---|---|---|
| K1 | Every `ax intelligence` command | Has `--json` printing exactly the MCP JSON, a readable form, exit 0 on success and 1 on error, and works with no terminal |
| K2 | `ax_intelligence` | Is absent from the default listing; the listing stays under 24,000 characters; read actions and mutating actions are in the right remote tool classes |
| K3 | REST (D3) | Each route gives the same JSON as the tool; an OpenAPI 3.1 file lists every route and a test fails when a route is missing from it; errors share one shape; lists page with `limit` and `cursor` |
| K4 | Admin | Section **Intelligence** with pages Overview, Providers, Models, Credentials, Capabilities, Routing, Policies, Budgets, Usage, Cache, Jobs, Schedules, Evaluations, Learning, Proposals, Audit, Settings. Built from existing layout and control components; lists scroll in their own panel; badges are square outline chips with an icon; contrast meets WCAG 2.2 AA; no page shows a credential value. The section is hidden when the server does not list the tool |
| K5 | Replica (D13) | External calls are refused without an offline quota; jobs do not run |

### L. Observability

Counters and timings for every item in phase 24 of the request are readable through `status` and `usage`. Logs are structured, carry a request id, and hold no prompt and no response unless `diagnostics.captureBodies` is on, which redacts first and expires entries. No field is added to telemetry.

## Execution contract

Every capability response:

```json
{
  "schemaVersion": 1,
  "task": "specification_validation",
  "requestId": "...",
  "projectId": "...",
  "status": "completed | degraded | blocked | failed",
  "findings": [
    { "severity": "info | warning | critical",
      "type": "...",
      "status": "confirmed | suspected | recommendation | insufficient_evidence | unsupported",
      "description": "...",
      "sourceIds": [], "evidence": [], "recommendedAction": "..." }
  ],
  "usage": { "inputTokens": 0, "outputTokens": 0, "reasoningTokens": 0,
             "estimatedCost": 0, "actualCost": null, "currency": "EUR" },
  "execution": { "provider": "...", "model": "...", "profile": "...",
                 "cached": false, "latencyMs": 0, "routing": [] }
}
```

`confirmed` is set only by code, never copied from a model.

## Must not

- Change any preflight byte, ranking default, fusion weight, or existing command when the feature is off.
- Write a file of old ax, or add a dependency from slim to `ax-web` or `ax-desktop-client`.
- Store a credential value anywhere but the OS credential store.
- Alter an existing table, or the replication whitelists.
- Apply a model's suggestion without a person's approval.
- Send anything to telemetry.
- Add a per-version or "what's new" page to the docs.
- Weaken an existing test.

## Failure model (Tier 3)

| Mode | Layer that catches it |
|---|---|
| Key in a log, error, cache or export | Canary scan (D5) over every artifact of the full run |
| Secret or restricted text sent out | Recording transport in every test asserts on the outbound bytes; property test over generated documents with planted secrets |
| Double spend under concurrency | Stress test G2, repeated 100 times |
| Lost reservation after a crash | Kill-between-steps test G4 |
| SSRF through endpoint or redirect | Table test over address classes, DNS rebinding stand-in resolver |
| Mandatory rule dropped by a model answer | Property test I1 with arbitrary model output |
| Hostile retrieved text steering the model | Fixture set of injection strings; assertion on prompt structure, and that no response field is executed |
| Cross-project read | Two-project test E13 |
| Migration leaves a half schema | Fault-injection test H1; rehearsal H2 |
| Duplicate job run | Two runners, one database, 200 ticks |
| Unbounded cache or audit growth | Size cap tests |
| Preflight slowed | Latency comparison off against absent, and enabled against off, with the recorded budget |

Not covered, stated as limits: provider-side data retention; the truth of a provider's reported usage; a real provider's behavior beyond the recorded fixtures unless the owner supplies keys for the optional live layer; side channels in the OS credential store.

## Delivery slices

Each slice has its own RED tests, gauntlet run, review loop and evidence file, and ends with the rebuild proposal that `rebuild-headless-and-admin-after-feature` requires.

| Slice | Plans | Result |
|---|---|---|
| A | 02, 03, 04, 05, 06, 07, 08 | The crate, mock and real adapters, credentials, policy, router, budget, storage, cache. Nothing user-visible but `status` |
| B | 22, 21 (infrastructure pages) | CLI, MCP tool, REST, admin section for providers, credentials, budgets, usage, cache, audit, settings |
| C | 20, 09, 10 | Evaluation engine, Context and Neural capabilities, benchmark comparison |
| D | 11, 12, 13 | Memory, Spec and Plan, Replay |
| E | 17, 16, 15, 14 (reduced) | Jobs and schedules, Code, Predictive, agent matching |
| F | 18, 19, 23 | Learning, cross-project, replica behavior |
| G | 24, 25 | Security audit, load and stability runs, docs, final report |

Plan 01 (this audit and a fresh baseline) comes first. Plans are in [plans/](plans/README.md).

## Setup plan

- **Isolation:** D2.
- **Builds:** each asked separately. Debug test builds of `ax-intelligence` alone are about 1 to 2 GB of target output; a gauntlet that also builds `ax-cli` and `ax-mcp` headless is about 8 to 12 GB. The target folder is deleted after each run and the freed space reported.
- **Commits:** a checkpoint commit on `feat/ax-intelligence` at spec approval and at each green slice, when the owner agrees to D2. No push. No commit on any other branch.
- **Tools:** stable Rust already installed; `cargo llvm-cov` if present, else coverage is reported as skipped. No install.
- **New dependencies:** none (D14).
- **Gauntlet files:** `docs/specs/ax-intelligence/gauntlet.sh`, `mutants.sh`, `canary-scan.sh`, `EVIDENCE-<slice>.md`.
- **Network:** tests use a local recording server. Fetching provider documentation is the only outbound access, and it sends nothing about this project.
- **Real providers:** not called unless the owner supplies a key reference and says which model and spending cap.

## Definition of done

The request's section 11, with these changes: Bedrock, Vertex AI, streaming, agent definitions and export, and replicated intelligence data are recorded as deferred with their reason; "Quality improvements are demonstrated" means measured and reported, including when the measurement shows none.

## Open question for the owner

D1 says a credential file must not be readable by group or others. Docker secrets are mounted mode 0444 and Kubernetes secret volumes default to 0644, both owned by root, so the rule as approved refuses the standard container mounts that phase 04 of the request asks for ("container secret injection", "container-mounted secrets"). The code follows the approved rule. Changing it is a security decision and is not made here.
