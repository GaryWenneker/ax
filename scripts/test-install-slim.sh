#!/usr/bin/env bash
# Tests install-slim.sh against a local release directory (no network).
# Usage: test-install-slim.sh [path-to-a-headless-ax-binary-for-this-host]
# Without a binary, a stand-in script is installed, which is enough for the installer's
# own logic. Covers: Linux, WSL2, WSL 1 and macOS (Intel, Apple silicon, Rosetta) asset
# selection through a stand-in `uname`, checksum verification, upgrade, a tampered
# archive and a binary that does not run (both refused), replacing a full ax (its install
# tree goes, its data stays), the PATH note, an unsupported system and uninstall.
# HOME points into the work folder, so nothing outside it is touched.
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
WORK="$(mktemp -d "${TMPDIR:-/tmp}/ax-slim-install.XXXXXX")"
trap 'rm -rf "$WORK"' EXIT

if [[ $# -ge 1 ]]; then
  BIN="$(cd "$(dirname "$1")" && pwd)/$(basename "$1")"
else
  BIN="$WORK/ax-standin"
  printf '#!/bin/sh\ncase "${1:-}" in version) echo "ax 0.0.0-test (headless)" ;; *) exit 2 ;; esac\n' > "$BIN"
  chmod 0755 "$BIN"
fi

TAG="v0.0.0-test"
RELEASES="$WORK/releases"
mkdir -p "$RELEASES/$TAG"
sha() { if command -v sha256sum >/dev/null 2>&1; then sha256sum "$1" | cut -d' ' -f1; else shasum -a 256 "$1" | cut -d' ' -f1; fi; }
sums() { (cd "$RELEASES/$TAG" && for f in ax-slim-*.tar.gz; do printf '%s  %s\n' "$(sha "$f")" "$f"; done > SHA256SUMS); }
for bundle in linux-x64 linux-arm64 darwin-x64 darwin-arm64; do
  AX_DIST_DIR="$RELEASES/$TAG" bash "$ROOT/scripts/package-slim-release.sh" "$bundle" "$BIN" >/dev/null
done
sums

# A stand-in `uname` (and `sysctl`) selects the platform the installer sees.
SHIM="$WORK/shim"
mkdir -p "$SHIM"
cat > "$SHIM/uname" <<'SH'
#!/bin/sh
case "${1:-}" in
  -s) echo "$FAKE_SYSTEM" ;;
  -m) echo "$FAKE_MACHINE" ;;
  -r) echo "$FAKE_RELEASE" ;;
  *) echo "$FAKE_SYSTEM" ;;
esac
SH
cat > "$SHIM/sysctl" <<'SH'
#!/bin/sh
[ "${2:-}" = sysctl.proc_translated ] && [ -n "${FAKE_TRANSLATED:-}" ] && { echo "$FAKE_TRANSLATED"; exit 0; }
exit 1
SH
chmod 0755 "$SHIM/uname" "$SHIM/sysctl"

fail() { echo "FAIL: $*" >&2; exit 1; }
# run_as SYSTEM MACHINE KERNEL-RELEASE BIN-DIR [installer options]; the GitHub API is
# unreachable on purpose, so the pinned version is used as is.
run_as() {
  local system="$1" machine="$2" release="$3" bin_dir="$4"; shift 4
  HOME="$WORK/home" FAKE_SYSTEM="$system" FAKE_MACHINE="$machine" FAKE_RELEASE="$release" PATH="$SHIM:$PATH" \
    AX_SLIM_DOWNLOAD_BASE="file://$RELEASES" AX_GITHUB_API="file://$WORK/no-api" AX_LATEST_URL="file://$WORK/no-latest.txt" GITHUB_TOKEN= GH_TOKEN= \
    sh "$ROOT/install-slim.sh" --bin-dir "$bin_dir" --version "$TAG" "$@"
}
# expect_asset LABEL EXPECTED-PLATFORM SYSTEM MACHINE KERNEL-RELEASE
expect_asset() {
  local label="$1" expected="$2" dir="$WORK/bin-$1"; shift 2
  run_as "$@" "$dir" 2>"$WORK/$label.log" || { cat "$WORK/$label.log" >&2; fail "$label: install"; }
  grep -q "installing headless ax $TAG ($expected" "$WORK/$label.log" || { cat "$WORK/$label.log" >&2; fail "$label: expected $expected"; }
  [[ -x "$dir/ax" ]] || fail "$label: ax was not installed"
  [[ "$(sha "$dir/ax")" == "$(sha "$BIN")" ]] || fail "$label: installed binary differs"
}

