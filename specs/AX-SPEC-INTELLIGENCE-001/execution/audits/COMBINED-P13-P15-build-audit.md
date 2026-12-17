# Combined build fixes audit (af93d307f..cedd61383)

Independent read-only audit (an agent in this session). No cargo, npm or file changes. ax Mode: DEGRADED.

**Verdict: PASS.** There are no P0–P2 findings. Every relaxed assertion matches the code's intended behaviour or a documented change on main, and no security property was loosened.

## Findings (carried; not fixed, because a code change would unbind the gate verdict from cedd61383)

- **F1 (P4):** `crates/ax-mcp/tests/parity_matrix.rs:427-471` and `crates/ax-mcp/src/tools.rs` routing-off tests compare recall results as sets.
  - The order difference is real: main's `history_use::weigh_memory_matches` (in af93d307f) reweights recall.
  - What's lost: a reorder bug with routing off is no longer caught. Duplicates are hidden, and the test name still says `byte_identical`.
  - Fix: build the golden with `weigh_memory_matches` and compare exact order again, or rename the test.
- **F2 (P4):** `scripts/release-gates.sh:288-299` always adds orchestration to the ax-mcp per-target sets, which CI's intelligence job does not.
  - Mitigation: the G4 combined intelligence set still runs all ax-mcp tests without orchestration.
  - Fix: add it only for `one_registry`.
- **F3 (P4):** `scripts/release-gates.sh:359-362`. With `AX_TELEMETRY` unset, telemetry defaults to on in gate test runs. Staying offline depends only on `AX_TELEMETRY_ENDPOINT=http://127.0.0.1:9/`, which is the only send path today.
  - Fix: a guard that fails when the endpoint is unset.
- **F4 (P4, outside the range):** `crates/ax-cli/src/main.rs:3067-3069, 3131-3133`. `ax tool --path X` calls `refresh_cwd_ide_files()`, which refreshes the current directory's project instead of X.
  - Scenario: running `ax tool --path other` from inside another ax project after an upgrade rewrites that project's instruction files. This was the root cause behind the ax-bench rewrite, which 6fd24739f avoids by setting the child's working directory.
  - Fix: refresh the `--path` project, or skip the refresh, when `--path` is given.
- **F5 (P5):**
  - `ax_admin` gets the REMOTE_ONLY reason, but `ADMIN_LOCAL_MCP_EXCEPTION` is more accurate.
  - `pageOf`/`pageCount` in `intelligenceModel.ts` are now dead code.
  - The admin log says "older actions are not shown", although an **Older** button pages back.
  - Virtual-table headers shift while scrolling.

## Checked and fine

- **Ceiling 25_000:** it was already `MAX_CHARS` at af93d307f (from main); the measured value is 24,720.
- **`instructions_transports`/`instructions_validation`:** match only `ax_admin` (asserted in `ax-capability/src/lib.rs:1285-1290`).
- **`remote_admin.rs`:** the cfg gating is required, since CI builds ax-mcp without orchestration; 54 − 10 = 44 settings rows.
- **`server.rs` registry scope test:** skips the tool only when the feature is off.
- **`pages.test.ts`:** follows main's `system-environments` page (`tools: []`, novice).
- **`admin_command.rs`:** matches the CLI that was designed.
- **ax-bench redaction tests:** the old assertions contradicted the code.
- **`served()`:** corrects the text users get. The local stdio server never dispatched `ax_admin`.
- **Seeding repair test:** this was a test-order bug. `ax init` seeds IDE files before the database (`init.rs:260`), and `history::establish` recording absent files as removed is by design.
- **Gate isolation without `AX_GLOBAL_DB`/`AX_USAGE_DB`:** holds through `AX_HOME_DIR` and the unset of every `AX_*`/`XDG_*` variable. `USERPROFILE` is handled correctly per OS. `AX_NO_UPDATE_CHECK` stays set.
- **`AssertSqlSafe`:** one test helper whose table names are literals.
- **ax-bench `cli_command`:** the only `ax` child, so the fix is complete. The other spawns are read-only (`rustc --version`, `git rev-parse`).
- **Admin UI virtual lists:** only window rows that are already loaded. Server paging is unchanged and no rows are lost.
- **Clippy changes:** keep the same behaviour. The `group:` values are known groups.
