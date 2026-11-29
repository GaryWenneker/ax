#!/bin/sh
# Scenarios A2 and A4 of docs/specs/headless-replication/SPEC.md, without a
# compile: the feature graph of ax-cli and the headless dependency tree.
#
#   sh docs/specs/headless-replication/check-features.sh
set -eu
cd "$(dirname "$0")/../../.."

cargo metadata --format-version 1 --offline --no-deps | python3 -c '
import json, sys
features = [p for p in json.load(sys.stdin)["packages"] if p["name"] == "ax-cli"][0]["features"]
want = {
    "web": {"dep:ax-web", "replication"},
    "replication": {"dep:ax-replication-setup", "ax-mcp/replication"},
}
for name, needed in want.items():
    missing = needed - set(features[name])
    if missing:
        sys.exit(f"FAIL: feature {name} lacks {sorted(missing)}")
if "replication" in features["default"]:
    sys.exit("FAIL: replication must come through web, not be a default of its own")
print("ok: web brings replication; replication brings the setup crate and the tool")
'

tree="$(cargo tree --offline -p ax-cli --no-default-features \
  --features "minimal-grammars mimalloc replication" -e normal --prefix none)"
has() { printf '%s\n' "$tree" | grep -c "^$1 v" || true; }
[ "$(has ax-replication-setup)" -ge 1 ] || { echo "FAIL: headless build lacks ax-replication-setup" >&2; exit 1; }
for old in ax-web ax-desktop-client; do
  [ "$(has "$old")" -eq 0 ] || { echo "FAIL: headless build depends on $old" >&2; exit 1; }
done
echo "ok: headless tree has ax-replication-setup, not ax-web, not ax-desktop-client"
