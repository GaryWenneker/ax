# Evidence: savings and model use visible in ax-admin

Spec approval: not obtained (autonomous run). The spec is a draft; review it with this change.

## What was run

| Check | Command | Result |
|---|---|---|
| Unit tests, usage and MCP | `cargo test -p ax-usage -p ax-mcp --no-fail-fast` | all suites pass; see the note on one flaky test |
| Format | `cargo fmt --all -- --check` | clean |
| Lints | `cargo clippy -p ax-usage -p ax-mcp --all-targets -- -D warnings` | clean |
| Web UI types | `npm run typecheck` in `crates/ax-admin/web-ui` | clean |
| Web UI tests | `npm test` in `crates/ax-admin/web-ui` | 736 pass, 0 fail |
| Docs site tests | `npm test` in `site` | 122 pass |
| Hand mutants | `docs/specs/admin-savings-visible/mutants.sh` | 11 killed, 0 survived |
| Real run, CLI | `ax tool ax_cost --args '{}'` in an empty sandbox home | `import` lists both folders as not found, `savings` counts the call, text ends with "Saved this month: 0 tokens ($0.00), 0 graph calls of 1 calls" |
| Real run, browser | `tools/ax-admin-e2e.sh` with `e2e/docs-screenshots.spec.ts` (Usage page and cost card) | pass; screenshots in `site/public/screenshots/` |

## Notes

- `tools::tests::policy_manage_handles_agents_like_rules_and_skills` in `ax-mcp` failed once in a full parallel run and passed three times alone and in another full run. It does not touch the changed code.
- The tool catalog is 23,981 characters against a ceiling of 24,000.
- The web UI has no lint configuration, so no lint ran there.

## Not covered

- No run on Windows. The folder logic is tested with paths passed in, including `CLAUDE_CONFIG_DIR`.
- The full ax-admin end-to-end suite was not run, only the docs screenshot story for the changed page.
- Agents other than Claude Code and Cursor are not imported (known limit in the spec).

## Alternatives considered

- Count `ax_preflight` as a saving: rejected, it does not replace a file read, so the figure would no longer be honest.
- Import on a timer in the server: rejected, an import behind the read with a five minute freshness window needs no background task and no setting.
- A seventh tile for month savings: rejected, the tiles follow the chosen period (R1).
