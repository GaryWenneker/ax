# Headless ax installer for Windows (x64 and arm64).
# Headless ax is the CLI and the MCP server, without a built-in interface.
# In WSL2, on Linux and on macOS use install-slim.sh instead.
#
#   irm https://getax.wenneker.io/install-slim.ps1 | iex
#
# With options, download the script first:
#   .\install-slim.ps1 -Version v10.1.2
#   .\install-slim.ps1 -Uninstall
#   .\install-slim.ps1 -Rollback
#
# Back to the ax that was installed before the last upgrade (no download):
#   $env:AX_ROLLBACK = '1'; irm https://getax.wenneker.io/install-slim.ps1 | iex
#
# Environment: AX_VERSION, AX_SLIM_INSTALL_DIR (default %LOCALAPPDATA%\ax-slim),
# AX_INSTALL_DIR (the full ax's folder, default %LOCALAPPDATA%\ax),
# AX_SKIP_PROJECT_INIT=1 (skip `ax init --all` after replacing a full ax),
# AX_ROLLBACK=1 (the same as -Rollback, for `irm ... | iex`, which takes no options),
# AX_VERIFY (auto, require or off), AX_GITHUB_REPO, AX_SLIM_DOWNLOAD_BASE, AX_GITHUB_API.
#
# Every download is checked against the release's SHA256SUMS. AX_VERIFY=auto (the
# default) also checks the Sigstore signature of SHA256SUMS when cosign is on PATH, or
# the archive's GitHub attestation when gh is signed in; require refuses a release it
# cannot check that way, off skips the signature check.
#
# Installs %LOCALAPPDATA%\ax-slim\bin\ax.exe and adds that folder to the user
# PATH (HKCU, no administrator rights; other entries and %VARIABLES% are kept as
# written) and to this session's PATH, then checks that `Get-Command ax` finds it.
# When a device policy blocks the PATH change, the script says so and prints the
# absolute path and the command to add it by hand. No self-update: run this script
# again to upgrade.
#
# An upgrade keeps the program it replaces as bin\ax.exe.previous (one copy). A device
# policy can refuse a new program some seconds after its first start, when its verdict
# arrives, so the installer's own trial start does not prove that it stays allowed.
# -Rollback (or AX_ROLLBACK=1) swaps the two programs, so a rollback can be undone the
# same way.
#
# A computer that still runs the full ax is moved to the headless ax: the full ax's
# programs stop, its program folders (%LOCALAPPDATA%\ax\current, versions and upgrade
# leftovers) and PATH entries are removed, a full ax in %USERPROFILE%\.cargo\bin is
# replaced, and `ax init --all` points agent hooks and MCP configurations at the
# headless ax. Projects, memories and settings stay; the headless ax upgrades their
# database schema when it opens them.
param(
  [string]$Version = $env:AX_VERSION,
  [switch]$Uninstall,
  [switch]$Rollback
)

$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'

$repo = if ($env:AX_GITHUB_REPO) { $env:AX_GITHUB_REPO } else { 'GaryWenneker/ax' }
$downloadBase = if ($env:AX_SLIM_DOWNLOAD_BASE) { $env:AX_SLIM_DOWNLOAD_BASE } else { "https://github.com/$repo/releases/download" }
$apiBase = if ($env:AX_GITHUB_API) { $env:AX_GITHUB_API } else { 'https://api.github.com' }
$installDir = if ($env:AX_SLIM_INSTALL_DIR) { $env:AX_SLIM_INSTALL_DIR } else { Join-Path $env:LOCALAPPDATA 'ax-slim' }
$binDir = Join-Path $installDir 'bin'
$exe = Join-Path $binDir 'ax.exe'
# The program an upgrade replaced. Not named ax.exe.old-*: those are removed.
$previous = "$exe.previous"
$rollbackCommand = "`$env:AX_ROLLBACK = '1'; irm https://getax.wenneker.io/install-slim.ps1 | iex"
$legacyRoot = if ($env:AX_INSTALL_DIR) { $env:AX_INSTALL_DIR } else { Join-Path $env:LOCALAPPDATA 'ax' }

function Say([string]$message) { Write-Host "ax: $message" }

# Runs a native program and returns its exit code and output. Local 'Continue': Windows
# PowerShell 5.1 turns a native program's stderr into errors, which 'Stop' would throw.
function Invoke-Native([string]$file, [string[]]$arguments) {
  $ErrorActionPreference = 'Continue'
  $out = & $file @arguments 2>&1 | Out-String
  return @{ Code = $LASTEXITCODE; Out = $out.Trim() }
}

