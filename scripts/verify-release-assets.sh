#!/usr/bin/env bash
# Verify that every release archive exists before the GitHub upload: six of headless ax
# (ax-slim-*) and six of ax-admin. The full ax is no longer released.
#
# Usage:
#   bash scripts/verify-release-assets.sh           # checks ./dist
#   bash scripts/verify-release-assets.sh /path/to/dist
set -euo pipefail

DIST="${1:-dist}"
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
if [[ "$DIST" != /* ]]; then
  DIST="${ROOT}/${DIST}"
fi

REQUIRED=(
  ax-slim-linux-x64.tar.gz
  ax-slim-linux-arm64.tar.gz
  ax-slim-darwin-x64.tar.gz
  ax-slim-darwin-arm64.tar.gz
  ax-slim-win32-x64.zip
  ax-slim-win32-arm64.zip
  ax-admin-linux-x64.tar.gz
  ax-admin-linux-arm64.tar.gz
  ax-admin-darwin-x64.tar.gz
  ax-admin-darwin-arm64.tar.gz
  ax-admin-win32-x64.zip
  ax-admin-win32-arm64.zip
)
# Archives of the full ax must not be published.
RETIRED=(
  ax-linux-x64.tar.gz
  ax-linux-arm64.tar.gz
  ax-darwin-x64.tar.gz
  ax-darwin-arm64.tar.gz
  ax-win32-x64.zip
  ax-win32-arm64.zip
)

missing=()
for name in "${REQUIRED[@]}"; do
  [[ -f "${DIST}/${name}" ]] || missing+=("$name")
done
retired=()
for name in "${RETIRED[@]}"; do
  [[ ! -e "${DIST}/${name}" ]] || retired+=("$name")
done

if ((${#missing[@]} > 0)); then
  echo "ax: incomplete release — missing ${#missing[@]}/${#REQUIRED[@]} required asset(s) in ${DIST}:" >&2
  for name in "${missing[@]}"; do
    echo "  - ${name}" >&2
  done
  echo >&2
  echo "Required: headless ax and ax-admin for Windows, macOS and Linux, on x64 and arm64." >&2
  exit 1
fi
if ((${#retired[@]} > 0)); then
  echo "ax: ${DIST} holds archives of the full ax, which is no longer released:" >&2
  for name in "${retired[@]}"; do
    echo "  - ${name}" >&2
  done
  exit 1
fi

echo "OK: all ${#REQUIRED[@]} release assets present in ${DIST}"
