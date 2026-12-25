#!/usr/bin/env bash
# Verify that every release archive exists before the GitHub upload: six of headless ax
# (ax-slim-*), six of ax-admin, the interface archive that `ax admin` downloads
# (ax-admin-ui.tar.gz), and six migration bundles (ax-<bundle>) under the names
# the full ax upgrades from. A migration bundle must hold only the headless binary of the
# matching ax-slim archive: the full ax is no longer released.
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
  ax-admin-ui.tar.gz
)
# Migration bundles: the names the full ax's `ax upgrade` downloads. Each must hold
# exactly ax-<bundle>/ax[.exe], identical to the binary in ax-slim-<bundle>.
MIGRATION=(
  ax-linux-x64.tar.gz
  ax-linux-arm64.tar.gz
  ax-darwin-x64.tar.gz
  ax-darwin-arm64.tar.gz
  ax-win32-x64.zip
  ax-win32-arm64.zip
)

missing=()
for name in "${REQUIRED[@]}" "${MIGRATION[@]}"; do
  [[ -f "${DIST}/${name}" ]] || missing+=("$name")
done

if ((${#missing[@]} > 0)); then
  total=$(( ${#REQUIRED[@]} + ${#MIGRATION[@]} ))
  echo "ax: incomplete release — missing ${#missing[@]}/${total} required asset(s) in ${DIST}:" >&2
  for name in "${missing[@]}"; do
    echo "  - ${name}" >&2
  done
  echo >&2
  echo "Required: headless ax, ax-admin and the migration bundles for Windows, macOS and Linux, on x64 and arm64." >&2
  echo "Create the migration bundles with: bash scripts/package-migration-bundles.sh ${DIST}" >&2
  exit 1
fi

# A zip entry named with a backslash (`folder\file`, as Windows PowerShell's
# Compress-Archive writes it) breaks the ZIP format, and winget refuses the archive.
zips=()
for name in "${REQUIRED[@]}" "${MIGRATION[@]}"; do
  case "$name" in *.zip) zips+=("${DIST}/${name}") ;; esac
done
if ! python3 "${ROOT}/scripts/zip_folder.py" --check "${zips[@]}"; then
  echo "ax: a Windows archive is not a zip every reader accepts; pack it with scripts/zip_folder.py" >&2
  exit 1
fi

# List entries and print the sha256 of one member, for tar.gz and zip alike.
archive_check() {
  python3 - "$@" <<'PY2'
import hashlib, sys, tarfile, zipfile
mode, path = sys.argv[1], sys.argv[2]
if path.endswith(".zip"):
    z = zipfile.ZipFile(path)
    names = [n for n in z.namelist() if not n.endswith("/")]
    read = z.read
else:
    t = tarfile.open(path, "r:gz")
    names = [m.name for m in t.getmembers() if m.isfile()]
    read = lambda n: t.extractfile(n).read()
if mode == "names":
    print("\n".join(names))
else:
    print(hashlib.sha256(read(sys.argv[3])).hexdigest())
PY2
}

# The interface `ax admin` downloads: its files at the archive root, index.html among them.
if ! archive_check names "${DIST}/ax-admin-ui.tar.gz" | grep -Fxq index.html; then
  echo "ax: ax-admin-ui.tar.gz holds no index.html at its root: it is not the ax-admin interface" >&2
  exit 1
fi

bad=()
for name in "${MIGRATION[@]}"; do
  bundle="${name#ax-}"; bundle="${bundle%.tar.gz}"; bundle="${bundle%.zip}"
  case "$bundle" in win32-*) ext=zip; exe=ax.exe ;; *) ext=tar.gz; exe=ax ;; esac
  entries="$(archive_check names "${DIST}/${name}")"
  if [[ "$entries" != "ax-${bundle}/${exe}" ]]; then
    bad+=("${name}: holds more than ax-${bundle}/${exe} (a full ax?)")
    continue
  fi
  want="$(archive_check sha "${DIST}/ax-slim-${bundle}.${ext}" "ax-slim-${bundle}/${exe}")"
  got="$(archive_check sha "${DIST}/${name}" "ax-${bundle}/${exe}")"
  [[ "$want" == "$got" ]] || bad+=("${name}: binary differs from ax-slim-${bundle}.${ext}")
done
if ((${#bad[@]} > 0)); then
  echo "ax: migration bundles must hold only the headless ax:" >&2
  for line in "${bad[@]}"; do
    echo "  - ${line}" >&2
  done
  exit 1
fi

echo "OK: all $(( ${#REQUIRED[@]} + ${#MIGRATION[@]} )) release assets present in ${DIST}; migration bundles hold the headless ax"
