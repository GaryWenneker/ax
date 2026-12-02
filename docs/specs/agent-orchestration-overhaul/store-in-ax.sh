#!/usr/bin/env bash
# Store the agent-orchestration-overhaul spec, its 12 plans and the phase-01
# findings in the ax project database of the current repository (CLI-only path,
# same functions as ax_spec_create / ax_spec_plan / ax_remember).
#
# Usage (from the repository root, with `ax` on PATH and the project initialised):
#   bash docs/specs/agent-orchestration-overhaul/store-in-ax.sh
#
# Idempotent for the spec and plans (a repeated create returns the recorded one or
# "exists"); memories are stored again on every run, so run it once per database.
set -euo pipefail
DIR="docs/specs/agent-orchestration-overhaul"
SESSION="${AX_SESSION:-aoo-phase-01}"
PROJECT="${AX_PROJECT_ID:-ax}"

body() { # kind file planId title [specTitle specFile]
  python3 -I - "$@" <<'PY'
import json, sys
kind, plan_file, plan_id, plan_title = sys.argv[1:5]
d = {"projectId": sys.argv[-1], "specId": "agent-orchestration-overhaul", "planId": plan_id,
     "planTitle": plan_title, "planBody": open(plan_file, encoding="utf-8").read(),
     "sessionId": sys.argv[-2], "turnId": f"{sys.argv[-2]}-{plan_id}"}
if kind == "create":
    d["specTitle"] = sys.argv[5]
    d["specBody"] = open(sys.argv[6], encoding="utf-8").read()
print(json.dumps(d))
PY
}

ax spec-create "$(body create "$DIR/PLAN-01.md" aoo-plan-01 "Phase 01: audit and specification" \
  "Agent orchestration overhaul" "$DIR/SPEC.md" "$SESSION" "$PROJECT")"

titles=(
  "02:Phase 02: single definition store and real migrations"
  "03:Phase 03: optional module activation and gates"
  "04:Phase 04: execution engine correctness"
  "05:Phase 05: scheduler host and workers"
  "06:Phase 06: security"
  "07:Phase 07: budgets and cost"
  "08:Phase 08: context, snapshot, replay"
  "09:Phase 09: vendor integration"
  "10:Phase 10: interfaces and service-crate consolidation"
  "11:Phase 11: admin UI"
  "12:Phase 12: performance, migration tests, failure suite, docs, independent audit"
)
for entry in "${titles[@]}"; do
  n="${entry%%:*}"; t="${entry#*:}"
  ax spec-plan "$(body plan "$DIR/PLAN-$n.md" "aoo-plan-$n" "$t" "$SESSION" "$PROJECT")"
done

# Durable findings, fetched by trigger name in a new session.
ax remember --kind decision --title "AOO handoff: agent-orchestration-overhaul phase state" \
  --trigger aoo-handoff --tag agent-orchestration --file "$DIR/PLANS.md" \
  "Agent orchestration overhaul. Spec agent-orchestration-overhaul (draft, NOT approved) with plans aoo-plan-01..12 under it; files in $DIR. Phase 01 (audit) delivered 2026-12-02 on commit 7938f5bc; phase 02 NOT started. Open: AOO-01-08 (test-suite baseline: needs owner's build yes per slim-ax-only), AOO-01-12 (owner approval of SPEC and PLAN-02), owner questions Q1-Q6 in SPEC.md. Resume: read PLANS.md Checkpoint, SPEC.md 'Points the owner must decide', then PLAN-02.md."
ax remember --kind bug_fix --title "AOO audit: critical orchestration defects OD-01..06" \
  --trigger aoo-audit --trigger aoo-critical --tag agent-orchestration --file "$DIR/AUDIT.md" \
  "OD-01 two agent stores: runtime reads orch_agents, policy_agents (SPEC-1B) cannot run (live). OD-02 ax schedule serve runs runs inline, one at a time (orch.rs:1076). OD-03 run >90s drops next fire under default Missed::Skip (schedule.rs:124,454). OD-04 any error ends the scheduler (.map_err(err)?). OD-05 secrets stored raw in orch_runs.output/error, logs are redacted (live). OD-06 agent inherits HOME/PATH and can run ax run approve / kill-switch off; no actor check. Full list OD-01..58 and OA-01..10 in $DIR/AUDIT.md."
ax remember --kind architecture --title "AOO audit: architecture problems OA-01..10" \
  --trigger aoo-architecture --tag agent-orchestration --file "$DIR/AUDIT.md" \
  "Commit 95842fb8 kept a full registry in ax-orchestrator although approved SPEC-1B made agents policy (OA-01). Logic in ax-cli/ax-mcp (OA-02). Scheduler in ax schedule serve, not ax server run (OA-03). ensure_schema instead of ax-db migrations, tables in both ax.db and global.db (OA-04). Run state shares ax.db with indexer, contention unmeasured (OA-05). Duplicates redaction, budgets, snapshot/replay, vendor catalog, context (OA-06). Adapter trait 5/12 ops, only claude runtime, flags unverified (OA-07). Module not optional; reads create tables (OA-08). Security rests on agent not running ax (OA-09). Old PLAN.md status contradicts code (OA-10)."
ax remember --kind note --title "AOO baseline 2026-12-02 (debug build)" \
  --trigger aoo-baseline --tag agent-orchestration --file "$DIR/AUDIT.md" \
  "Debug build target-dev/debug/ax 2026.3.0, 4 vCPU container. ax init on repo: 505.5s, 376MB RSS, 23955 nodes, ax.db 129.6MB. ax preflight: median 1.16s (1.07-1.25), RSS ~150MB, inject 88,799 chars, 9,781 syscalls (7,818 pread64, 77 pwrite64, 3 fsync), opens ax.db, global.db, usage.db; touches no orch_* table. ax agent list 0.05s/66MB; serve --once 0.07-0.09s/68MB; idle serve 30s = 16 pwrite64. Test suites NOT run (build approval needed)."
ax remember --kind convention --title "AOO: builds need the owner's yes (slim-ax-only)" \
  --trigger aoo-builds --tag agent-orchestration \
  "For agent-orchestration-overhaul work: ask the owner before every local build and clean build output after (slim-ax-only, CRITICAL). A default-feature cargo build of ax-cli rebuilds crates/ax-web/web-ui/dist (old ax) - restore it with git checkout/clean; build slim ax instead. ax init modifies AGENTS.md and seeds .agents/rules - do not commit those side effects."
echo "Stored. Check: ax spec agent-orchestration-overhaul ; ax recall --cue aoo-handoff"
