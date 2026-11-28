#!/usr/bin/env bash
# Package a headless (slim) binary for GitHub Releases.
# Usage: package-slim-release.sh <bundle> <path-to-ax-binary>
#   bundle: linux-x64 | linux-arm64 | darwin-x64 | darwin-arm64 | win32-x64 | win32-arm64
# Creates dist/ax-slim-<bundle>.tar.gz (or .zip for win32) containing
# ax-slim-<bundle>/ax[.exe], the layout install-slim.sh and install-slim.ps1
# expect. A bare <x64|arm64> means Linux.
set -euo pipefail

BUNDLE="${1:?bundle, for example linux-x64}"
BIN="${2:?path to the slim ax binary}"
case "${BUNDLE}" in x64|arm64) BUNDLE="linux-${BUNDLE}" ;; esac
case "${BUNDLE}" in
  linux-x64|linux-arm64|darwin-x64|darwin-arm64|win32-x64|win32-arm64) ;;
  *) echo "unsupported bundle '${BUNDLE}'" >&2; exit 1 ;;
esac
[[ -f "${BIN}" ]] || { echo "binary not found: ${BIN}" >&2; exit 1; }

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
OUT_DIR="${AX_DIST_DIR:-${ROOT}/dist}"
NAME="ax-slim-${BUNDLE}"
STAGE="${OUT_DIR}/${NAME}"

mkdir -p "${OUT_DIR}"
rm -rf "${STAGE}"
mkdir -p "${STAGE}"
case "${BUNDLE}" in
  win32-*)
    cp "${BIN}" "${STAGE}/ax.exe"
    rm -f "${OUT_DIR}/${NAME}.zip"
    if command -v zip >/dev/null 2>&1; then
      (cd "${OUT_DIR}" && zip -q -r "${NAME}.zip" "${NAME}")
    else
      # Git Bash on a Windows runner has no zip.
      (cd "${OUT_DIR}" && powershell -NoProfile -Command "Compress-Archive -Path '${NAME}' -DestinationPath '${NAME}.zip' -Force")
    fi
    ARCHIVE="${NAME}.zip"
    ;;
  *)
    cp "${BIN}" "${STAGE}/ax"
    chmod 0755 "${STAGE}/ax"
    (cd "${OUT_DIR}" && tar -czf "${NAME}.tar.gz" "${NAME}")
    ARCHIVE="${NAME}.tar.gz"
    ;;
esac
rm -rf "${STAGE}"
[[ -s "${OUT_DIR}/${ARCHIVE}" ]] || { echo "archive was not created" >&2; exit 1; }
echo "Created ${OUT_DIR}/${ARCHIVE}"
