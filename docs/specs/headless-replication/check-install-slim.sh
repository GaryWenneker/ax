#!/bin/sh
# Scenario A7 of docs/specs/headless-replication/SPEC.md: which `ax` the
# headless installer treats as a full ax. Uses stand-in scripts and the
# `--uninstall` path, so nothing is downloaded and no real ax is touched.
#
#   sh docs/specs/headless-replication/check-install-slim.sh
#
# Exits non-zero on the first wrong answer, and when a stand-in cannot be made.
set -eu

root="$(cd "$(dirname "$0")/../../.." && pwd)"
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT

# stand_in <dir> <version line> <exit code of `server --help`>
stand_in() {
  mkdir -p "$work/$1"
  cat > "$work/$1/ax" <<EOF
#!/bin/sh
case "\$1" in
  version) echo "$2" ;;
  server) exit $3 ;;
  *) exit 2 ;;
esac
EOF
  chmod +x "$work/$1/ax"
}

# expect <installer> <dir> <removed|kept>
expect() {
  if sh "$1" --uninstall --bin-dir "$work/$2" >/dev/null 2>&1; then answer=removed; else answer=kept; fi
  [ -e "$work/$2/ax" ] && left=kept || left=removed
  if [ "$answer" != "$3" ] || [ "$left" != "$3" ]; then
    echo "FAIL: $1 on $2: expected $3, installer said $answer, file $left" >&2
    exit 1
  fi
  echo "ok: $(basename "$(dirname "$1")")/$(basename "$1") $2 -> $3"
}

for installer in "$root/install-slim.sh" "$root/site/public/install-slim.sh"; do
  # Headless with replication: says headless, has `ax server`.
  stand_in new-headless "ax 10.1.4 (headless)" 0
  expect "$installer" new-headless removed
  # Headless from before this change: no mark, no `ax server`.
  stand_in old-headless "ax 10.1.3" 2
  expect "$installer" old-headless removed
  # Full ax: no mark, has `ax server`. Refused without --force.
  stand_in full "ax 10.1.3" 0
  expect "$installer" full kept
  rm -rf "$work/new-headless" "$work/old-headless" "$work/full"
done
echo "install-slim: 6 of 6"
