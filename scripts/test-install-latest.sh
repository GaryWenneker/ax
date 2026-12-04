#!/usr/bin/env bash
# Tests how install-slim.sh, install-admin.sh and (with pwsh) install-slim.ps1 and
# install-admin.ps1 find the newest release when the GitHub API refuses, as behind a
# company proxy or on a shared connection over GitHub's limit: they read the version the
# website names (latest.txt) and install it; with neither reachable they stop with a
# message that names AX_VERSION. No network: a local server stands in for both.
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
WORK="$(mktemp -d "${TMPDIR:-/tmp}/ax-install-latest.XXXXXX")"
SERVER=""
trap '[[ -n "$SERVER" ]] && kill "$SERVER" 2>/dev/null; rm -rf "$WORK"' EXIT
fail() { echo "FAIL: $*" >&2; exit 1; }
sha() { if command -v sha256sum >/dev/null 2>&1; then sha256sum "$@"; else shasum -a 256 "$@"; fi; }

case "$(uname -s)" in Linux) OS=linux ;; Darwin) OS=darwin ;; *) fail "unsupported host" ;; esac
case "$(uname -m)" in x86_64|amd64) ARCH=x64 ;; aarch64|arm64) ARCH=arm64 ;; *) fail "unsupported host" ;; esac

BIN="$WORK/standin"
printf '#!/bin/sh\ncase "${1:-}" in version) echo "ax 0.0.0-test (headless)" ;; *) exit 2 ;; esac\n' > "$BIN"
chmod 0755 "$BIN"

TAG="v2099.7.1"
REL="$WORK/rel/$TAG"
mkdir -p "$REL"
AX_DIST_DIR="$REL" bash "$ROOT/scripts/package-slim-release.sh" "$OS-$ARCH" "$BIN" >/dev/null
AX_DIST_DIR="$REL" bash "$ROOT/scripts/package-admin-release.sh" "$OS-$ARCH" "$BIN" >/dev/null
for arch in x64 arm64; do
  AX_DIST_DIR="$REL" bash "$ROOT/scripts/package-slim-release.sh" "win32-$arch" "$BIN" >/dev/null
  AX_DIST_DIR="$REL" bash "$ROOT/scripts/package-admin-release.sh" "win32-$arch" "$BIN" >/dev/null
done
(cd "$REL" && sha ax-* > SHA256SUMS)
printf '%s\n' "$TAG" > "$WORK/rel/latest.txt"

PORT="$(python3 -c 'import socket; s=socket.socket(); s.bind(("127.0.0.1",0)); print(s.getsockname()[1])')"
# The API answers 403 Forbidden, the way GitHub does over its limit; files are served as is.
cat > "$WORK/server.py" <<'PY'
import http.server, sys, os
os.chdir(sys.argv[2])
class H(http.server.SimpleHTTPRequestHandler):
    def do_GET(self):
        if self.path.startswith('/api/'):
            self.send_response(403); self.end_headers(); self.wfile.write(b'{"message":"API rate limit exceeded"}'); return
        super().do_GET()
    def log_message(self, *a): pass
http.server.ThreadingHTTPServer(('127.0.0.1', int(sys.argv[1])), H).serve_forever()
PY
python3 "$WORK/server.py" "$PORT" "$WORK/rel" &
SERVER=$!
for _ in $(seq 1 50); do curl -fs "http://127.0.0.1:$PORT/latest.txt" >/dev/null 2>&1 && break; sleep 0.1; done
BASE="http://127.0.0.1:$PORT"

# install INSTALLER LATEST-URL: newest release, API refusing, into a fresh folder.
install() {
  local installer="$1" latest="$2" dest="$WORK/inst-$RANDOM$RANDOM"
  local common=(HOME="$WORK/home" GITHUB_TOKEN= GH_TOKEN= AX_VERSION= AX_VERIFY=off AX_SKIP_PROJECT_INIT=1
    AX_GITHUB_API="$BASE/api" AX_LATEST_URL="$latest")
  case "$installer" in
    install-slim.sh) env "${common[@]}" AX_SLIM_DOWNLOAD_BASE="$BASE" sh "$ROOT/install-slim.sh" --bin-dir "$dest" ;;
    install-admin.sh) env "${common[@]}" AX_ADMIN_DOWNLOAD_BASE="$BASE" sh "$ROOT/install-admin.sh" --bin-dir "$dest" ;;
    install-slim.ps1) env "${common[@]}" LOCALAPPDATA="$WORK/local" AX_SLIM_INSTALL_DIR="$dest" AX_SLIM_DOWNLOAD_BASE="$BASE" \
      pwsh -NoProfile -NonInteractive -File "$ROOT/install-slim.ps1" ;;
    install-admin.ps1) env "${common[@]}" LOCALAPPDATA="$WORK/local" AX_ADMIN_INSTALL_DIR="$dest" AX_ADMIN_DOWNLOAD_BASE="$BASE" \
      pwsh -NoProfile -NonInteractive -File "$ROOT/install-admin.ps1" ;;
  esac
}
flat() { perl -0pe 's/\e\[[0-9;]*m//g; s/\s*\n\s*(\|\s*)?/ /g' "$1"; }

check() {
  local i="$1" log="$WORK/$1.log"
  install "$i" "$BASE/latest.txt" >"$log" 2>&1 || { cat "$log" >&2; fail "$i: did not install with the API refusing"; }
  flat "$log" | grep -qF "installing $TAG, the newest release the website names" || { cat "$log" >&2; fail "$i: no fallback notice"; }
  flat "$log" | grep -qF "$TAG" || fail "$i: installed another version"

  log="$WORK/$i-none.log"
  if install "$i" "$BASE/missing-latest.txt" >"$log" 2>&1; then cat "$log" >&2; fail "$i: installed with nothing to name a version"; fi
  flat "$log" | grep -qF "AX_VERSION" || { cat "$log" >&2; fail "$i: the error does not name AX_VERSION"; }
  echo "ok $i finds the release without the GitHub API"
}

check install-slim.sh
check install-admin.sh
if command -v pwsh >/dev/null 2>&1; then
  check install-slim.ps1
  check install-admin.ps1
else
  echo "note: pwsh is not installed; the PowerShell installers are not covered"
fi
echo "installer release lookup without the GitHub API: all passed"
