# ax-admin installer for Windows (x64 and arm64).
# ax-admin is the standalone admin application for a remote Ax. It is a separate
# program: this script never installs, replaces or removes ax itself.
#
#   irm https://getax.wenneker.io/install-admin.ps1 | iex
#
# With options, download the script first:
#   .\install-admin.ps1 -Version v10.1.2
#   .\install-admin.ps1 -Uninstall
#
# Environment: AX_VERSION, AX_ADMIN_INSTALL_DIR (default %LOCALAPPDATA%\ax-admin),
# AX_VERIFY (auto, require or off), AX_GITHUB_REPO, AX_ADMIN_DOWNLOAD_BASE, AX_GITHUB_API.
#
# Every download is checked against the release's SHA256SUMS. AX_VERIFY=auto (the
# default) also checks the Sigstore signature of SHA256SUMS when cosign is on PATH, or
# the archive's GitHub attestation when gh is signed in; require refuses a release it
# cannot check that way, off skips the signature check.
#
# Installs %LOCALAPPDATA%\ax-admin\bin\ax-admin.exe and adds that folder to the
# user PATH. Saved connections (%USERPROFILE%\.ax-admin) and keys (Windows
# Credential Manager) are left in place on uninstall. Run again to upgrade.
param(
  [string]$Version = $env:AX_VERSION,
  [switch]$Uninstall
)

$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'

$repo = if ($env:AX_GITHUB_REPO) { $env:AX_GITHUB_REPO } else { 'GaryWenneker/ax' }
$downloadBase = if ($env:AX_ADMIN_DOWNLOAD_BASE) { $env:AX_ADMIN_DOWNLOAD_BASE } else { "https://github.com/$repo/releases/download" }
$apiBase = if ($env:AX_GITHUB_API) { $env:AX_GITHUB_API } else { 'https://api.github.com' }
$installDir = if ($env:AX_ADMIN_INSTALL_DIR) { $env:AX_ADMIN_INSTALL_DIR } else { Join-Path $env:LOCALAPPDATA 'ax-admin' }
$binDir = Join-Path $installDir 'bin'
$exe = Join-Path $binDir 'ax-admin.exe'

function Say([string]$message) { Write-Host "ax-admin: $message" }

# Runs a native program and returns its exit code and output. Local 'Continue': Windows
# PowerShell 5.1 turns a native program's stderr into errors, which 'Stop' would throw.
function Invoke-Native([string]$file, [string[]]$arguments) {
  $ErrorActionPreference = 'Continue'
  $out = & $file @arguments 2>&1 | Out-String
  return @{ Code = $LASTEXITCODE; Out = $out.Trim() }
}

# The user PATH is read and written unexpanded, so entries such as
# %USERPROFILE%\bin stay as they are.
function Get-UserPathEntries {
  $key = [Microsoft.Win32.Registry]::CurrentUser.OpenSubKey('Environment')
  if (-not $key) { return @() }
  try {
    $path = $key.GetValue('Path', '', [Microsoft.Win32.RegistryValueOptions]::DoNotExpandEnvironmentNames)
  } finally {
    $key.Dispose()
  }
  if (-not $path) { return @() }
  return @(([string]$path).Split(';') | Where-Object { $_ })
}

function Set-UserPathEntries([string[]]$entries) {
  $key = [Microsoft.Win32.Registry]::CurrentUser.CreateSubKey('Environment')
  try {
    $key.SetValue('Path', ($entries -join ';'), [Microsoft.Win32.RegistryValueKind]::ExpandString)
  } finally {
    $key.Dispose()
  }
  # A direct registry write is not announced. Tell running programs (Explorer
  # among them) that the environment changed, so a new terminal sees the PATH.
  # The PATH is already changed at this point; a system that does not allow
  # this call (constrained language mode) only misses the announcement.
  try {
    if (-not ('AxAdmin.Environment' -as [type])) {
      Add-Type -Namespace AxAdmin -Name Environment -MemberDefinition @'
[DllImport("user32.dll", SetLastError = true, CharSet = CharSet.Auto)]
public static extern IntPtr SendMessageTimeout(IntPtr hWnd, uint Msg, UIntPtr wParam, string lParam, uint fuFlags, uint uTimeout, out UIntPtr lpdwResult);
'@
    }
    $result = [UIntPtr]::Zero
    # HWND_BROADCAST, WM_SETTINGCHANGE, SMTO_ABORTIFHUNG, 5 seconds
    [void][AxAdmin.Environment]::SendMessageTimeout([IntPtr]0xffff, 0x1A, [UIntPtr]::Zero, 'Environment', 2, 5000, [ref]$result)
  } catch {
    Say 'the PATH change could not be announced; sign out and in again if a new terminal does not see it'
  }
}

