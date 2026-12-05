#!/usr/bin/env bash
# Exercises install-slim.ps1 with PowerShell 7 against a local HTTP server.
# Usage: test-install-slim-ps1.sh [path-to-a-headless-ax-binary-for-this-host]
# Without a binary, a stand-in script is installed. On macOS/Linux this checks
# download, checksum, extraction, upgrade, the tampered-archive refusal, a
# program that does not run and uninstall. The user PATH change and replacing a
# running ax.exe are Windows-only and are not covered here.
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
command -v pwsh >/dev/null 2>&1 || { echo "pwsh is required" >&2; exit 1; }
WORK="$(mktemp -d "${TMPDIR:-/tmp}/ax-slim-ps1.XXXXXX")"
SERVER=""
trap '[[ -n "$SERVER" ]] && kill "$SERVER" 2>/dev/null; rm -rf "$WORK"' EXIT

if [[ $# -ge 1 ]]; then
  BIN="$(cd "$(dirname "$1")" && pwd)/$(basename "$1")"
else
  BIN="$WORK/ax-standin"
  printf '#!/bin/sh\ncase "${1:-}" in version) echo "ax 0.0.0-test (headless)" ;; *) exit 2 ;; esac\n' > "$BIN"
  chmod 0755 "$BIN"
fi

TAG="v0.0.0-test"
REL="$WORK/rel/$TAG"
mkdir -p "$REL"
sha() { if command -v sha256sum >/dev/null 2>&1; then sha256sum "$@"; else shasum -a 256 "$@"; fi; }
sums() { (cd "$REL" && sha ax-slim-*.zip > SHA256SUMS); }
for arch in x64 arm64; do
  AX_DIST_DIR="$REL" bash "$ROOT/scripts/package-slim-release.sh" "win32-$arch" "$BIN" >/dev/null
done
sums

PORT="$(python3 -c 'import socket; s=socket.socket(); s.bind(("127.0.0.1",0)); print(s.getsockname()[1])')"
(cd "$WORK/rel" && exec python3 -m http.server "$PORT" --bind 127.0.0.1 >/dev/null 2>&1) &
SERVER=$!
for _ in $(seq 1 50); do curl -fs "http://127.0.0.1:$PORT/$TAG/SHA256SUMS" >/dev/null 2>&1 && break; sleep 0.1; done

# The API stand-in answers 404, so a pinned version is used as is.
run() {
  LOCALAPPDATA="$WORK/local" AX_SLIM_INSTALL_DIR="$WORK/inst" AX_VERSION= \
    AX_SLIM_DOWNLOAD_BASE="http://127.0.0.1:$PORT" AX_GITHUB_API="http://127.0.0.1:$PORT/no-api" AX_LATEST_URL="http://127.0.0.1:$PORT/no-latest.txt" \
    pwsh -NoProfile -NonInteractive -File "$ROOT/install-slim.ps1" "$@"
}
fail() { echo "FAIL: $*" >&2; exit 1; }
EXE="$WORK/inst/bin/ax.exe"

run -Version "$TAG" >"$WORK/install.log" 2>&1 || { cat "$WORK/install.log" >&2; fail "install"; }
[[ -f "$EXE" ]] || fail "ax.exe was not installed"
cmp -s "$EXE" "$BIN" || fail "installed binary differs"
grep -q "installing headless ax $TAG (win32-" "$WORK/install.log" || { cat "$WORK/install.log" >&2; fail "no install line"; }
# The new program is tried in the install folder (not %TEMP%), and that staging folder goes.
[[ -z "$(cd "$WORK/inst" && ls -d staging-* 2>/dev/null)" ]] || fail "a staging folder was left in the install folder"
echo "ok install"

printf 'stale' > "$EXE"
run -Version "${TAG#v}" >/dev/null 2>&1 || fail "upgrade (version without the v prefix)"
cmp -s "$EXE" "$BIN" || fail "upgrade left the old binary"
echo "ok upgrade"

# Without a version and without an API there is nothing to install.
if run >"$WORK/noapi.log" 2>&1; then fail "installed without a version and without the API"; fi
grep -q "Cannot find the newest release" "$WORK/noapi.log" || { cat "$WORK/noapi.log" >&2; fail "no API error"; }
cmp -s "$EXE" "$BIN" || fail "binary changed although nothing could be resolved"
echo "ok unreachable API reported"

mkdir -p "$WORK/good" && cp "$REL"/ax-slim-*.zip "$WORK/good/"
for zip in "$REL"/ax-slim-*.zip; do printf 'x' >> "$zip"; done
if run -Version "$TAG" >"$WORK/tamper.log" 2>&1; then fail "a tampered archive was installed"; fi
grep -q "checksum mismatch" "$WORK/tamper.log" || { cat "$WORK/tamper.log" >&2; fail "no checksum error"; }
cmp -s "$EXE" "$BIN" || fail "binary changed after a refused download"
echo "ok tampered archive refused"

# A download that does not run here leaves the working program in place.
for arch in x64 arm64; do
  rm -rf "$WORK/broken" && mkdir -p "$WORK/broken/ax-slim-win32-$arch"
  printf '#!/bin/sh\nexit 3\n' > "$WORK/broken/ax-slim-win32-$arch/ax.exe"
  chmod 0755 "$WORK/broken/ax-slim-win32-$arch/ax.exe"
  rm -f "$REL/ax-slim-win32-$arch.zip"
  (cd "$WORK/broken" && zip -q -r "$REL/ax-slim-win32-$arch.zip" "ax-slim-win32-$arch")
done
sums
if run -Version "$TAG" >"$WORK/broken.log" 2>&1; then fail "a program that does not run was installed"; fi
grep -q "does not run on this computer" "$WORK/broken.log" || { cat "$WORK/broken.log" >&2; fail "no does-not-run error"; }
cmp -s "$EXE" "$BIN" || fail "the working program was replaced by a broken one"
[[ ! -e "$EXE.new" ]] || fail "a staged file was left behind"
echo "ok unusable download refused"

# A release without the asset in SHA256SUMS is refused.
cp "$WORK/good"/ax-slim-*.zip "$REL/"
: > "$REL/SHA256SUMS"
if run -Version "$TAG" >"$WORK/nosum.log" 2>&1; then fail "installed without a checksum entry"; fi
grep -q "has no entry" "$WORK/nosum.log" || { cat "$WORK/nosum.log" >&2; fail "no missing-checksum error"; }
echo "ok missing checksum refused"

run -Uninstall >/dev/null 2>&1 || fail "uninstall"
[[ ! -e "$EXE" ]] || fail "ax.exe still present after uninstall"
echo "ok uninstall"
echo "install-slim.ps1: all checks passed"
