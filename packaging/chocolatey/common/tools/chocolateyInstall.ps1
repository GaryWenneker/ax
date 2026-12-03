$ErrorActionPreference = 'Stop'

# Installs one program from the GitHub release of the same version into this
# package's tools folder. Chocolatey creates the shim on PATH and removes the
# folder and the shim on uninstall. scripts/chocolatey_prepare.py fills in the
# program name, the archive name and the SHA-256 checksums before choco pack.

$packageName = '__AX_PACKAGE__'
$exeName = '__AX_EXE__.exe'
$bundle = '__AX_BUNDLE__'
$version = $env:ChocolateyPackageVersion
if (-not $version) { throw 'ChocolateyPackageVersion is missing' }
$toolsDir = Split-Path -Parent $MyInvocation.MyCommand.Definition

$osArch = $null
try {
  $osArch = [System.Runtime.InteropServices.RuntimeInformation]::OSArchitecture.ToString()
} catch {
  $osArch = if ($env:PROCESSOR_ARCHITEW6432) { $env:PROCESSOR_ARCHITEW6432 } else { $env:PROCESSOR_ARCHITECTURE }
}
switch -Regex ($osArch) {
  '^(X64|AMD64)$' { $arch = 'x64'; $checksum = '__AX_SHA256_X64__' }
  '^(Arm64|ARM64)$' { $arch = 'arm64'; $checksum = '__AX_SHA256_ARM64__' }
  default { throw "Unsupported Windows architecture: $osArch (x64 or arm64 is required)" }
}
if ($checksum -notmatch '^[0-9a-fA-F]{64}$') {
  throw 'The package checksums were not filled in before choco pack.'
}

$folder = "$bundle-win32-$arch"
$url = "https://github.com/GaryWenneker/ax/releases/download/v$version/$folder.zip"
$zipPath = Join-Path $env:TEMP "$packageName-$version-$folder.zip"

Get-ChocolateyWebFile -PackageName $packageName -FileFullPath $zipPath -Url $url `
  -Checksum $checksum -ChecksumType 'sha256'
try {
  Get-ChocolateyUnzip -FileFullPath $zipPath -Destination $toolsDir -PackageName $packageName
} finally {
  Remove-Item -Force $zipPath -ErrorAction SilentlyContinue
}

$inner = Join-Path $toolsDir $folder
$exe = Join-Path $toolsDir $exeName
if (Test-Path (Join-Path $inner $exeName)) {
  Move-Item -Force (Join-Path $inner $exeName) $exe
  Remove-Item -Recurse -Force $inner
}
if (-not (Test-Path $exe)) { throw "$exeName was not found in $url" }

# The program must start on a clean Windows: run it once and check the version.
$output = (& $exe version 2>&1 | Out-String).Trim()
$code = $LASTEXITCODE
if ($code -ne 0) {
  $hint = ''
  if ($code -eq -1073741515) { $hint = ' (a DLL it needs is missing)' }
  throw "$exeName version exited with code $code$hint. Output: '$output'"
}
if ($output -notmatch [regex]::Escape($version)) {
  throw "$exeName reports '$output', expected version $version"
}
Write-Host "$output installed. Run '__AX_EXE__' from a new shell." -ForegroundColor Green