# The user PATH is read and written unexpanded, so entries such as
# %USERPROFILE%\bin stay as they are. Callers wrap the result in @(): PowerShell
# unrolls a returned array, so a PATH with one entry would come back as a string,
# and `string + string` joins two folders without a ';' (the folder ax was added
# to became one broken entry; a new user's PATH has exactly one entry).
# The .NET registry API is tried first; reg.exe is the fallback for a session in
# constrained language mode, where device policy blocks .NET calls.
function Get-UserPathEntries {
  $path = $null
  try {
    $key = [Microsoft.Win32.Registry]::CurrentUser.OpenSubKey('Environment')
    if ($key) {
      try {
        $path = $key.GetValue('Path', '', [Microsoft.Win32.RegistryValueOptions]::DoNotExpandEnvironmentNames)
      } finally {
        $key.Dispose()
      }
    }
  } catch {
    $first = $_.Exception.Message
    # The whole key, so a user without a Path value is not an error.
    $r = Invoke-Native 'reg.exe' @('query', 'HKCU\Environment')
    if ($r.Code -ne 0) { throw "cannot read the user PATH ($first; reg.exe: $($r.Out))" }
    foreach ($line in ($r.Out -split "`r?`n")) {
      if ($line -match '^\s+Path\s+REG_(EXPAND_)?SZ\s+(.*)$') { $path = $Matches[2]; break }
    }
  }
  if (-not $path) { return @() }
  return @(([string]$path).Split(';') | Where-Object { $_ })
}

