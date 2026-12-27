#!/usr/bin/env python3
"""EXPERIMENT, not for main: are f01, f11 and f08 as reliable as on main?

Runs main's version of the tests, the new one, and the new one with a longer
run lease, in turns on the same machine, four at a time as the CI job does.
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
    "f01": "f01_a_host_killed_mid_run_leaves_unknown_outcome_and_runs_nothing_again",
    "f08": "f08_two_hosts_one_leader_and_one_run_per_fire_time",
    "f11": "f11_the_kill_switch_stops_runs_and_says_why",
}
VARIANTS = {
    "main (900 ms, no wait)": {"AX_PROBE_OLD": "1", "AX_PROBE_LEASE_MS": "900"},
    "new, 900 ms": {"AX_PROBE_LEASE_MS": "900"},
    "new, 2700 ms": {"AX_PROBE_LEASE_MS": "2700"},
}
PLANS = {
    # f08 has no wait of its own, so main's version and "new, 900 ms" are the same test.
    "f01-f11": [(v, t) for v in VARIANTS for t in ("f01", "f11", "f11")],
    "f08": [(v, "f08") for v in ("main (900 ms, no wait)", "new, 2700 ms")],
}


def main() -> int:
    parser = argparse.ArgumentParser()
    parser.add_argument("--plan", choices=sorted(PLANS), required=True)
    parser.add_argument("--busy", type=int, default=0)
    parser.add_argument("--writing", type=int, default=0)
    parser.add_argument("--seconds", type=int, default=300)
    parser.add_argument("--workers", type=int, default=4)
    args = parser.parse_args()
    begun = time.monotonic()
    suite = build()["failure_suite"]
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
