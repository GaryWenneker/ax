#!/bin/sh
#
# Headless ax installer — Linux, WSL2 and macOS, on x86_64 and arm64.
# For workstations, servers, Vercel Sandbox, container images and CI runners.
# In WSL2 it installs the Linux build; Windows itself uses install-slim.ps1.
# It is the only ax that is distributed; the full ax no longer is.
#
#   curl -fsSL https://getax.wenneker.io/install-slim.sh | sh
#   wget -qO- https://getax.wenneker.io/install-slim.sh | sh
#
# Options (or the matching environment variables):
#   --version vX.Y.Z   AX_VERSION     install this release instead of the newest one
#   --bin-dir DIR      AX_BIN_DIR     default /usr/local/bin as root, else ~/.local/bin
#   --uninstall                       remove the slim binary from the bin directory
#   --force                           with --uninstall: also remove a full ax
#   AX_SKIP_PROJECT_INIT=1            after replacing a full ax, skip `ax init --all`
#   AX_VERIFY=auto|require|off        signature check of the release (cosign, else gh; see below)
#
# Installs one binary (static on Linux). No ~/.ax install tree and no self-update:
# re-run this script to upgrade.
#
# Every download is checked against the release's SHA256SUMS. With AX_VERIFY=auto (the
# default) the installer also checks the Sigstore signature of SHA256SUMS when cosign is
# on PATH, or the archive's GitHub attestation when gh is signed in; require refuses a
# release it cannot check that way, off skips the signature check.
#
# A machine that still runs the full ax is moved to the headless ax: the full ax in the
# bin directory (and a copy in ~/.cargo/bin) is replaced, its install tree
# (~/.ax/current, ~/.ax/versions and upgrade leftovers) is removed, and `ax init --all`
# points agent hooks and MCP configurations at the headless ax. Project databases,
# memories and settings in ~/.ax stay; the headless ax upgrades their schema when it
# opens them.
set -eu

REPO="${AX_GITHUB_REPO:-GaryWenneker/ax}"
DOWNLOAD_BASE="${AX_SLIM_DOWNLOAD_BASE:-https://github.com/$REPO/releases/download}"
API_BASE="${AX_GITHUB_API:-https://api.github.com}"
VERSION="${AX_VERSION:-}"
FORCE=0
UNINSTALL=0
if [ -n "${AX_BIN_DIR:-}" ]; then
  BIN_DIR="$AX_BIN_DIR"
elif [ "$(id -u)" = "0" ]; then
  BIN_DIR="/usr/local/bin"
else
  BIN_DIR="${HOME:-/tmp}/.local/bin"
fi

usage() {
  cat <<'USAGE'
Headless ax installer for Linux, WSL2 and macOS, on x86_64 and arm64.

  curl -fsSL https://getax.wenneker.io/install-slim.sh | sh
  curl -fsSL https://getax.wenneker.io/install-slim.sh | sh -s -- --version v10.1.1

Options (or environment variables):
  --version vX.Y.Z   AX_VERSION   install this release instead of the newest one
  --bin-dir DIR      AX_BIN_DIR   default /usr/local/bin as root, else ~/.local/bin
  --uninstall                     remove the slim binary from the bin directory
  --force                         with --uninstall: also remove a full ax

A full ax found on this machine is replaced by the headless ax.
USAGE
}

say() { printf 'ax: %s\n' "$*" >&2; }
die() { say "$*"; exit 1; }

while [ $# -gt 0 ]; do
  case "$1" in
    --version) [ $# -ge 2 ] || die "--version needs a value"; VERSION="$2"; shift 2 ;;
    --version=*) VERSION="${1#*=}"; shift ;;
    --bin-dir) [ $# -ge 2 ] || die "--bin-dir needs a value"; BIN_DIR="$2"; shift 2 ;;
    --bin-dir=*) BIN_DIR="${1#*=}"; shift ;;
    --force) FORCE=1; shift ;;
    --uninstall) UNINSTALL=1; shift ;;
    -h|--help) usage; exit 0 ;;
    *) die "unknown option '$1' (see --help)" ;;
  esac
