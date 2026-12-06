# P02-I: integration of `feat/ax-intelligence` (OD-01, ADR-000)

Plan by a read-only Plan subagent (L5, OD-03), stored by the orchestrator (condensed). Inputs: `origin/main` `a7a5a83`, branch tip `891c8200`, merge base `9969e024` (2026-11-29). The branch has 52 linear commits; main has 336 since the base. `git merge-tree --write-tree` gives tree `bc8f6ee3`.

## Conflicts (7 files)

| File | Resolution |
|---|---|
| `crates/ax-mcp/src/tools.rs` | Take main's prompt hook (`policy_sources()` refactor). Re-insert the branch's two `#[cfg(feature="intelligence")]` blocks: `intelligence_hook::apply` between `predicted_block` and `maybe_reorder`, and the note insert after `record_totals`. |
| `crates/ax-mcp/src/remote/server.rs` | Write-gate: keep both `ax_offline` and `ax_intelligence`. Service start: keep main's `orchestration_host` supervisor; the branch's 60 s runner loop moves onto it (D11, step E). |
| `crates/ax-admin/web-ui/src/pages.ts` | Union of `PageId` and `NavGroupId` (agents + intelligence). |
| `crates/ax-admin/web-ui/src/pages/index.tsx` | Keep both imports. |
| `crates/ax-admin/web-ui/src/pages.test.ts` | Nav order `home, policy, agents, code, reference, activity, intelligence, system`; tool list with both `ax_orchestration` and `ax_intelligence`; keep both sides' tests. |
| `crates/ax-admin/web-ui/package.json` | Join the `test` file lists. |
| `site/astro.config.mjs` | Keep both sidebar entries. |

Clean merges that may still break semantically: ax-cli `main.rs` / `help_text.rs` / `commands/mod.rs` (main's "every MCP tool from the CLI" change `92a1cf9f`), `new_tools_smoke.rs`, `remote_admin.rs`.

Old ax is not touched. No new third-party crates (lockfile drift only). The crate version is `10.1.4`; align it with the workspace.

## Reconciliation (P01-F703)

- **D11 runner:** keep `jobs.rs` (tables, fenced lease, job kinds). Drop the spawned loop in `server.rs`. Drive `runner::tick` from `ax-mcp/src/orchestration_host.rs`, which covers both `ax mcp remote serve` and `ax server run`. Use `ax_orchestrator::service::replication_role` for the Primary check. Follow-up: intelligence job kinds become non-agent orchestrator jobs (P04).
- **D4 `~/.ax/intelligence.db`:** keep it (user-wide budgets must not be per project or replicated). Resolve it through the same `AX_HOME_DIR` as ax-global-db.
- **Learning:** keep it as settings-profile versioning plus the human-approved promotion gate. No model, adapter or weight records: model lifecycle goes only through `ax-neural` (ADR-006). Enforce this with a schema test.

## Steps

| ID | Step | Owned paths |
|---|---|---|
| P02-I.A | Merge `891c8200` into the writing branch (separate worktree while the P01 measurement runs) | git |
| P02-I.B | Resolve Rust conflicts in `tools.rs`, `remote/server.rs` | `crates/ax-mcp/src/**` |
| P02-I.C | Fit `ax intelligence` into main's CLI registry; align crate version | `crates/ax-cli/**`, `crates/ax-intelligence/Cargo.toml`, `Cargo.lock` |
| P02-I.D | Resolve admin web-ui conflicts | `crates/ax-admin/web-ui/**` |
| P02-I.E | Move the D11 runner onto `orchestration_host` | `crates/ax-mcp/src/orchestration_host.rs`, `remote/server.rs`, `crates/ax-cli/src/server_http.rs`, `crates/ax-intelligence/src/runner.rs` |
| P02-I.F | D4 home-dir parity; learning boundary schema test; ADR notes | `crates/ax-intelligence/src/{storage,learning,dispatch}.rs`, `adr/` |
| P02-I.G | Docs/CI/slim union; slim default feature held for an owner decision | `site/**`, `.github/workflows/{ci,release}.yml`, `slim/**` |
| P02-I.H | Boundary: build/test (needs the owner's build yes), evidence | `specs/AX-SPEC-INTELLIGENCE-001/**` |

Boundary checks (after the owner's yes): `cargo check` of slim ax-cli with and without `intelligence` and without `replication`; `cargo test -p ax-intelligence`; `cargo test -p ax-mcp` with and without the feature; `cargo test -p ax-cli --features intelligence --test intelligence_cli`; `cargo test -p ax-orchestrator`; web-ui `npm run typecheck && npm test`; clippy `-D warnings`; `cargo fmt --check`; `python3 scripts/check_dependency_age.py`; `cargo check -p ax-cli` with default features (old ax still compiles; on failure stop and ask, per `slim-ax-only`).

Deviation from the subagent's plan: no `cargo check` after each step (phase-boundary rule). Work happens on the writing branch, not a new `feat/` branch (session push policy).
