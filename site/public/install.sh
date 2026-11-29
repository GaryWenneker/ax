#!/bin/sh
#
# The full ax is no longer distributed, and this script installs nothing.
# Ax is two programs, each with its own installer:
#
#   ax (headless: CLI and MCP server), on Linux, WSL2 and macOS:
#     curl -fsSL https://getax.wenneker.io/install-slim.sh | sh
#   ax-admin (the visual interface), on Linux and macOS:
#     curl -fsSL https://getax.wenneker.io/install-admin.sh | sh
#
# Windows uses install-slim.ps1 and install-admin.ps1.
set -eu

cat >&2 <<'NOTICE'
ax: the full ax, with the built-in Command Center, is no longer distributed.
ax: nothing was installed or changed.

Ax is two programs now, each with its own installer:

  ax, headless (CLI and MCP server):
    curl -fsSL https://getax.wenneker.io/install-slim.sh | sh

  ax-admin, the visual interface:
    curl -fsSL https://getax.wenneker.io/install-admin.sh | sh

Guide: https://getax.wenneker.io/getting-started/installation/
NOTICE
exit 1
