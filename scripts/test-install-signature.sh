#!/usr/bin/env bash
# Tests the signature check of install-slim.sh, install-admin.sh and (with pwsh)
# install-slim.ps1 and install-admin.ps1 against a local release, with stand-in `cosign`
# and `gh` programs (no network, no real signatures). Covers AX_VERIFY auto, require, off
# and an invalid value; a release without SHA256SUMS.sigstore.json; a signature that
# verifies and one that does not (cosign); the gh attestation fallback; and no tool.
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
WORK="$(mktemp -d "${TMPDIR:-/tmp}/ax-install-signature.XXXXXX")"
SERVER=""
trap '[[ -n "$SERVER" ]] && kill "$SERVER" 2>/dev/null; rm -rf "$WORK"' EXIT
fail() { echo "FAIL: $*" >&2; exit 1; }
sha() { if command -v sha256sum >/dev/null 2>&1; then sha256sum "$@"; else shasum -a 256 "$@"; fi; }

case "$(uname -s)" in Linux) OS=linux ;; Darwin) OS=darwin ;; *) fail "unsupported host" ;; esac
case "$(uname -m)" in x86_64|amd64) ARCH=x64 ;; aarch64|arm64) ARCH=arm64 ;; *) fail "unsupported host" ;; esac

BIN="$WORK/standin"
printf '#!/bin/sh\ncase "${1:-}" in version) echo "ax 0.0.0-test (headless)" ;; *) exit 2 ;; esac\n' > "$BIN"
chmod 0755 "$BIN"

TAG="v0.0.0-test"
REL="$WORK/rel/$TAG"
mkdir -p "$REL"
AX_DIST_DIR="$REL" bash "$ROOT/scripts/package-slim-release.sh" "$OS-$ARCH" "$BIN" >/dev/null
AX_DIST_DIR="$REL" bash "$ROOT/scripts/package-admin-release.sh" "$OS-$ARCH" "$BIN" >/dev/null
for arch in x64 arm64; do
  AX_DIST_DIR="$REL" bash "$ROOT/scripts/package-slim-release.sh" "win32-$arch" "$BIN" >/dev/null
  AX_DIST_DIR="$REL" bash "$ROOT/scripts/package-admin-release.sh" "win32-$arch" "$BIN" >/dev/null
done
(cd "$REL" && sha ax-* > SHA256SUMS)
signed() { printf '{"stand-in": "bundle"}\n' > "$REL/SHA256SUMS.sigstore.json"; }
unsigned() { rm -f "$REL/SHA256SUMS.sigstore.json"; }

# Stand-ins: cosign exits COSIGN_EXIT; gh signs in with GH_AUTH and verifies with GH_VERIFY.
# Each records its arguments.
STUB="$WORK/stub"
mkdir -p "$STUB"
cat > "$STUB/cosign" <<'SH'
#!/bin/sh
printf '%s\n' "$*" > "$STUB_LOG/cosign.args"
echo "stand-in cosign" >&2
exit "${COSIGN_EXIT:-0}"
SH
cat > "$STUB/gh" <<'SH'
#!/bin/sh
case "$1 $2" in
  "auth status") exit "${GH_AUTH:-0}" ;;
  "attestation verify")
    [ "${3:-}" = --help ] && exit 0
    printf '%s\n' "$*" > "$STUB_LOG/gh.args"
    exit "${GH_VERIFY:-0}" ;;
esac
exit 2
SH
chmod 0755 "$STUB/cosign" "$STUB/gh"
# Only gh: a folder with the gh stand-in, for runs without cosign.
GHONLY="$WORK/ghonly"
mkdir -p "$GHONLY"
cp "$STUB/gh" "$GHONLY/gh"
NO_COSIGN=1
command -v cosign >/dev/null 2>&1 && NO_COSIGN=0

PORT="$(python3 -c 'import socket; s=socket.socket(); s.bind(("127.0.0.1",0)); print(s.getsockname()[1])')"
(cd "$WORK/rel" && exec python3 -m http.server "$PORT" --bind 127.0.0.1 >/dev/null 2>&1) &
SERVER=$!
for _ in $(seq 1 50); do curl -fs "http://127.0.0.1:$PORT/$TAG/SHA256SUMS" >/dev/null 2>&1 && break; sleep 0.1; done

