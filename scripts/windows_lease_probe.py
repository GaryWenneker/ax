#!/usr/bin/env python3
"""EXPERIMENT ONLY, not for `main`: how close the lease test comes to losing its lease.

`a_slow_context_keeps_the_lease_and_nothing_blocks` failed in five Windows CI
jobs in December 2026 with `StaleWorker`: the run lost its 800 ms lease. This
runs the test many times with that lease and with a longer one, alone and
beside busy processes, and reports how little of the lease was ever left and
how long the slowest round of the test's own loop took.

    python scripts/windows_lease_probe.py --runs 60
"""

from __future__ import annotations

import argparse
import json
import os
import re
import statistics
import subprocess
import sys
import tempfile
import threading
import time
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
CRATE = ROOT / "crates" / "ax-orchestrator"
TEST = "a_slow_context_keeps_the_lease_and_nothing_blocks"
PROBE = re.compile(r"PROBE lease_ms=(\d+) least_left_ms=(-?\d+) slowest_round_ms=(\d+) taken=(\d+)")
OUTCOME = re.compile(r"PROBE outcome=(\S+)")

CPU_HOG = "while True: pass"
# Writes and flushes 4 MB over and over in the folder the tests keep their databases in.
DISK_HOG = (
    "import os, sys, tempfile\n"
    "block = os.urandom(4 << 20)\n"
    "with tempfile.NamedTemporaryFile(dir=tempfile.gettempdir(), prefix='lease-probe-') as f:\n"
    "    while True:\n"
    "        f.seek(0); f.write(block); f.flush(); os.fsync(f.fileno())\n"
)


def log(*parts: object) -> None:
    print(*parts, flush=True)


def build(release: bool) -> str:
    command = ["cargo", "test", "--locked", "--no-run", "--message-format=json", "-p", "ax-orchestrator",
               "--test", "process"]
    if release:
        command.insert(2, "--release")
    log("+", " ".join(command))
    proc = subprocess.Popen(command, cwd=ROOT, stdout=subprocess.PIPE)
    found = ""
    assert proc.stdout is not None
    for raw in proc.stdout:
        try:
            message = json.loads(raw.decode("utf-8", "replace"))
        except ValueError:
            continue
        if message.get("reason") == "compiler-artifact" and message.get("executable") \
                and message.get("target", {}).get("name") == "process":
            found = message["executable"]
    if proc.wait() != 0 or not found:
        sys.exit("the build failed")
    return found


def one(executable: str, lease: int) -> dict:
    started = time.monotonic()
    try:
        done = subprocess.run([executable, TEST, "--exact", "--nocapture"], cwd=CRATE,
                              env=dict(os.environ, AX_PROBE_LEASE_MS=str(lease)),
                              stdout=subprocess.PIPE, stderr=subprocess.STDOUT, timeout=300)
        code, text = done.returncode, done.stdout.decode("utf-8", "replace")
    except subprocess.TimeoutExpired as error:
        code, text = -1, (error.stdout or b"").decode("utf-8", "replace")
    probe, outcome = PROBE.search(text), OUTCOME.search(text)
    return {
        "code": code,
        "seconds": time.monotonic() - started,
        "left": int(probe[2]) if probe else None,
        "slowest": int(probe[3]) if probe else None,
        "taken": int(probe[4]) if probe else None,
        "outcome": outcome[1] if outcome else "no-outcome-line",
        "tail": text[-600:],
    }


def spread(values: list[float]) -> str:
    if not values:
        return "none"
    ordered = sorted(values)
    low = ordered[max(0, int(len(ordered) * 0.05) - 1)]
    high = ordered[min(len(ordered) - 1, int(len(ordered) * 0.95))]
    return (f"min {ordered[0]:.0f} / 5% {low:.0f} / median {statistics.median(ordered):.0f} / "
            f"95% {high:.0f} / max {ordered[-1]:.0f}")


def measure(executable: str, lease: int, runs: int, at_once: int, cpu: int, disk: int) -> None:
    busy = [subprocess.Popen([sys.executable, "-c", CPU_HOG]) for _ in range(cpu)]
    busy += [subprocess.Popen([sys.executable, "-c", DISK_HOG]) for _ in range(disk)]
    results: list[dict] = []
    lock = threading.Lock()
    left = [runs]

    def work() -> None:
        while True:
            with lock:
                if left[0] <= 0:
                    return
                left[0] -= 1
            result = one(executable, lease)
            with lock:
                results.append(result)

    started = time.monotonic()
    try:
        threads = [threading.Thread(target=work) for _ in range(at_once)]
        for thread in threads:
            thread.start()
        for thread in threads:
            thread.join()
    finally:
        for proc in busy:
            proc.kill()
        for proc in busy:
            proc.wait()
    failed = [r for r in results if r["code"] != 0]
    outcomes: dict[str, int] = {}
    for result in results:
        outcomes[result["outcome"]] = outcomes.get(result["outcome"], 0) + 1
    log(f"\n== lease {lease} ms, {cpu} busy + {disk} writing processes, {at_once} tests at once: "
        f"{len(results)} runs in {time.monotonic() - started:.0f} s, {len(failed)} failed")
    log(f"   outcomes: {outcomes}")
    log(f"   least of the lease ever left, ms:  {spread([r['left'] for r in results if r['left'] is not None])}")
    log(f"   slowest round of the 60 ms loop, ms: {spread([r['slowest'] for r in results if r['slowest'] is not None])}")
    log(f"   test time, s: {spread([r['seconds'] for r in results])}")
    for result in failed[:3]:
        log("   --- a failed run ends with:")
        for line in result["tail"].splitlines()[-8:]:
            log("      " + line[:220])


def main() -> None:
    parser = argparse.ArgumentParser()
    parser.add_argument("--runs", type=int, default=60, help="runs with the 800 ms lease, per load; half for the long one")
    parser.add_argument("--long-lease", type=int, default=2400)
    parser.add_argument("--release", action="store_true", help="build with --release (local runs)")
    args = parser.parse_args()
    executable = build(args.release)
    log(f"test program: {executable}; temp folder: {tempfile.gettempdir()}; cpus: {os.cpu_count()}")
    for cpu, disk in ((0, 0), (4, 2), (8, 4)):
        measure(executable, 800, args.runs, 3, cpu, disk)
        measure(executable, args.long_lease, max(args.runs // 2, 1), 3, cpu, disk)


if __name__ == "__main__":
    main()