expect_asset linux-x64 "linux-x64)" Linux x86_64 6.8.0-generic
expect_asset linux-arm64 "linux-arm64)" Linux aarch64 6.8.0-generic
grep -q "note:" "$WORK/linux-x64.log" && fail "plain Linux printed a WSL note"
echo "ok Linux x86_64 and arm64"

expect_asset mac-arm64 "darwin-arm64)" Darwin arm64 25.1.0
expect_asset mac-x64 "darwin-x64)" Darwin x86_64 25.1.0
FAKE_TRANSLATED=1 expect_asset mac-rosetta "darwin-arm64)" Darwin x86_64 25.1.0
FAKE_TRANSLATED=0 expect_asset mac-intel "darwin-x64)" Darwin x86_64 25.1.0
echo "ok macOS Intel, Apple silicon and a Rosetta shell"

expect_asset wsl2 "linux-x64, WSL 2)" Linux x86_64 5.15.167.4-microsoft-standard-WSL2
grep -q "keep projects on the Linux filesystem" "$WORK/wsl2.log" || fail "WSL2: no filesystem note"
grep -q "this is WSL 1" "$WORK/wsl2.log" && fail "WSL2 was reported as WSL 1"
expect_asset wsl2-arm "linux-arm64, WSL 2)" Linux aarch64 6.6.87.2-microsoft-standard-WSL2
expect_asset wsl1 "linux-x64, WSL 1)" Linux x86_64 4.4.0-19041-Microsoft
grep -q "this is WSL 1; ax is supported on WSL2" "$WORK/wsl1.log" || fail "WSL 1: no warning"
echo "ok WSL2 and WSL 1"

if run_as MINGW64_NT-10.0-26100 x86_64 3.5.4 "$WORK/bin-win" 2>"$WORK/win.log"; then fail "installed on an unsupported system"; fi
grep -q "install-slim.ps1" "$WORK/win.log" || { cat "$WORK/win.log" >&2; fail "no pointer to the Windows installer"; }
grep -q "inside a WSL2 distribution" "$WORK/win.log" || { cat "$WORK/win.log" >&2; fail "no WSL2 hint on Windows shells"; }
[[ ! -e "$WORK/bin-win/ax" ]] || fail "a binary was installed on an unsupported system"
if run_as Linux riscv64 6.8.0 "$WORK/bin-riscv" 2>"$WORK/riscv.log"; then fail "installed on an unsupported CPU"; fi
grep -q "unsupported architecture" "$WORK/riscv.log" || fail "no architecture error"
echo "ok unsupported system and CPU refused"

# The remaining steps use one bin directory on a plain Linux x64 identity.
B="$WORK/bin"
linux() { run_as Linux x86_64 6.8.0-generic "$B" "$@"; }
linux 2>/dev/null || fail "install"

printf 'stale' > "$B/ax"
linux 2>/dev/null || fail "upgrade"
[[ "$(sha "$B/ax")" == "$(sha "$BIN")" ]] || fail "upgrade left the old binary"
echo "ok upgrade"

