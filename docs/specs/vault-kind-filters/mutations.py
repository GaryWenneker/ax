"""Manual mutants for docs/specs/vault-kind-filters/SPEC.md.

Each mutant changes one line, runs the test that must notice, and counts as
killed only when that run fails AND names the expected failing test. A run that
fails any other way (build error, missing target) stops the script. Sources are
restored after every mutant and compared byte for byte at the end.

    python3 docs/specs/vault-kind-filters/mutations.py --self-test
    python3 docs/specs/vault-kind-filters/mutations.py
"""
from pathlib import Path
import os
import subprocess
import sys

ROOT = Path(__file__).resolve().parents[3]
UI = ROOT / "crates/ax-admin/web-ui"
STORE = ROOT / "crates/ax-memory/src/store.rs"
TOOLS = ROOT / "crates/ax-mcp/src/tools.rs"
SCHEMAS = ROOT / "crates/ax-mcp/src/tool_schemas.rs"
CLI = ROOT / "crates/ax-cli/src/commands/memory_manage.rs"
MAIN = ROOT / "crates/ax-cli/src/main.rs"
MODEL = UI / "src/memoryModel.ts"

MEMORY_TEST = ["cargo", "test", "-p", "ax-memory", "--test", "list_scope"]
MCP_TEST = ["cargo", "test", "-p", "ax-mcp", "--lib", "memory_"]
CLI_TEST = ["cargo", "test", "-p", "ax-cli", "--", "list_params", "memory_list_scope"]
UI_TEST = ["node", "--experimental-strip-types", "--test", str(UI / "src/memoryModel.test.ts")]

# name, file, old, new, command, text the failing run must contain
MUTANTS = [
    ("kept scope keeps automatic kinds", STORE, '"kind NOT IN ",', '"kind IN ",', MEMORY_TEST,
     "list_scope_kept_excludes_automatic_kinds ... FAILED"),
    ("automatic scope keeps kept kinds", STORE, 'concat!("kind IN ", crate::types::recall_only_kinds_sql!())',
     'concat!("kind NOT IN ", crate::types::recall_only_kinds_sql!())', MEMORY_TEST,
     "list_scope_automatic_keeps_only_automatic_kinds ... FAILED"),
    ("kind counts follow the kind filter", STORE, "list_condition(filter, false)", "list_condition(filter, true)",
     MEMORY_TEST, "kind_counts_ignore_the_kind_filter ... FAILED"),
    ("unknown scope is accepted", TOOLS, '.ok_or("scope must be kept, automatic or all")?',
     ".unwrap_or(ax_memory::MemoryScope::All)", MCP_TEST, "memory_list_filter_rejects_unknown_scope ... FAILED"),
    ("list sends no kind counts", TOOLS, '"memories": memories, "kinds": kinds }', '"memories": memories }',
     MCP_TEST, "memory_list_returns_kind_counts ... FAILED"),
    ("schema lists no scope values", SCHEMAS, '"scope": { "type": "string", "enum": ["kept", "automatic", "all"],',
     '"scope": { "type": "string",', MCP_TEST, "memory_manage_schema_describes_scope ... FAILED"),
    ("cli drops the scope", CLI, 'p.insert("scope".into(), json!(v));', "let _ = v;", CLI_TEST,
     "list_params_sends_scope ... FAILED"),
    ("cli accepts any scope", MAIN, '            value_parser = ["kept", "automatic", "all"],\n', "", CLI_TEST,
     "memory_list_scope_accepts_its_three_names_only ... FAILED"),
    ("graph change shares the note icon", MODEL, "icon: 'diff'", "icon: 'note'", UI_TEST,
     "every kind has its own label, icon and tone"),
    ("stored filter opens on everything", MODEL, "?? DEFAULT_FILTER.scope,", "?? 'all',", UI_TEST,
     "a stored filter without a scope opens on kept and keeps the rest"),
    ("scope change keeps an impossible kind", MODEL, "isAutomaticKind(kind) === (scope === 'automatic') ? kind : 'all'",
     "isAutomaticKind(kind) === (scope === 'automatic') ? kind : kind", UI_TEST,
     "changing the scope drops a kind that cannot have rows there"),
    ("counts lose their separators", MODEL, "return n.toLocaleString('en-US');", "return String(n);", UI_TEST,
     "counts get thousands separators"),
    ("row text keeps line breaks", MODEL, "return text.replace(/\\s+/g, ' ').trim();", "return text.trim();", UI_TEST,
     "row text is one line"),
    ("scope does not change the stat label", MODEL, " && filter.scope === DEFAULT_FILTER.scope;", ";", UI_TEST,
     "the stat is labelled kept on the default view and matching otherwise"),
    ("automatic kinds are not known", MODEL, "return AUTOMATIC_KINDS.has(kind);", "return false;", UI_TEST,
     "automatic kinds are the recall-only kinds and are always dim"),
    ("empty state ignores the scope", MODEL, "if (scope === 'automatic') return 'No automatic records yet.';", "", UI_TEST,
     "the empty state names the scope, or the words that matched nothing"),
    ("menu forgets the selected kind", MODEL, "const chosen = selected === 'all' ? [] : [selected];",
     "const chosen: string[] = selected === 'never' ? [selected] : [];", UI_TEST,
     "the kind menu keeps the selected kind when no row has it any more"),
]

# A change no test can notice: the runner must report it as a survivor.
CONTROL = ("comment only", MODEL, "/** 374649 → \"374,649\", the same in every browser language. */",
           "/** Formats a count. */", UI_TEST, "counts get thousands separators")


def run(args):
    env = {**os.environ, "AX_SKIP_WEB_BUILD": "1"}
    return subprocess.run(args, cwd=ROOT, text=True, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, env=env)


def attempt(name, path, old, new, command, marker):
    """True when the mutant is killed, False when it survives."""
    original = path.read_bytes()
    text = original.decode("utf-8")
    if text.count(old) != 1:
        raise RuntimeError(f"{name}: expected exactly one mutation target, found {text.count(old)}")
    try:
        path.write_bytes(text.replace(old, new).encode("utf-8"))
        result = run(command)
    finally:
        path.write_bytes(original)
    if result.returncode == 0:
        return False
    if marker not in result.stdout:
        raise RuntimeError(f"{name}: the run failed without the expected failure '{marker}'\n{result.stdout[-3000:]}")
    return True


def main():
    files = sorted({m[1] for m in MUTANTS} | {CONTROL[1]})
    before = {f: f.read_bytes() for f in files}
    if "--self-test" in sys.argv:
        if attempt(*CONTROL):
            raise SystemExit("SELF-TEST FAILED: a comment-only change was reported as killed")
        print("self-test ok: a change no test can notice is reported as a survivor")
        return
    survivors = []
    for mutant in MUTANTS:
        killed = attempt(*mutant)
        print(f"{'KILLED' if killed else 'SURVIVED'}: {mutant[0]}", flush=True)
        if not killed:
            survivors.append(mutant[0])
    if any(f.read_bytes() != before[f] for f in files):
        raise SystemExit("sources were not restored")
    print(f"{len(MUTANTS) - len(survivors)}/{len(MUTANTS)} manual mutants killed; sources restored.")
    if survivors:
        raise SystemExit(f"survivors: {', '.join(survivors)}")


if __name__ == "__main__":
    main()
