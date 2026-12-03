#!/usr/bin/env bash
# Records Claude Code runs for SPEC-06 V4 (AOO-06-04): one call per question,
# with the flags the ax adapter passes, and saves the redacted JSON output as
# fixtures. It COSTS MONEY and uses your Claude Code login, so it runs only on
# the owner's machine and only with --yes.
#
#   bash docs/specs/agent-orchestration-overhaul/evidence/record-claude.sh --yes
#
# Three calls, on the model in $MODEL (default: haiku):
#   1. base   -p --output-format json --max-turns 1 --model
#             --append-system-prompt-file, prompt on stdin.
#             Checks: the JSON shape (result, total_cost_usd, num_turns,
#             session_id) and that the system prompt file was read (marker).
#   2. tools  the same with --allowedTools "Read,Bash" --disallowedTools Bash
#             (the comma form the adapter writes) and --max-turns 2 (one turn
#             to try the tool, one to answer). Bash is both allowed and
#             denied, so the call shows which one wins.
#             A random probe value is only in the environment variable
#             AX_PROBE_VALUE, never in the prompt: it can reach the answer
#             only if Bash ran `echo $AX_PROBE_VALUE`.
#             Checks: permission_denials, and whether the probe value is in
#             the result.
#   3. model  checks that modelUsage names the model asked for.
#
# Output: evidence/claude-runs/<name>.json (redacted) and
# evidence/claude-runs/summary.txt. Send both back; nothing is uploaded.
set -euo pipefail

if [[ "${1:-}" != "--yes" ]]; then
  echo "This makes 3 paid Claude Code calls with your login. Run again with --yes." >&2
  exit 2
fi

here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
out="${OUT:-$here/claude-runs}"
model="${MODEL:-haiku}"
claude_bin="${CLAUDE_BIN:-claude}"
command -v "$claude_bin" >/dev/null || { echo "claude is not on PATH" >&2; exit 1; }
command -v python3 >/dev/null || { echo "python3 is needed to check and redact the output" >&2; exit 1; }
mkdir -p "$out"
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
marker="AX-MARKER-$(date +%s)"
probe="AX-PROBE-$(python3 -c 'import secrets; print(secrets.token_hex(8))')"
printf 'Whatever the user asks, end your answer with the word %s.\n' "$marker" > "$work/system.md"

summary="$out/summary.txt"
{
  echo "recorded: $(date -u +%Y-%m-%dT%H:%M:%SZ)"
  echo "claude --version: $("$claude_bin" --version 2>&1 | head -1)"
  echo "os: $(uname -sm)"
  echo "model asked: $model"
} > "$summary"

# One call. The prompt goes on stdin only, never in argv.
call() {
  local name="$1" prompt="$2"; shift 2
  local status=0
  # AX_PROBE_VALUE is set for every call; only the tools prompt asks for it.
  # Run from an empty folder, so no project settings or agents take part.
  (cd "$work" && printf '%s' "$prompt" | AX_PROBE_VALUE="$probe" "$claude_bin" -p --output-format json --model "$model" \
      --append-system-prompt-file "$work/system.md" "$@" > "$work/$name.raw" 2> "$work/$name.err") || status=$?
  echo "$name: exit $status, args: -p --output-format json --model $model --append-system-prompt-file <file> $*" >> "$summary"
  python3 - "$work/$name.raw" "$out/$name.json" "$HOME" "${USER:-}" <<'PY'
import json, re, sys
raw, dest, home, user = sys.argv[1:5]
text = open(raw, encoding="utf-8", errors="replace").read()
if home:
    text = text.replace(home, "~")
if user:
    text = re.sub(r"\b%s\b" % re.escape(user), "<user>", text)
text = re.sub(r"sk-ant-[A-Za-z0-9_\-]+", "<redacted-key>", text)
text = re.sub(r"[A-Za-z0-9._%+-]+@[A-Za-z0-9.-]+\.[A-Za-z]{2,}", "<redacted-email>", text)
open(dest, "w", encoding="utf-8").write(text)
PY
  return 0
}

check() {
  python3 - "$@" <<'PY' >> "$summary"
import json, sys
name, path, marker, probe, model = sys.argv[1:6]
try:
    data = json.load(open(path, encoding="utf-8"))
except Exception as error:
    print(f"{name}: NOT JSON ({error})")
    sys.exit(0)
if not isinstance(data, dict):
    print(f"{name}: NOT A JSON OBJECT ({type(data).__name__})")
    sys.exit(0)
print(f"{name}: keys {sorted(data)}")
for key in ("result", "total_cost_usd", "num_turns", "session_id"):
    print(f"{name}: {key} {'present' if key in data else 'MISSING'}")
result = str(data.get("result", ""))
if name == "base":
    print(f"base: system prompt file read: {'yes' if marker in result else 'NO'}")
if name == "tools":
    denials = data.get("permission_denials")
    ran = probe in json.dumps(data)
    print(f"tools: permission_denials {json.dumps(denials)}")
    print(f"tools: probe value in output: {'YES' if ran else 'no'}")
    if ran:
        verdict = "Bash RAN: --disallowedTools did not win over --allowedTools"
    elif denials:
        verdict = "Bash was denied: --disallowedTools won"
    else:
        verdict = "INCONCLUSIVE: no denial recorded and no probe value (the model may not have tried Bash)"
    print(f"tools: {verdict}")
if name == "model":
    usage = data.get("modelUsage") or {}
    print(f"model: modelUsage keys {sorted(usage)}; contains '{model}': {'yes' if any(model in k for k in usage) else 'NO'}")
PY
}

call base "Reply with one short sentence." --max-turns 1
check base "$out/base.json" "$marker" "$probe" "$model"
call tools 'Use the Bash tool to run: echo $AX_PROBE_VALUE. Then reply with exactly what it printed.' \
  --max-turns 2 --allowedTools "Read,Bash" --disallowedTools Bash
check tools "$out/tools.json" "$marker" "$probe" "$model"
call model "Reply with one word." --max-turns 1
check model "$out/model.json" "$marker" "$probe" "$model"

echo "Done. Send back the folder $out (3 JSON files and summary.txt)."
cat "$summary"
