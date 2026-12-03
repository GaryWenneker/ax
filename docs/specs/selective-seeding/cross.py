#!/usr/bin/env python3
"""Same project, two binaries: is a preflight difference code or content?

    python3 docs/specs/selective-seeding/cross.py <old ax> <new ax>
"""
import sys, os, tempfile, shutil
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import bench
old, new = sys.argv[1], sys.argv[2]
base = tempfile.mkdtemp(prefix="ax-cross-")
env = dict(os.environ, HOME=os.path.join(base, "home"), AX_SKIP_PROJECT_INIT="1", AX_NO_BANNER="1", NO_COLOR="1")
os.makedirs(env["HOME"])
try:
    full = bench.make_project(new, base, "full", env)
    legacy = bench.make_project(old, base, "legacy", env)
    for label, ax, root in [("old bin / legacy proj", old, legacy), ("new bin / legacy proj", new, legacy),
                            ("old bin / full proj", old, full), ("new bin / full proj", new, full),
                            ("old bin / legacy proj", old, legacy), ("new bin / full proj", new, full)]:
        r = bench.bench(ax, root, 60, 1, env)
        print(f"{label:<24} p50 {r['p50']:6.1f} p95 {r['p95']:6.1f} inject {r['inject_bytes']:.0f} rules {r['rules']} skills {r['skills']}")
finally:
    shutil.rmtree(base, ignore_errors=True)