done
case "$BIN_DIR" in /*) ;; *) BIN_DIR="$(pwd)/$BIN_DIR" ;; esac
TARGET_BIN="$BIN_DIR/ax"
# The full ax's install tree; only its program folders are removed, never its data.
LEGACY_DIR="${AX_INSTALL_DIR:-${HOME:-/tmp}/.ax}"

# A headless build says so in `ax version`. One from before that existed has no
# `ax server`; a full ax has it and does not say headless.
is_full_ax() {
  [ -x "$1" ] || return 1
  "$1" version 2>/dev/null | grep -q '(headless)' && return 1
  "$1" server --help >/dev/null 2>&1
}

if [ "$UNINSTALL" = 1 ]; then
  if [ ! -e "$TARGET_BIN" ]; then say "nothing to remove at $TARGET_BIN"; exit 0; fi
  if is_full_ax "$TARGET_BIN" && [ "$FORCE" != 1 ]; then
    die "$TARGET_BIN is the full ax, not the headless build; pass --force to remove it"
  fi
  rm -f "$TARGET_BIN"
  say "removed $TARGET_BIN"
  exit 0
fi

case "$(uname -s)" in
  Linux) OS="linux" ;;
  Darwin) OS="darwin" ;;
  *) die "unsupported system '$(uname -s)'; this installer is for Linux, macOS and WSL2. On Windows, run in PowerShell: irm https://getax.wenneker.io/install-slim.ps1 | iex (or run this installer inside a WSL2 distribution)" ;;
esac
case "$(uname -m)" in
  x86_64|amd64) ARCH="x64" ;;
  aarch64|arm64) ARCH="arm64" ;;
  *) die "unsupported architecture '$(uname -m)' (x86_64 and arm64 only)" ;;
esac
# A shell running under Rosetta reports x86_64 on Apple silicon; install the native build.
if [ "$OS" = darwin ] && [ "$ARCH" = x64 ] && [ "$(sysctl -n sysctl.proc_translated 2>/dev/null || true)" = 1 ]; then
  ARCH="arm64"
fi
# WSL runs the Linux build. WSL 1 kernels end in "-Microsoft"; WSL2 kernels contain
# "microsoft-standard-WSL2".
WSL=""
if [ "$OS" = linux ]; then
  case "$(uname -r 2>/dev/null || true)" in
    *WSL2*) WSL=2 ;;
    *-Microsoft) WSL=1 ;;
    *microsoft*) WSL=2 ;;
  esac
fi
NAME="ax-slim-$OS-$ARCH"
ASSET="$NAME.tar.gz"
PLATFORM="$OS-$ARCH"
if [ -n "$WSL" ]; then PLATFORM="$PLATFORM, WSL $WSL"; fi

if command -v curl >/dev/null 2>&1; then
  fetch() {
    if [ -n "${2:-}" ]; then
      curl -fsSL --retry 3 -H "User-Agent: ax-install-slim" -H "Authorization: Bearer $2" "$1"
    else
      curl -fsSL --retry 3 -H "User-Agent: ax-install-slim" "$1"
    fi
  }
  fetch_to() { curl -fsSL --retry 3 -H "User-Agent: ax-install-slim" -o "$2" "$1"; }
elif command -v wget >/dev/null 2>&1; then
  fetch() {
    if [ -n "${2:-}" ]; then
      wget -qO- --header="User-Agent: ax-install-slim" --header="Authorization: Bearer $2" "$1"
    else
      wget -qO- --header="User-Agent: ax-install-slim" "$1"
    fi
  }
  fetch_to() { wget -qO "$2" --header="User-Agent: ax-install-slim" "$1"; }
else
  die "curl or wget is required"
fi
if command -v sha256sum >/dev/null 2>&1; then
  sha256() { sha256sum "$1" | cut -d' ' -f1; }
elif command -v shasum >/dev/null 2>&1; then
  sha256() { shasum -a 256 "$1" | cut -d' ' -f1; }
else
  die "sha256sum or shasum is required to verify the download"
fi
command -v tar >/dev/null 2>&1 || die "tar is required"

# GitHub API GET; a stale GITHUB_TOKEN/GH_TOKEN must not block a public download.
api_get() {
  token="${GITHUB_TOKEN:-${GH_TOKEN:-}}"
  # Without a token the API allows 60 calls an hour per address; gh has one.
  if [ -z "$token" ] && command -v gh >/dev/null 2>&1; then
    token="$(gh auth token 2>/dev/null || true)"
  fi
  if [ -n "$token" ] && fetch "$API_BASE/repos/$REPO/$1" "$token" 2>/dev/null; then return 0; fi
  fetch "$API_BASE/repos/$REPO/$1" 2>/dev/null
}

# Print "tag" for every non-draft, non-prerelease release in the JSON on stdin that
# lists $ASSET. GitHub puts tag_name, draft and prerelease before the assets array.
tags_with_asset() {
  # shellcheck disable=SC2020  # one newline per JSON separator, on purpose
  tr ',{}[]' '\n\n\n\n\n' | sed 's/^[[:space:]]*//' | awk -v asset="$ASSET" '
    /^"tag_name":/   { tag = $0; sub(/^"tag_name": *"/, "", tag); sub(/".*$/, "", tag); draft = 0; pre = 0; next }
    /^"draft": *true/      { draft = 1; next }
    /^"prerelease": *true/ { pre = 1; next }
    /^"name":/ {
      n = $0; sub(/^"name": *"/, "", n); sub(/".*$/, "", n)
      if (n == asset && tag != "" && !draft && !pre && !(tag in seen)) { seen[tag] = 1; print tag }
    }'
}

