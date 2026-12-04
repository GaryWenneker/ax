$ErrorActionPreference = 'Stop'

# Stop the program this package installed before an upgrade or uninstall
# replaces or removes it. Other copies elsewhere on the machine stay running.

$toolsDir = Split-Path -Parent $MyInvocation.MyCommand.Definition
$exe = Join-Path $toolsDir '__AX_EXE__.exe'

Get-Process -Name '__AX_EXE__' -ErrorAction SilentlyContinue |
  Where-Object { $_.Path -and ($_.Path -ieq $exe) } |
  ForEach-Object {
    Write-Host "Stopping $($_.ProcessName) (pid $($_.Id))"
    Stop-Process -Id $_.Id -Force -ErrorAction SilentlyContinue
  }