# install INSTALLER PATH-PREFIX [VAR=value ...]: runs one installer into a fresh folder.
install() {
  local installer="$1" prefix="$2"; shift 2
  local dest="$WORK/inst-$RANDOM$RANDOM"
  rm -f "$WORK/cosign.args" "$WORK/gh.args"
  local common=(HOME="$WORK/home" STUB_LOG="$WORK" PATH="$prefix:$PATH" GITHUB_TOKEN= GH_TOKEN=
    AX_SKIP_PROJECT_INIT=1 AX_GITHUB_API="http://127.0.0.1:$PORT/no-api" AX_LATEST_URL="http://127.0.0.1:$PORT/no-latest.txt" "$@")
  case "$installer" in
    install-slim.sh)
      env "${common[@]}" AX_SLIM_DOWNLOAD_BASE="http://127.0.0.1:$PORT" \
        sh "$ROOT/install-slim.sh" --bin-dir "$dest" --version "$TAG" ;;
    install-admin.sh)
      env "${common[@]}" AX_ADMIN_DOWNLOAD_BASE="http://127.0.0.1:$PORT" \
        sh "$ROOT/install-admin.sh" --bin-dir "$dest" --version "$TAG" ;;
    install-slim.ps1)
      env "${common[@]}" LOCALAPPDATA="$WORK/local" AX_SLIM_INSTALL_DIR="$dest" AX_VERSION= \
        AX_SLIM_DOWNLOAD_BASE="http://127.0.0.1:$PORT" \
        pwsh -NoProfile -NonInteractive -File "$ROOT/install-slim.ps1" -Version "$TAG" ;;
    install-admin.ps1)
      env "${common[@]}" LOCALAPPDATA="$WORK/local" AX_ADMIN_INSTALL_DIR="$dest" AX_VERSION= \
        AX_ADMIN_DOWNLOAD_BASE="http://127.0.0.1:$PORT" \
        pwsh -NoProfile -NonInteractive -File "$ROOT/install-admin.ps1" -Version "$TAG" ;;
  esac
}
# expect ok|refused INSTALLER LABEL PATTERN PATH-PREFIX [VAR=value ...]
expect() {
  local want="$1" installer="$2" label="$3" pattern="$4" prefix="$5"; shift 5
  local log="$WORK/$installer-$label.log"
  if install "$installer" "$prefix" "$@" >"$log" 2>&1; then
    [[ "$want" == ok ]] || { cat "$log" >&2; fail "$installer $label: installed, expected a refusal"; }
  else
    [[ "$want" == refused ]] || { cat "$log" >&2; fail "$installer $label: refused, expected an install"; }
  fi
  # PowerShell wraps and colours error messages; compare against one flat line.
  perl -0pe 's/\e\[[0-9;]*m//g; s/\s*\n\s*(\|\s*)?/ /g' "$log" | grep -qF -- "$pattern" \
    || { cat "$log" >&2; fail "$installer $label: no '$pattern'"; }
}

check() {
  local i="$1"
  unsigned
  expect ok "$i" unsigned-auto "has no signature to check" "$STUB"
  expect refused "$i" unsigned-require "AX_VERIFY=require refuses it" "$STUB" AX_VERIFY=require
  expect refused "$i" bad-mode "AX_VERIFY must be auto, require or off" "$STUB" AX_VERIFY=maybe

  signed
  expect ok "$i" cosign-ok "checked with cosign" "$STUB"
  grep -q "verify-blob .*SHA256SUMS --bundle .*SHA256SUMS.sigstore.json" "$WORK/cosign.args" \
    || fail "$i: cosign was not asked to verify SHA256SUMS with its bundle"
  grep -q "certificate-identity-regexp ^https://github.com/GaryWenneker/ax/.github/workflows/release.yml@" "$WORK/cosign.args" \
    || fail "$i: cosign was not given the release workflow identity"
  grep -q "certificate-oidc-issuer https://token.actions.githubusercontent.com" "$WORK/cosign.args" \
    || fail "$i: cosign was not given the GitHub OIDC issuer"
  expect refused "$i" cosign-bad "does not verify; nothing was installed" "$STUB" COSIGN_EXIT=1
  expect ok "$i" off "installing" "$STUB" COSIGN_EXIT=1 AX_VERIFY=off
  [[ ! -e "$WORK/cosign.args" ]] || fail "$i: AX_VERIFY=off still ran cosign"

  if [[ "$NO_COSIGN" == 1 ]]; then
    expect ok "$i" gh-ok "checked with gh" "$GHONLY"
    grep -q "attestation verify .*ax-.* --repo GaryWenneker/ax" "$WORK/gh.args" || fail "$i: gh was not asked to verify the archive"
    expect refused "$i" gh-bad "does not verify; nothing was installed" "$GHONLY" GH_VERIFY=1
    expect ok "$i" no-tool "install cosign (or sign in to gh)" "$GHONLY" GH_AUTH=1
    expect refused "$i" no-tool-require "needs cosign, or gh signed in" "$GHONLY" GH_AUTH=1 AX_VERIFY=require
  else
    echo "note: a real cosign is on PATH; the gh and no-tool cases of $i are skipped"
  fi
  echo "ok $i signature check"
}

check install-slim.sh
check install-admin.sh
if command -v pwsh >/dev/null 2>&1; then
  check install-slim.ps1
  check install-admin.ps1
else
  echo "note: pwsh is not installed; the PowerShell installers are not covered"
fi
echo "installer signature checks: all passed"
