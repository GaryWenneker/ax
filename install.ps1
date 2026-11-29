# The full ax is no longer distributed, and this script installs nothing.
# Ax is two programs, each with its own installer:
#
#   ax (headless: CLI and MCP server):
#     irm https://getax.wenneker.io/install-slim.ps1 | iex
#   ax-admin (the visual interface):
#     irm https://getax.wenneker.io/install-admin.ps1 | iex
#
# Linux, WSL2 and macOS use install-slim.sh and install-admin.sh.

$notice = @'
ax: the full ax, with the built-in Command Center, is no longer distributed.
ax: nothing was installed or changed.

Ax is two programs now, each with its own installer:

  ax, headless (CLI and MCP server):
    irm https://getax.wenneker.io/install-slim.ps1 | iex

  ax-admin, the visual interface:
    irm https://getax.wenneker.io/install-admin.ps1 | iex

Guide: https://getax.wenneker.io/getting-started/installation/
'@
Write-Host $notice -ForegroundColor Yellow
# No exit: under `irm | iex` that would close the caller's PowerShell window.
throw 'ax: the full ax is no longer distributed; see the installers above.'