# Compares PATH entries the way Windows resolves them: variables expanded, no
# trailing '\', case-insensitive.
function Get-PathKey([string]$entry) {
  $value = $entry.Trim().Trim('"')
  try { $value = [Environment]::ExpandEnvironmentVariables($value) } catch { }
  return $value.TrimEnd('\').ToLowerInvariant()
}

function Test-PathHasEntry([string[]]$entries, [string]$dir) {
  $want = Get-PathKey $dir
  return [bool](@($entries | Where-Object { $_ -and (Get-PathKey $_) -eq $want }).Count)
}

function Set-UserPathEntries([string[]]$entries) {
  $value = (@($entries | Where-Object { $_ }) -join ';')
  try {
    $key = [Microsoft.Win32.Registry]::CurrentUser.CreateSubKey('Environment')
    try {
      $key.SetValue('Path', $value, [Microsoft.Win32.RegistryValueKind]::ExpandString)
    } finally {
      $key.Dispose()
    }
  } catch {
    $first = $_.Exception.Message
    $r = Invoke-Native 'reg.exe' @('add', 'HKCU\Environment', '/v', 'Path', '/t', 'REG_EXPAND_SZ', '/d', $value, '/f')
    if ($r.Code -ne 0) { throw "the user PATH could not be written ($first; reg.exe: $($r.Out))" }
  }
  if ($value.Length -gt 2047) {
    Say "note: the user PATH is $($value.Length) characters; some programs read only the first 2047. Remove entries you no longer need if 'ax' is not found."
  }
  # A direct registry write is not announced. Tell running programs (Explorer
  # among them) that the environment changed, so a new terminal sees the PATH.
  # The PATH is already changed at this point; a system that does not allow
  # this call (constrained language mode) only misses the announcement.
  try {
    if (-not ('AxSlim.Environment' -as [type])) {
      Add-Type -Namespace AxSlim -Name Environment -MemberDefinition @'
[DllImport("user32.dll", SetLastError = true, CharSet = CharSet.Auto)]
public static extern IntPtr SendMessageTimeout(IntPtr hWnd, uint Msg, UIntPtr wParam, string lParam, uint fuFlags, uint uTimeout, out UIntPtr lpdwResult);
'@
    }
    $result = [UIntPtr]::Zero
    # HWND_BROADCAST, WM_SETTINGCHANGE, SMTO_ABORTIFHUNG, 5 seconds
    [void][AxSlim.Environment]::SendMessageTimeout([IntPtr]0xffff, 0x1A, [UIntPtr]::Zero, 'Environment', 2, 5000, [ref]$result)
  } catch {
    Say 'the PATH change could not be announced; sign out and in again if a new terminal does not see it'
  }
}

# This session's PATH, so `ax` works here without a new terminal.
function Add-SessionPath([string]$dir) {
  if (-not (Test-PathHasEntry @($env:Path -split ';') $dir)) {
    $env:Path = $dir + ';' + $env:Path
  }
}

# Windows keeps a running program's file locked. An earlier run renames such a
# file aside; it can be removed once that program has stopped.
function Remove-StaleBinaries {
  if (-not (Test-Path -LiteralPath $binDir)) { return }
  Get-ChildItem -LiteralPath $binDir -Filter 'ax.exe.old-*' -ErrorAction SilentlyContinue |
    ForEach-Object { Remove-Item -LiteralPath $_.FullName -Force -ErrorAction SilentlyContinue }
}

# First line of `ax version`, or nothing when the program does not start.
function Get-AxVersion([string]$path) {
  $out = $null
  try { $out = & $path version 2>$null } catch { $global:LASTEXITCODE = 1; return $null }
  if ($LASTEXITCODE -ne 0) { return $null }
  return "$($out | Select-Object -First 1)" -replace '\x1b\[[0-9;]*m', ''
}

$onWindows = $env:OS -eq 'Windows_NT'

if ($Rollback -or $env:AX_ROLLBACK -eq '1') {
  # Once: `$env:AX_ROLLBACK = '1'` stays set in the terminal that ran `irm ... | iex`,
  # and the next install there must not roll back again.
  Remove-Item Env:AX_ROLLBACK -ErrorAction SilentlyContinue
  if (-not (Test-Path -LiteralPath $previous)) {
    throw "there is no previous ax to go back to ($previous does not exist). The installer keeps one when it upgrades an installed ax; nothing was changed. To install a specific release instead: `$env:AX_VERSION = 'v2026.5.0' and run the installer again."
  }
  Remove-StaleBinaries
  # A program can be renamed while it runs or while Windows refuses to start it.
  $aside = $null
  if (Test-Path -LiteralPath $exe) {
    $aside = "$exe.old-" + [Guid]::NewGuid().ToString('N')
    try {
      Move-Item -LiteralPath $exe -Destination $aside -Force
    } catch {
      throw "cannot move $exe aside; nothing was changed. ($($_.Exception.Message))"
    }
  }
  try {
    Move-Item -LiteralPath $previous -Destination $exe -Force
  } catch {
    if ($aside) { Move-Item -LiteralPath $aside -Destination $exe -Force -ErrorAction SilentlyContinue }
    throw "cannot put $previous back; nothing was changed. ($($_.Exception.Message))"
  }
  $undo = $false
  if ($aside) {
    try {
      Move-Item -LiteralPath $aside -Destination $previous -Force
      $undo = $true
    } catch {
      Say "note: the ax that was installed could not be kept as $previous ($($_.Exception.Message))"
    }
  }
  $now = Get-AxVersion $exe
  if ($now) {
    Say "put the previous ax back: $now"
  } else {
    Say "put the previous ax back at $exe, but it does not start here either"
  }
  if ($undo) {
    Say "the ax that was installed is kept as $previous; the same command swaps them again"
  }
  Say 'programs that were already running (an agent, an MCP server) keep their version until they restart'
  return
}

if ($Uninstall) {
  Remove-StaleBinaries
  if (Test-Path -LiteralPath $exe) {
    try {
      Remove-Item -LiteralPath $exe -Force
    } catch {
      throw "cannot remove $exe; stop the programs that run it (an agent's MCP server, ax watch) and run this again. ($($_.Exception.Message))"
    }
    Say "removed $exe"
  } else {
    Say "nothing to remove at $exe"
  }
  if (Test-Path -LiteralPath $previous) {
    Remove-Item -LiteralPath $previous -Force -ErrorAction SilentlyContinue
    Say "removed $previous"
  }
  if ($onWindows) {
    try {
      $entries = @(Get-UserPathEntries)
      $kept = @($entries | Where-Object { (Get-PathKey $_) -ne (Get-PathKey $binDir) })
      if ($kept.Count -ne $entries.Count) {
        Set-UserPathEntries $kept
        Say "removed $binDir from the user PATH (open a new terminal to see it)"
      }
    } catch {
      Say "note: $binDir could not be removed from the user PATH ($($_.Exception.Message)); remove it by hand"
    }
  }
  Say 'project indexes (.ax in each project) and ~/.ax were left in place'
  return
}

$arch = if ($env:PROCESSOR_ARCHITECTURE -eq 'ARM64' -or $env:PROCESSOR_ARCHITEW6432 -eq 'ARM64') { 'arm64' } else { 'x64' }
$name = "ax-slim-win32-$arch"
$asset = "$name.zip"
$headers = @{ 'User-Agent' = 'ax-install-slim' }
# GitHub API calls carry a token when one is at hand (GITHUB_TOKEN, GH_TOKEN or
# `gh auth token`): without one the API allows 60 calls an hour per address.
$apiHeaders = @{ 'User-Agent' = 'ax-install-slim' }
$apiToken = if ($env:GITHUB_TOKEN) { $env:GITHUB_TOKEN } elseif ($env:GH_TOKEN) { $env:GH_TOKEN } else { $null }
if (-not $apiToken -and (Get-Command gh -ErrorAction SilentlyContinue)) {
  try { $apiToken = (& gh auth token 2>$null | Out-String).Trim() } catch { $apiToken = $null }
}
if ($apiToken) { $apiHeaders['Authorization'] = "Bearer $apiToken" }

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
    $pinned = $null
    try {
      $pinned = Invoke-RestMethod -Uri "$apiBase/repos/$repo/releases/tags/$Version" -Headers $apiHeaders
    } catch {
      # API unreachable or the tag is unknown to it: trust the pin; the download
      # and the checksum still verify it.
      return $Version
    }
    if (Get-ReleaseTagsWithAsset $pinned) { return $Version }
    Say "release $Version has no $asset; installing the newest release that has one"
  }
  try {
    $latest = Invoke-RestMethod -Uri "$apiBase/repos/$repo/releases/latest" -Headers $apiHeaders
    $tag = Get-ReleaseTagsWithAsset $latest | Select-Object -First 1
    if ($tag) { return $tag }
    $releases = Invoke-RestMethod -Uri "$apiBase/repos/$repo/releases?per_page=30" -Headers $apiHeaders
    $tag = Get-ReleaseTagsWithAsset $releases |
      Sort-Object { [version](($_ -replace '^v', '') -replace '[^0-9.].*$', '') } -Descending |
      Select-Object -First 1
    if ($tag) { return $tag }
  } catch {
    $apiError = $_.Exception.Message
    $tag = Resolve-TagWithoutApi
    if ($tag) {
      Say "the GitHub API is not reachable ($apiError); installing $tag, the newest release the website names"
      if (-not $apiToken -and $apiError -match '403|rate limit') {
        Say "hint: the GitHub API limits calls without a token; set GITHUB_TOKEN or sign in with 'gh auth login' to avoid this"
      }
      return $tag
    }
    throw "Cannot find the newest release: the GitHub API refused ($apiError) and $latestUrl could not be read. Set AX_VERSION to a release, for example `$env:AX_VERSION = 'v2026.1.0', and run the installer again."
  }
  throw "No published release of $repo contains $asset yet."
}

