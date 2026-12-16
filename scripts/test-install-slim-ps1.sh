#!/usr/bin/env bash
# Exercises install-slim.ps1 with PowerShell 7 against a local HTTP server.
# Usage: test-install-slim-ps1.sh [path-to-a-headless-ax-binary-for-this-host]
# Without a binary, a stand-in script is installed. On macOS/Linux this checks
# download, checksum, extraction, upgrade, the previous program an upgrade keeps
# and the rollback to it, the tampered-archive refusal, a program that does not
# run and uninstall. The user PATH change, replacing a running ax.exe and a
# program that Windows refuses after its first start are Windows-only and are
# not covered here.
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
[[ ! -e "$EXE.previous" ]] || fail "a first install kept a previous program"
if grep -q "AX_ROLLBACK" "$WORK/install.log"; then fail "a first install names a rollback"; fi
echo "ok install"

# Nothing to go back to: said plainly, and nothing changes.
if run -Rollback >"$WORK/norollback.log" 2>&1; then fail "a rollback without a previous program succeeded"; fi
grep -q "there is no previous ax to go back to" "$WORK/norollback.log" || { cat "$WORK/norollback.log" >&2; fail "no missing-previous message"; }
cmp -s "$EXE" "$BIN" || fail "a refused rollback changed ax.exe"
echo "ok rollback without a previous program refused"

printf 'stale' > "$EXE"
printf 'leftover' > "$EXE.old-0123"
run -Version "${TAG#v}" >"$WORK/upgrade.log" 2>&1 || { cat "$WORK/upgrade.log" >&2; fail "upgrade (version without the v prefix)"; }
cmp -s "$EXE" "$BIN" || fail "upgrade left the old binary"
echo "ok upgrade"

# The replaced program is kept, once, and the last line names the way back.
[[ "$(cat "$EXE.previous" 2>/dev/null)" == stale ]] || fail "the replaced program was not kept as ax.exe.previous"
[[ ! -e "$EXE.old-0123" ]] || fail "a leftover of a running ax was not removed"
tail -n 1 "$WORK/upgrade.log" | grep -q "is kept as .*ax.exe.previous.*AX_ROLLBACK = '1'; irm https://getax.wenneker.io/install-slim.ps1 | iex" \
  || { cat "$WORK/upgrade.log" >&2; fail "the last line does not name the rollback command"; }
# Installing the same program again keeps the older copy.
run -Version "$TAG" >/dev/null 2>&1 || fail "reinstall"
[[ "$(cat "$EXE.previous")" == stale ]] || fail "a reinstall of the same program replaced the kept copy"
[[ "$(cd "$WORK/inst/bin" && ls | wc -l | tr -d ' ')" == 2 ]] || fail "more than ax.exe and ax.exe.previous in bin: $(ls "$WORK/inst/bin")"
echo "ok previous program kept"

# Rollback through the environment (irm | iex takes no options): the two swap.
AX_ROLLBACK=1 run >"$WORK/rollback.log" 2>&1 || { cat "$WORK/rollback.log" >&2; fail "rollback (AX_ROLLBACK=1)"; }
[[ "$(cat "$EXE")" == stale ]] || fail "rollback did not put the previous program back"
cmp -s "$EXE.previous" "$BIN" || fail "rollback did not keep the program it replaced"
grep -q "does not start here either" "$WORK/rollback.log" || { cat "$WORK/rollback.log" >&2; fail "a previous program that does not start was not reported"; }
# And back again with the switch: a rollback can be undone.
run -Rollback >"$WORK/rollback2.log" 2>&1 || { cat "$WORK/rollback2.log" >&2; fail "rollback (-Rollback)"; }
cmp -s "$EXE" "$BIN" || fail "the second rollback did not swap back"
[[ "$(cat "$EXE.previous")" == stale ]] || fail "the second rollback lost the other program"
grep -q "put the previous ax back: ax 0.0.0-test" "$WORK/rollback2.log" || { cat "$WORK/rollback2.log" >&2; fail "rollback does not name the version it put back"; }
grep -q "the same command swaps them again" "$WORK/rollback2.log" || fail "rollback does not say it can be undone"
[[ "$(cd "$WORK/inst/bin" && ls | wc -l | tr -d ' ')" == 2 ]] || fail "rollback left files behind: $(ls "$WORK/inst/bin")"
echo "ok rollback and undo"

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
[[ ! -e "$EXE.previous" ]] || fail "ax.exe.previous still present after uninstall"
echo "ok uninstall"
echo "install-slim.ps1: all checks passed"
