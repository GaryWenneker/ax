#!/usr/bin/env bash
# Tests package-migration-bundles.sh and verify-release-assets.sh on stand-in archives.
# The Windows archives are packed as the release packs them (scripts/zip_folder.py).
# One written with a backslash entry name, as Windows PowerShell's Compress-Archive
# wrote them up to 2026.13.14, has to be refused.
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
WORK="$(mktemp -d "${TMPDIR:-/tmp}/ax-release-scripts.XXXXXX")"
trap 'rm -rf "$WORK"' EXIT
DIST="$WORK/dist"
mkdir -p "$DIST"
fail() { echo "FAIL: $*" >&2; exit 1; }

tarball() { # name file-in-folder content
  local dir="$WORK/stage/$1"
  mkdir -p "$dir"
  printf '%s' "$3" > "$dir/$2"
  (cd "$WORK/stage" && COPYFILE_DISABLE=1 tar -czf "$DIST/$1.tar.gz" "$1")
  rm -rf "$WORK/stage"
}
winzip() { # name file-in-folder content
  local dir="$WORK/stage/$1"
  mkdir -p "$dir"
  printf '%s' "$3" > "$dir/$2"
  python3 "$ROOT/scripts/zip_folder.py" "$dir" "$DIST/$1.zip"
  rm -rf "$WORK/stage"
}
backslash_zip() { # name file-in-folder content
  python3 - "$DIST/$1.zip" "$1\\$2" "$3" <<'PY'
import sys, zipfile
with zipfile.ZipFile(sys.argv[1], "w", zipfile.ZIP_DEFLATED) as z:
    z.writestr(sys.argv[2], sys.argv[3])
PY
}

for b in linux-x64 linux-arm64 darwin-x64 darwin-arm64; do
  tarball "ax-slim-$b" ax "headless $b"
  tarball "ax-admin-$b" ax-admin "admin $b"
done
for b in win32-x64 win32-arm64; do
  winzip "ax-slim-$b" ax.exe "headless $b"
  winzip "ax-admin-$b" ax-admin.exe "admin $b"
done

bash "$ROOT/scripts/package-migration-bundles.sh" "$DIST" >/dev/null || fail "packing migration bundles"
# Without the interface archive of `ax admin` the release is incomplete.
if bash "$ROOT/scripts/verify-release-assets.sh" "$DIST" >/dev/null 2>&1; then fail "a release without ax-admin-ui.tar.gz passed"; fi
mkdir -p "$WORK/ui/assets"
echo "<!doctype html>" > "$WORK/ui/index.html"
echo "console.log(1)" > "$WORK/ui/assets/app.js"
first="$(AX_DIST_DIR="$DIST" bash "$ROOT/scripts/package-admin-ui.sh" "$WORK/ui" 2>/dev/null | tail -n 1)" || fail "packing the interface archive"
[[ "$first" =~ ^[0-9a-f]{64}$ ]] || fail "no SHA-256 for the interface archive: $first"
touch "$WORK/ui/index.html"
again="$(AX_DIST_DIR="$DIST" bash "$ROOT/scripts/package-admin-ui.sh" "$WORK/ui" 2>/dev/null | tail -n 1)"
[[ "$first" == "$again" ]] || fail "the interface archive is not reproducible"
echo "ok interface archive required and reproducible"
bash "$ROOT/scripts/verify-release-assets.sh" "$DIST" >/dev/null || fail "verifying the release"
names="$(python3 -c 'import sys, zipfile; print(" ".join(zipfile.ZipFile(sys.argv[1]).namelist()))' "$DIST/ax-win32-x64.zip")"
[[ "$names" == "ax-win32-x64/ax.exe" ]] || fail "Windows migration bundle holds: $names"
echo "ok Windows archives repacked and verified"

# A Windows archive with a backslash entry name is refused: winget cannot install it.
cp "$DIST/ax-slim-win32-x64.zip" "$WORK/keep.zip"
backslash_zip ax-slim-win32-x64 ax.exe "headless win32-x64"
refusal="$(bash "$ROOT/scripts/verify-release-assets.sh" "$DIST" 2>&1 >/dev/null)" && fail "a Windows archive with a backslash entry name passed"
[[ "$refusal" == *"ax-slim-win32-x64.zip"*"backslash"* ]] || fail "the refusal does not name the archive and the backslash: $refusal"
cp "$WORK/keep.zip" "$DIST/ax-slim-win32-x64.zip"
bash "$ROOT/scripts/verify-release-assets.sh" "$DIST" >/dev/null || fail "verifying the release after restoring the archive"
echo "ok Windows archive with a backslash entry name refused"

# A migration bundle with anything besides the headless binary is refused.
mkdir -p "$WORK/bad/ax-linux-x64/web"
echo full > "$WORK/bad/ax-linux-x64/ax"
echo page > "$WORK/bad/ax-linux-x64/web/index.html"
(cd "$WORK/bad" && COPYFILE_DISABLE=1 tar -czf "$DIST/ax-linux-x64.tar.gz" ax-linux-x64)
if bash "$ROOT/scripts/verify-release-assets.sh" "$DIST" >/dev/null 2>&1; then fail "a full-ax migration bundle passed"; fi
echo "ok full-ax migration bundle refused"
echo "release scripts: all checks passed"
