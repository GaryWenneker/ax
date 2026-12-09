#!/usr/bin/env bash
# Container start-up test for the ax remote MCP server image the registry pins
# (https://getax.wenneker.io/deploy/). Starts the server with a volume exactly as the
# Docker/Podman templates do, then checks:
#   1. /health answers {"ready":true} (with an orchestration summary when built with it)
#   2. the MCP endpoint answers 401 without a key and with a wrong key
#   3. MCP initialize succeeds with the key
#   4. SIGTERM stops the container cleanly (exit 0) within 30 seconds
#   5. after a restart the server is healthy again and kept its checkout on the volume
# Usage: deploy/tests/smoke.sh [docker|podman] [image]
set -euo pipefail

engine="${1:-docker}"
here="$(cd "$(dirname "$0")" && pwd)"
version="$(node -e 'process.stdout.write(require(process.argv[1]).axVersion)' "$here/../registry/registry.json")"
image="${2:-ghcr.io/garywenneker/ax-slim:${version}-server}"
name="ax-smoke-$$"
volume="$name-data"
curl_image="docker.io/curlimages/curl:8.11.1"
key="$(openssl rand -hex 32)"
repo="${AX_SMOKE_REPO:-https://github.com/octocat/Hello-World}"

cleanup() { "$engine" rm -f "$name" >/dev/null 2>&1 || true; "$engine" volume rm -f "$volume" >/dev/null 2>&1 || true; }
trap cleanup EXIT
pass() { printf 'ok   %s\n' "$*"; }
fail() { printf 'FAIL %s\n' "$*" >&2; "$engine" logs "$name" 2>&1 | tail -30 >&2 || true; exit 1; }
# Requests go from a helper container in the server's network namespace, so the test does
# not depend on how the engine publishes ports (a Podman VM on macOS, rootless networking).
http() { "$engine" run --rm --network "container:$name" "$curl_image" -s "$@"; }
init='{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18","capabilities":{},"clientInfo":{"name":"smoke","version":"1"}}}'
mcp() { http -X POST "http://127.0.0.1:8080/projects/project/mcp" -H 'content-type: application/json' -H 'accept: application/json, text/event-stream' "$@" -d "$init"; }
wait_healthy() {
  for _ in $(seq 1 120); do
    # A build with orchestration adds an "orchestration" summary beside "ready".
    case "$(http http://127.0.0.1:8080/health 2>/dev/null || true)" in '{'*'"ready":true'*'}') return 0 ;; esac
    sleep 3
  done
  return 1
}

echo "image: $image ($engine)"
"$engine" pull -q "$image" >/dev/null
"$engine" pull -q "$curl_image" >/dev/null
"$engine" volume create "$volume" >/dev/null
"$engine" run -d --name "$name" --cap-drop ALL --security-opt no-new-privileges \
  -e AX_REPO_URL="$repo" -e AX_API_KEY="$key" -e AX_PUBLIC_URL=https://ax.example.com \
  -e AX_WORKDIR=/home/ax/project -v "$volume:/home/ax" "$image" >/dev/null

wait_healthy || fail "server did not become healthy"
pass "health answers {\"ready\":true}"

[ "$(mcp -o /dev/null -w '%{http_code}')" = 401 ] || fail "no key was not refused"
[ "$(mcp -o /dev/null -w '%{http_code}' -H "authorization: Bearer $(openssl rand -hex 32)")" = 401 ] || fail "a wrong key was not refused"
pass "401 without a key and with a wrong key"

body="$(mcp -H "authorization: Bearer $key")"
grep -q '"result"' <<<"$body" || fail "initialize with the key failed: ${body:0:200}"
pass "MCP initialize with the key"

head_before="$("$engine" exec "$name" git -C /home/ax/project rev-parse HEAD)"
start=$(date +%s)
"$engine" stop -t 30 "$name" >/dev/null
took=$(( $(date +%s) - start ))
code="$("$engine" inspect "$name" --format '{{.State.ExitCode}}')"
[ "$code" = 0 ] || fail "exit code after SIGTERM was $code"
[ "$took" -lt 30 ] || fail "stop took ${took}s"
pass "SIGTERM stop in ${took}s with exit 0"

"$engine" start "$name" >/dev/null
wait_healthy || fail "server did not become healthy after a restart"
head_after="$("$engine" exec "$name" git -C /home/ax/project rev-parse HEAD)"
[ "$head_before" = "$head_after" ] || fail "the checkout on the volume was not kept"
"$engine" exec "$name" test -f /home/ax/project/.ax/ax.db || fail "the index is not on the volume"
pass "restart: healthy again, checkout and index kept on the volume"
echo "all checks passed"
