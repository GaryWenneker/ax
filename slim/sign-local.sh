#!/bin/sh
# Sign locally built ax binaries with this machine's own code-signing identity.
#
#   slim/sign-local.sh ~/.local/bin/ax ~/.local/bin/ax-admin
#
# An ad-hoc signature changes with every build, so the macOS keychain treats a
# rebuilt ax-admin as a new program and asks again for its stored connection
# keys. A fixed identity keeps the same designated requirement across builds,
# so one "Always Allow" lasts. The identity is a self-signed certificate in the
# login keychain, named by AX_SIGN_IDENTITY (default "ax local signing").
# Without it, or off macOS, the binaries are left as they are.
set -eu

[ "$(uname -s)" = Darwin ] || exit 0
identity="${AX_SIGN_IDENTITY:-ax local signing}"
if ! security find-identity -p codesigning 2>/dev/null | grep -qF "\"$identity\""; then
    echo "sign-local: no code-signing identity \"$identity\"; leaving the ad-hoc signature" >&2
    exit 0
fi

for binary in "$@"; do
    name="$(basename "$binary")"
    # A running program keeps its file: sign a copy beside it and rename it over the old one.
    copy="$binary.signing"
    cp "$binary" "$copy"
    codesign --force --sign "$identity" --identifier "dev.ax.$name" "$copy"
    mv -f "$copy" "$binary"
    echo "sign-local: signed $binary as dev.ax.$name"
done
