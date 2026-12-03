# SPEC-02: agent orchestration as an optional module, with its settings

Master spec: [SPEC.md](SPEC.md) (N2, N3). Plan: [PLAN-02.md](PLAN-02.md). Evidence: [EVIDENCE-02.md](EVIDENCE-02.md).

Status: **implemented in the working tree.** Scope comes from the owner's Phase 02 instruction of 2026-12-02 ("AX Agent Orchestration — Phase 02/12: Optional Module and Settings"). The owner's answer of the same day to the build question was "Allow all": builds and tests are allowed in this cloud session for Phase 02. The master spec itself is still a draft, so this detail spec records what was built against that instruction. Approval of this spec is still owed.

## Phase numbering

In the owner's sequence, Phase 02 is "optional module and settings". Phase 01 drafted that as PLAN-03 and drafted "single definition store" as PLAN-02. The two plans swap numbers: [PLAN-02](PLAN-02.md) is this phase, and [PLAN-03](PLAN-03.md) is the definition store. Requirement ids follow the plan file: `AOO-02-*` is this phase, `AOO-03-*` is the store.

## Existing settings architecture (inspected, extended; no parallel system)

| Piece | Where | Used for |
|---|---|---|
| Machine config `~/.ax/config.json` | written under `ax_utils::update_locked` (`<path>.lock`, atomic replace) by `ax-agent` and `ax-policy` | `orchestration.*` machine keys |
| Project config `<root>/ax.json` | written under `ax_utils::update_locked_at` with the lock `.ax/ax.json.lock` by `ax-policy` | `orchestration.enabled` and `orchestration.maxConcurrency` as project restrictions |
| `ax_settings` (get/set, schema-driven) | `crates/ax-mcp/src/settings_tool.rs`, called by stdio MCP and remote MCP (admin grant only) | 10 new rows in group `modules`, each schema entry with `scope` (`machine` or `project`) |
| ax-admin Settings page | `crates/ax-admin/web-ui/src/pages/settings.tsx`, `settingsModel.ts` | New section **Optional modules**, rendered from the schema |
| Module state | `crates/ax-orchestrator/src/settings.rs` (was a 46-line on/off reader) | The one reader and gate that every surface uses |

## Settings

| Key | Scope | Stored as | Default | Valid values |
|---|---|---|---|---|
| `orchestration.enabled` | machine | `orchestration.enabled` | `false` | boolean; switching on also records `orchestration.enabledAt` (ms) |
| `orchestration.autoStart` | machine | `orchestration.autoStart` | `false` | boolean; stored now, used by the service supervisor in phase 03 |
| `orchestration.maxConcurrency` | machine | same | `1` | 1–32 |
| `orchestration.defaultRuntime` | machine | same (absent when none) | none | `""` or `claude`: only runtimes ax can execute |
| `orchestration.defaultTimeoutSecs` | machine | same | `900` | 30–86,400 |
| `orchestration.defaultMaxTurns` | machine | same | none | 1–1,000 or null |
| `orchestration.defaultMaxCostUsd` | machine | same | none | 0.01–100,000 USD (rounded to the cent) or null |
| `orchestration.monthlyLimitUsd` | machine | same | none | 0.01–100,000 USD or null |
| `orchestration.project.enabled` | project | `ax.json` `orchestration.enabled` | `true` | boolean; `false` switches the module off for this project only |
| `orchestration.project.maxConcurrency` | project | `ax.json` `orchestration.maxConcurrency` | none | 1–32 or null; lowers the machine value, never raises it |

**Rules.**
- The module is effectively on only when the machine says `true` and the project does not say `false`.
- The effective concurrency is the smaller of the machine and project values.
- A broken or wrongly typed master switch, on either level, is **off**.
- A bad optional machine value falls back to its default and is named in `notes`.
- A bad project concurrency value restricts to 1.

## Behaviours