# Highest vMAJOR.MINOR.PATCH from stdin.
highest_tag() {
  awk '{ t = $0; v = t; sub(/^v/, "", v); n = split(v, p, ".");
         k = sprintf("%09d%09d%09d", p[1] + 0, p[2] + 0, p[3] + 0);
         if (k > best) { best = k; bt = t } } END { if (bt != "") print bt }'
}

# Without the GitHub API (a proxy blocks it, or a shared company connection used up its
# limit per address): the version the website points at, then GitHub's latest-release page.
LATEST_URL="${AX_LATEST_URL:-https://getax.wenneker.io/releases/latest.txt}"
resolve_without_api() {
  t="$(fetch "$LATEST_URL" 2>/dev/null | tr -d ' \r\n' || true)"
  case "$t" in v[0-9]*.[0-9]*.[0-9]*) printf '%s\n' "$t"; return 0 ;; esac
  if command -v curl >/dev/null 2>&1; then
    url="$(curl -fsSL -o /dev/null -w '%{url_effective}' "${DOWNLOAD_BASE%/download}/latest" 2>/dev/null || true)"
    t="${url##*/releases/tag/}"
    case "$url" in */releases/tag/v[0-9]*.[0-9]*.[0-9]*) printf '%s\n' "$t"; return 0 ;; esac
  fi
  return 1
}

resolve_version() {
  if [ -n "$VERSION" ]; then
    case "$VERSION" in v*) ;; *) VERSION="v$VERSION" ;; esac
    json="$(api_get "releases/tags/$VERSION" || true)"
    if [ -z "$json" ]; then
      # API unreachable: trust the pin; the download and checksum still verify it.
      printf '%s\n' "$VERSION"; return 0
    fi
    if printf '%s' "$json" | tags_with_asset | grep -qx "$VERSION"; then
      printf '%s\n' "$VERSION"; return 0
    fi
    say "release $VERSION has no $ASSET; installing the newest release that has one"
  fi
  json="$(api_get "releases/latest" || true)"
  tag="$(printf '%s' "$json" | tags_with_asset | head -n 1)"
  if [ -z "$tag" ]; then
    json="$(api_get "releases?per_page=30" || true)"
    tag="$(printf '%s' "$json" | tags_with_asset | highest_tag)"
  fi
  if [ -z "$tag" ] && [ -z "$json" ]; then
    tag="$(resolve_without_api || true)"
    [ -n "$tag" ] && say "the GitHub API is not reachable; installing $tag, the newest release the website names"
  fi
  [ -n "$tag" ] || die "no published release of $REPO contains $ASSET yet, or neither the GitHub API nor $LATEST_URL is reachable; pin one with --version (or AX_VERSION)"
  printf '%s\n' "$tag"
}