$tag = Resolve-Tag
Say "installing headless ax $tag (win32-$arch) to $exe"

$stagingDir = $null
$temp = Join-Path ([IO.Path]::GetTempPath()) ("ax-slim-" + [Guid]::NewGuid().ToString('N'))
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
  $source = Join-Path (Join-Path $temp $name) 'ax.exe'
  if (-not (Test-Path -LiteralPath $source)) { throw "archive $asset does not contain $name\ax.exe" }

  # The new program is tried in the install folder, not in %TEMP%: device policy
  # (AppLocker, App Control, attack surface reduction, antivirus) often blocks
  # programs in the temp folder while it allows them under %LOCALAPPDATA%.
  New-Item -ItemType Directory -Path $binDir -Force | Out-Null
  Remove-StaleBinaries
  $stagingDir = Join-Path $installDir ('staging-' + [Guid]::NewGuid().ToString('N'))
  New-Item -ItemType Directory -Path $stagingDir -Force | Out-Null
  $staged = Join-Path $stagingDir 'ax.exe'
  Copy-Item -LiteralPath $source -Destination $staged -Force

  # The working program is replaced only by one that runs on this computer.
  $installed = $null
  $blocked = $null
  try { $installed = & $staged version } catch { $blocked = $_.Exception.Message; $global:LASTEXITCODE = 1 }
  if ($blocked) {
    throw "Windows did not allow ax to run from $stagingDir ($blocked). A device policy (AppLocker, App Control, attack surface reduction or antivirus) probably blocks programs there; ask your IT department to allow ax, or set AX_SLIM_INSTALL_DIR to a folder where programs may run. $exe was left as it was."
  }
  if ($LASTEXITCODE -ne 0) { throw "the downloaded ax does not run on this computer; $exe was left as it was" }

  # Keep the program that is replaced, as the way back when Windows refuses the new
  # one after all. Installing the same program again keeps the copy that is there:
  # it is the older one.
  $keptVersion = $null
  if (Test-Path -LiteralPath $exe) {
    $same = $false
    try {
      $same = (Get-FileHash -LiteralPath $exe -Algorithm SHA256).Hash -eq (Get-FileHash -LiteralPath $staged -Algorithm SHA256).Hash
    } catch { }
    if (-not $same) {
      $keptVersion = Get-AxVersion $exe
      try {
        Copy-Item -LiteralPath $exe -Destination $previous -Force
      } catch {
        Say "note: the ax that is replaced could not be kept as $previous ($($_.Exception.Message))"
      }
    }
  }

  try {
    Move-Item -LiteralPath $staged -Destination $exe -Force
  } catch {
    # ax.exe is running (an agent's MCP server, ax watch). A running program
    # can be renamed but not overwritten: move it aside and put the new one in.
    $aside = "$exe.old-" + [Guid]::NewGuid().ToString('N')
    try {
      Move-Item -LiteralPath $exe -Destination $aside -Force
      Move-Item -LiteralPath $staged -Destination $exe -Force
    } catch {
      Remove-Item -LiteralPath $staged -Force -ErrorAction SilentlyContinue
      throw "cannot replace $exe; stop the programs that run it and run this again. ($($_.Exception.Message))"
    }
    Say 'ax was running: programs started earlier keep the old version until they restart'
  }
} finally {
  Remove-Item -LiteralPath $temp -Recurse -Force -ErrorAction SilentlyContinue
  if ($stagingDir) { Remove-Item -LiteralPath $stagingDir -Recurse -Force -ErrorAction SilentlyContinue }
}
Say "installed $(($installed | Select-Object -First 1) -replace '\x1b\[[0-9;]*m', '')"