| # | Given | When | Then |
|---|---|---|---|
| B1 | No `orchestration` key anywhere, which covers every existing installation | any status read | off, reason "agent orchestration is off on this machine", the defaults above, no notes |
| B2 | Machine on, project `enabled:false` | status | off, reason "… off for this project" |
| B3 | Machine off, project `enabled:true` | status | off: a project cannot override the machine |
| B4 | Machine `maxConcurrency` 4, project 2 / 16 | status | 2 / 4 |
| B5 | `set` with machine and project keys | `ax_settings` | Each file is replaced atomically under its existing lock. Other keys in `config.json`, including unknown ones inside `orchestration`, are kept. Turning the module on records `enabledAt`. |
| B6 | Any invalid value in a `set` | `ax_settings` | The error names the key. Nothing is written, including the valid keys of the same `set`. |
| B7 | `ax.json` changed by another writer after this `set` read it | save | Refused with "changed while the settings were saved". The other writer's content stays. |
| B8 | The caller runs inside an agent run (`AX_RUN_ID` in its environment) | `set` of any `orchestration.*` key | Refused. Reading still works, and non-module keys can still be changed. |
| B9 | Module off | any `Access::Execute` path: `create_run`, `schedule::{trigger_now,fire_startup,tick}`, `events::process`, `workflow::{start,advance_all,approve_node}`, `runs::replay`, `exec::{work_once,execute}`, retry after failure | `Error::Disabled`. No run is queued and no table is created. |
| B10 | Module off | CLI or remote MCP read (`Read`) or stop (`Shutdown`: cancel, pause, disable, kill switch on) | Allowed on stored data. If the project has no orchestration tables, it answers "nothing is stored" without creating any. |
| B11 | Module off | CLI or remote MCP `Author` or `Execute` | Refused with "Turn it on under Settings > Optional modules". |
| B12 | A run is running | the module goes off | Within about 2 s the executor kills the process group and records `running → cancelling → cancelled` with the reason. No retry is queued. |
| B13 | Module goes off while `ax schedule serve` runs | next tick | `stop_for_disable`: pending, queued, waiting and preparing runs become `cancelled`; running and paused runs become `cancelling`. Audit `module.disabled`. The scheduler exits. Every row is kept. |
| B14 | A run queued before the latest `enabledAt` | the next worker claim | Cancelled with "queued before orchestration was last turned on". It does not start by surprise. |
| B15 | Active runs ≥ effective max concurrency | a worker claim, or `ax agent run` | No claim. `ax agent run` leaves the run queued and says why. |
| B16 | An agent with no vendor, `defaultRuntime` `claude` | `create_run` | Run vendor is `claude`. An agent's own vendor wins. |
| B17 | An agent with no `budget.maxCostUsd`, `defaultMaxCostUsd` set | `create_run` under a cost limit | The default is reserved. Without it, the run waits for approval (unchanged D13). |
| B18 | A project without period limits, `monthlyLimitUsd` set | `create_run` | That 30-day limit applies. The project's own limits replace it. |
| B19 | An agent with no turn limit, `defaultMaxTurns` set | execution | The runtime gets that limit, and the snapshot shows it. |
| B20 | Settings page, module off | load | Section "Optional modules" shows the enforced state (off and reason), each machine row has the badge "whole machine", and number rows show their unit. |
| B21 | Admin navigation, module off or unknown | load / deep link | The six orchestration pages and their nav group are absent. `#/agents/...` opens the first page. The only `ax_orchestration` call is one `module` read, with no polling. |
| B22 | Admin, module switched on in Settings | save | The navigation re-reads the module state once and shows the pages without a reload. |
| B23 | Admin, module switched off in Settings | save | A confirmation dialog appears first. The pages disappear, and visited orchestration pages are unmounted, so their polling stops. |
| B24 | `ax_orchestration` `module` action | any | Returns the status without opening a database. Allowed while off. |

## Service lifecycle interface (phase 03 completes supervision)

- `settings::ModuleSource`: reads the state again on every call. `ConfigFiles` (the two files) is the production source.
- `settings::transition(before, after)` returns one of `None | Enabled | Disabled(reason) | Reconfigured`.
- `settings::ModuleWatch::observe()` is called once per host tick.
- `runs::stop_for_disable(pool, reason) -> StopReport` and `runs::cancel_stale_queued(pool, enabled_at)` apply a transition to stored runs.
- Today's host is `ax schedule serve`. It observes every tick: on `Disabled` it stops runs and exits, and on `Reconfigured` it rebuilds its options.
- Phase 03 hosts the same loop in `ax server run` under a supervisor. It starts the loop on `Enabled` when `autoStart` is set and restarts it after a crash.

## Must not change

- Existing tests stay green. Three count assertions change from 18 to 28 schema rows, and one test passes the module state to `visiblePages`. Both are listed in the evidence.
- No table changes shape.
- The policy Agents page, which shows definitions, stays visible whatever the module state.
- Old ax (`ax-web`, `ax-desktop-client`) is not touched.

## Found while building (fixed here)

- **OD-59** (pre-existing): `budget_verdict` summed with `SUM(COALESCE(cost_usd, reserved_usd, 0))`. When every earlier run had neither value, SQLite returned an INTEGER that would not decode as `f64`, so `create_run` failed under any cost limit. The fix is `TOTAL(COALESCE(…, 0.0))`. Test S16 found it (RED, then GREEN).
- **OD-60** (pre-existing): `ax_settings` found the machine config through `$HOME`, while the enforcing code uses `ax_utils::paths::home_dir()`, which honours `AX_HOME_DIR`. The settings page could therefore show a different file than the one in force. The settings tool now uses `home_dir()`.
- **OD-61** (pre-existing): `ax_settings` wrote `ax.json` with a plain `std::fs::write`, which is neither atomic nor locked. It now uses `update_locked_at` and checks that the file is unchanged (B7).
