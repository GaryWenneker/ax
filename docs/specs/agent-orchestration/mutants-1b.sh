#!/bin/sh
# Manual mutants for docs/specs/agent-orchestration/SPEC-1B.md: the ownership
# check of the IDE file (.claude/agents/<name>.md), the name check, import, and
# the remote listing. Each mutant breaks the change in one place, runs the
# tests that should notice, and restores the file from a copy. A mutant that is
# not noticed, or that could not be applied, fails the script.
#
#   sh docs/specs/agent-orchestration/mutants-1b.sh
#
# Builds into target-dev (debug) unless CARGO_TARGET_DIR says otherwise.
set -eu
cd "$(dirname "$0")/../../.."
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-target-dev}"
keep="$(mktemp -d)"
restore() {
  [ -f "$keep/file" ] && cp "$keep/file" "$(cat "$keep/path")"
  rm -rf "$keep"
}
trap restore EXIT
killed=0
total=0

# mutant <name> <file> <old text> <new text> <command that must fail>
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
  echo "killed: $name ($how)"
  killed=$((killed + 1))
  cp "$keep/file" "$file"; rm -f "$keep/file"
}

agents() { cargo test --offline -p ax-policy --lib agents::; }
EXPORT=crates/ax-policy/src/agent_export.rs
STORE=crates/ax-policy/src/agents.rs

# The unchanged code must pass first; otherwise every mutant "fails" for
# nothing and the run proves nothing.
if ! agents > "$keep/out" 2>&1; then
  echo "FAIL: the tests do not pass on the unchanged code"; tail -20 "$keep/out"; exit 1
fi
if ! cargo test --offline -p ax-mcp --test remote_admin agents_need_the_admin_grant > "$keep/out" 2>&1; then
  echo "FAIL: the remote test does not pass on the unchanged code"; tail -20 "$keep/out"; exit 1
fi

mutant "M1 any file counts as owned, whatever its content" "$EXPORT" \
  '(Ok(bytes), Some(hash)) if bytes_hash(&bytes) == hash => IdeFile::Owned,' \
  '(Ok(_), _) => IdeFile::Owned,' \
  agents

mutant "M2 a save writes over a file Ax does not own" "$EXPORT" \
  'let outcome = match (inspect(project_root, name, recorded_hash), content) {' \
  'let outcome = match (match inspect(project_root, name, recorded_hash) { IdeFile::Foreign if content.is_some() => IdeFile::Owned, state => state }, content) {' \
  agents

mutant "M3 disable and delete remove a file Ax does not own" "$EXPORT" \
  'let outcome = match (inspect(project_root, name, recorded_hash), content) {' \
  'let outcome = match (match inspect(project_root, name, recorded_hash) { IdeFile::Foreign if content.is_none() => IdeFile::Owned, state => state }, content) {' \
  agents

mutant "M4 disable and delete leave the file Ax owns" "$EXPORT" \
  'std::fs::remove_file(&file).map_err(|e| format!("{}: {e}", file.display()))?;' \
  'let _ = &file;' \
  agents

mutant "M5 symbolic links are followed" "$EXPORT" \
  'fn is_symlink(path: &Path) -> bool {' \
  'fn is_symlink(path: &Path) -> bool {
    if !path.as_os_str().is_empty() { return false; }' \
  agents

mutant "M6 a project without .claude gets the folder" "$EXPORT" \
  '    if !claude.is_dir() {
        return IdeFile::NoFolder;
    }' \
  '' \
  agents

mutant "M7 the hash of a written file is not recorded" "$EXPORT" \
  'record: Some(Some(bytes_hash(content.as_bytes()))),' \
  'record: None,' \
  agents

mutant "M8 managed agents are listed as unmanaged too" "$EXPORT" \
  '            if managed.iter().any(|m| m == &name) {
                return None;
            }' \
  '' \
  agents

mutant "M9 import replaces an agent already in policy" "$STORE" \
  'if select_one(pool, name).await?.is_some() {' \
  'if false {' \
  agents

mutant "M10 import rewrites the IDE file" "$STORE" \
  '        agent_export_state(project_root, &agent)
    } else {' \
  '        sync_and_record(pool, project_root, &mut agent).await?
    } else {' \
  agents

mutant "M11 a name may hold a slash or a dot" "$STORE" \
  ".all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')" \
  ".all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' || c == '/' || c == '.')" \
  agents

mutant "M13 a switch to files does not write the database rows out" "$STORE" \
  '            if !agent.source_path.is_empty() {' \
  '            if true {' \
  agents

mutant "M14 a policy file Ax cannot read is written over" "$STORE" \
  '            if indexed.is_none() || on_disk != indexed {' \
  '            if indexed.is_none() && on_disk.is_some() && false {' \
  agents

mutant "M15 a switch to files writes over a file somebody changed" "$STORE" \
  '            if on_disk.is_some() && on_disk != known(&name) {' \
  '            if false {' \
  agents

mutant "M16 an unchanged file is indexed again on every pass" "$STORE" \
  '            if known(&stem).as_deref() == Some(hash.as_str()) {' \
  '            if false {' \
  agents

mutant "M17 delete removes a policy file Ax does not own" "$STORE" \
  '    } else if hash_on_disk(&path) == owned {' \
  '    } else if path.is_file() {' \
  agents

mutant "M18 a pulled change does not reach the IDE folder" "$STORE" \
  '                        sync_and_record(pool, project_root, &mut agent).await?;' \
  '                        let _ = &mut agent;' \
  agents

mutant "M19 a folder that cannot be listed removes every agent" "$STORE" \
  '    if storage == PolicyStorage::Files && !folder_link && !unlisted {' \
  '    if storage == PolicyStorage::Files && !folder_link && (unlisted || !unlisted) {' \
  agents

mutant "M20 a row from before migration 49 owns no file" "$STORE" \
  '"SELECT name, CASE WHEN file_hash IS NULL AND source_path != '"'"''"'"' THEN content_hash ELSE file_hash END, source_path FROM policy_agents",' \
  '"SELECT name, file_hash, source_path FROM policy_agents",' \
  agents

mutant "M21 a forced index takes a changed file over a newer database save" "$STORE" \
  '            if states.get(&stem).is_some_and(|(_, source)| source.is_empty()) {' \
  '            if false {' \
  agents

mutant "M22 an agent made in database mode owns a file with its text" "$STORE" \
  "CASE WHEN file_hash IS NULL AND source_path != '' THEN content_hash ELSE file_hash END" \
  "COALESCE(file_hash, content_hash)" \
  agents

mutant "M23 a database save takes the hash of its own new text" "$STORE" \
  '        file_states(pool).await?.remove(&name).and_then(|(hash, _)| hash)
    };' \
  '        Some(crate::agent_export::bytes_hash(raw.as_bytes()))
    };' \
  agents

mutant "M12 the remote server does not list ax_agents" crates/ax-mcp/src/remote/server.rs \
  'for name in ["ax_memory_manage", "ax_agents"] {' \
  'for name in ["ax_memory_manage"] {' \
  cargo test --offline -p ax-mcp --test remote_admin agents_need_the_admin_grant

echo "$killed of $total mutants killed"
[ "$killed" -eq "$total" ]
