#!/bin/sh
#
# The full ax is no longer distributed. This address installs the headless ax instead,
# so the old install command moves a machine to it:
#
#   curl -fsSL https://getax.wenneker.io/install.sh | sh
#
# It runs install-slim.sh with the same options. On a machine that still runs the full
# ax, that installer replaces it, removes its install tree (~/.ax/current, ~/.ax/versions)
# and points agent hooks and MCP configurations at the headless ax. Projects, memories and
# settings stay.
#
# ax-admin, the visual interface, has its own installer:
#   curl -fsSL https://getax.wenneker.io/install-admin.sh | sh
# Windows uses install-slim.ps1 and install-admin.ps1.
set -eu

URL="${AX_INSTALL_SLIM_URL:-https://getax.wenneker.io/install-slim.sh}"
say() { printf 'ax: %s\n' "$*" >&2; }

say "the full ax is no longer distributed; installing the headless ax (CLI and MCP server)"
TMP="$(mktemp -d 2>/dev/null || mktemp -d -t ax-install)"
trap 'rm -rf "$TMP"' EXIT INT TERM
if command -v curl >/dev/null 2>&1; then
  curl -fsSL --retry 3 -H "User-Agent: ax-install" -o "$TMP/install-slim.sh" "$URL"
elif command -v wget >/dev/null 2>&1; then
  wget -qO "$TMP/install-slim.sh" --header="User-Agent: ax-install" "$URL"
else
  say "curl or wget is required"; exit 1
fi || { say "download failed: $URL"; exit 1; }
sh "$TMP/install-slim.sh" "$@"
say "the visual interface is ax-admin: curl -fsSL https://getax.wenneker.io/install-admin.sh | sh"
