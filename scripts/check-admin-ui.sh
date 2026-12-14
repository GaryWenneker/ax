#!/usr/bin/env bash
# Check that a built ax serves the released ax-admin interface through `ax admin`.
# Usage: check-admin-ui.sh <path-to-ax> <path-to-ax-admin-ui.tar.gz> [--pin-only]
#
# 1. The SHA-256 of the archive is fixed in the program (AX_ADMIN_UI_SHA256 at build
#    time). A program built without it, or for another archive, fails here.
# 2. The program downloads the archive (from a web server this script starts on this
#    computer), verifies it, unpacks it and serves it; a second start works from the
#    copy it kept, without the web server.
#
# --pin-only does step 1 alone, by reading the program file: for a program this
# machine cannot start (another CPU).
# The program runs with its own temporary home and keeps keys in memory, so no saved
# connection or key store of this machine is touched.
set -euo pipefail

BIN="${1:?path to the ax binary}"
ARCHIVE="${2:?path to ax-admin-ui.tar.gz}"
MODE="${3:-}"
[[ -f "${BIN}" ]] || { echo "binary not found: ${BIN}" >&2; exit 1; }
[[ -s "${ARCHIVE}" ]] || { echo "interface archive not found: ${ARCHIVE}" >&2; exit 1; }
BIN="$(cd "$(dirname "${BIN}")" && pwd)/$(basename "${BIN}")"
ARCHIVE="$(cd "$(dirname "${ARCHIVE}")" && pwd)/$(basename "${ARCHIVE}")"
PYTHON="$(command -v python3 || command -v python)" || { echo "python is needed" >&2; exit 1; }
SHA="$("${PYTHON}" -c 'import hashlib,sys; print(hashlib.sha256(open(sys.argv[1],"rb").read()).hexdigest())' "${ARCHIVE}")"

if [[ "${MODE}" == "--pin-only" ]]; then
  grep -q -a -F "${SHA}" "${BIN}" || { echo "this ax is not built for ${ARCHIVE} (sha256 ${SHA} is not in the program)" >&2; exit 1; }
  echo "ax is pinned to $(basename "${ARCHIVE}") sha256 ${SHA} (program not started)"
  exit 0
fi

WORK="$(mktemp -d)"
PIDS=()
cleanup() {
  for pid in "${PIDS[@]:-}"; do [[ -n "${pid}" ]] && kill "${pid}" 2>/dev/null || true; done
  rm -rf "${WORK}"
}
trap cleanup EXIT
cd "${WORK}"
ax() {
  HOME="${WORK}" USERPROFILE="${WORK}" AX_HOME_DIR="${WORK}" AX_ADMIN_HOME="${WORK}/admin-home" \
    AX_ADMIN_SECRET_STORE=memory AX_NO_UPDATE_CHECK=1 NO_COLOR=1 "${BIN}" "$@"
}

PINNED="$(ax admin version | tr -d '\r' | sed -n 's/^interface: ax-admin-ui\.tar\.gz sha256 //p')"
if [[ "${PINNED}" != "${SHA}" ]]; then
  echo "this ax is not built for ${ARCHIVE}: it says '${PINNED:-no pinned interface}', the archive is sha256 ${SHA}" >&2
  exit 1
fi

# The archive on a web server of this computer, as the release would publish it.
mkdir "${WORK}/release"
cp "${ARCHIVE}" "${WORK}/release/ax-admin-ui.tar.gz"
"${PYTHON}" - "${WORK}/release" > "${WORK}/web.log" 2>&1 <<'PY' &
import functools, http.server, sys
handler = functools.partial(http.server.SimpleHTTPRequestHandler, directory=sys.argv[1])
server = http.server.ThreadingHTTPServer(("127.0.0.1", 0), handler)
print(server.server_address[1], flush=True)
server.serve_forever()
PY
WEB_PID=$!
PIDS+=("${WEB_PID}")
WEB_PORT=""
for _ in $(seq 1 100); do
  WEB_PORT="$(head -n 1 "${WORK}/web.log" 2>/dev/null | tr -d '\r')"
  [[ "${WEB_PORT}" =~ ^[0-9]+$ ]] && break
  sleep 0.1
done
[[ "${WEB_PORT}" =~ ^[0-9]+$ ]] || { echo "the local web server did not start" >&2; cat "${WORK}/web.log" >&2; exit 1; }

# Starts `ax admin` with the archive at $1 and checks the page it serves.
serve_and_check() {
  local url="$1" log="$2" pid address page script
  AX_ADMIN_UI_URL="${url}" ax admin --port 0 --no-open > "${WORK}/${log}.out" 2> "${WORK}/${log}.err" &
  pid=$!
  PIDS+=("${pid}")
  address=""
  for _ in $(seq 1 300); do
    address="$(sed -n 's/^ax admin is running at \(http:\/\/127\.0\.0\.1:[0-9]*\/\).*$/\1/p' "${WORK}/${log}.out" | head -n 1)"
    [[ -n "${address}" ]] && break
    kill -0 "${pid}" 2>/dev/null || break
    sleep 0.1
  done
  if [[ -z "${address}" ]]; then
    echo "ax admin did not start (${log}):" >&2
    cat "${WORK}/${log}.out" "${WORK}/${log}.err" >&2
    return 1
  fi
  page="$(curl --fail --silent --show-error --max-time 10 --noproxy '*' "${address}")"
  grep -q '<div id="root">' <<< "${page}" || { echo "ax admin index is not the interface:" >&2; echo "${page}" >&2; return 1; }
  script="$(sed -n 's/.*<script[^>]* src="\([^"]*\)".*/\1/p' <<< "${page}" | head -n 1)"
  [[ -n "${script}" ]] || { echo "ax admin index names no script" >&2; return 1; }
  curl --fail --silent --show-error --max-time 10 --noproxy '*' --output /dev/null "${address%/}${script}"
  kill "${pid}" 2>/dev/null || true
  wait "${pid}" 2>/dev/null || true
  echo "${address} ${script}"
}

FIRST="$(serve_and_check "http://127.0.0.1:${WEB_PORT}/ax-admin-ui.tar.gz" first)"
grep -q "downloading the interface" "${WORK}/first.err" || { echo "the first start did not download the interface" >&2; cat "${WORK}/first.err" >&2; exit 1; }
kill "${WEB_PID}" 2>/dev/null || true
# The second start has no web server to ask: it serves the copy it verified and kept.
SECOND="$(serve_and_check "http://127.0.0.1:${WEB_PORT}/ax-admin-ui.tar.gz" second)"
if grep -q "downloading the interface" "${WORK}/second.err"; then
  echo "the second start downloaded the interface again" >&2; exit 1
fi
echo "ax admin downloaded, verified and served the interface (${FIRST}); the second start used the kept copy (${SECOND}); sha256 ${SHA}"
