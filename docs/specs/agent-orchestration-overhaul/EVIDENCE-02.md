# EVIDENCE-02: agent orchestration as an optional module

Spec: [SPEC-02.md](SPEC-02.md) · Plan: [PLAN-02.md](PLAN-02.md)

**Status: done; the review loop ended with a round that had no findings** (see "Review rounds"). Two known pre-existing failures remain, and neither comes from this phase (see "Failures that are not from this phase").

| Item | Value |
|---|---|
| Base commit | `7938f5bc` |
| First commit of this phase | `02b1e899` |
| Review-round fixes | in the commit that adds this file |
| Builds | This cloud container, with the owner's "Allow all" for phase 02 (`slim-ax-only` asks for a yes). Slim `ax-cli` is built with `--no-default-features --features "minimal-grammars mimalloc replication"`. `ax-admin` is built in the debug profile. |

## Tests (fresh run after the last review fix)

| Suite | Command | Result |
|---|---|---|
| ax-orchestrator, all targets | `cargo test -p ax-orchestrator` | **137 passed**, 0 failed, 1 ignored (pre-existing). Includes `tests/module.rs`: 23 tests, S1–S17 and r1–r6. |
| ax-mcp, all targets | `cargo test -p ax-mcp --no-fail-fast` | **546 passed**, 0 failed, across 15 targets, before the round-3 to round-5 rollback fixes. After them, `cargo test -p ax-mcp --lib settings_tool` gives **38 passed** (m1–m9). Includes `remote_admin` (45 tests, among them `orchestration_follows_the_module_switch_and_creates_nothing_while_off`). |
| ax-cli, headless features | `cargo test -p ax-cli --no-default-features --features "minimal-grammars mimalloc replication" --no-fail-fast` | **370 passed, 1 failed**: `uninit_confirm::a_hook_that_cannot_be_cleaned_keeps_the_ax_directory`. This container runs as uid 0, and root ignores the read-only file permission the test relies on. That is environmental, not from this phase. |
| web-ui unit | `npm test` (crates/ax-admin/web-ui) | **443 passed**, 0 failed (436 before) |
| web-ui types | `npm run typecheck` | clean |
| web-ui production build | `npm run build` | exit 0 |
| clippy | `cargo clippy --no-deps -D warnings` on ax-orchestrator (all targets), ax-mcp (lib and tests), ax-cli (headless) | clean. Without `--no-deps`, `ax-neural/src/predict.rs:145` fails a new toolchain lint (`drop` of a closure). That code predates this phase and is not changed here. |

### RED before GREEN

| Test | RED on | Observed |
|---|---|---|
| S16 `budget_defaults_bound_runs…` | the phase 02 working tree before the OD-59 fix | `mismatched types; Rust type f64 … not compatible with SQL type INTEGER` |
| S8 (`replay` arm) | before the replay gate | `assertion failed: disabled(runs::replay(..))` |
| r1, r5, r6 | `02b1e899` source with today's tests | `FAILED` ×3 (`cargo test -p ax-orchestrator --test module r`, src stashed) |
| r2 | `02b1e899` | passes there. It adds the missing test of an existing guard; it does not reproduce a bug. |
| r3, r4 | `02b1e899` | need APIs that are new in this round (`retry_run`, `claim_next_within`), so they do not compile there |

## Browser (Playwright, `tools/ax-admin-e2e.sh`, Chromium 1243, slim debug ax + ax-admin)

| Story | Result |
|---|---|
| `e2e/modules.spec.ts`, on its own | **3 of 3 passed**: off by default (no navigation, deep links fall back, exactly 1 `ax_orchestration` call, no increase over 6 s, 0 tables); switched on in Settings, pages appear without a reload; switched off after the confirmation dialog, pages are hidden and no calls follow. |
| `e2e/modules.spec.ts` after `admin.spec.ts` | 3 of 3 passed |
| `admin.spec.ts`, base build vs this phase | Identical. 24 of 28 pass on both. The same 4 fail on both: F1-F3 (the palette opens a rule for "startup"), nested plans, focus lap (`/shared/agents` redirects to `/shared/skills/startup`), and access. Log: [evidence/e2e-02.log](evidence/e2e-02.log). |

Not proven by a browser: the focus lap on the new Settings inputs. The focus-lap story stops before Settings on both builds. The inputs use the existing `stg-input` classes.

## CLI end to end ([evidence/smoke-02.sh](evidence/smoke-02.sh), [evidence/smoke-02.log](evidence/smoke-02.log))

