#!/usr/bin/env bash
# SPEC-12 V8 (AOO-12-09): the `orchestration` cargo feature decides whether
# the orchestration crate is linked into the headless ax.
#
#   docs/specs/agent-orchestration-overhaul/evidence/12/feature-check.sh
#
# Fails when the headless feature set without `orchestration` still has
# ax-orchestrator in its normal dependency tree, or when the set with it has
# lost it. Reads Cargo metadata only; nothing is built.
set -euo pipefail
cd "$(dirname "$0")/../../../../.."

without="minimal-grammars mimalloc replication"
with="minimal-grammars mimalloc replication orchestration"
status=0

tree() { cargo tree --locked -p ax-cli --no-default-features --features "$1" -e normal --prefix none 2>&1; }

if out="$(tree "$without")"; then
  if grep -q '^ax-orchestrator ' <<<"$out"; then
    echo "FAIL: --features \"$without\" links ax-orchestrator:"
    grep '^ax-orchestrator ' <<<"$out" | sort -u
    status=1
  else
    echo "ok: --features \"$without\" has no ax-orchestrator"
  fi
else
  echo "FAIL: cargo tree --features \"$without\" failed:"; echo "$out"; status=1
fi

if out="$(tree "$with")"; then
  if grep -q '^ax-orchestrator ' <<<"$out"; then
    echo "ok: --features \"$with\" links ax-orchestrator"
  else
    echo "FAIL: --features \"$with\" has no ax-orchestrator"
    status=1
  fi
else
  echo "FAIL: cargo tree --features \"$with\" failed:"; echo "$out"; status=1
fi
exit $status
