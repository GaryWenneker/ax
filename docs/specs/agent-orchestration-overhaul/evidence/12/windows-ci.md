# Phase 12: the Windows CI failures

Date: 2026-12-07. Branch `ccr-1c3a22de-jkmzkj`, on top of the uncommitted fix batch (part 1 and part 2) and slice 12-G.

Source: CI run 47808751804 on commit `6e103736`, job 146593401713 (`windows-latest`). Linux and macOS passed every test. On Windows 7 tests failed, in 5 test binaries.

How it was done:
- Windows cannot be run here. Each verdict comes from the test, the code path, and the CI log (panic text, and the time each test binary took).
- ax MCP was unreachable (connect timeout). Mode: DEGRADED. The CLI preflight ran once.
- A check of the Windows target (`cargo check --target x86_64-pc-windows-msvc -p ax-orchestrator --tests`) is not possible on this machine: the C build scripts of `ring` and `libsqlite3-sys` need the MSVC headers (`lib.exe` is missing; with `clang-cl-18` and `llvm-lib`, `assert.h` is missing). The Windows-only code added here uses only `std` and `tokio` calls that the Unix branch next to it already uses.
- The next CI run is the check of these verdicts.

| # | Test | Verdict | Change |
|---|---|---|---|
| W1 | `ax-mcp` `remote::orchestration::contract::the_admin_fixture_matches_the_server` | Test assumes LF line ends | test compares without CR; `.gitattributes` keeps the fixture LF |
| W2 | `ax-orchestrator` `module.rs` `s11_turning_the_module_off_stops_a_running_run_and_queues_no_retry` | **Product defect on Windows** | `exec.rs` stop: no grace wait when `taskkill` asked nothing |
| W3 | `ax-orchestrator` `runs.rs` `a_run_past_its_timeout_is_stopped_and_retried_within_its_limit` | **Product defect on Windows** (the same one) | as W2 |
| W4 | `ax-orchestrator` `workflows_model.rs` `mappings_fill_a_later_prompt_inside_a_fence_it_cannot_close` | Cause not certain from the log; most likely the 9 KB script argument | test reads the large answer from a file and names the run's error on failure |
| W5-W7 | `ax-orchestrator` `workflows_restart.rs` (3 tests) | Test assumes Unix (`ps -eo`) | Windows reads the process list from WMI |

## W1. The admin fixture compared byte for byte

- CI: `crates\ax-mcp\src\remote\orchestration.rs:2255`, "orchestrationContract.json is out of date". `left` starts `"{\r\n  \"actions\"`, `right` starts `"{\n  \"actions\"`. The content is the same; only the line ends differ.
- Cause: the Windows checkout (`core.autocrlf`) writes the JSON fixture with CRLF. The test compares the file with the server's contract byte for byte.
- Verdict: the test assumes LF. Not a product defect: the admin parses the JSON, and parsing ignores line ends.
- Change:
  - `crates/ax-mcp/src/remote/orchestration.rs:2273-2276`: the file is read with `\r\n` replaced by `\n` before the comparison.
  - New `.gitattributes`: `crates/ax-admin/web-ui/src/orchestrationContract.json text eol=lf`, so a checkout keeps the file LF and `AX_UPDATE_FIXTURES=1` on Windows writes no line-end diff.
- Other fixture comparisons: `AX_UPDATE_FIXTURES` is used by this one test only. `ax-orchestrator/tests/schema.rs` and `ax-mcp/tests/upgrade_2026_3_0.rs` `include_str!` an SQL fixture and run it (no byte comparison); `ax-orchestrator/tests/normalize.rs` reads fixtures and passed on Windows. None changed.

## W2 and W3. Every stop on Windows lasted the full grace (10 s)

