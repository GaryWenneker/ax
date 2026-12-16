#!/usr/bin/env python3
"""Print every answer next to the truth, plus per-category metrics from grades.json."""
import json, os, sys, pathlib, re, collections

ROOT = pathlib.Path(os.environ.get("AX_E2E_DIR", pathlib.Path(__file__).parent))
run = sys.argv[1]
d = ROOT / "results" / run
qs = {q["id"]: q for q in json.loads((ROOT / "questions.json").read_text())}
recs = [json.loads(p.read_text()) for p in sorted(d.glob("*.json")) if p.name != "grades.json"]
grades_path = d / "grades.json"
grades = json.loads(grades_path.read_text()) if grades_path.exists() else {}

def toks(r):
    u = r["usage"] or {}
    return (u.get("input_tokens", 0) + u.get("cache_read_input_tokens", 0)
            + u.get("cache_creation_input_tokens", 0) + u.get("output_tokens", 0))

def ctx_hit(r):
    """Did any ax output (preflight/recall/history/...) contain the truth facts?"""
    q = qs[r["id"]]
    if q.get("negative"):
        return None
    text = " ".join(c.get("result_head", "") for c in r["ax_calls"]).lower()
    if not text:
        return False
    need = q["facts"]
    got = sum(1 for f in need if any(alt.lower() in text for alt in f.split("|")))
    return got >= max(1, len(need) // 2)

if "--show" in sys.argv:
    for r in recs:
        print(f"## {r['id']} [{r['arm']}] {r['wall_s']}s tok={toks(r)} ctx_hit={ctx_hit(r)}")
        print("Q:", r["q"]); print("T:", r["truth"])
        print("ax:", [c["tool"].replace("mcp__ax__", "") + f":{c['result_chars']}" for c in r["ax_calls"]])
        print("A:", r["answer"][:1500]); print()
    sys.exit()

rows = collections.defaultdict(lambda: collections.Counter())
lat = collections.defaultdict(list)
for r in recs:
    g = grades.get(f"{r['id']}-{r['arm']}", {})
    key = (r["cat"], r["arm"])
    c = rows[key]
    c["n"] += 1
    c["correct"] += g.get("correct", 0)
    c["partial"] += 1 if g.get("correct") == 0.5 else 0
    c["halluc"] += g.get("halluc", 0)
    c["tokens"] += toks(r)
    if r["arm"] == "ax":
        c["axused"] += 1 if r["ax_calls"] else 0
        c["ctxhit"] += 1 if ctx_hit(r) else 0
    lat[key].append(r["wall_s"])
print("| categorie | arm | vragen | juist | ax gebruikt | ax-context-hit | verzinsels | tokens gem. | latency gem. |")
print("|---|---|---|---|---|---|---|---|---|")
for (cat, arm), c in sorted(rows.items()):
    n = c["n"]
    print(f"| {cat} | {arm} | {n} | {c['correct']:g}/{n} | "
          f"{c['axused'] if arm=='ax' else '-'} | {c['ctxhit'] if arm=='ax' else '-'} | {c['halluc']} | "
          f"{c['tokens']//n:,} | {sum(lat[(cat,arm)])/n:.0f}s |")
