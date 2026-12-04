import sqlite3, sys, glob, os
db, proj = sys.argv[1], sys.argv[2]
project_db = sys.argv[3] if len(sys.argv) > 3 else None
c = sqlite3.connect(db)
def q(title, sql):
    print(f"-- {title}")
    try:
        cur = c.execute(sql); cols=[d[0] for d in cur.description]; rows=cur.fetchall()
        print("   " + " | ".join(cols))
        for r in rows: print("   " + " | ".join("" if v is None else str(v) for v in r))
        if not rows: print("   (no rows)")
    except Exception as e: print("   ERROR", e)
q("Sessions registry (ax_session)", "SELECT session_id,status,source,agent,title FROM ax_session")
q("Turns registry (ax_session_turn)", "SELECT session_id,turn_id,seq,state,source FROM ax_session_turn")
q("Call log (mcp_call_log)", "SELECT id,tool,transport,ok,session_id FROM mcp_call_log ORDER BY id")
q("Session events (mcp_session_index)", "SELECT session_id,tool,count(*) AS n FROM mcp_session_index GROUP BY 1,2 ORDER BY min(id)")
q("Activity (ax_activity_event)", "SELECT operation,source,agent,session_id,turn_id FROM ax_activity_event ORDER BY timestamp_ms")
logs = sorted(glob.glob(os.path.join(proj, ".ax", "mcp-verbose-*.log")))
lines = [l for f in logs for l in open(f, errors="replace")]
tool = [l for l in lines if "inbound tool=" in l]
print(f"-- Verbose log: {len(tool)} inbound tool lines, {sum('session=' in l for l in tool)} carry session=")
for l in tool[:6]: print("   " + l.strip()[:220])
if project_db and os.path.exists(project_db):
    c = sqlite3.connect(project_db)
    q("Memory (project ax.db: memories written by CLI turns)",
      "SELECT kind, source, title, substr(replace(body, char(10), ' '), 1, 90) AS body FROM memories WHERE source NOT LIKE 'policy%' ORDER BY created_at")
