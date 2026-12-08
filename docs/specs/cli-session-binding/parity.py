#!/usr/bin/env python3
"""MCP vs CLI parity: the same calls through a real MCP stdio server and through
`ax tool`, each in its own copy of test-smoke with its own HOME, then a comparison
of the replies and of what ax recorded.

Usage: parity.py <ax-binary> <scratch-dir>
"""
import json, os, re, shutil, sqlite3, subprocess, sys

AX = os.path.abspath(sys.argv[1])
W = os.path.abspath(sys.argv[2])
HERE = os.path.dirname(os.path.abspath(__file__))
REPO = subprocess.check_output(["git", "-C", HERE, "rev-parse", "--show-toplevel"], text=True).strip()
CHAT = "parity-chat"

# One agent turn, as an MCP client sends it.
TURN = [
    ("ax_preflight", {"prompt": "How does the Dashboard render?"}),
    ("ax_explore", {"query": "dashboard render"}),
    ("ax_explore", {"query": "dashboard render"}),          # repeated: reuse cache
    ("ax_search", {"query": "Dashboard"}),
    ("ax_node", {"symbol": "Dashboard"}),
    ("ax_remember", {"body": "Dashboard renders cards from props", "title": "Dashboard render", "triggers": ["dashboard-render"]}),
    ("ax_recall", {"cue": "dashboard-render"}),
    ("ax_session", {"action": "add", "facts": ["Dashboard is a React component"]}),
    ("ax_preflight", {"prompt": "Now add a loading state"}),  # second turn: bodies not resent
]


def setup(name):
    root = os.path.join(W, name)
    shutil.rmtree(root, ignore_errors=True)
    os.makedirs(os.path.join(root, "home"))
    proj = os.path.join(root, "proj")
    shutil.copytree(os.path.join(REPO, "test-smoke"), proj)
    env = dict(os.environ, HOME=os.path.join(root, "home"), AX_HOME_DIR=os.path.join(root, "home"),
               AX_USAGE_DB=os.path.join(root, "home", ".ax", "usage.db"), AX_TELEMETRY="0",
               AX_NO_UPDATE_CHECK="1", AX_AGENT="claude", AX_NO_SPINNER="1")
    for k in ("AX_SESSION", "CLAUDECODE"):
        env.pop(k, None)
    run = lambda *a: subprocess.run(a, cwd=proj, env=env, capture_output=True, text=True)
    run("git", "init", "-q", ".")
    run("git", "add", "-A")
    run("git", "-c", "user.email=t@t", "-c", "user.name=t", "commit", "-qm", "init")
    run(AX, "init")
    run(AX, "index")
    return proj, env


class Mcp:
    def __init__(self, proj, env):
        self.p = subprocess.Popen([AX, "serve", "--mcp", "--path", proj], cwd=proj, env=env,
                                  stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                                  stderr=subprocess.DEVNULL, text=True)
        self.n = 0
        self.req("initialize", {"protocolVersion": "2025-06-18", "capabilities": {},
                                "clientInfo": {"name": "parity-client", "version": "1"}})
        self.p.stdin.write(json.dumps({"jsonrpc": "2.0", "method": "notifications/initialized"}) + "\n")
        self.p.stdin.flush()

    def req(self, method, params):
        self.n += 1
        self.p.stdin.write(json.dumps({"jsonrpc": "2.0", "id": self.n, "method": method, "params": params}) + "\n")
        self.p.stdin.flush()
        while True:
            line = self.p.stdout.readline()
            if not line:
                raise RuntimeError("MCP server closed")
            msg = json.loads(line)
            if msg.get("id") == self.n:
                return msg

    def call(self, name, args):
        msg = self.req("tools/call", {"name": name, "arguments": dict(args, session=CHAT)})
        if "error" in msg:
            return True, msg["error"].get("message", "")
        r = msg["result"]
        return bool(r.get("isError")), "\n".join(c.get("text", "") for c in r.get("content", []))

    def close(self):
        self.p.stdin.close()
        self.p.wait(timeout=60)


def cli_call(proj, env, name, args):
    p = subprocess.run([AX, "tool", name, "--session", CHAT, "--json", "--args", json.dumps(args)],
                       cwd=proj, env=env, capture_output=True, text=True)
    try:
        r = json.loads(p.stdout)
    except ValueError:
        return True, (p.stdout + p.stderr).strip()
    return bool(r.get("isError")), "\n".join(c.get("text", "") for c in r.get("content", []))


STALE_BANNER = re.compile(r"⚠️ Some files referenced below were edited since the last index sync.*?The rest of this response is fresh\.\n", re.S)
STALE_FOOTER = re.compile(r"\n*\(Note: \d+ file\(s\) elsewhere in this project are pending index sync[^)]*\)")


