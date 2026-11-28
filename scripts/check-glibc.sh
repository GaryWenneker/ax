#!/usr/bin/env bash
# Fails when a Linux binary needs a newer glibc than the given version, so it would not
# start on older distributions ("version `GLIBC_2.xx' not found").
# Usage: check-glibc.sh <binary> <max-version, for example 2.35>
set -euo pipefail
BIN="${1:?binary}"
MAX="${2:?highest glibc version allowed}"
[[ -f "$BIN" ]] || { echo "binary not found: $BIN" >&2; exit 1; }
need="$(objdump -T "$BIN" | grep -o 'GLIBC_[0-9][0-9.]*' | sed 's/GLIBC_//' | sort -uV | tail -n 1)"
if [[ -z "$need" ]]; then
  echo "$BIN: no glibc symbol versions (static or not glibc)"
  exit 0
fi
if [[ "$(printf '%s\n%s\n' "$need" "$MAX" | sort -V | tail -n 1)" != "$MAX" ]]; then
  echo "::error::$BIN needs glibc $need; it must run on glibc $MAX" >&2
  objdump -T "$BIN" | grep "GLIBC_$need" | awk '{print $NF}' | sort -u | head -20 >&2
  exit 1
fi
echo "$BIN: needs glibc $need (at most $MAX)"