# Full ax programs that this install replaces: the one in the bin directory, the copy the
# full installer kept in ~/.cargo/bin, and the one in its install tree.
MIGRATE=0
FULL_COPIES=""
for candidate in "$TARGET_BIN" "${HOME:-/tmp}/.cargo/bin/ax"; do
  if [ -e "$candidate" ] && is_full_ax "$candidate"; then
    MIGRATE=1
    FULL_COPIES="$FULL_COPIES $candidate"
  fi
done
if [ -e "$LEGACY_DIR/current/ax" ]; then MIGRATE=1; fi
if [ "$MIGRATE" = 1 ]; then
  say "found the full ax; it is replaced by the headless ax (projects, memories and settings stay)"
fi

TAG="$(resolve_version)"
say "installing headless ax $TAG ($PLATFORM) to $TARGET_BIN"

TMP="$(mktemp -d 2>/dev/null || mktemp -d -t ax-slim)"
trap 'rm -rf "$TMP"' EXIT INT TERM
fetch_to "$DOWNLOAD_BASE/$TAG/$ASSET" "$TMP/$ASSET" || die "download failed: $DOWNLOAD_BASE/$TAG/$ASSET"
fetch_to "$DOWNLOAD_BASE/$TAG/SHA256SUMS" "$TMP/SHA256SUMS" || die "download failed: $DOWNLOAD_BASE/$TAG/SHA256SUMS"
expected="$(awk -v a="$ASSET" '{ f = $2; sub(/^\*/, "", f) } f == a { print $1; exit }' "$TMP/SHA256SUMS")"
[ -n "$expected" ] || die "SHA256SUMS of $TAG has no entry for $ASSET"
actual="$(sha256 "$TMP/$ASSET")"
[ "$expected" = "$actual" ] || die "checksum mismatch for $ASSET (expected $expected, got $actual)"

# Signature check, set with AX_VERIFY: auto (default), require or off. Releases sign
# SHA256SUMS with Sigstore (SHA256SUMS.sigstore.json); with the checksum check above, a
# valid signature on SHA256SUMS covers the archive. Without cosign, an authenticated gh
# checks the archive's GitHub attestation instead. Releases from before signing have no
# SHA256SUMS.sigstore.json; auto installs those on the checksum alone, require refuses.
verify_signature() {
  mode="${AX_VERIFY:-auto}"
  case "$mode" in
    off) return 0 ;;
    auto|require) ;;
    *) die "AX_VERIFY must be auto, require or off (got $mode)" ;;
  esac
  if ! fetch_to "$DOWNLOAD_BASE/$TAG/SHA256SUMS.sigstore.json" "$TMP/SHA256SUMS.sigstore.json" 2>/dev/null; then
    [ "$mode" = require ] && die "$TAG has no signature (SHA256SUMS.sigstore.json); AX_VERIFY=require refuses it"
    say "$TAG has no signature to check; the checksum was checked"
    return 0
  fi
  if command -v cosign >/dev/null 2>&1; then
    out="$(cosign verify-blob "$TMP/SHA256SUMS" --bundle "$TMP/SHA256SUMS.sigstore.json" \
      --certificate-identity-regexp "^https://github.com/$REPO/.github/workflows/release.yml@" \
      --certificate-oidc-issuer https://token.actions.githubusercontent.com 2>&1)" \
      || die "the Sigstore signature of SHA256SUMS in $TAG does not verify; nothing was installed ($out)"
    say "Sigstore signature of $TAG checked with cosign"
  elif command -v gh >/dev/null 2>&1 && gh auth status >/dev/null 2>&1 && gh attestation verify --help >/dev/null 2>&1; then
    out="$(gh attestation verify "$TMP/$ASSET" --repo "$REPO" 2>&1)" \
      || die "the GitHub attestation of $ASSET does not verify; nothing was installed ($out)"
    say "GitHub attestation of $ASSET checked with gh"
  elif [ "$mode" = require ]; then
    die "AX_VERIFY=require needs cosign, or gh signed in, on PATH"
  else
    say "install cosign (or sign in to gh) to have the signature checked; the checksum was checked"
  fi
}
verify_signature