def norm(text):
    # The MCP server's file watcher adds staleness notes, a "files pending sync" list
    # and marks working notes stale when it re-indexes; a one-shot CLI process has no
    # watcher (`ax sync` does that work). Only those watcher lines are masked.
    text = STALE_FOOTER.sub("", STALE_BANNER.sub("", text))
    text = re.sub(r"\n\d+ files pending sync; call `ax_status` for details\.(\n- [^\n]*)*", "", text)
    text = text.replace("stale=true>", "stale=<watcher>>").replace("stale=false>", "stale=<watcher>>")
    text = re.sub(re.escape(W) + r"/(mcp|cli)/", "<w>/", text)
    text = re.sub(r"[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}", "<uuid>", text)
    text = re.sub(r"(tokens|tok)=\d+", r"\1=<n>", text)
    text = re.sub(r"(axs|cc|trn|turn|mem|ctx)[_-][0-9a-f]{6,}", r"\1_<id>", text)
    text = re.sub(r"\b[0-9a-f]{12,64}\b", "<hash>", text)
    text = re.sub(r"\d+(\.\d+)?\s?(ms|s)\b", "<t>", text)
    text = re.sub(r"\d{4}-\d{2}-\d{2}[T ][\d:.]+Z?", "<ts>", text)
    text = re.sub(r"\b\d{10,13}\b", "<ts>", text)
    text = re.sub(r"(duration|elapsed|age|took)[^\n,;)]*", r"\1 <t>", text)
    return text.strip()


def rows(env, proj):
    out = {}
    c = sqlite3.connect(env["AX_USAGE_DB"])
    q = lambda sql: c.execute(sql).fetchall()
    out["call log (tool, transport, session)"] = q("SELECT tool, transport, session_id FROM mcp_call_log WHERE tool NOT IN ('ax_index') ORDER BY id")
    out["session events per tool"] = q(f"SELECT tool, count(*) FROM mcp_session_index WHERE session_id='{CHAT}' GROUP BY tool ORDER BY tool")
    out["session registry"] = q(f"SELECT session_id, status FROM ax_session WHERE session_id='{CHAT}'")
    pc = sqlite3.connect(os.path.join(proj, ".ax", "ax.db"))
    out["memories (non-policy) kinds"] = pc.execute(
        "SELECT kind, title FROM memories WHERE source NOT LIKE 'policy%' AND kind <> 'turn' ORDER BY title").fetchall()
    out["working-context notes"] = q(f"SELECT count(*) FROM ax_working_context WHERE session_id='{CHAT}'") if \
        q("SELECT name FROM sqlite_master WHERE name='ax_working_context'") else "n/a"
    return out


def main():
    os.makedirs(W, exist_ok=True)
    mproj, menv = setup("mcp")
    cproj, cenv = setup("cli")

    print("## A. One agent turn, MCP stdio server vs `ax tool`\n")
    mcp = Mcp(mproj, menv)
    same = 0
    for name, args in TURN:
        m_err, m_txt = mcp.call(name, args)
        c_err, c_txt = cli_call(cproj, cenv, name, args)
        equal = (m_err == c_err) and norm(m_txt) == norm(c_txt)
        same += equal
        tag = "cache hit" if "[ax cache hit]" in c_txt else ""
        print(f"{'SAME' if equal else 'DIFF'}  {name:<14} mcp={len(m_txt):>5} chars  cli={len(c_txt):>5} chars  {tag}")
        if not equal:
            ml, cl = norm(m_txt).splitlines(), norm(c_txt).splitlines()
            for i, (a, b) in enumerate(zip(ml, cl)):
                if a != b:
                    print(f"      first difference, line {i + 1}:\n        mcp: {a[:150]}\n        cli: {b[:150]}")
                    break
            else:
                print(f"      lines: mcp {len(ml)} vs cli {len(cl)}")
    print(f"\n{same}/{len(TURN)} replies identical after normalising ids and timings.\n")

    print("## B. What ax recorded\n")
    mcp.close()
    mr, cr = rows(menv, mproj), rows(cenv, cproj)
    for key in mr:
        print(f"-- {key}")
        print(f"   mcp: {mr[key]}")
        print(f"   cli: {cr[key]}")

    print("\n## C. Every tool in tools/list, called with {} through both\n")
    mcp = Mcp(mproj, menv)
    tools = [t["name"] for t in mcp.req("tools/list", {})["result"]["tools"]]
    skip = {"ax_index", "ax_sync", "ax_offline"}  # rebuild/spool side effects; covered by A and the CLI commands
    agree = 0
    lines = []
    for name in tools:
        if name in skip:
            lines.append(f"  skip  {name}")
            continue
        m_err, m_txt = mcp.call(name, {})
        c_err, c_txt = cli_call(cproj, cenv, name, {})
        ok = m_err == c_err
        agree += ok
        detail = ""
        if norm(m_txt) != norm(c_txt):
            ml, cl = norm(m_txt).splitlines(), norm(c_txt).splitlines()
            first = next((i for i, (a, b) in enumerate(zip(ml, cl)) if a != b), min(len(ml), len(cl)))
            a = ml[first] if first < len(ml) else "<end>"
            b = cl[first] if first < len(cl) else "<end>"
            detail = f"  text differs at line {first + 1}: mcp «{a[:70]}» cli «{b[:70]}»"
        lines.append(f"  {'SAME' if ok else 'DIFF'}  {name:<28} {'error' if m_err else 'ok':<5} / {'error' if c_err else 'ok'}{detail}")
    mcp.close()
    print("\n".join(lines))
    print(f"\n{agree}/{len(tools) - len(skip & set(tools))} tools give the same ok/error outcome through MCP and `ax tool`; {len(tools)} tools listed.")


if __name__ == "__main__":
    main()
