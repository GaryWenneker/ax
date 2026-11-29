import os, subprocess, sys, tempfile, time, statistics, json, shutil
S = sys.argv[1]
work = tempfile.mkdtemp()
home = os.path.join(work, "home"); proj = os.path.join(work, "proj")
os.makedirs(home); os.makedirs(os.path.join(proj, "src"))
for i in range(40):
    open(os.path.join(proj, "src", f"m{i}.rs"), "w").write(
        "".join(f"pub fn f{i}_{j}(x: u32) -> u32 {{ x + {j} }}\n// login session token handler {j}\n" for j in range(30)))
env = dict(os.environ, AX_HOME_DIR=home, HOME=home, AX_TELEMETRY="0", AX_NO_UPDATE_CHECK="1", AX_USAGE_DB=os.path.join(work, "usage.db"), AX_GLOBAL_DB=os.path.join(work, "global.db"))
def run(binary, *args, stdin=None):
    return subprocess.run([binary, *args], cwd=proj, env=env, capture_output=True, text=True, input=stdin, timeout=300)
r = run(os.path.join(S, "ax-without"), "init", "--yes") if "--yes" in run(os.path.join(S,"ax-without"),"init","--help").stdout else run(os.path.join(S, "ax-without"), "init")
r2 = run(os.path.join(S, "ax-without"), "index")
outs = {}
times = {"without": [], "with": []}
order = ["without", "with"] * 60
for name in order[:4]:  # warm-up
    run(os.path.join(S, f"ax-{name}"), "preflight", "--prompt", "fix the login session token handler", "--json")
for name in order:
    t = time.perf_counter()
    r = run(os.path.join(S, f"ax-{name}"), "preflight", "--prompt", "fix the login session token handler", "--json")
    times[name].append((time.perf_counter() - t) * 1000)
    outs.setdefault(name, r.stdout)
    if r.returncode != 0:
        print("preflight failed", name, r.stderr[-400:]); sys.exit(1)
def strip(text):
    v = json.loads(text)
    for k in ("session", "turn", "elapsedMs", "generatedAt", "durationMs", "timings", "chat"):
        v.pop(k, None)
    return v
same = strip(outs["without"]).keys() == strip(outs["with"]).keys()
for name in ("without", "with"):
    xs = sorted(times[name]); print(f"{name}: n={len(xs)} median={statistics.median(xs):.1f} ms p95={xs[int(len(xs)*0.95)-1]:.1f} ms")
m0, m1 = statistics.median(times["without"]), statistics.median(times["with"])
print(f"difference of medians: {100*(m1-m0)/m0:+.1f} %")
print("same top-level fields:", same, "| 'intelligence' field present with the feature:", "intelligence" in json.loads(outs["with"]))
shutil.rmtree(work)
