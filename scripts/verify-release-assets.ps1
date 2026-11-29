# Verify that every release archive exists before the GitHub upload: six of headless ax
# (ax-slim-*) and six of ax-admin. The full ax is no longer released.
param(
    [string]$DistDir = (Join-Path (Split-Path -Parent $PSScriptRoot) 'dist')
)

$Required = @(
    'ax-slim-linux-x64.tar.gz',
    'ax-slim-linux-arm64.tar.gz',
    'ax-slim-darwin-x64.tar.gz',
    'ax-slim-darwin-arm64.tar.gz',
    'ax-slim-win32-x64.zip',
    'ax-slim-win32-arm64.zip',
    'ax-admin-linux-x64.tar.gz',
    'ax-admin-linux-arm64.tar.gz',
    'ax-admin-darwin-x64.tar.gz',
    'ax-admin-darwin-arm64.tar.gz',
    'ax-admin-win32-x64.zip',
    'ax-admin-win32-arm64.zip'
)
# Archives of the full ax must not be published.
$Retired = @(
    'ax-linux-x64.tar.gz',
    'ax-linux-arm64.tar.gz',
    'ax-darwin-x64.tar.gz',
    'ax-darwin-arm64.tar.gz',
    'ax-win32-x64.zip',
    'ax-win32-arm64.zip'
)

$missing = @($Required | Where-Object { -not (Test-Path (Join-Path $DistDir $_)) })
$present = @($Retired | Where-Object { Test-Path (Join-Path $DistDir $_) })

if ($missing.Count -gt 0) {
    $list = ($missing | ForEach-Object { "  - $_" }) -join "`n"
    Write-Error @"
Incomplete release — missing $($missing.Count)/$($Required.Count) required asset(s) in ${DistDir}:
$list
Required: headless ax and ax-admin for Windows, macOS and Linux, on x64 and arm64.
"@
    exit 1
}
if ($present.Count -gt 0) {
    $list = ($present | ForEach-Object { "  - $_" }) -join "`n"
    Write-Error "$DistDir holds archives of the full ax, which is no longer released:`n$list"
    exit 1
}

Write-Host "OK: all $($Required.Count) release assets present in $DistDir" -ForegroundColor Green
