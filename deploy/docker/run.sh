#!/bin/sh
# Start the ax remote MCP server with docker run or podman run, with a volume for the
# checkout and the index. Put ax.env next to this script (see ax.env.example), then:
#
#   sh run.sh                 # Docker
#   AX_ENGINE=podman sh run.sh
#
# The server listens on 127.0.0.1:8080 (AX_BIND to change it). Put an HTTPS proxy in front
# for remote agents, or use compose.yaml, which brings Caddy.
set -eu

engine="${AX_ENGINE:-docker}"
image="ghcr.io/garywenneker/ax-slim:2026.13.11-server"
name="${AX_CONTAINER_NAME:-ax-mcp}"
bind="${AX_BIND:-127.0.0.1:8080}"
dir="$(cd "$(dirname "$0")" && pwd)"
env_file="${AX_ENV_FILE:-$dir/ax.env}"

[ -f "$env_file" ] || { echo "run.sh: $env_file not found; copy ax.env.example to ax.env and fill it in" >&2; exit 1; }
command -v "$engine" >/dev/null 2>&1 || { echo "run.sh: $engine is not installed" >&2; exit 1; }

"$engine" volume create "$name-data" >/dev/null
exec "$engine" run -d --name "$name" \
  --restart unless-stopped \
  --cap-drop ALL --security-opt no-new-privileges \
  --env-file "$env_file" -e AX_WORKDIR=/home/ax/project \
  -v "$name-data:/home/ax" \
  -p "$bind:8080" \
  "$image"
