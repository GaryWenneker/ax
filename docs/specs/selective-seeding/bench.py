#!/usr/bin/env python3
"""Preflight latency and context size per seeding profile.

Runs `ax preflight --json` against throwaway projects under an isolated HOME,
so the machine's own ~/.ax and IDE configs are never touched.

    python3 docs/specs/selective-seeding/bench.py --ax ~/.local/bin/ax --runs 60
    python3 docs/specs/selective-seeding/bench.py --profiles legacy   # a binary without profiles

Prints one row per profile: p50/p95/p99 wall time (ms), inject bytes, and the
number of rules and skills preflight returned. `--concurrency N` runs N
preflights at the same time against the same project.
"""

import argparse
import concurrent.futures
import json
import os
import shutil
import statistics
import subprocess
import tempfile
import time

PROMPTS = [
    "fix the failing test in the parser",
    "add a docker image build step and a kubernetes deployment",
    "refactor the css design tokens of the settings page",
    "review this pull request for security issues",
]


def pct(values, p):
    if not values:
        return float("nan")
    values = sorted(values)
    k = (len(values) - 1) * p / 100
    lo, hi = int(k), min(int(k) + 1, len(values) - 1)
    return values[lo] + (values[hi] - values[lo]) * (k - lo)


def make_project(ax, base, profile, env):
    root = os.path.join(base, f"proj-{profile}")
    os.makedirs(root)
    with open(os.path.join(root, "main.rs"), "w") as f:
        f.write("fn main() { println!(\"hi\"); }\n")
    subprocess.run(["git", "init", "-q", root], check=True, env=env)
    args = [ax, "init", root]
    if profile != "legacy":
        args += ["--profile", profile, "--non-interactive"]
    subprocess.run(args, stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL,
                   stderr=subprocess.DEVNULL, check=True, env=env)
    return root


def one(ax, root, prompt, env):
    start = time.perf_counter()
    out = subprocess.run([ax, "preflight", "--json", "--path", root, "--prompt", prompt],
                         capture_output=True, env=env)
    ms = (time.perf_counter() - start) * 1000
    try:
        data = json.loads(out.stdout or b"{}")
    except json.JSONDecodeError:
        data = {}
    inject = data.get("inject") or ""
    rules = data.get("rules") or []
    skills = data.get("skills") or []
    return ms, len(inject.encode()), len(rules), len(skills)


def bench(ax, root, runs, concurrency, env):
    jobs = [PROMPTS[i % len(PROMPTS)] for i in range(runs)]
    with concurrent.futures.ThreadPoolExecutor(max_workers=concurrency) as pool:
        rows = list(pool.map(lambda p: one(ax, root, p, env), jobs))
    ms = [r[0] for r in rows[2:]] or [r[0] for r in rows]  # drop warm-up
    return {
        "p50": pct(ms, 50), "p95": pct(ms, 95), "p99": pct(ms, 99),
        "inject_bytes": statistics.median(r[1] for r in rows),
        "rules": max(r[2] for r in rows), "skills": max(r[3] for r in rows),
    }


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--ax", default=os.path.expanduser("~/.local/bin/ax"))
    ap.add_argument("--runs", type=int, default=60)
    ap.add_argument("--concurrency", type=int, default=1)
    ap.add_argument("--profiles", default="clean,recommended,full")
    args = ap.parse_args()
    base = tempfile.mkdtemp(prefix="ax-seed-bench-")
    env = dict(os.environ, HOME=os.path.join(base, "home"), AX_SKIP_PROJECT_INIT="1",
               AX_NO_BANNER="1", NO_COLOR="1")
    os.makedirs(env["HOME"])
    try:
        print(f"{'profile':<12} {'conc':>4} {'p50 ms':>8} {'p95 ms':>8} {'p99 ms':>8} "
              f"{'inject B':>9} {'rules':>6} {'skills':>6}")
        for profile in args.profiles.split(","):
            root = make_project(args.ax, base, profile, env)
            r = bench(args.ax, root, args.runs, args.concurrency, env)
            print(f"{profile:<12} {args.concurrency:>4} {r['p50']:>8.1f} {r['p95']:>8.1f} "
                  f"{r['p99']:>8.1f} {r['inject_bytes']:>9.0f} {r['rules']:>6} {r['skills']:>6}")
    finally:
        shutil.rmtree(base, ignore_errors=True)


if __name__ == "__main__":
    main()
