#!/usr/bin/env python3
"""Expected context for the preflight retrieval eval, from agent transcripts.

The call log (usage.db) sees ax tool calls only; an agent reads and edits with
its own tools. This links each `ax_preflight` call in a COPY of usage.db to the
Claude Code transcript that made it (the prompt text the agent sent), and
lists what the agent read, edited, grepped and fetched with ax in that turn,
up to its next preflight. The output is AX_EVAL_TRANSCRIPT_CASES for
crates/ax-mcp/tests/preflight_retrieval_eval.rs.

    python3 -I tools/preflight_eval_cases.py <usage.db copy> <out.json> \
        [--days 7] [--projects /path/a,/path/b] [--transcripts ~/.claude/projects]

Opens usage.db read-only; only reads the transcripts.
"""
import argparse
import glob
import json
import os
import sqlite3
import sys


def prompt_of(prompt, request):
    if prompt.strip():
        return prompt
    try:
        return json.loads(request).get("prompt", "")
    except Exception:
        return ""


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("usage_db")
    ap.add_argument("out")
    ap.add_argument("--days", type=int, default=7)
    ap.add_argument("--projects", required=True, help="comma-separated project roots")
    ap.add_argument("--transcripts", default="~/.claude/projects")
    args = ap.parse_args()
    projects = [p for p in args.projects.split(",") if p]
    con = sqlite3.connect(f"file:{args.usage_db}?mode=ro", uri=True)
    newest = con.execute("SELECT MAX(created_at) FROM mcp_call_log").fetchone()[0]
    marks = ",".join("?" * len(projects))
    rows = con.execute(
        f"""SELECT id, coalesce(prompt, ''), coalesce(request_preview, '') FROM mcp_call_log
            WHERE tool = 'ax_preflight' AND internal = 0 AND ok = 1 AND created_at >= ?
              AND project IN ({marks}) ORDER BY id""",
        (newest - args.days * 86_400_000, *projects),
    ).fetchall()
    by_prompt = {}
    for id_, prompt, request in rows:
        text = prompt_of(prompt, request).strip()[:300]
        if text:
            by_prompt.setdefault(text, id_)
    pattern = os.path.join(os.path.expanduser(args.transcripts), "**", "*.jsonl")
    cases = {}
    for path in glob.glob(pattern, recursive=True):
        try:
            lines = open(path, errors="replace").read().splitlines()
        except OSError:
            continue
        turn = None
        for line in lines:
            if '"tool_use"' not in line:
                continue
            try:
                content = json.loads(line).get("message", {}).get("content")
            except Exception:
                continue
            if not isinstance(content, list):
                continue
            for c in content:
                if c.get("type") != "tool_use":
                    continue
                name, inp = c.get("name", ""), c.get("input") or {}
                if name.endswith("ax_preflight"):
                    id_ = by_prompt.get((inp.get("prompt") or "").strip()[:300])
                    turn = None
                    if id_ is not None:
                        turn = cases.setdefault(
                            id_, {"id": id_, "read": [], "edit": [], "grep": [], "ax": []}
                        )
                    continue
                if turn is None:
                    continue
                if name == "Read":
                    turn["read"].append(inp.get("file_path", ""))
                elif name in ("Edit", "Write", "MultiEdit", "NotebookEdit"):
                    turn["edit"].append(inp.get("file_path", ""))
                elif name == "Grep":
                    turn["grep"].append([inp.get("pattern", ""), str(inp.get("path", ""))])
                elif name.startswith("mcp__ax__"):
                    keep = ("name", "query", "path", "paths", "id", "symbol")
                    turn["ax"].append([name[9:], {k: v for k, v in inp.items() if k in keep}])
    out = sorted(cases.values(), key=lambda c: c["id"])
    active = [c for c in out if c["read"] or c["edit"] or c["grep"] or c["ax"]]
    print(
        f"{len(rows)} preflight calls, {len(by_prompt)} distinct prompts, "
        f"{len(out)} linked to a transcript, {len(active)} with reads, edits or fetches",
        file=sys.stderr,
    )
    with open(args.out, "w") as f:
        json.dump(out, f, indent=1)


if __name__ == "__main__":
    main()
