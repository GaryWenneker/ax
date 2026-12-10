#!/usr/bin/env bash
# Check that a built ax serves the real ax-admin interface through `ax admin`,
# not the placeholder page of a build that skipped the interface build.
# Usage: check-admin-ui.sh <path-to-ax>
# The program runs with its own temporary home and keeps keys in memory, so no
# saved connection or key store of this machine is touched.
set -euo pipefail

BIN="${1:?path to the ax binary}"
[[ -f "${BIN}" ]] || { echo "binary not found: ${BIN}" >&2; exit 1; }
BIN="$(cd "$(dirname "${BIN}")" && pwd)/$(basename "${BIN}")"

WORK="$(mktemp -d)"
PID=""
cleanup() {
  [[ -n "${PID}" ]] && kill "${PID}" 2>/dev/null || true
  rm -rf "${WORK}"
}
trap cleanup EXIT

cd "${WORK}"
HOME="${WORK}" USERPROFILE="${WORK}" AX_HOME_DIR="${WORK}" AX_ADMIN_HOME="${WORK}/admin-home" \
  AX_ADMIN_SECRET_STORE=memory AX_NO_UPDATE_CHECK=1 NO_COLOR=1 \
  "${BIN}" admin --port 0 --no-open > "${WORK}/out.log" 2> "${WORK}/err.log" &
PID=$!

URL=""
for _ in $(seq 1 100); do
  URL="$(sed -n 's/^ax admin is running at \(http:\/\/127\.0\.0\.1:[0-9]*\/\).*$/\1/p' "${WORK}/out.log" | head -n 1)"
  [[ -n "${URL}" ]] && break
  kill -0 "${PID}" 2>/dev/null || break
  sleep 0.1
done
if [[ -z "${URL}" ]]; then
  echo "ax admin did not print its address" >&2
  cat "${WORK}/out.log" "${WORK}/err.log" >&2
  exit 1
fi

PAGE="$(curl --fail --silent --show-error --max-time 10 "${URL}")"
if grep -q 'built without its UI' <<< "${PAGE}"; then
  echo "ax admin serves the placeholder page: this build has no interface" >&2
  exit 1
fi
grep -q '<div id="root">' <<< "${PAGE}" || { echo "ax admin index is not the interface:" >&2; echo "${PAGE}" >&2; exit 1; }
SCRIPT="$(sed -n 's/.*<script[^>]* src="\([^"]*\)".*/\1/p' <<< "${PAGE}" | head -n 1)"
[[ -n "${SCRIPT}" ]] || { echo "ax admin index names no script" >&2; exit 1; }
curl --fail --silent --show-error --max-time 10 --output /dev/null "${URL%/}${SCRIPT}"
echo "ax admin serves the interface at ${URL} (${SCRIPT})"
