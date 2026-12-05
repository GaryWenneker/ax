# Full-review fixes: final test pass

Final testing as set out in [SPEC.md](SPEC.md), "Final testing", after every review PR was merged. One fresh run on `main` at **7b73ec8e** (2026-11-29), on macOS (Apple silicon, 14 cores), with a fresh debug build in its own target directory. CI runs are on GitHub Actions (Ubuntu, macOS, Windows).

Defects the run found are fixed in PR #387 (this file's PR) unless a row says otherwise. Each code fix there has a test that failed before the fix and passes after it.

## Summary

| Part | Result |
|---|---|
| 1. Static checks | clippy clean; `cargo audit` and `npm audit` find no vulnerabilities; `cargo fmt --check` failed (19 diffs, 9 files) → fixed in #384, which also adds the check to CI |
| 2. Tests | 3995 passed, 0 failed, 13 ignored locally, in parallel; formerly flaky suites 20/20; both local `ax-mcp` failures now pass; CI with parallel tests in #388 |
| 3. Interfaces | Command Center 885 unit + 137 Playwright; ax-admin 255 unit + story 22/23 (1 failing test, owner decision); site 121 + build |
| 4. Gauntlets | review-caused stale checks fixed; pre-existing failures listed below |
| 5. Security | all probes pass after #387 (4 defects found and fixed) |
| 6. Data safety | pass after #387, except `install.sh --uninstall` (fix is in open PR #332) |
| 7. Indexer | no panic on a 391-file hostile corpus or on this repository |
| 8. End to end | all container stacks healthy; 2 defects found and fixed |
| 9. Mutation spot check | 30/30 reverts caught; 29/30 by the named test, the 30th now too (#387) |

## 1. Static checks

| Check | Result |
|---|---|
| `cargo fmt --all --check` | FAIL: 19 differences in 9 files (ax-admin, ax-cli, ax-memory, ax-replication-setup, ax-usage, ax-web). Fixed in #384, which also adds `cargo fmt --all --check` to the CI lint job; main had no format check in CI, which is how the drift returned after wave 0. |
| `cargo clippy --workspace --all-targets -- -D warnings` | clean |
| `cargo audit` | 0 vulnerabilities in 1013 crates. 7 "unmaintained" warnings: chrono, chrono-tz, paste, unsafe-libyaml, zbus_names, zvariant, zvariant_derive |
| `npm audit` (full and `--omit=dev`) | 0 vulnerabilities in `crates/ax-web/web-ui`, `crates/ax-admin/web-ui` and `site` |

## 2. Tests

| Check | Result |
|---|---|
| `cargo test --workspace --no-fail-fast` (default parallel threads) | 3995 passed, 0 failed, 13 ignored |
| `ax-web --test dav_vault`, 20 runs | 20/20 pass (31 tests each) |
| `ax-memory --test history`, 20 runs | 20/20 pass (27 tests each) |
| `ax-mcp` `unchanged_catalog_and_memory_titles_are_sent_once_per_session`, `preflight_returns_exact_indexed_manifest_line` | both pass |
| CI on Ubuntu, macOS and Windows | see #388. Parallel tests: Ubuntu and macOS pass. Windows fails 2 tests in `ax-mcp` `remote_admin`, both Windows-only, not concurrency: `vault_folders_are_managed_by_the_admin_grant_and_every_change_is_recorded` (a `\\?\` path; fails on main's own CI too, run 46258140811) and `knowledge_is_published_to_the_wiki_by_the_admin_grant_only` (`git clone` of a local wiki remote). Both come from admin work merged after the review and are not fixed here. |
| CI `--test-threads=1` workaround | removed in #388. One timing race surfaced under parallel load (`ax-neural` `heavy_neural_work_leaves_the_runtime_thread_free`) and is fixed there; no "Database unavailable" in any run. |

## 3. Interfaces

| Check | Result |
|---|---|
| Command Center (`crates/ax-web/web-ui`) | `npm test` 885 pass, 0 fail; `tsc --noEmit` ok; build ok; Playwright desktop-chrome 137 passed |
| ax-admin (`crates/ax-admin/web-ui`) | `npm test` 255 pass; typecheck ok; build ok |
| ax-admin browser story, `tools/ax-admin-e2e.sh` | 13 passed, 1 failed, 9 did not run. Without the failing test: 22 passed, "no key in ax-admin's files or log". The failure is deterministic: `e2e/admin.spec.ts:831` expects the focus light to contain the accent `rgb(185, 255, 106)`, but `styles/shell.css` (since 9ceac246) overrides the `focus-lap` animation with a quieter mix (22 % / 55 % accent). Which look is intended is an owner decision; CI never runs this story. |
| Site | `npm test` 121 pass; build ok |

## 4. Gauntlets

Every `tools/gauntlet-*` and `scripts/gauntlet-*` script, the installer test scripts and the mutant scripts were run, each failure was re-run, and each remaining failure was compared with the pre-review commit 90b244c9.

Passing: admin-nested-plans (18/18 mutants killed), admin-related-links (49/49), content-width, graph-history, macos-theme, preflight-quality, skill-groups, policy-storage (once `rg` is on PATH), install-shell-path, test-install-admin, test-install-admin-ps1, test-install-slim, test-install-slim-ps1, mutants-client-cleanup, and `gauntlet-ax-admin.sh` layers L1–L9 and L11–L13.

`gauntlet-ax-admin.sh --mutation` layer L14: the self-test passes. The full run had 30 killed, 0 survived and 13 broken: their anchors no longer matched after review PRs moved the code. #387 updates 12 anchors (all 12 now killed) and drops M33, which the mcp-remote-034 fix made impossible to tell apart.

Stale checks caused by review PRs, fixed in #387: the CSS split (`styles/*.css`, #334) in policy-zip-package, policy-table-oneline and policy-git-share-indicator; the deleted `tagOneline` test (#334); `out.skip_unparsed` in agents-git-share (#329); `AX_E2E_BACKEND=live` for md-editor-caret `.sh`/`.ps1` (#377); mutant anchors C6, E6, T8, T20, M4, P7 (#330, #331, #336, #338) and H3 (#335, not a review PR); the missing `ax server enroll` heading in the CLI reference (#369).

Failures that already existed at 90b244c9 and are not fixed in this pass:

| Script | Failing check |
|---|---|
| gauntlet-admin-accent, gauntlet-admin-focus-lap | the focus-lap accent assertion (part 3) |
| gauntlet-md-editor-caret (`.sh`, `.ps1`) | "drag-select a wrapping paragraph does not ghost a second copy" (height delta 333.5, limit 24); fails identically at 90b244c9 |
| gauntlet-policy-revisions | expected schema version 20 (46 at 90b244c9, 47 now) |
| gauntlet-verbose-mcp-settings | checks a Settings toggle removed in 1b1efa06 (before the review) |
| gauntlet-ste-removal | a one-off snapshot compare against b8d832b1 |
| gauntlet-git-hooks, gauntlet-install-daemon-hygiene, gauntlet-turn-outcomes | step 2 exits silently when there are no failures; 109 CLI commands have no heading in `cli.md`; hook lines are now written as `'<path>/ax' …`; prune archives instead of deleting (P1) |
| gauntlet-per-turn-memory | layer 2 had 4 failures under heavy concurrent load; the 4 tests pass in isolation 3/3 with the normal and a fresh HOME. Exporting `AX_TELEMETRY=0` makes 3 ax-telemetry tests fail. |
| mutants-git-hooks M9, mutants-per-turn-memory M1–M3 and P1, mutants-turn-outcomes P2, P3, R6, R7, H8 and C1, gauntlet-graph-only.ps1 layer 8 (2 of 12) | anchors already stale at 90b244c9 |

## 5. Security, against a running fresh build

| Probe | Result |
|---|---|
| `curl --path-as-is` traversal on static, asset, DAV, API and file routes (`..`, `%2e%2e`, `..%2f`, `//`, `%5c`) | 404, 400 or 403 everywhere; `/api/source` answers 403 "path outside project root". Encoded `%2e%2e` and `//` on the app fallback got 200 with the app shell (no file leaked) → **404 after #387** |
| Foreign Host (`evil.example.com`, `127.0.0.1.nip.io`, `localhost.evil.com`, LAN IP, `0x7f000001`) | 403; loopback names 200 |
| Spoofed owner headers (`X-Forwarded-For`, `Forwarded`, `X-Real-IP`, `X-Forwarded-Host`, `CF-Connecting-IP`, `True-Client-IP`, `X-Ax-Local-Peer`), from loopback and from a LAN peer with and without the share token | no owner rights (401/403) |
| Read-only mode, 161 writing routes | all refused except `POST /api/web-auth/recovery/rotate`, which issued new codes; six more sign-in handlers lacked the check → **all refused after #387** |
| SonarQube proxy without Origin, with a foreign Origin, `Origin: null` or `Sec-Fetch-Site: cross-site` | 403 |
| Zip and tar fixtures with `..`, absolute, `//` and inner-escape entries | policy packages (web and CLI) and skill tar archives refused. A skill zip with an absolute entry was installed inside the skill (`enclosed_name` drops the `/`) → **refused after #387** |
| Absolute `source:` locally, in the Command Center and over remote MCP | refused; the outside file is never read |
| `ax_guard` outside the project (MCP, remote MCP, CLI) | refused with `outside-project` |

## 6. Data safety, in a temporary HOME

| Probe | Result |
|---|---|
| `install.sh --uninstall` keeps `~/.ax`; `--purge` removes it | **FAIL on main**: `--uninstall` deletes `~/.ax`, `--purge` does not exist, and the script runs `pkill -9 -x ax`. The fix is in the open delivery PR #332. |
| JSONC IDE config left byte-for-byte unchanged | Cursor, Claude, Gemini and Kiro configs unchanged. VS Code and Zed configs with comments were rewritten as plain JSON (with an `.ax-backup`) → **left byte-for-byte unchanged after #387**, with a message naming the file (owner decision) |
| Existing `.clinerules` (file and folder), `AGENTS.md`, `.windsurfrules` | preserved; ax appends its block once |
| Empty profile id (`""`, `"   "`, `"../x"`) | refused (web and CLI) |
| `ax daemon stop` with a stale pid naming a live `sleep` | the process survives; the stale record is removed |

## 7. Indexer robustness

| Probe | Result |
|---|---|
| Corpus of 391 files over 30 extensions: unbalanced braces, emoji/Latin-1/RTL identifiers, truncated files, invalid UTF-8 and NUL, BOM, a 4 MB line, 20k-deep nesting, a 50k-function file, 60-level folders, symlink loops | `ax init`, `ax index`, `ax index --force`, `ax sync`: exit 0, no panic, max RSS 232 MB; 281 files, 50292 nodes, 100056 edges |
| Fresh index of this repository (`git archive` of 7b73ec8e) | no panic; 1897 files, 22557 nodes, 137984 edges |
| Comparison with the pre-review binary | **not run** (no pre-review counts exist to compare with; building 90b244c9 was out of the time box). The long-lived index on this machine is not comparable: it uses an older binary and includes untracked files; the difference is in symbol kinds (function vs method) and new `imports`/`covers` edges, not lost coverage. |

## 8. End to end

| Stack | Result |
|---|---|
| `deploy/docker` (ax + Caddy) with Podman Compose, image built locally | healthy; `/health` 200, MCP initialize 401 without/wrong key and 200 with it, 27 tools, search works, http → https 308 |
| `deploy/portainer` | same results |
| `deploy/standalone` | healthy; `/health` 200, snapshot 401 without auth and with the pairing key, enrollment with a wrong key 403 |
| Quadlet units | `quadlet -dryrun` exit 0 for all four; translated to `podman run`: healthy, same probe results |
| Compose healthcheck | **defect**: always healthy under Podman, which splits the perl script on spaces → **fixed in #387** |
| `Dockerfile.standalone` on a 4 GB Podman machine | **defect**: out of memory, then out of disk → **documented and `CARGO_BUILD_JOBS` added in #387** |
| ax-admin against a local server | `tools/ax-admin-e2e.sh`, see part 3 |
| Installers' own test scripts | test-install-admin, -admin-ps1, -slim, -slim-ps1 pass |

## 9. Mutation spot check

30 fixes across all evidence files were reverted one at a time, and each named test was run: **30/30 caught**, and every test passes again on the restored code. 29 were caught by the named test. The exception was mcp-remote-002 (`read_guarded_project_file` reading any path directly): the named test still passed, because the later `outside-project` refusal (#329) hides the read; the oversized-file and FIFO tests caught it. #387 adds `guard_never_opens_a_file_outside_the_project`, which fails on that revert.

## Not run

- Comparison of index counts with the pre-review binary (part 7).
- `Dockerfile.standalone` end to end after the #387 change (an earlier build of the unchanged file succeeded with `CARGO_BUILD_JOBS=2` and `--layers=false`).
- Pre-existing gauntlet and mutant failures listed in part 4 were not fixed.