- CI: W2 `tests\module.rs:434`, "stopped within a few seconds" (limit 10 s). W3 `tests\runs.rs:248`, `started.elapsed() < Duration::from_secs(10)`. The `runs.rs` binary took 11.87 s, the `module.rs` binary 14.96 s.
- Code path: `crates/ax-orchestrator/src/exec.rs`, `Group::stop`, Windows branch (now `:604-625`). It ran `taskkill /T /PID <pid>` (without `/F`), then waited up to `kill_grace` for the runtime to exit, and only then terminated the job object. `ExecOptions::local` sets `kill_grace` to 10 s (`exec.rs:294`).
- Cause: `taskkill` without `/F` closes windows. A console program (`sh`, `sleep`, and every vendor CLI) has none, so `taskkill` refuses it ("can only be terminated forcefully") and asks nothing. The wait that followed always ran the full 10 s. W3: 1 s timeout + 10 s grace = 11 s and more, which is what the binary took. W2: the module switch is read every 2 s, then the same 10 s.
- Verdict: **product defect on Windows.** A stop the user asks for (module off, cancel, timeout) took at least 10 s on Windows, against "within a few seconds" (SPEC-05 and the module story S11). On Unix the ask is SIGTERM, which a shell acts on at once.
- Fix: `exec.rs:607-620`. The exit status of `taskkill` is read. Only when it was accepted is the grace waited; otherwise the job is terminated at once. The force step is unchanged, so the end result is the same, only without the 10 s that asked nothing. The doc comment of `Group::stop` says so.
- Red evidence: the CI run above (both tests red on Windows only). Green evidence: the next Windows CI run.
- Not covered: a Windows runtime with a window (a GUI program) still gets the polite ask and up to `kill_grace` to close.

## W4. The fence test's node run failed on Windows

- CI: `tests\workflows_model.rs:574`, the node `inspect` ended `failed` with "run is failed" (the agent run itself failed, not the output check). The other 17 tests in the file, which run the same `sh -c` runtime with short answers, passed.
- What is different in this test: the runtime script carries the 9 KB answer (`"ab " × 3072`) inside the script, which is one command-line argument of `sh` (`ShellRuntime`, `exec.rs:92-95`). On Windows that argument passes through the Windows command line and the Git for Windows `sh` launcher. The log does not show the run's error, so the cause is not certain.
- Verdict: the test depends on passing a large script argument on Windows, which is not what it is about (the fence and the mapping of a large output). Treated as a test portability issue.
- Change: `crates/ax-orchestrator/tests/workflows_model.rs:572-590`. The answer is written to a file in the fixture folder and the script `cat`s it (a path with `/`, which the Git `sh` accepts). The assertion now also prints the run's stored error (`run_error`), so a remaining failure names its cause in the next CI log.
- If it stays red on Windows, the printed error decides between a product defect (for example in how the runtime's output is read) and another test assumption.

## W5-W7. The restart tests wait for the runtime with `ps`

- CI: all three tests of `tests\workflows_restart.rs` at `:170`, "timed out waiting for the runtime up", after "work running and gate waiting" had passed.
- Cause: `alive(marker)` ran `ps -eo stat=,args=`. Windows has no such `ps` (the Git `ps` takes other options), so the output was empty and the 30 s wait ran out. The product part (the workflow run, the `running` node, the waiting approval) had already been reached.
- Verdict: the test assumes Unix. Made portable (cheap):
  - `crates/ax-orchestrator/tests/workflows_restart.rs:173-184`: the `ps` version is `#[cfg(unix)]`, unchanged.
  - `:186-202`: a `#[cfg(windows)]` version lists the command lines of all processes through PowerShell (`Get-CimInstance Win32_Process`).
  - `:255-258`: "the cut-off runtime is stopped" looks for the marker `36.101` alone, not `sleep 36.101`: on Windows the command line of `sleep` is its program path and then the number. On Unix both the `sh -c` line and the `sleep` line still contain it.
- Not covered on Windows by these tests: whether a process in a dead state can still be listed (Unix skips zombies with `stat`). If the stop check fails on Windows only, that is the first thing to look at.

## Gates (Linux)

See `fix-batch.md`, "Part 2", Gates.

## Green run after the fixes

- CI run 47832147107 (`workflow_dispatch`, `only_orchestration=true`), commit `7b56b817`, 2026-12-07.
- Jobs:
  - `orchestration-windows-latest`: success, 101 test binaries, 2577 passed, 0 failed, 5 ignored. `ax version` printed `ax 2026.3.0 (headless)`. Job 146673547210.
  - `orchestration-macos-latest`: success, 2644 passed, 0 failed, 5 ignored. Job 146673546759.
  - `orchestration-ubuntu-latest`: success, 2644 passed, 0 failed, 5 ignored. Job 146673547159.
- Windows runs 67 tests fewer than Linux and macOS. The Unix-only tests (`tests/service.rs` is `#![cfg(unix)]`, plus the per-test `#[cfg(unix)]` cases) are the expected source; the 67 were not matched one by one.
- W1 to W7 are green on Windows. W4 passed, so the large-argument cause stays unconfirmed, and the file-based answer is kept.
- What this shows: the orchestration crates build, and their tests pass, on Windows, macOS and Linux runners. It does not show a real vendor runtime on any of them (AOO-12-03).