# Negative control: a tampered archive must be refused and nothing replaced.
ASSET="ax-slim-linux-x64.tar.gz"
cp "$RELEASES/$TAG/$ASSET" "$WORK/good.tar.gz"
printf 'x' >> "$RELEASES/$TAG/$ASSET"
if linux 2>"$WORK/tamper.log"; then fail "a tampered archive was installed"; fi
grep -q "checksum mismatch" "$WORK/tamper.log" || { cat "$WORK/tamper.log" >&2; fail "no checksum error"; }
[[ "$(sha "$B/ax")" == "$(sha "$BIN")" ]] || fail "binary changed after a refused download"
cp "$WORK/good.tar.gz" "$RELEASES/$TAG/$ASSET"
echo "ok tampered archive refused"

# A download that does not run here leaves the working binary in place.
mkdir -p "$WORK/broken/ax-slim-linux-x64"
printf '#!/bin/sh\nexit 3\n' > "$WORK/broken/ax-slim-linux-x64/ax"
chmod 0755 "$WORK/broken/ax-slim-linux-x64/ax"
(cd "$WORK/broken" && tar -czf "$RELEASES/$TAG/$ASSET" ax-slim-linux-x64)
sums
if linux 2>"$WORK/broken.log"; then fail "a binary that does not run was installed"; fi
grep -q "does not run on this host" "$WORK/broken.log" || { cat "$WORK/broken.log" >&2; fail "no does-not-run error"; }
[[ "$(sha "$B/ax")" == "$(sha "$BIN")" ]] || fail "working binary was replaced by a broken one"
[[ ! -e "$B/ax.new" ]] || fail "a staged file was left behind"
cp "$WORK/good.tar.gz" "$RELEASES/$TAG/$ASSET"
sums
echo "ok unusable download refused"

# A full ax (it has `ax server`) is replaced by the headless ax without --force: the copy in
# the bin directory and in ~/.cargo/bin, and its install tree. Its data stays.
F="$WORK/bin-full"
H="$WORK/home"
full_ax() { mkdir -p "$(dirname "$1")"; printf '#!/bin/sh\nexit 0\n' > "$1"; chmod 0755 "$1"; }
full_ax "$F/ax"
full_ax "$H/.cargo/bin/ax"
full_ax "$H/.ax/current/ax"
mkdir -p "$H/.ax/versions/v10.1.4" "$H/.ax/upgrade-staging-42" "$H/.ax/projects"
echo data > "$H/.ax/global.db"
echo memory > "$H/.ax/projects/keep.txt"
echo failed > "$H/.ax/upgrade-status.txt"
run_as Darwin arm64 25.1.0 "$F" 2>"$WORK/full.log" || { cat "$WORK/full.log" >&2; fail "replacing a full ax"; }
grep -q "found the full ax" "$WORK/full.log" || { cat "$WORK/full.log" >&2; fail "no notice about the full ax"; }
[[ "$(sha "$F/ax")" == "$(sha "$BIN")" ]] || fail "the full ax in the bin directory was not replaced"
[[ "$(sha "$H/.cargo/bin/ax")" == "$(sha "$BIN")" ]] || fail "the full ax in ~/.cargo/bin was not replaced"
for gone in current versions upgrade-staging-42 upgrade-status.txt; do
  [[ ! -e "$H/.ax/$gone" ]] || fail "~/.ax/$gone of the full ax is still there"
done
[[ "$(cat "$H/.ax/global.db")" == data && "$(cat "$H/.ax/projects/keep.txt")" == memory ]] \
  || fail "data in ~/.ax was changed"
grep -q "ax init --all" "$WORK/full.log" || { cat "$WORK/full.log" >&2; fail "agent configurations were not refreshed"; }
echo "ok full ax replaced, its data kept"

# A leftover install tree alone (the bin directory already headless) is cleared as well.
full_ax "$H/.ax/current/ax"
AX_SKIP_PROJECT_INIT=1 run_as Darwin arm64 25.1.0 "$F" 2>"$WORK/tree.log" || fail "install over a leftover tree"
[[ ! -e "$H/.ax/current" ]] || fail "a leftover ~/.ax/current was kept"
grep -q "skipped project discovery" "$WORK/tree.log" || { cat "$WORK/tree.log" >&2; fail "AX_SKIP_PROJECT_INIT was ignored"; }
[[ -e "$H/.ax/global.db" ]] || fail "global.db was removed"

