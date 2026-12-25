#!/usr/bin/env bash
# Pack the Windows programs of a published release with this commit's packer, and stamp
# the winget manifest for an address they are served from on this machine.
#
# A pull request has no release of its own. The winget workflow takes the programs of
# the newest release, packs them with scripts/package-slim-release.sh as the Release
# workflow does, serves the result with scripts/serve_folder.py and lets winget install
# it. That shows the packer writes an archive winget accepts before a release has to.
#
# Usage:
#   bash scripts/winget-local-release.sh <release folder> <out folder> <version> <address>
#
#   <release folder>  ax-slim-win32-x64.zip and ax-slim-win32-arm64.zip of the release
#   <out folder>      gets served/ (the two archives, packed again) and winget/ (the
#                     manifest, where scripts/winget_prepare.py writes it)
#   <address>         where served/ is reachable, e.g. http://127.0.0.1:8765
#
# Prints the folder of the manifest.
set -euo pipefail

SRC="${1:?folder with the Windows archives of the release}"
OUT="${2:?folder to write in}"
VERSION="${3:?version of the release, e.g. 2026.14.0}"
BASE="${4:?address the archives are served from}"
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
# The first python that runs. On Windows `python3` can be a stand-in that only points
# at the Store.
find_python() {
  local candidate
  for candidate in python3 python; do
    if "${candidate}" -c 'import zipfile' >/dev/null 2>&1; then echo "${candidate}"; return 0; fi
  done
  return 1
}
PYTHON="$(find_python)" || { echo "python is needed" >&2; exit 1; }
[[ "${VERSION}" =~ ^[0-9]+\.[0-9]+\.[0-9]+$ ]] || { echo "not a version: ${VERSION}" >&2; exit 1; }

mkdir -p "${OUT}"
OUT="$(cd "${OUT}" && pwd)"
rm -rf "${OUT}/programs" "${OUT}/served" "${OUT}/winget"

for arch in x64 arm64; do
  name="ax-slim-win32-${arch}"
  [[ -s "${SRC}/${name}.zip" ]] || { echo "the release folder holds no ${name}.zip" >&2; exit 1; }
  # Reads an entry named with a backslash as a path, as the releases up to 2026.13.14 have it.
  "${PYTHON}" "${ROOT}/scripts/zip_folder.py" --extract "${SRC}/${name}.zip" "${OUT}/programs"
  [[ -s "${OUT}/programs/${name}/ax.exe" ]] || { echo "${name}.zip holds no ${name}/ax.exe" >&2; exit 1; }
  AX_DIST_DIR="${OUT}/served" bash "${ROOT}/scripts/package-slim-release.sh" "win32-${arch}" "${OUT}/programs/${name}/ax.exe" >&2
done
rm -rf "${OUT}/programs"

"${PYTHON}" "${ROOT}/scripts/zip_folder.py" --check "${OUT}/served/ax-slim-win32-x64.zip" "${OUT}/served/ax-slim-win32-arm64.zip"
printf 'A test of the packaging: the programs of ax %s, packed again and served from this machine.\n' "${VERSION}" > "${OUT}/notes.md"
"${PYTHON}" "${ROOT}/scripts/winget_prepare.py" --tag "v${VERSION}" --out "${OUT}/winget" \
  --archives "${OUT}/served" --notes-file "${OUT}/notes.md" --download-base "${BASE}"
