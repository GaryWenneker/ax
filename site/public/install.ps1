# The full ax is no longer distributed. This address installs the headless ax
# instead, so the old install command moves a computer to it:
#
#   irm https://getax.wenneker.io/install.ps1 | iex
#
# It runs install-slim.ps1. On a computer that still runs the full ax, that
# installer stops it, removes its program folders and PATH entries, and points
# agent hooks and MCP configurations at the headless ax. Projects, memories and
# settings stay.
#
# ax-admin, the visual interface, has its own installer:
#   irm https://getax.wenneker.io/install-admin.ps1 | iex
# Linux, WSL2 and macOS use install-slim.sh and install-admin.sh.

$axInstallSlimUrl = if ($env:AX_INSTALL_SLIM_URL) { $env:AX_INSTALL_SLIM_URL } else { 'https://getax.wenneker.io/install-slim.ps1' }
Write-Host 'ax: the full ax is no longer distributed; installing the headless ax (CLI and MCP server)'
# No exit anywhere: under `irm | iex` that would close the caller's PowerShell window.
$axInstallSlim = Invoke-RestMethod -Uri $axInstallSlimUrl -Headers @{ 'User-Agent' = 'ax-install' } -UseBasicParsing
& ([ScriptBlock]::Create($axInstallSlim))
Write-Host 'ax: the visual interface is ax-admin: irm https://getax.wenneker.io/install-admin.ps1 | iex'
