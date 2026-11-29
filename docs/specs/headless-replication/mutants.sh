#!/bin/sh
# Manual mutants for docs/specs/headless-replication/SPEC.md. Each one breaks
# the change in one place, runs the check that should notice, and restores the
# file from a copy. A mutant that is not noticed, or that could not be applied,
# fails the script.
#
#   sh docs/specs/headless-replication/mutants.sh
#
# Builds into target-slim (the headless feature set, debug).
set -eu
cd "$(dirname "$0")/../../.."
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-target-slim}"
FEATURES="minimal-grammars mimalloc replication"
keep="$(mktemp -d)"
restore() {
  [ -f "$keep/file" ] && cp "$keep/file" "$(cat "$keep/path")"
  rm -rf "$keep"
}
trap restore EXIT
killed=0
total=0

# mutant <name> <file> <python: old> <python: new> <command that must fail>
mutant() {
  name="$1"; file="$2"; old="$3"; new="$4"; shift 4
  total=$((total + 1))
  cp "$file" "$keep/file"; printf '%s' "$file" > "$keep/path"
  OLD="$old" NEW="$new" python3 - "$file" <<'PY'
import os, sys
path = sys.argv[1]
text = open(path, encoding="utf-8").read()
old, new = os.environ["OLD"], os.environ["NEW"]
if text.count(old) != 1:
    sys.exit(f"mutant not applied: {text.count(old)} matches in {path}")
open(path, "w", encoding="utf-8", newline="").write(text.replace(old, new))
PY
  if "$@" > "$keep/out" 2>&1; then
    echo "SURVIVED: $name"
    cp "$keep/file" "$file"
    exit 1
  fi
  how="test failure"
  grep -q 'could not compile' "$keep/out" && how="compile error"
  grep -q '^FAIL' "$keep/out" && how="check failure"
  echo "killed: $name ($how)"
  killed=$((killed + 1))
  cp "$keep/file" "$file"; rm -f "$keep/file"
}

cli() { cargo test --offline -p ax-cli --no-default-features --features "$FEATURES" --test server_command -- "$@"; }

mutant "M1 saved service is not started again at MCP start" crates/ax-cli/src/main.rs \
  'let started = ax_replication_setup::setup::auto_start(root).await;' \
  'let started = Ok::<(), String>(());' \
  cli serve_mcp_brings_a_saved_service_back

mutant "M2 version does not say headless" crates/ax-cli/src/main.rs \
  'const BUILD_SUFFIX: &str = " (headless)";' \
  'const BUILD_SUFFIX: &str = "";' \
  cli version_names_the_headless_build

mutant "M3 the tool is not compiled into the remote server" crates/ax-cli/Cargo.toml \
  'replication = ["dep:ax-replication-setup", "ax-mcp/replication"]' \
  'replication = ["dep:ax-replication-setup"]' \
  cli the_remote_server_of_this_build_has_the_replication_tool

mutant "M4 web no longer brings replication" crates/ax-cli/Cargo.toml \
  'web = ["dep:ax-web", "replication"]' \
  'web = ["dep:ax-web"]' \
  sh docs/specs/headless-replication/check-features.sh

mutant "M5 the server command stays behind web" crates/ax-cli/src/main.rs \
  '    #[cfg(feature = "replication")]
    Server {' \
  '    #[cfg(feature = "web")]
    Server {' \
  cli server_help_lists_the_six_actions

mutant "M6 the installer takes every ax with a server command for the full ax" install-slim.sh \
  '  "$1" version 2>/dev/null | grep -q '"'"'(headless)'"'"' && return 1' \
  '  :' \
  sh docs/specs/headless-replication/check-install-slim.sh

# The next three break code this change does not edit. They prove that tests
# which passed the first time they ran can fail.
setup() { cargo test --offline -p ax-replication-setup --features test-fake-node --test tool -- "$@"; }

mutant "M7 a Primary without an advertised address listens on every interface" crates/ax-replication-setup/src/setup.rs \
  '.unwrap_or(std::net::IpAddr::V4(std::net::Ipv4Addr::LOCALHOST));' \
  '.unwrap_or(std::net::IpAddr::V4(std::net::Ipv4Addr::UNSPECIFIED));' \
  setup start_without_advertise_binds_loopback_only

mutant "M8 the audit row of a start holds the control credential" crates/ax-replication-setup/src/tool.rs \
  'details: json!({"role": role}),' \
  'details: json!({"role": role, "control": std::env::var("AX_COMMAND_CENTER_NODE_CONTROL").ok()}),' \
  setup no_answer_or_audit_row_holds_a_credential

mutant "M9 two automatic starts do not wait for each other" crates/ax-replication-setup/src/setup.rs \
  '    let _lock = operation_lock(root)?;
    let credentials = stored_credentials(root, &saved.config.node_id).await?;
    if service_running(&saved, &credentials).await {' \
  '    let credentials = stored_credentials(root, &saved.config.node_id).await?;
    if service_running(&saved, &credentials).await {' \
  setup concurrent_auto_starts_leave_one_service

echo "mutants: $killed of $total killed"
