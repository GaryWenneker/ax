#!/usr/bin/env python3
"""EXPERIMENT, not for main: do the restart tests lose their run's lease as well?

Runs them with main's 900 ms lease and with 2,700 ms, in turns on the same
machine, four at a time as the CI job does.
"""
from __future__ import annotations

import argparse
import collections
import os
import random
import re
import sys
import threading
import time
from concurrent.futures import ThreadPoolExecutor

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from windows_alive_load import Load, build, run_test, say

TESTS = {
    "graceful-retry": "a_graceful_restart_retries_the_running_node_and_the_approval_still_waits",
    "graceful-fail": "a_graceful_restart_fails_a_node_without_retries_with_the_reason",
    "crash": "after_a_crash_the_running_node_retries_and_the_approval_still_waits",
}
VARIANTS = {
    "900 ms (main)": {"AX_PROBE_LEASE_MS": "900"},
    "2700 ms": {"AX_PROBE_LEASE_MS": "2700"},
}
PLANS = {"restart": [(v, t) for v in VARIANTS for t in TESTS]}


def main() -> int:
    parser = argparse.ArgumentParser()
    parser.add_argument("--plan", choices=sorted(PLANS), required=True)
    parser.add_argument("--busy", type=int, default=0)
    parser.add_argument("--writing", type=int, default=0)
    parser.add_argument("--seconds", type=int, default=300)
    parser.add_argument("--workers", type=int, default=4)
    args = parser.parse_args()
    begun = time.monotonic()
    suite = build()["workflows_restart"]
    say(f"built in {time.monotonic() - begun:.0f} s")
    rows: list[tuple[str, str, bool, float, str]] = []
    waiting: list[tuple[str, str]] = []
    lock = threading.Lock()
    dice = random.Random(20261227)

    def take() -> tuple[str, str]:
        with lock:
            if not waiting:
                waiting.extend(PLANS[args.plan])
                dice.shuffle(waiting)
            return waiting.pop()

    end = time.monotonic() + args.seconds

    def lane(_: int) -> None:
        while time.monotonic() < end:
            variant, test = take()
            ok, took, text = run_test(suite, TESTS[test], VARIANTS[variant])
            rows.append((variant, test, ok, took, text))

    with Load(args.busy, args.writing), ThreadPoolExecutor(args.workers) as pool:
        list(pool.map(lane, range(args.workers)))
    label = f"{args.busy} busy, {args.writing} writing"
    for variant in VARIANTS:
        for test in TESTS:
            mine = [row for row in rows if row[0] == variant and row[1] == test]
            if not mine:
                continue
            failed = [row for row in mine if not row[2]]
            times = sorted(row[3] for row in mine)
            up = sorted(int(m) for row in mine for m in re.findall(r"PROBE up_after_ms=(\d+)", row[4]))
            left = [int(m) for row in mine for m in re.findall(r"PROBE strict_left=(\d+)", row[4])]
            why = collections.Counter()
            for row in failed:
                found = re.search(r"panicked at [^\n]*\n([^\n]*)(?:\n\s*left: ([^\n]*))?", row[4])
                why[" / ".join(p.strip()[:90] for p in found.groups() if p) if found else row[4][-120:]] += 1
            say(f"RESULT [{label}] {test} {variant}: runs={len(mine)} failed={len(failed)} "
                f"time median={times[len(times) // 2]:.1f}s max={times[-1]:.1f}s | "
                f"wait for the runtime, ms: median={up[len(up) // 2] if up else '-'} max={up[-1] if up else '-'} | "
                f"looks with processes left: {sum(1 for n in left if n)} of {len(left)} | why: {dict(why)}")
            for row in failed[:3]:
                for line in row[4].splitlines():
                    if re.search(r"PROBE (dump|run|schedule|a=)", line):
                        say("        " + line.strip()[:420])
                say("        --")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