Isolated home, fake `claude`. All steps pass:

- **P1:** fresh install, the module is off, `ax agent list` says "nothing is stored", 0 `orch_*` tables in `ax.db` and `global.db`.
- **P2:** `agent install`, `agent run`, `schedule trigger`, `run retry` and `event emit` are refused with exit 1.
- **P3:** a bad value is named and nothing is saved.
- **P4:** after switching on with `defaultRuntime=claude`, an agent without a vendor runs on `claude`, and the config holds `enabledAt`.
- **P5:** the project switches itself off and is refused with a hint to `orchestration.project.enabled`; reading still works.
- **P6:** switching off while `ax schedule serve` runs a 30 s agent: the run is `cancelled`, serve exits 0, 2 run rows before and 2 after, no agent process left.
- **P7:** after switching on again, an old queued run is cancelled with "queued before orchestration was last turned on; not started".
- **P8:** `AX_RUN_ID` set: `settings set` is refused.

## Activity while off (base slim vs phase 02 slim, same machine, debug profile)

| Measure | Base `7938f5bc` | Phase 02 |
|---|---|---|
| `ax agent list` while off: writes (strace) | 517 `pwrite64`, 6 `fsync` | 36 `pwrite64`, 1 `fsync` |
| `orch_*` tables after `agent list`, `run list`, `schedule list` and `worker status` | 18 in `ax.db` + 18 in `global.db` | 0 + 0 |
| `ax run list` / `ax worker status` writes | 36 / 20 | 36 / 20. These are the database opens every command does; nothing is orchestration-specific. |
| `ax preflight` (5 runs, on this repo) | 1.03–1.59 s, median 1.18 s | 1.06–1.31 s, median 1.15 s |
| preflight `pread64` / `pwrite64` (2 samples) | 8,244 / 74; 8,288 / 76 | 8,343 / 74; 8,306 / 75 |
| ax-admin, module off | not applicable (the module was not optional) | 1 `ax_orchestration` call (`module`) per connection, no polling (browser story) |

## Review rounds

| Round | Reviewer | Findings | Fixed |
|---|---|---|---|
| 1 | Independent read-only subagent, whole diff of `02b1e899` | 12 (1 high, 6 medium, 5 low): the Cancelling→Cancelling race, claim TOCTOU, stale-queued compared on `created_at`, workflow failing on Disabled, budget fallback after clearing, partial settings write, `enabledAt` per project, gating of approve/retry, Shell object identity and stale reads, schema order, project switch-off without a question, an untested retry gate | all 12, with tests r1–r6 and m-tests |
| 2 | Independent, the round-1 fix diff | 3 low: the remaining window of the state re-read, the settings rollback missing, the wording of the r2 header; plus 2 nits | all |
| 3 | Independent, the round-2 fix diff | 3: the restore could stamp `enabledAt` (medium), it restored normalised instead of raw values (low), the comment overstated what it does (low) | all, with test m9 |
| 4 | Independent, the round-3 fix | 0 correctness defects; 2 low (an empty `orchestration` object was left behind; `enabledAt` was reset when this set had not stamped it) and 1 test gap | all, with m9 extended |
| 5 | Independent, the round-4 fix | **0 defects.** 1 low test-strength note (the first m9 case did not tell a stamp from no stamp), fixed and passing. 2 notes accepted as documented behaviour: an empty config file is read like a missing one, and restoring from a snapshot overwrites a concurrent edit of the same keys | loop ended |

## Failures that are not from this phase

- `ax-cli` `uninit_confirm::a_hook_that_cannot_be_cleaned_keeps_the_ax_directory` fails because this container runs as root.
- `admin.spec.ts` F1-F3, nested plans, focus lap and access fail the same way on the base build.
- `ax-mcp` `remote::probe::…endpoint_check…` failed once under full-suite load (100 ms client timeout). It passed alone and in the two later full runs.

## Remaining limitations (handed to phase 03)

- `orchestration.autoStart` is stored but nothing starts the service yet. That is phase 03.
- Waiting runs are cancelled at once only when a host observes the switch; otherwise this happens at the next claim after the module is switched on again. That is phase 03 (always-on host).
- When a `set` is refused after its check, the rules-folder rename and `.ax/ship.toml` are not rolled back. Only the machine config is restored.
- Compile-time exclusion of the module (AOO-02-15) moved to phase 10.