tar -xzf "$TMP/$ASSET" -C "$TMP"
SRC="$TMP/$NAME/ax"
[ -f "$SRC" ] || die "archive $ASSET does not contain $NAME/ax"

mkdir -p "$BIN_DIR" 2>/dev/null || die "cannot create $BIN_DIR; run as root or pass --bin-dir"
[ -w "$BIN_DIR" ] || die "$BIN_DIR is not writable; run as root (sudo) or pass --bin-dir"
cp "$SRC" "$TARGET_BIN.new"
chmod 0755 "$TARGET_BIN.new"
# An existing ax is replaced only by one that runs on this host.
if ! "$TARGET_BIN.new" version >/dev/null 2>&1; then
  rm -f "$TARGET_BIN.new"
  die "the downloaded ax does not run on this host; $TARGET_BIN was left as it was"
fi

# Stop the full ax's long-running processes (Command Center, desktop, MCP servers started
# from its install tree); agents start the headless ax the next time they need it.
stop_full_ax() {
  command -v pkill >/dev/null 2>&1 || return 0
  pkill -f "$LEGACY_DIR/current/ax" 2>/dev/null || true
  pkill -f '(^|/)ax (web|desktop)( |$)' 2>/dev/null || true
}

# Remove the full ax's program folders. global.db, project databases, memories, policy
# and settings in the same folder are kept.
retire_full_ax_tree() {
  [ -d "$LEGACY_DIR" ] || return 0
  for dir in current current.old versions; do
    if [ -e "$LEGACY_DIR/$dir" ]; then rm -rf "${LEGACY_DIR:?}/$dir" && say "removed $LEGACY_DIR/$dir"; fi
  done
  find "$LEGACY_DIR" -maxdepth 1 -type d -name 'upgrade-staging-*' -exec rm -rf {} + 2>/dev/null || true
  rm -f "$LEGACY_DIR/upgrade-status.txt"
}

if [ "$MIGRATE" = 1 ]; then stop_full_ax; fi
mv -f "$TARGET_BIN.new" "$TARGET_BIN"
say "installed $("$TARGET_BIN" version 2>/dev/null | sed 's/\x1b\[[0-9;]*m//g')"

if [ "$MIGRATE" = 1 ]; then
  for copy in $FULL_COPIES; do
    [ "$copy" = "$TARGET_BIN" ] && continue
    if cp "$TARGET_BIN" "$copy.new" 2>/dev/null && chmod 0755 "$copy.new" && mv -f "$copy.new" "$copy"; then
      say "replaced the full ax at $copy"
    else
      rm -f "$copy.new"
      say "note: $copy is still the full ax; remove it by hand"
    fi
  done
  retire_full_ax_tree
  if [ "${AX_SKIP_PROJECT_INIT:-}" = 1 ]; then
    say "skipped project discovery (AX_SKIP_PROJECT_INIT=1); run 'ax init --all' to point agents at the headless ax"
  else
    say "pointing agent hooks and MCP configurations at the headless ax (ax init --all)"
    "$TARGET_BIN" init --all >&2 || say "project discovery reported errors; re-run: ax init --all"
  fi
fi

case ":${PATH:-}:" in
  *":$BIN_DIR:"*)
    # Another ax earlier on PATH (an older full ax, or one from Homebrew) would still win.
    first="$(command -v ax 2>/dev/null || true)"
    if [ -n "$first" ] && [ "$first" != "$TARGET_BIN" ] && ! [ "$first" -ef "$TARGET_BIN" ] 2>/dev/null; then
      say "note: 'ax' on PATH is $first, not $TARGET_BIN; put $BIN_DIR first in PATH or remove the other ax"
    fi
    ;;
  *) say "add $BIN_DIR to PATH: export PATH=\"$BIN_DIR:\$PATH\"" ;;
esac
if [ "$WSL" = 1 ]; then
  say "note: this is WSL 1; ax is supported on WSL2. Convert the distribution from PowerShell: wsl --set-version <distribution> 2"
fi
if [ -n "$WSL" ]; then
  say "note: keep projects on the Linux filesystem (~/...), not under /mnt/c: file locks and indexing are unreliable and slow on Windows drives"
fi
