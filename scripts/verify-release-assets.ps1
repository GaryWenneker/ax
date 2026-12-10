# Verify that every release archive exists before the GitHub upload: six of headless ax
# (ax-slim-*), six of ax-admin, and six migration bundles (ax-<bundle>) under the names
# the full ax upgrades from. A migration bundle must hold only ax-<bundle>/ax[.exe]:
# the full ax is no longer released. The release workflow runs verify-release-assets.sh,
# which also checks that binary against the matching ax-slim archive.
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
    'ax-admin-win32-arm64.zip',
    'ax-admin-ui.tar.gz'
)
# Migration bundles: the names the full ax's `ax upgrade` downloads.
$Migration = @(
    'ax-linux-x64.tar.gz',
    'ax-linux-arm64.tar.gz',
    'ax-darwin-x64.tar.gz',
    'ax-darwin-arm64.tar.gz',
    'ax-win32-x64.zip',
    'ax-win32-arm64.zip'
)

$all = @($Required + $Migration)
$missing = @($all | Where-Object { -not (Test-Path (Join-Path $DistDir $_)) })

if ($missing.Count -gt 0) {
    $list = ($missing | ForEach-Object { "  - $_" }) -join "`n"
    Write-Error @"
Incomplete release — missing $($missing.Count)/$($all.Count) required asset(s) in ${DistDir}:
$list
Required: headless ax, ax-admin and the migration bundles for Windows, macOS and Linux, on x64 and arm64.
Create the migration bundles with: bash scripts/package-migration-bundles.sh
"@
    exit 1
}
# tar.exe (Windows 10 and later) lists both .tar.gz and .zip archives.
$bad = @()
foreach ($name in $Migration) {
    $bundle = $name -replace '^ax-', '' -replace '\.tar\.gz$', '' -replace '\.zip$', ''
    $exe = if ($bundle -like 'win32-*') { 'ax.exe' } else { 'ax' }
    $entries = @(& tar -tf (Join-Path $DistDir $name) | Where-Object { $_ -and -not $_.EndsWith('/') })
    if ($LASTEXITCODE -ne 0 -or $entries.Count -ne 1 -or $entries[0] -ne "ax-$bundle/$exe") {
        $bad += "  - ${name}: holds more than ax-$bundle/$exe (a full ax?)"
    }
}
if ($bad.Count -gt 0) {
    Write-Error "Migration bundles must hold only the headless ax:`n$($bad -join "`n")"
    exit 1
}

Write-Host "OK: all $($all.Count) release assets present in $DistDir" -ForegroundColor Green
