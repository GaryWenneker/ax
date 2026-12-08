# Slice 12-C: the `orchestration` cargo feature (AOO-12-09, SPEC-12 V8, Q12-8 (a))

Base: `e9b13ac8`. Built in this cloud container with
`CARGO_INCREMENTAL=0 CARGO_PROFILE_DEV_DEBUG=0 AX_SKIP_WEB_BUILD=1` and
`--target-dir target-dev`. No default, web or desktop build of ax-cli. Nothing in
`crates/ax-web`, `crates/ax-desktop-client` or `crates/ax-orchestrator` was edited.

## What changed

| Where | Change |
|---|---|
| `Cargo.toml` (workspace) | `ax-mcp = { path, default-features = false }`: each member chooses ax-mcp's features. Without this, `ax-agent` (which depends on ax-mcp) would switch `ax-mcp/orchestration` on in every build. |
| `crates/ax-mcp/Cargo.toml` | `default = ["orchestration"]`, `orchestration = ["dep:ax-orchestrator"]`; `ax-orchestrator` is optional. |
| `crates/ax-cli/Cargo.toml` | `orchestration = ["dep:ax-orchestrator", "ax-mcp/orchestration"]`, in `default`; `ax-orchestrator` is optional. |
| `crates/ax-admin/Cargo.toml` | its dev-dependency on ax-mcp keeps ax-mcp's default features (`default-features = true`), so its tests see the server as before. ax-admin itself does not link ax-mcp. |
| ax-mcp `lib.rs` | `agent_editor`, `agent_migration`, `orchestration_host` and `remote::orchestration` exist only with the feature. New `ORCHESTRATION_BUILT_IN`, `ORCHESTRATION_NOT_BUILT_IN` and `orchestration_budget(root)` (the budget section, or "not built in"). |
| ax-mcp `remote/server.rs` | without the feature: no `ax_orchestration` in `tools/list` and no dispatch to it, no orchestration services started or stopped, `/health` answers `{"ready":true}`, tool calls are not wrapped in a caller identity (`as_caller!`). |
| ax-mcp `settings_tool.rs` | without the feature: no `orchestration.*` row in the schema or the values, a `set` of one is refused ("agent orchestration is not built in to this ax"), and `status.modules.orchestration` is `{"builtIn":false,"enabled":false,"reason":…}`. With it, the same object carries `"builtIn":true`. |
| ax-mcp `tools.rs` | `call_tool` attributes writes to a run only with the feature; `ax_policy_manage` for agents goes through `agent_checks` (the orchestration gate, R3 check, grant audit and usages with the feature; the policy engine alone without). `save_shape_problem` moved here from `orchestration_host` (re-exported there): rules and skills need it in every build. |
| ax-cli | `commands::orch` and the commands `schedule`, `event`, `workflow`, `audit`, `run`, `vendor`, `worker` and the agent registry subcommands of `ax agent` exist only with the feature; `ax agent` keeps `economics` and `optimize`. `ax server` starts no orchestration service; `ax policy enable` skips the run gate; `ax budget` uses `orchestration_budget`. |
| Tests | the ax-mcp integration tests that use orchestration, and `ax-cli/tests/orchestration_parity.rs`, carry `#![cfg(feature = "orchestration")]`. |
| ax-admin web UI | `parseModule` keeps `builtIn: false`; `orchestrationNotBuiltIn(toolNames, facts)` in `modulesModel.ts` (no `ax_orchestration` and the settings say not built in); Settings > Status shows "Agent orchestration: Not built in", and the module banner says so. Unit test in `modulesModel.test.ts`. |
| Slim builds | `slim/build.sh`, `slim/Dockerfile`, `.github/workflows/release.yml` (both headless builds), `tools/gauntlet-*.sh`, `slim/README.md` and the site guide `headless-ax.md` add `orchestration`. |
| CI | `headless-build` matrix gets `orchestration: [with]` plus an `include` entry `ubuntu-latest / without` (job `headless-check-ubuntu-latest-no-orchestration`): it runs `feature-check.sh`, builds without the feature and runs `feature-smoke.sh`. The existing entries check `"… replication orchestration"` and `"minimal-grammars mimalloc orchestration"`. |

Feature strings:

- headless, as shipped: `--no-default-features --features "minimal-grammars mimalloc replication orchestration"`
- headless without orchestration: `--no-default-features --features "minimal-grammars mimalloc replication"`

## Checks (written first)

- `feature-check.sh`: `cargo tree -p ax-cli --no-default-features --features "minimal-grammars mimalloc replication" -e normal` has no `ax-orchestrator`, and the set with `orchestration` has it.
- `feature-smoke.sh AX_BINARY`: `ax version` ends "(headless)"; `ax --help` names no `schedule/event/workflow/audit/run/vendor/worker`; `ax agent list`, `ax agent create`, `ax schedule list`, `ax run list`, `ax worker list`, `ax workflow list`, `ax event list`, `ax vendor list` and `ax audit` fail as unknown commands; `ax agent economics` is still there; `ax mcp remote serve` with an admin API key lists no `ax_orchestration` in `tools/list`; `ax_settings` reports `builtIn:false` and no `orchestration.*` setting; `/health` answers.

