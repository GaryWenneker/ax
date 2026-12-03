# AX-PLAN-RESILIENT-MEMORY-I: Documentation, migration and release

Spec: AX-SPEC-RESILIENT-MEMORY ([SPEC.md](../SPEC.md)). Depends on: Phase A-H.
Status: see the table. Draft; capture is not approval. Acceptance criteria are
the AC ids of the same step in [REQUEST.md](../REQUEST.md) section 13.

| Step | What | Status | Evidence |
|---|---|---|---|
| I.1 Technical documentation | architecture, protocol, schemas, recovery semantics | IMPLEMENTED | SPEC.md section 1 rewritten as built (component per crate); sections 2 to 7 protocol and recovery; JSON Schemas in `crates/ax-offline/templates/`; a stale "250 ms" corrected to the configured 50 ms |
| I.2 User documentation | offline operation, fallback, recovery, troubleshooting | IMPLEMENTED | New `site/src/content/docs/guides/offline-memory.md` (fallback ladder and status lines, lifecycle, troubleshooting table), sidebar link, links from `guides/memory.md` and README |
| I.3 Integration documentation | MCP, CLI, file-only, remote | IMPLEMENTED | Guide section "Integrations" with a file-only example (event plus ready marker); `reference/cli.md` and `reference/mcp-server.md` from Phase F/G |
| I.4 Migration | existing and new projects, configurations, pending journals | IMPLEMENTED | Guide section "Migration": automatic migrations (`offline_applied`, `offline_id_map`), `ax upgrade` refreshing unedited agent files once per version, defaults without an `"offline"` key, events written before an upgrade |
| I.5 Product documentation | feature docs, compatibility matrix, limitations | IMPLEMENTED | Guide sections "Compatibility" and "Limitations". No changelog or per-version page (rule `no-per-version-updates`) |
| I.6 Final acceptance audit | requirements, steps, criteria, evidence | IMPLEMENTED | [ACCEPTANCE.md](../ACCEPTANCE.md): verdict not done; objectives, 72 steps, scenarios and PERF with what closes each gap. Found and fixed: PLAN-D still said PARTIAL for D.5 and D.7, which Phase F completed |
| I.7 Implementation report | components, decisions, tests, benchmarks, risks | IMPLEMENTED | [REPORT.md](../REPORT.md), the 20 sections of REQUEST.md section 18 |
| I.8 Release readiness | builds, packaging, slim and headless, commit, repository status | PARTIAL | Checklist below. Nothing built, packaged, tagged or published |

The documents were checked by hand: every link of the new guide resolves to an
existing page and heading. The site was not built.

## I.8 Release readiness, 2026-12-03

| Check | State |
|---|---|
| Branch | `feat/resilient-memory`, pushed; 8 commits ahead of `origin/main`, 3 behind; `git merge-tree` reports no conflicts |
| Pull request | None opened |
| Rust tests | 1103 of 1103 (core crates), ax-mcp 461 of 461 lib, last run Phase H |
| Web UI | `tsc` clean, 501 of 501 (Phase G) |
| Slim build | Compile check clean; no binary built, nothing installed |
| ax-admin build | Not built (its `build.rs` runs `npm ci`) |
| Platforms | macOS only; CI matrix not dispatched |
| Version | `ax-cli` 2026.3.0 in `Cargo.toml`; `site/public/releases/latest.txt` says v2026.2.0. Not bumped, no tag |
| Spec approval | SPEC.md and plans A to I are drafts |
| Publish or deploy | Not done; needs the owner's authorization |

Before a release: owner approval of the spec, a slim ax and ax-admin build
with the end-to-end runs, the CI matrix, then a pull request into `main`.
