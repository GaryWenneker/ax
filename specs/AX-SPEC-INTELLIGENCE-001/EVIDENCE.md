# AX-SPEC-INTELLIGENCE-001: evidence ledger

One section per phase. Round and audit records sit in `execution/rounds/` and `execution/audits/`; the append-only history is `execution/audit-log.jsonl`. Failures and limitations are recorded as well as passes. No secrets.

## Execution environment (2026-12-06)

- Container: Linux cloud session; `cargo`/`rustc` at `/root/.cargo/bin`, Node 22 at `/opt/node22/bin`.
- ax MCP server: not connected. `ax` CLI: not on PATH. ax mode is **DEGRADED / AX: OFFLINE**. No `.ax/` directory exists in the checkout, so no offline manifest; state is persisted in this git-tracked directory, which is the repo's existing spec convention (`specs/<id>/SPEC.md` + `EVIDENCE.md`).
- Subagents: the Agent tool is available. Agents in this session share the same underlying model as the orchestrator. They run in separate contexts with role-limited write scope, which gives separation of context but not independence of model. This is recorded as limitation L5.

## Cross-cutting limitations and conflicts

| ID | Limitation | Effect | Handling |
|---|---|---|---|
| L1 | `.agents/rules/slim-ax-only.mdc` (priority 1000) requires the owner's yes before every local build, and forbids building in the cloud to get a binary to run or test. | Phase-boundary builds and build-dependent baselines (P01.F) cannot run autonomously in this cloud session. | Recorded as BLOCKED on owner approval. Doc-only phases record build N/A. |
| L2 | The spec asks for a rebase after every round; the session's git policy forbids force-pushing a published branch. | Rebase is safe only for unpublished commits. | Rebase local round commits onto `origin/main` before the first push; after publishing, integrate `origin/main` by merge. Each round records which. |
| L3 | No ax MCP or CLI. | No `ax_preflight`, no graph tools, no AX-native spec/plan store. | Plain Grep/Read; state in `specs/AX-SPEC-INTELLIGENCE-001/`. |
| L4 | `always-commit-and-push-finished-work` says to merge PRs; the session policy forbids opening a PR unless the owner asks. | No PR is opened. | Work is committed and pushed to `claude/new-session-ei5m3p` only. |
| L5 | Subagents share the orchestrator's model. The `subagents` rule asks every subagent to run ax preflight, which is impossible without ax. | Audits are context-independent, not model-independent. | Labelled as such. No step is called independently VERIFIED from the orchestrator's own review. |
| L6 | The spec header says "Proposed"; the ax spec rule says capture is not approval. | The spec is stored as received and not treated as approved beyond what its own text authorises (P00, P01, then unblocked phases). | Any change to scope is a draft for the owner. |

## P00: Development governance and evidence infrastructure

Base commit: `a7a5a83ad1fc44992b040e45311fd3044090b6a3`. Round: `P00-R01` (implementation, orchestrator), then `P00-R02` (independent audit).

| Step | Evidence | Status |
|---|---|---|
| P00.A | Inspected: `.agents/rules/*.mdc` (58 rules, including `slim-ax-only`, `subagents`, `always-commit-and-push-finished-work`, `docs-with-features`, `cli-mcp-parity-ide-rules`, `generated-files`, `english-only`), `.agents/skills/` (`ship`, `subagents`, `pr`, `pre-pr-check`), spec convention `specs/<date>-<slug>/SPEC.md` + `EVIDENCE.md` and `docs/specs/`, evidence locations `docs/evidence/`, `docs/audits/`, `.github/PIPELINES.md`, every workflow trigger (table below). | IMPLEMENTED |
| P00.B | `.agents/rules/development-orchestration.mdc` (CRITICAL, scope project, tag `ax-repo-internal`, not shared) holds roles, independence, delegation brief, phases/rounds, rebase checkpoint, evidence layout, IDs and states. Pointer added in `AGENTS.md` outside the AX-managed block. | IMPLEMENTED |
| P00.C | Rule section "Phases and rounds" item 6: no routine waits; genuine blockers stop dependent work only. | IMPLEMENTED |
| P00.D | Rule items 2–5. The build-triggering workflow inventory is below: nothing builds on a feature-branch push. | IMPLEMENTED |
| P00.E | Rule section "Rebase checkpoint after every round"; integration base `origin/main` (`git remote show origin`: HEAD branch main). | IMPLEMENTED |
| P00.F | `PROGRESS.md`, `EVIDENCE.md`, `execution/state.json`, `execution/rounds/`, `execution/audits/`, `execution/audit-log.jsonl`. Concurrency: one file per round/audit record, single writer each; only the orchestrator appends to the log and edits the index/ledger. Recovery: read `state.json` and the log, fetch, reconcile. | IMPLEMENTED |
| P00.G | `execution/state.json` → `pink_gate` (PAUSED, `threshold: null`, scoring/activation/auto-rounds false, evidence collection true); same block in the rule. No code reads it, so nothing can activate it. | IMPLEMENTED |
| P00.H | Independent audit `P00-R02`, see below. | see audit |

### Workflow trigger inventory (P00.D)

| Workflow | Automatic triggers | Builds code? | Effect on phase rule |
|---|---|---|---|
| `ci.yml`, `release.yml`, `deploy-site.yml`, `deploy-telemetry.yml`, `standalone-docker.yml`, `installers-live.yml` | none (`workflow_dispatch` only) | yes when dispatched | Never dispatched mid-phase. |
| `chocolatey.yml`, `homebrew.yml` | `workflow_call` (+ dispatch) | packaging | Only via release. |
| `dependency-policy.yml` | `pull_request` touching lockfiles, manifests, `.github/workflows/**`, Dockerfiles | dependency checks only | Avoid those paths mid-phase. |
| `dependency-monitor.yml`, `dependency-autofix.yml` | push to `main` on lockfiles; daily schedule | checks only | Not affected by feature-branch pushes. |
| `deploy-templates.yml` | push to `main` / PR on `deploy/**`, `render.yaml`, `.do/**` | template validation | Avoid those paths mid-phase. |
| `deploy-maintenance.yml`, `mcp-spec-monitor.yml` | weekly schedule | no | Unrelated. |

Conclusion: pushing `claude/new-session-ei5m3p` triggers no build. Workflows stay manual-only (owner suspension of 2026-10-11 respected; nothing re-enabled).

### P00 build/test boundary

Build: NOT_APPLICABLE. P00 changes only Markdown, JSON and one `.mdc` policy file. No Rust, TypeScript or workflow file changed, and no existing rule requires a build for policy docs.
