# AX Resilient Memory: where the work stands

Updated 2026-12-03 on `feat/resilient-memory`. A new session reads this
file, then [SPEC.md](SPEC.md), then the plan it continues. The
machine-readable record is [progress.json](progress.json); the two must agree.

Registry: spec `ax-spec-resilient-memory` v1 (draft) with plans
`ax-plan-resilient-memory-a` to `-i` v1 (drafts), project `local`. Nothing is
approved; only the owner approves.

## Counters (from the plan tables, not estimated)

| | Count |
|---|---|
| Steps implemented (verified ones included) | 72 of 72 (A.1 to I.8; I.8 partial) |
| Steps verified | 5 of 72 (A.1 to A.5) |
| Steps tested | 35 (B.1 to B.8; C.1 to C.7; D.1 to D.8; E.1 to E.5, E.7, E.8; F.1, F.2, F.3, F.5, F.6; G.1 to G.7; H.1 to H.4, H.6 to H.8) plus C.8, E.6, F.4, F.7, F.8, G.8, H.5 partly. Last runs 2026-12-03: Phase C 547 of 547, Phase D 458 of 458, Phase E 1062 of 1062, Phase F 1084 of 1084 and ax-mcp lib 460 of 460, Phase G 1094 of 1094, ax-mcp lib 461 of 461 and web UI 501 of 501, Phase H 1103 of 1103 and ax-mcp 595 of 596 then 461 of 461 (one flaky test) |
| Steps blocked | 0 whole steps; AC-B.1.1 and C.8 MCP/CLI-only open; E.6 graph and replication untested; F.4 and F.8 not run against a real remote; G.8 browser story not run; H.5 Linux and Windows not run |
| Phases verified | 0 of 9 |
| End-to-end tests passed | 0 of 76 counted: the Phase B tests cover parts of 25 scenarios at crate level, but no scenario runs end to end before Phase D |
| Performance criteria measured and met | 5 of 12 ([PERFORMANCE.md](PERFORMANCE.md); debug profile) |

## Next, in order

1. Done: Phases B to I (each plan's results; [ACCEPTANCE.md](ACCEPTANCE.md), [REPORT.md](REPORT.md)).
2. Owner review of SPEC.md (protocol v1) — the decisions in section 9,
   including the single opt-in `ax_offline` tool.
3. An end-to-end run on a rebuilt slim ax: `ax offline` commands and
   `ax offline sync --remote` against `ax mcp remote serve` (needs the
   owner's build approval).
4. Run `e2e/offline.spec.ts` on a slim ax and ax-admin build (owner's
   build approval).
5. Run the CI matrix (Linux, Windows) by `workflow_dispatch` (owner's OK).
6. A release-profile benchmark, then a pull request into `main` (PLAN-I, I.8).

## Not done

Verification: the verdict in ACCEPTANCE.md is "not done". Performance is measured in debug only (PERFORMANCE.md); release,
peak memory and CPU are not. Linux and Windows have not run. The Offline &
recovery page in ax-admin exists; its browser story has not run.
