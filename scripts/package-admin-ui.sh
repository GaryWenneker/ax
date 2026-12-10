#!/usr/bin/env bash
# Package the built ax-admin interface as the release asset that `ax admin` downloads.
# Usage: package-admin-ui.sh [dist-folder-of-the-interface]
#   default: crates/ax-admin/web-ui/dist (run `npm ci && npm run build` there first)
# Creates dist/ax-admin-ui.tar.gz (AX_DIST_DIR to change the folder) with the files at
# the archive root, and prints its SHA-256 on the last line. The headless ax is built
# with that hash in AX_ADMIN_UI_SHA256 and serves no other archive.
# The archive is reproducible: sorted names, no timestamps, owners or modes of this
# machine, so the same interface files always give the same hash.
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
SRC="${1:-${ROOT}/crates/ax-admin/web-ui/dist}"
OUT_DIR="${AX_DIST_DIR:-${ROOT}/dist}"
[[ -f "${SRC}/index.html" ]] || { echo "no built interface in ${SRC} (index.html is missing)" >&2; exit 1; }
PYTHON="$(command -v python3 || command -v python)" || { echo "python is needed to write the archive" >&2; exit 1; }
mkdir -p "${OUT_DIR}"

"${PYTHON}" - "${SRC}" "${OUT_DIR}/ax-admin-ui.tar.gz" <<'PY'
import gzip, hashlib, os, sys, tarfile

src, out = sys.argv[1], sys.argv[2]
files = []
for folder, dirs, names in os.walk(src):
    dirs.sort()
    for name in names:
        path = os.path.join(folder, name)
        if os.path.islink(path) or not os.path.isfile(path):
            sys.exit(f"not a regular file: {path}")
        files.append(os.path.relpath(path, src).replace(os.sep, "/"))
files.sort()
with open(out, "wb") as raw:
    with gzip.GzipFile(filename="", mode="wb", fileobj=raw, mtime=0) as packed:
        with tarfile.open(fileobj=packed, mode="w", format=tarfile.USTAR_FORMAT) as tar:
            for name in files:
                with open(os.path.join(src, name), "rb") as handle:
                    data = handle.read()
                info = tarfile.TarInfo(name)
                info.size = len(data)
                info.mode = 0o644
                info.mtime = 0
                info.uid = info.gid = 0
                info.uname = info.gname = ""
                tar.addfile(info, __import__("io").BytesIO(data))
with open(out, "rb") as handle:
    digest = hashlib.sha256(handle.read()).hexdigest()
print(f"Created {out}: {len(files)} files, {os.path.getsize(out)} bytes", file=sys.stderr)
print(digest)
PY
