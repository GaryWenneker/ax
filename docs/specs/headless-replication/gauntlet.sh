#!/bin/sh
# Every check of docs/specs/headless-replication/SPEC.md, in one run.
#
#   sh docs/specs/headless-replication/gauntlet.sh
#
# Builds (debug) into target-replication-gauntlet, a folder of its own so that
# another build in this checkout cannot remove it half way. Delete it after:
#   rm -rf target-replication-gauntlet
# Stops at the first layer that fails.
set -eu
cd "$(dirname "$0")/../../.."
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-target-replication-gauntlet}"
HEADLESS="minimal-grammars mimalloc replication"
BARE="minimal-grammars mimalloc"
here=docs/specs/headless-replication

step() { printf '\n== %s\n' "$*"; }

step "source state"
git rev-parse HEAD
git status --short | wc -l | sed 's/^ */files changed against HEAD: /'
rustc --version
cargo --version

step "old ax and the eight server modules are not written (must not change)"
changed="$(git status --short crates/ax-web crates/ax-desktop-client \
  crates/ax-cli/src/server_apply.rs crates/ax-cli/src/server_cli.rs \
  crates/ax-cli/src/server_data.rs crates/ax-cli/src/server_exchange.rs \
  crates/ax-cli/src/server_http.rs crates/ax-cli/src/server_push.rs \
  crates/ax-cli/src/server_replica.rs crates/ax-cli/src/server_snapshot.rs)"
[ -z "$changed" ] || { echo "FAIL: changed: $changed" >&2; exit 1; }
echo "ok: none changed"

step "feature graph and headless dependency tree (A2, A4)"
sh "$here/check-features.sh"

step "installer rule (A7)"
sh "$here/check-install-slim.sh"

step "ax-cli, headless with replication: whole suite"
cargo test --offline -p ax-cli --no-default-features --features "$HEADLESS"

step "ax-cli, headless without replication: the command is absent (A3)"
cargo test --offline -p ax-cli --no-default-features --features "$BARE" --test server_command

step "ax-replication-setup: tool against a stand-in service"
cargo test --offline -p ax-replication-setup --features test-fake-node

step "ax-mcp with replication: remote server tests"
cargo test --offline -p ax-mcp --features replication --test remote_admin

step "clippy, warnings denied, on the crates this change writes"
cargo clippy --offline --no-deps -p ax-cli --no-default-features --features "$HEADLESS" --all-targets -- -D warnings
cargo clippy --offline --no-deps -p ax-cli --no-default-features --features "$BARE" --all-targets -- -D warnings
cargo clippy --offline --no-deps -p ax-replication-setup --features test-fake-node --all-targets -- -D warnings

step "mutants"
sh "$here/mutants.sh"

printf '\ngauntlet: every layer passed\n'
