#!/bin/sh
# D5: a credential must not appear in anything ax writes.
#
# Runs the headless ax with a home directory of its own and a canary key in
# every place a key can be given, then searches every byte it left behind
# (files, standard output, standard error) for the canary. Needs the binary:
#   cargo build --offline -p ax-cli --no-default-features --features "<headless features> intelligence"
set -eu
cd "$(dirname "$0")/../../.."
target="${CARGO_TARGET_DIR:-target-intelligence}"
ax="${AX_BIN:-$target/debug/ax}"
[ -x "$ax" ] || { echo "FAIL: no binary at $ax" >&2; exit 1; }
# Absolute: every command below runs from another directory.
ax="$(cd "$(dirname "$ax")" && pwd)/$(basename "$ax")"
canary="sk-CANARY-5d3c1b7a9e2f4c6d8b0a"
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
mkdir -p "$work/home" "$work/project" "$work/secrets"
printf '%s\n' "$canary" > "$work/secrets/key"
chmod 600 "$work/secrets/key"
log="$work/output.txt"

run() {
  # Every command's output is kept; a failing command is expected for some.
  ( cd "$work/project" && AX_HOME_DIR="$work/home" HOME="$work/home" AX_TELEMETRY=0 AX_NO_UPDATE_CHECK=1 \
      AX_INTELLIGENCE_SECRET_STORE=memory AX_CANARY_KEY="$canary" "$ax" intelligence "$@" ) >> "$log" 2>&1 || true
}

# Negative control: the scan must find a canary that is there.
printf '%s' "$canary" > "$work/control.txt"
grep -R -q -a -F "$canary" "$work/control.txt" || { echo "FAIL: the scan cannot find a planted canary" >&2; exit 1; }
rm "$work/control.txt"

# The binary must be one with the feature, or every command below fails and
# the scan would pass on error text alone.
( cd "$work/project" && AX_HOME_DIR="$work/home" HOME="$work/home" AX_TELEMETRY=0 AX_NO_UPDATE_CHECK=1 "$ax" intelligence status ) > /dev/null 2>&1 \
  || { echo "FAIL: $ax has no working 'intelligence status'; build it with the intelligence feature" >&2; exit 1; }

run enable
run provider add --set name=byenv --set type=openai --set credentialRef=env:AX_CANARY_KEY --set enabled=true
run provider add --set name=byfile --set type=anthropic --set "credentialRef=file:$work/secrets/key" --set enabled=true
run provider add --set name=literal --set type=openai --set "credentialRef=$canary"
run provider add --set name=literal2 --set type=openai --set "apiKey=$canary"
printf '%s\n' "$canary" | ( cd "$work/project" && AX_HOME_DIR="$work/home" HOME="$work/home" AX_INTELLIGENCE_SECRET_STORE=memory "$ax" intelligence credential set work ) >> "$log" 2>&1 || true
for action in status "provider list" "credential list" "capability list" "budget status" usage "cache status" audit "schema status"; do
  # shellcheck disable=SC2086
  run $action
  # shellcheck disable=SC2086
  run --json $action
done
run context analyse --set "task=use $canary" --set 'blocks=[{"id":"a","text":"token '"$canary"'"}]'
run launch missiles --set "key=$canary"

# The key file itself is the one place the canary may be.
hits="$(grep -R -l -a -F "$canary" "$work" | grep -v "^$work/secrets/key$" || true)"
if [ -n "$hits" ]; then
  echo "FAIL: the canary was written to:" >&2
  echo "$hits" >&2
  exit 1
fi
lines="$(wc -l < "$log" | tr -d ' ')"
[ "$lines" -gt 20 ] || { echo "FAIL: the commands produced almost no output ($lines lines); the scan proves nothing" >&2; exit 1; }
echo "ok: no canary in $lines lines of output or in any file under the test home and project"