$onWindows = $env:OS -eq 'Windows_NT'


if ($Uninstall) {
  if (Test-Path -LiteralPath $exe) {
    Remove-Item -LiteralPath $exe -Force
    Say "removed $exe"
  } else {
    Say "nothing to remove at $exe"
  }
  if ($onWindows) {
    $entries = @(Get-UserPathEntries)
    $kept = @($entries | Where-Object { $_.TrimEnd('\') -ne $binDir.TrimEnd('\') })
    if ($kept.Count -ne $entries.Count) {
      Set-UserPathEntries $kept
      Say "removed $binDir from the user PATH (open a new terminal to see it)"
    }
  }
  Say 'saved connections and keys in Windows Credential Manager were left in place'
  return
}

$arch = if ($env:PROCESSOR_ARCHITECTURE -eq 'ARM64') { 'arm64' } else { 'x64' }
$name = "ax-admin-win32-$arch"
$asset = "$name.zip"
$headers = @{ 'User-Agent' = 'ax-install-admin' }

function Get-ReleaseTagsWithAsset($releases) {
  foreach ($release in @($releases)) {
    if ($release.draft -or $release.prerelease) { continue }
    if (@($release.assets | Where-Object { $_.name -eq $asset }).Count -gt 0) { $release.tag_name }
  }
}

# Without the GitHub API (a proxy blocks it, or a shared company connection used up its
# limit per address): the version the website points at, then GitHub's latest-release page.
$latestUrl = if ($env:AX_LATEST_URL) { $env:AX_LATEST_URL } else { 'https://getax.wenneker.io/releases/latest.txt' }
function Resolve-TagWithoutApi {
  try {
    $text = (Invoke-WebRequest -Uri $latestUrl -Headers $headers -UseBasicParsing).Content
    if ($text -is [byte[]]) { $text = [Text.Encoding]::UTF8.GetString($text) }
    $tag = "$text".Trim()
    if ($tag -match '^v\d+\.\d+\.\d+$') { return $tag }
  } catch { }
  try {
    $page = ($downloadBase -replace '/download$', '') + '/latest'
    $response = Invoke-WebRequest -Uri $page -Headers $headers -UseBasicParsing
    $final = if ($response.BaseResponse.ResponseUri) { $response.BaseResponse.ResponseUri.AbsoluteUri } else { $response.BaseResponse.RequestMessage.RequestUri.AbsoluteUri }
    if ($final -match '/releases/tag/(v\d+\.\d+\.\d+)$') { return $Matches[1] }
  } catch { }
  return $null
}

function Resolve-Tag {
  if ($Version) {
    if ($Version -notmatch '^v') { $script:Version = "v$Version" }
    return $Version
  }
  try {
    $latest = Invoke-RestMethod -Uri "$apiBase/repos/$repo/releases/latest" -Headers $headers
    $tag = Get-ReleaseTagsWithAsset $latest | Select-Object -First 1
    if ($tag) { return $tag }
    $releases = Invoke-RestMethod -Uri "$apiBase/repos/$repo/releases?per_page=30" -Headers $headers
    $tag = Get-ReleaseTagsWithAsset $releases |
      Sort-Object { [version](($_ -replace '^v', '') -replace '[^0-9.].*$', '') } -Descending |
      Select-Object -First 1
    if ($tag) { return $tag }
  } catch {
    $apiError = $_.Exception.Message
    $tag = Resolve-TagWithoutApi
    if ($tag) {
      Say "the GitHub API is not reachable ($apiError); installing $tag, the newest release the website names"
      return $tag
    }
    throw "Cannot find the newest release: the GitHub API refused ($apiError) and $latestUrl could not be read. Set AX_VERSION to a release, for example `$env:AX_VERSION = 'v2026.1.0', and run the installer again."
  }
  throw "No published release of $repo contains $asset yet."
}

$tag = Resolve-Tag
Say "installing ax-admin $tag (win32-$arch) to $exe"

$stagingDir = $null
$temp = Join-Path ([IO.Path]::GetTempPath()) ("ax-admin-" + [Guid]::NewGuid().ToString('N'))
New-Item -ItemType Directory -Path $temp -Force | Out-Null
try {
  $zip = Join-Path $temp $asset
  $sums = Join-Path $temp 'SHA256SUMS'
  Invoke-WebRequest -Uri "$downloadBase/$tag/$asset" -OutFile $zip -Headers $headers -UseBasicParsing
  Invoke-WebRequest -Uri "$downloadBase/$tag/SHA256SUMS" -OutFile $sums -Headers $headers -UseBasicParsing

  $expected = $null
  foreach ($line in [IO.File]::ReadAllLines($sums)) {
    $parts = $line -split '\s+', 2
    if ($parts.Count -eq 2 -and $parts[1].TrimStart('*') -eq $asset) { $expected = $parts[0].ToLowerInvariant(); break }
  }
  if (-not $expected) { throw "SHA256SUMS of $tag has no entry for $asset" }
  $actual = (Get-FileHash -LiteralPath $zip -Algorithm SHA256).Hash.ToLowerInvariant()
  if ($actual -ne $expected) { throw "checksum mismatch for $asset (expected $expected, got $actual)" }

  # Signature check, set with AX_VERIFY: auto (default), require or off. Releases sign
  # SHA256SUMS with Sigstore (SHA256SUMS.sigstore.json); with the checksum check above, a
  # valid signature on SHA256SUMS covers the archive. Without cosign, a signed-in gh
  # checks the archive's GitHub attestation instead. Releases from before signing have no
  # SHA256SUMS.sigstore.json; auto installs those on the checksum alone, require refuses.
  $verify = if ($env:AX_VERIFY) { $env:AX_VERIFY.ToLowerInvariant() } else { 'auto' }
  if ($verify -notin @('auto', 'require', 'off')) { throw "AX_VERIFY must be auto, require or off (got $verify)" }
  if ($verify -ne 'off') {
    $bundle = Join-Path $temp 'SHA256SUMS.sigstore.json'
    $signed = $true
    try {
      Invoke-WebRequest -Uri "$downloadBase/$tag/SHA256SUMS.sigstore.json" -OutFile $bundle -Headers $headers -UseBasicParsing
    } catch { $signed = $false }
    $cosign = Get-Command cosign -ErrorAction SilentlyContinue
    $gh = Get-Command gh -ErrorAction SilentlyContinue
    if ($gh -and ((Invoke-Native $gh.Source @('auth', 'status')).Code -ne 0 -or
                  (Invoke-Native $gh.Source @('attestation', 'verify', '--help')).Code -ne 0)) { $gh = $null }
    if (-not $signed) {
      if ($verify -eq 'require') { throw "$tag has no signature (SHA256SUMS.sigstore.json); AX_VERIFY=require refuses it" }
      Say "$tag has no signature to check; the checksum was checked"
    } elseif ($cosign) {
      $r = Invoke-Native $cosign.Source @('verify-blob', $sums, '--bundle', $bundle,
        '--certificate-identity-regexp', "^https://github.com/$repo/.github/workflows/release.yml@",
        '--certificate-oidc-issuer', 'https://token.actions.githubusercontent.com')
      if ($r.Code -ne 0) { throw "the Sigstore signature of SHA256SUMS in $tag does not verify; nothing was installed ($($r.Out))" }
      Say "Sigstore signature of $tag checked with cosign"
    } elseif ($gh) {
      $r = Invoke-Native $gh.Source @('attestation', 'verify', $zip, '--repo', $repo)
      if ($r.Code -ne 0) { throw "the GitHub attestation of $asset does not verify; nothing was installed ($($r.Out))" }
      Say "GitHub attestation of $asset checked with gh"
    } elseif ($verify -eq 'require') {
      throw 'AX_VERIFY=require needs cosign, or gh signed in, on PATH'
    } else {
      Say 'install cosign (or sign in to gh) to have the signature checked; the checksum was checked'
    }
  }

  Expand-Archive -LiteralPath $zip -DestinationPath $temp -Force
  $source = Join-Path (Join-Path $temp $name) 'ax-admin.exe'
  if (-not (Test-Path -LiteralPath $source)) { throw "archive $asset does not contain $name\ax-admin.exe" }

  # The new program is tried in the install folder, not in %TEMP%: device policy
  # (AppLocker, App Control, attack surface reduction, antivirus) often blocks
  # programs in the temp folder while it allows them under %LOCALAPPDATA%.
  New-Item -ItemType Directory -Path $binDir -Force | Out-Null
  $stagingDir = Join-Path $installDir ('staging-' + [Guid]::NewGuid().ToString('N'))
  New-Item -ItemType Directory -Path $stagingDir -Force | Out-Null
  $staged = Join-Path $stagingDir 'ax-admin.exe'
  Copy-Item -LiteralPath $source -Destination $staged -Force

  # The working program is replaced only by one that runs on this computer.
  $installed = $null
  try {
    $installed = & $staged version
  } catch {
    throw "Windows did not allow ax-admin to run from $stagingDir ($($_.Exception.Message)). A device policy (AppLocker, App Control, attack surface reduction or antivirus) probably blocks programs there; ask your IT department to allow ax-admin, or set AX_ADMIN_INSTALL_DIR to a folder where programs may run. $exe was left as it was."
  }
  if ($LASTEXITCODE -ne 0) { throw "the downloaded ax-admin does not run on this computer; $exe was left as it was" }

  try {
    Move-Item -LiteralPath $staged -Destination $exe -Force
  } catch {
    # ax-admin.exe is running (the update from AX Admin itself). A running program
    # can be renamed but not overwritten: move it aside and put the new one in.
    $aside = "$exe.old-" + [Guid]::NewGuid().ToString('N')
    try {
      Move-Item -LiteralPath $exe -Destination $aside -Force
      Move-Item -LiteralPath $staged -Destination $exe -Force
    } catch {
      throw "cannot replace $exe; close ax-admin and run this again. ($($_.Exception.Message))"
    }
    Say 'ax-admin was running: it keeps the old version until it restarts'
  }
} finally {
  Remove-Item -LiteralPath $temp -Recurse -Force -ErrorAction SilentlyContinue
  if ($stagingDir) { Remove-Item -LiteralPath $stagingDir -Recurse -Force -ErrorAction SilentlyContinue }
}
Say "installed $installed"

if (-not $onWindows) {
  Say "run it as: $exe"
  return
}
# @(): PowerShell unrolls a returned array, so a user PATH with one entry came back
# as a string and `string + string` glued the new folder onto it without a ';'.
$entries = @(Get-UserPathEntries)
if (-not ($entries | Where-Object { $_.TrimEnd('\') -eq $binDir.TrimEnd('\') })) {
  try {
    Set-UserPathEntries ($entries + $binDir)
    Say "added $binDir to the user PATH (new terminals see it)"
  } catch {
    Say "the user PATH could not be changed ($($_.Exception.Message)); run ax-admin by its full path: $exe"
  }
}
if (-not (@($env:Path -split ';') | Where-Object { $_.TrimEnd('\') -eq $binDir.TrimEnd('\') })) {
  $env:Path = $binDir + ';' + $env:Path
}
Say 'start it with: ax-admin'
