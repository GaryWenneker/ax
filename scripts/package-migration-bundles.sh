#!/usr/bin/env bash
# Repack each headless archive under the name the full ax looks for, so `ax upgrade`
# on a machine that still runs the full ax installs the headless ax.
#
#   dist/ax-slim-<bundle>.tar.gz  ->  dist/ax-<bundle>.tar.gz   (ax-<bundle>/ax)
#   dist/ax-slim-<bundle>.zip     ->  dist/ax-<bundle>.zip      (ax-<bundle>/ax.exe)
#
# The full ax's upgrade reads ax-<bundle>/ax (macOS, Linux) or ax-<bundle>/ax.exe
# (Windows) from that archive. Each migration bundle holds that one file, byte for
# byte the binary of the matching ax-slim archive; verify-release-assets.sh checks it.
#
# Usage: bash scripts/package-migration-bundles.sh [dist]
set -euo pipefail

DIST="${1:-dist}"
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
[[ "$DIST" == /* ]] || DIST="${ROOT}/${DIST}"
WORK="$(mktemp -d)"
trap 'rm -rf "$WORK"' EXIT

for bundle in linux-x64 linux-arm64 darwin-x64 darwin-arm64 win32-x64 win32-arm64; do
  case "$bundle" in win32-*) ext=zip; exe=ax.exe ;; *) ext=tar.gz; exe=ax ;; esac
  src="${DIST}/ax-slim-${bundle}.${ext}"
  [[ -f "$src" ]] || { echo "missing ${src}" >&2; exit 1; }
  rm -rf "${WORK:?}"/*
  mkdir -p "${WORK}/in" "${WORK}/out/ax-${bundle}"
  if [[ "$ext" == zip ]]; then
    python3 - "$src" "${WORK}/in" <<'PY'
import os, sys, zipfile
# Windows PowerShell's Compress-Archive writes entries with backslashes
# (ax-slim-win32-x64\ax.exe); extract them as real folders.
z = zipfile.ZipFile(sys.argv[1])
for info in z.infolist():
    name = info.filename.replace("\\", "/")
    if name.endswith("/") or name.startswith("/") or ".." in name.split("/"):
        continue
    out = os.path.join(sys.argv[2], *name.split("/"))
    os.makedirs(os.path.dirname(out), exist_ok=True)
    with open(out, "wb") as f:
        f.write(z.read(info))
PY
  else
    tar -xzf "$src" -C "${WORK}/in"
  fi
  bin="${WORK}/in/ax-slim-${bundle}/${exe}"
  [[ -f "$bin" ]] || { echo "${src} has no ax-slim-${bundle}/${exe}" >&2; exit 1; }
  cp "$bin" "${WORK}/out/ax-${bundle}/${exe}"
  chmod 0755 "${WORK}/out/ax-${bundle}/${exe}"
  out="${DIST}/ax-${bundle}.${ext}"
  rm -f "$out"
  if [[ "$ext" == zip ]]; then
    python3 - "${WORK}/out" "ax-${bundle}/${exe}" "$out" <<'PY'
import os, sys, zipfile
root, rel, out = sys.argv[1:]
with zipfile.ZipFile(out, "w", zipfile.ZIP_DEFLATED) as z:
    z.write(os.path.join(root, rel), rel)
PY
  else
    # COPYFILE_DISABLE keeps macOS tar from adding ._ AppleDouble entries.
    (cd "${WORK}/out" && COPYFILE_DISABLE=1 tar -czf "$out" "ax-${bundle}")
  fi
  echo "Created ${out}"
done
