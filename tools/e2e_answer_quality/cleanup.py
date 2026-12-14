#!/usr/bin/env python3
"""Remove one harness run from Gary's ax history, with a backup of everything removed.

usage: python3 cleanup.py <run>

- turn memories of the run's sessions in the project's ax.db: switched off (`ax memory disable`)
- chat rows (ax_durable_entry/scope) and session rows (ax_session, ax_session_turn) in ~/.ax/usage.db: deleted
- the Claude transcripts of the run: moved to removed-transcripts/<run>/
Backups go to removed-<run>.json.
"""
import glob
import json
import os
import shutil
import sqlite3
import subprocess
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
PROJECT = os.environ.get("AX_E2E_PROJECT", os.path.expanduser("~/io/ax"))
USAGE = os.path.expanduser("~/.ax/usage.db")
TRANSCRIPTS = os.path.expanduser("~/.claude/projects/" + PROJECT.replace("/", "-"))


def sessions(run):
    out = set()
    for path in glob.glob(os.path.join(HERE, "results", run, "*.jsonl")):
        for line in open(path):
            try:
                ev = json.loads(line)
            except ValueError:
                continue
            if ev.get("session_id"):
                out.add(ev["session_id"])
                break
    return sorted(out)


def main():
    run = sys.argv[1]
    sess = sessions(run)
    if not sess:
        sys.exit(f"no sessions for run {run}")
    q = ",".join("?" * len(sess))
    backup = {"sessions": sess}

    ax = sqlite3.connect(f"file:{PROJECT}/.ax/ax.db?mode=ro", uri=True)
    turns = [r[0] for r in ax.execute(
        f"select id from memories where enabled=1 and session_id in ({q})", sess)]
    ax.close()
    backup["disabled_memories"] = turns
    for mid in turns:
        subprocess.run(["ax", "memory", "disable", mid], cwd=PROJECT,
                       stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)

    db = sqlite3.connect(USAGE, timeout=30)
    convs = {r[0] for r in db.execute(
        f"select conversation from ax_durable_scope where session in ({q})", sess)}
    convs |= {r[0] for r in db.execute(
        f"select distinct conversation_id from ax_durable_entry where conversation_id in ({q})", sess)}
    convs = sorted(convs)
    for table, col, keys in [("ax_durable_entry", "conversation_id", convs),
                             ("ax_durable_scope", "session", sess),
                             ("ax_session_turn", "session_id", sess),
                             ("ax_session", "session_id", sess)]:
        if not keys:
            continue
        kq = ",".join("?" * len(keys))
        cols = [r[1] for r in db.execute(f"pragma table_info({table})")]
        rows = db.execute(f"select * from {table} where {col} in ({kq})", keys).fetchall()
        backup[table] = {"cols": cols, "rows": rows}
        db.execute(f"delete from {table} where {col} in ({kq})", keys)
    db.commit()
    db.close()

    dest = os.path.join(HERE, "removed-transcripts", run)
    os.makedirs(dest, exist_ok=True)
    moved = 0
    for sid in sess:
        src = os.path.join(TRANSCRIPTS, sid + ".jsonl")
        if os.path.exists(src):
            shutil.move(src, dest)
            moved += 1
    json.dump(backup, open(os.path.join(HERE, f"removed-{run}.json"), "w"), default=str)
    print(f"{run}: {len(sess)} sessions, {len(turns)} turns off, "
          + ", ".join(f"{t} {len(backup[t]['rows'])}" for t in backup if isinstance(backup[t], dict))
          + f", {moved} transcripts moved")


if __name__ == "__main__":
    main()
