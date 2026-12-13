#!/usr/bin/env python3
"""End-to-end quality run: user question -> claude -p (with/without ax) -> answer.

Uses only the installed `claude` CLI (Gary's own login), never an API key.
Writes one JSON per (question, arm) into results/<run>/.
"""
import json, os, subprocess, sys, time, pathlib, concurrent.futures as cf

ROOT = pathlib.Path(os.environ.get("AX_E2E_DIR", pathlib.Path(__file__).parent))
CWD = os.environ.get("AX_E2E_PROJECT", os.path.expanduser("~/io/ax"))
MODEL = sys.argv[2] if len(sys.argv) > 2 else "sonnet"
RUN = sys.argv[1] if len(sys.argv) > 1 else time.strftime("%Y%m%d-%H%M")
OUT = ROOT / "results" / RUN
OUT.mkdir(parents=True, exist_ok=True)
ONLY = set(sys.argv[3].split(",")) if len(sys.argv) > 3 else None
ARMS = sys.argv[4].split(",") if len(sys.argv) > 4 else ["ax", "base"]

SUFFIX = ("\n\nAntwoord kort in het Nederlands. Noem alleen feiten die je echt gevonden hebt; "
          "zeg het eerlijk als je iets niet kunt vinden.")

def cmd(arm, q):
    c = ["claude", "-p", q + SUFFIX, "--model", MODEL, "--output-format", "stream-json",
         "--verbose", "--max-turns", "30"]
    if arm == "ax":
        c += ["--allowedTools", "mcp__ax", "Bash(git:*)", "Bash(ax:*)", "Read", "Grep", "Glob"]
    else:
        c += ["--setting-sources", "project,local", "--strict-mcp-config",
              "--mcp-config", '{"mcpServers":{}}',
              "--allowedTools", "Bash(git:*)", "Read", "Grep", "Glob",
              "--disallowedTools", "Bash(ax:*)", "mcp__ax"]
    return c

def run(item, arm):
    path = OUT / f"{item['id']}-{arm}.json"
    if path.exists():
        return json.loads(path.read_text())
    t0 = time.time()
    try:
        p = subprocess.run(cmd(arm, item["q"]), cwd=CWD, capture_output=True, text=True, timeout=600)
        lines = p.stdout.splitlines()
    except subprocess.TimeoutExpired as e:
        lines = (e.stdout or b"").decode(errors="replace").splitlines() if isinstance(e.stdout, bytes) else (e.stdout or "").splitlines()
    wall = time.time() - t0
    (OUT / f"{item['id']}-{arm}.jsonl").write_text("\n".join(lines))
    tools, ax_calls, ax_result_chars, result = [], [], 0, {}
    hook_text = ""
    pending = {}
    for ln in lines:
        try:
            ev = json.loads(ln)
        except Exception:
            continue
        if ev.get("type") == "system" and ev.get("subtype") == "hook_response" and "UserPromptSubmit" in ev.get("hook_event", ""):
            hook_text += ev.get("output") or ev.get("stdout") or ""
        if ev.get("type") == "assistant":
            for b in ev["message"].get("content", []):
                if b.get("type") == "tool_use":
                    name = b["name"]
                    inp = b.get("input", {})
                    tools.append(name if name != "Bash" else "Bash:" + inp.get("command", "")[:80])
                    if name.startswith("mcp__ax") or (name == "Bash" and inp.get("command", "").lstrip().startswith("ax ")):
                        pending[b["id"]] = {"tool": name, "input": inp}
        elif ev.get("type") == "user":
            for b in ev["message"].get("content", []) if isinstance(ev["message"].get("content"), list) else []:
                if b.get("type") == "tool_result" and b.get("tool_use_id") in pending:
                    c = b.get("content")
                    txt = c if isinstance(c, str) else "".join(x.get("text", "") for x in (c or []) if isinstance(x, dict))
                    call = pending.pop(b["tool_use_id"])
                    call["result_chars"] = len(txt)
                    call["result_head"] = txt[:4000]
                    ax_calls.append(call)
                    ax_result_chars += len(txt)
        elif ev.get("type") == "result":
            result = ev
    rec = {
        "id": item["id"], "cat": item["cat"], "arm": arm, "q": item["q"], "truth": item["truth"],
        "answer": result.get("result", ""), "is_error": result.get("is_error", True),
        "duration_ms": result.get("duration_ms"), "wall_s": round(wall, 1),
        "turns": result.get("num_turns"), "cost_usd": result.get("total_cost_usd"),
        "usage": result.get("usage", {}), "tools": tools, "ax_calls": ax_calls,
        "ax_result_chars": ax_result_chars, "hook_chars": len(hook_text),
        "hook_text": hook_text,
    }
    path.write_text(json.dumps(rec, ensure_ascii=False, indent=1))
    return rec

def main():
    items = json.loads((ROOT / "questions.json").read_text())
    if ONLY:
        items = [i for i in items if i["id"] in ONLY]
    # Questions about earlier chats run first, in a phase of their own: a run of the
    # same round asking "Waar haalt ax zijn embedding-modellen vandaan?" is otherwise
    # found as what the person asked (round 4, H1).
    history = {"periode", "chat", "verzinsel", "onderwerp"}
    phases = [[i for i in items if i.get("cat") in history],
              [i for i in items if i.get("cat") not in history]]
    for phase in phases:
        jobs = [(i, a) for i in phase for a in ARMS]
        run_jobs(jobs)

def run_jobs(jobs):
    with cf.ThreadPoolExecutor(4) as ex:
        for rec in ex.map(lambda j: run(*j), jobs):
            u = rec["usage"]
            print(f"{rec['id']:3} {rec['arm']:4} {rec['wall_s']:6}s turns={rec['turns']} "
                  f"in={u.get('input_tokens',0)+u.get('cache_read_input_tokens',0)+u.get('cache_creation_input_tokens',0)} "
                  f"out={u.get('output_tokens')} axcalls={len(rec['ax_calls'])} hook={rec['hook_chars']} err={rec['is_error']}", flush=True)

if __name__ == "__main__":
    main()