### Red (before the feature, HEAD binary built with the slim set)

```
$ evidence/12/feature-check.sh
FAIL: --features "minimal-grammars mimalloc replication" links ax-orchestrator:
ax-orchestrator v2026.3.0 (/home/user/ax/crates/ax-orchestrator)
FAIL: cargo tree --features "minimal-grammars mimalloc replication orchestration" failed:
error: the package 'ax-cli' does not contain this feature: orchestration
exit 1

$ evidence/12/feature-smoke.sh target-dev/debug/ax
ok:   ax version: ax 2026.3.0 (headless)
FAIL: ax --help names orchestration commands: schedule event workflow audit run vendor worker
FAIL: ax agent list: exit 0
FAIL: ax agent create x.yaml: exit 1: [err] orchestration is off: agent orchestration is off on this machine. …
FAIL: ax schedule list: exit 0: agent orchestration is off on this machine. …
FAIL: ax run list / worker list / workflow list / event list / vendor list / audit: exit 0
ok:   ax agent economics is still there
FAIL: tools/list (56 tools, admin key) has ax_orchestration
FAIL: ax_settings: "modules":{"orchestration":{"enabled":false,"maxConcurrency":1,"notes":[],"reason":"agent orchestration is off on this machine"}
ok:   /health: {"orchestration":{…,"stopped":1,…},"ready":true}
feature smoke: 12 failed
```

### Green

```
$ evidence/12/feature-check.sh
ok: --features "minimal-grammars mimalloc replication" has no ax-orchestrator
ok: --features "minimal-grammars mimalloc replication orchestration" links ax-orchestrator

$ cargo build --locked -p ax-cli --no-default-features --features "minimal-grammars mimalloc replication" --target-dir target-dev
$ evidence/12/feature-smoke.sh <that binary>
ok:   ax version: ax 2026.3.0 (headless)
ok:   ax --help names no orchestration command
ok:   ax agent list: unknown command (exit 2)
ok:   ax agent create x.yaml: unknown command (exit 2)
ok:   ax schedule list / run list / worker list / workflow list / event list / vendor list / audit: unknown command (exit 2)
ok:   ax agent economics is still there
ok:   tools/list (55 tools, admin key) has no ax_orchestration
ok:   ax_settings: orchestration builtIn false, no orchestration.* setting
ok:   /health: {"ready":true}
feature smoke: all passed
```

The binary with `orchestration` fails the same smoke test as it should (12 failed: the commands, `ax_orchestration`, `builtIn:true`). By hand, without the feature: `ax settings set orchestration.enabled=true` → `[err] orchestration.enabled: agent orchestration is not built in to this ax` (exit 1); `ax budget` prints `Orchestration limits: agent orchestration is not built in to this ax`.

## Gates

| Gate | Result |
|---|---|
| `cargo fmt --all -- --check` | clean |
| `cargo clippy -p ax-mcp -p ax-cli --no-default-features --features "ax-cli/minimal-grammars ax-cli/mimalloc ax-cli/replication[ ax-cli/orchestration]" -- -D warnings` | clean, both sets |
| `cargo clippy -p ax-admin --all-targets -- -D warnings`; `cargo clippy -p ax-mcp --all-targets -- -D warnings` (default features) | clean |
| `cargo test -p ax-mcp` (default features) | 671 passed, 0 failed |
| `cargo test -p ax-cli --no-default-features --features "minimal-grammars mimalloc replication orchestration" --bin ax` | 310 passed, 0 failed |
| same, `--test orchestration_parity` | 28 passed, 0 failed |
| `cargo check -p ax-web -p ax-agent` (old ax still compiles with ax-mcp's features now chosen per member) | compiles |
| `npm test` / `npx tsc --noEmit -p .` / `-p tsconfig.tools.json` in `crates/ax-admin/web-ui` | 656 passed / clean / clean |

The clippy runs pass `-A clippy::drop-non-drop`: the toolchain's clippy (1.97) flags `crates/ax-neural/src/predict.rs:145` (`drop(push)` of a closure), a crate this slice does not touch (not re-run at the base commit).

## Size (dev profile, debug info off, Linux x86_64)

| Build | Bytes |
|---|---|
| `minimal-grammars mimalloc replication orchestration` | 184,745,840 |
| `minimal-grammars mimalloc replication` | 166,944,024 (−17,801,816, −9.6 %) |

Not measured: `release-slim` sizes (fat LTO builds of both sets were not run here).

## Left open

- Older spec scripts that build a headless binary with their own feature list (`docs/specs/headless-replication/*.sh`, `docs/specs/vault-kind-filters/verify.sh`) and past evidence documents were not changed; they now build without orchestration, which is what they tested before it existed.
- `ax settings --help` still names `orchestration.enabled=true` as an example in a build without the module.
