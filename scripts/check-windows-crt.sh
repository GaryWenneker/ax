#!/usr/bin/env bash
# Fail when a Windows release program links the Visual C++ runtime as a DLL.
# Release builds link it statically (+crt-static), so the program starts on a
# clean Windows without the VC++ Redistributable, as the Chocolatey test VM is.
# Usage: check-windows-crt.sh <program.exe>...
set -euo pipefail
status=0
for exe in "$@"; do
  [[ -f "${exe}" ]] || { echo "not found: ${exe}" >&2; exit 1; }
  dlls="$(LC_ALL=C grep -aoiE '(vcruntime|msvcp)[0-9a-z_]*\.dll' "${exe}" | sort -fu || true)"
  if [[ -n "${dlls}" ]]; then
    echo "::error::${exe} needs the VC++ runtime DLLs: ${dlls//$'\n'/ }. Build it with -C target-feature=+crt-static." >&2
    status=1
  else
    echo "${exe}: C runtime linked statically"
  fi
done
exit "${status}"