# A plain headless install leaves ~/.ax alone and runs no project discovery.
run_as Darwin arm64 25.1.0 "$F" 2>"$WORK/plain.log" || fail "headless reinstall"
grep -q "found the full ax\|ax init --all" "$WORK/plain.log" && { cat "$WORK/plain.log" >&2; fail "a headless reinstall acted as a migration"; }

# --uninstall still refuses a full ax without --force.
U="$WORK/bin-full-uninstall"
full_ax "$U/ax"
if run_as Darwin arm64 25.1.0 "$U" --uninstall 2>/dev/null; then fail "a full ax was uninstalled without --force"; fi
run_as Darwin arm64 25.1.0 "$U" --uninstall --force 2>/dev/null || fail "--uninstall --force"
[[ ! -e "$U/ax" ]] || fail "--uninstall --force kept the full ax"
echo "ok uninstall of a full ax needs --force"

# The old install.sh address hands over to install-slim.sh, which replaces a full ax.
O="$WORK/bin-old-command"
full_ax "$O/ax"
HOME="$WORK/home" FAKE_SYSTEM=Linux FAKE_MACHINE=x86_64 FAKE_RELEASE=6.8.0-generic PATH="$SHIM:$PATH" \
  AX_INSTALL_SLIM_URL="file://$ROOT/install-slim.sh" AX_SKIP_PROJECT_INIT=1 \
  AX_SLIM_DOWNLOAD_BASE="file://$RELEASES" AX_GITHUB_API="file://$WORK/no-api" AX_LATEST_URL="file://$WORK/no-latest.txt" GITHUB_TOKEN= GH_TOKEN= \
  sh "$ROOT/install.sh" --bin-dir "$O" --version "$TAG" 2>"$WORK/old-command.log" \
  || { cat "$WORK/old-command.log" >&2; fail "install.sh"; }
[[ "$(sha "$O/ax")" == "$(sha "$BIN")" ]] || fail "install.sh did not install the headless ax over the full ax"
grep -q "no longer distributed; installing the headless ax" "$WORK/old-command.log" || fail "install.sh gave no notice"
echo "ok old install.sh address installs the headless ax"

# Another ax earlier on PATH is pointed out; the same file is not.
OTHER="$WORK/other"
mkdir -p "$OTHER"
cp "$F/ax" "$OTHER/ax"
PATH="$OTHER:$B:$PATH" linux 2>"$WORK/shadow.log" || fail "install with another ax on PATH"
grep -q "note: 'ax' on PATH is $OTHER/ax" "$WORK/shadow.log" || { cat "$WORK/shadow.log" >&2; fail "no note about the other ax"; }
PATH="$B:$OTHER:$PATH" linux 2>"$WORK/first.log" || fail "install with this ax first on PATH"
grep -q "note:" "$WORK/first.log" && { cat "$WORK/first.log" >&2; fail "a note although this ax is first on PATH"; }
linux 2>"$WORK/nopath.log" || fail "install outside PATH"
grep -q "add $B to PATH" "$WORK/nopath.log" || fail "no PATH hint"
echo "ok PATH notes"

# A release without the asset in SHA256SUMS is refused.
: > "$RELEASES/$TAG/SHA256SUMS"
if linux 2>"$WORK/nosum.log"; then fail "installed without a checksum entry"; fi
grep -q "has no entry" "$WORK/nosum.log" || fail "no missing-checksum error"
echo "ok missing checksum refused"

linux --uninstall 2>/dev/null || fail "uninstall"
[[ ! -e "$B/ax" ]] || fail "ax still present after uninstall"
echo "ok uninstall"
echo "install-slim.sh: all checks passed"