# The last line of an install that kept a previous program.
function Show-RollbackHint {
  if (-not (Test-Path -LiteralPath $previous)) { return }
  $what = if ($keptVersion) { "the previous ax ($keptVersion)" } else { 'the previous ax' }
  Say "$what is kept as $previous. If Windows refuses the new ax (Access is denied), go back with: $rollbackCommand"
}

if (-not $onWindows) {
  Say "run it as: $exe"
  Show-RollbackHint
  return
}
$pathPersisted = $true
try {
  $entries = @(Get-UserPathEntries)
  if (Test-PathHasEntry $entries $binDir) {
    Say "$binDir is already on the user PATH"
  } else {
    Set-UserPathEntries ($entries + $binDir.TrimEnd('\'))
    Say "added $binDir to the user PATH (new terminals see it)"
  }
} catch {
  $pathPersisted = $false
  Say "the user PATH could not be changed: $($_.Exception.Message)"
  Say 'a device or group policy probably blocks it. ax is installed and works by its full path:'
  Say "  $exe"
  Say 'add it to your PATH by hand (PowerShell, no administrator rights):'
  Say "  `$p = (Get-Item 'HKCU:\Environment').GetValue('Path', '', 'DoNotExpandEnvironmentNames'); Set-ItemProperty 'HKCU:\Environment' Path ((@(`$p -split ';' | Where-Object { `$_ }) + '$($binDir.TrimEnd('\'))') -join ';') -Type ExpandString"
  Say "or: Start, 'Edit environment variables for your account', Path, New: $binDir"
  Say "or ask your IT department to add $binDir to your PATH. Agents can use the full path: `$env:AX_BIN = '$exe' before 'ax init --all'."
}
Add-SessionPath $binDir
# Move a computer that runs the full ax to the headless ax.
function Test-FullAx([string]$path) {
  if (-not (Test-Path -LiteralPath $path)) { return $false }
  $out = $null
  try { $out = & $path version 2>$null } catch { return $false }
  return -not (($out | Out-String) -match '\(headless\)')
}

$legacyCurrent = Join-Path $legacyRoot 'current'
$cargoAx = Join-Path $env:USERPROFILE '.cargo\bin\ax.exe'
$fullCargo = Test-FullAx $cargoAx
if ((Test-Path -LiteralPath $legacyCurrent) -or $fullCargo) {
  Say 'found the full ax; it is replaced by the headless ax (projects, memories and settings stay)'
  # Its programs (Command Center, desktop, MCP servers) hold the files open.
  Get-Process -Name ax, ax-desktop -ErrorAction SilentlyContinue |
    Where-Object { $_.Path -and ($_.Path -like "$legacyRoot\*" -or $_.Path -eq $cargoAx) } |
    Stop-Process -Force -ErrorAction SilentlyContinue
  Start-Sleep -Milliseconds 500
  foreach ($dir in @('current', 'current.old', 'versions')) {
    $target = Join-Path $legacyRoot $dir
    if (Test-Path -LiteralPath $target) {
      try {
        Remove-Item -LiteralPath $target -Recurse -Force
        Say "removed $target"
      } catch {
        Say "note: $target could not be removed yet; remove it after the programs that use it stop"
      }
    }
  }
  if (Test-Path -LiteralPath $legacyRoot) {
    Get-ChildItem -LiteralPath $legacyRoot -Directory -Filter 'upgrade-staging-*' -ErrorAction SilentlyContinue |
      ForEach-Object { Remove-Item -LiteralPath $_.FullName -Recurse -Force -ErrorAction SilentlyContinue }
    Remove-Item -LiteralPath (Join-Path $legacyRoot 'upgrade-status.txt') -Force -ErrorAction SilentlyContinue
  }
  # The full ax's PATH entries point into its install folder.
  $prefix = $legacyRoot.TrimEnd('\') + '\'
  $entries = @()
  try { $entries = @(Get-UserPathEntries) } catch { Say "note: the user PATH could not be read ($($_.Exception.Message))" }
  $kept = @($entries | Where-Object {
      $expanded = [Environment]::ExpandEnvironmentVariables($_).TrimEnd('\') + '\'
      ((Get-PathKey $_) -eq (Get-PathKey $binDir)) -or
        -not $expanded.StartsWith($prefix, [StringComparison]::OrdinalIgnoreCase)
    })
  if ($kept.Count -ne $entries.Count) {
    try {
      Set-UserPathEntries $kept
      Say "removed the full ax's folders from the user PATH"
    } catch {
      Say "note: the full ax's folders could not be removed from the user PATH ($($_.Exception.Message)); remove them by hand"
    }
  }
  if ($fullCargo) {
    try {
      Copy-Item -LiteralPath $exe -Destination $cargoAx -Force
      Say "replaced the full ax at $cargoAx"
    } catch {
      Say "note: $cargoAx is still the full ax; remove it by hand"
    }
  }
  # This session finds the headless ax first, so the configurations name it.
  $env:Path = $binDir + ';' + (@($env:Path -split ';' | Where-Object {
        $_ -and ((Get-PathKey $_) -ne (Get-PathKey $binDir)) -and
          -not ([Environment]::ExpandEnvironmentVariables($_).TrimEnd('\') + '\').StartsWith($prefix, [StringComparison]::OrdinalIgnoreCase)
      }) -join ';')
  if ($env:AX_SKIP_PROJECT_INIT -eq '1') {
    Say "skipped project discovery (AX_SKIP_PROJECT_INIT=1); run 'ax init --all' to point agents at the headless ax"
  } else {
    Say 'pointing agent hooks and MCP configurations at the headless ax (ax init --all)'
    & $exe init --all
    if ($LASTEXITCODE -ne 0) { Say 'project discovery reported errors; re-run: ax init --all' }
  }
}

# Verify: this session finds ax by name. Another ax earlier on PATH (an older full ax)
# would still win.
$first = Get-Command ax -CommandType Application -ErrorAction SilentlyContinue | Select-Object -First 1
if (-not $first) {
  Say "warning: Get-Command ax finds nothing in this session; run ax by its full path: $exe"
} elseif ($first.Source -and ($first.Source -ne $exe)) {
  Say "note: Get-Command ax finds $($first.Source), not $exe; remove the other ax or put $binDir before it in PATH"
} elseif ($pathPersisted) {
  Say "verified: Get-Command ax -> $($first.Source). ax works in this terminal and in new ones."
} else {
  Say "verified for this terminal only: Get-Command ax -> $($first.Source). New terminals need the PATH change above."
}
Show-RollbackHint
