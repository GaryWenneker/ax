#!/usr/bin/env python3
"""EXPERIMENT, not for main: does a run's process tree go on Windows, and do the tests see it?

Runs on a Windows runner. It builds two test programs of ax-orchestrator and
then, one part after the other:

  A  what the check on main sees: `ps -eo stat=,args=` with the process up.
  B  the two tests (f01, f11) many times, side by side, alone and beside busy
     processes: how many fail, and which process was left.
  C  the start race in the product: a process that starts a child before it is
     put in its job object. Many starts, alone and beside busy processes, with
     a late assignment as the control that must leave processes.
  D  the two tests with the job object left out: they must fail.

Every copy of a test gets its own marker, so copies do not see each other.
"""
from __future__ import annotations

import argparse
import collections
import json
import os
import re
import subprocess
import sys
import tempfile
import threading
import time
from concurrent.futures import ThreadPoolExecutor

F01 = "f01_a_host_killed_mid_run_leaves_unknown_outcome_and_runs_nothing_again"
F11 = "f11_the_kill_switch_stops_runs_and_says_why"
BUSY = "x = 1\nwhile True:\n    x = (x * 1103515245 + 12345) % 2147483648\n"
WRITER = ("import os, sys\npath = sys.argv[1]\nblock = os.urandom(1 << 20)\n"
          "while True:\n    with open(path, 'wb') as f:\n        for _ in range(64):\n            f.write(block)\n"
          "        f.flush()\n        os.fsync(f.fileno())\n")


def say(text: str) -> None:
    print(text, flush=True)


class Load:
    """Busy processes beside a measurement."""

    def __init__(self, cpu: int, disk: int) -> None:
        self.cpu, self.disk = cpu, disk
        self.procs: list[subprocess.Popen] = []
        self.files: list[str] = []

    def __enter__(self) -> "Load":
        for _ in range(self.cpu):
            self.procs.append(subprocess.Popen([sys.executable, "-c", BUSY]))
        for index in range(self.disk):
            path = os.path.join(tempfile.gettempdir(), f"ax-load-{os.getpid()}-{index}.bin")
            self.files.append(path)
            self.procs.append(subprocess.Popen([sys.executable, "-c", WRITER, path]))
        if self.procs:
            time.sleep(1.5)
        return self

    def __exit__(self, *_: object) -> None:
        for proc in self.procs:
            proc.kill()
        for proc in self.procs:
            proc.wait()
        for path in self.files:
            try:
                os.remove(path)
            except OSError:
                pass


def build() -> dict[str, str]:
    done = subprocess.run(
        ["cargo", "test", "--locked", "-p", "ax-orchestrator", "--test", "failure_suite", "--test", "zz_alive_probe",
         "--no-run", "--message-format", "json"], stdout=subprocess.PIPE, text=True, encoding="utf-8")
    if done.returncode != 0:
        raise SystemExit(f"the build failed: {done.returncode}")
    found = {}
    for line in done.stdout.splitlines():
        try:
            row = json.loads(line)
        except ValueError:
            continue
        if row.get("reason") == "compiler-artifact" and row.get("executable") and row["profile"]["test"]:
            found[row["target"]["name"]] = row["executable"]
    return found


COUNTER = iter(range(10_000_000))
LOCK = threading.Lock()


def suffix() -> str:
    with LOCK:
        return f"{next(COUNTER):06d}"


def run_test(program: str, test: str, extra: dict[str, str], limit: float = 90) -> tuple[bool, float, str]:
    env = dict(os.environ, AX_PROBE_MARKER=suffix(), **extra)
    begun = time.monotonic()
    try:
        done = subprocess.run([program, "--exact", test, "--nocapture"], env=env, stdout=subprocess.PIPE,
                              stderr=subprocess.STDOUT, timeout=limit, cwd="crates/ax-orchestrator")
        text = done.stdout.decode("utf-8", "replace")
        return done.returncode == 0, time.monotonic() - begun, text
    except subprocess.TimeoutExpired as error:
        return False, time.monotonic() - begun, "TIMEOUT\n" + (error.stdout or b"").decode("utf-8", "replace")


def many(program: str, label: str, seconds: float, workers: int, extra: dict[str, str]) -> None:
    """f01 and f11 in turn, `workers` at a time, for `seconds`."""
    end = time.monotonic() + seconds
    rows: list[tuple[str, bool, float, str]] = []

    def lane(index: int) -> None:
        turn = index
        while time.monotonic() < end:
            test = (F01, F11)[turn % 2]
            turn += 1
            ok, took, text = run_test(program, test, extra)
            rows.append((test[:3], ok, took, text))

    with ThreadPoolExecutor(workers) as pool:
        list(pool.map(lane, range(workers)))
    for name in ("f01", "f11"):
        mine = [row for row in rows if row[0] == name]
        failed = [row for row in mine if not row[1]]
        times = sorted(row[2] for row in mine) or [0.0]
        up = collections.Counter(m for row in mine for m in re.findall(r"PROBE at_running (\S+)", row[3]))
        left = [int(m) for row in mine for m in re.findall(r"PROBE strict_left=(\d+)", row[3])]
        gone = [int(m) for row in mine for m in re.findall(r"PROBE gone_after_ms=(\d+)", row[3])]
        say(f"RESULT {label} {name}: runs={len(mine)} failed={len(failed)} "
            f"time median={times[len(times) // 2]:.1f}s max={times[-1]:.1f}s | process at state Running: {dict(up)} | "
            f"looks at the assertion with processes left: {sum(1 for n in left if n)} of {len(left)} | "
            f"ms until gone, max: {max(gone) if gone else '-'}")
        for row in failed[:4]:
            lines = [line for line in row[3].splitlines() if re.search(r"panicked|timed out|left:|right:|PROBE|TIMEOUT", line)]
            say("    failed: " + " | ".join(line.strip()[:260] for line in lines[:8]))


def race(program: str, label: str, seconds: int, workers: int, late_ms: int) -> None:
    """The product's start: spawn, then put the process in its job."""
    totals = collections.Counter()
    assign: list[int] = []
    shown = 0

    def lane(_: int) -> str:
        env = dict(os.environ, AX_PROBE_MARKER=suffix(), AX_PROBE_SECONDS=str(seconds), AX_PROBE_LATE_MS=str(late_ms))
        done = subprocess.run([program, "--exact", "start_race", "--nocapture", "--ignored"], env=env, timeout=1500,
                              stdout=subprocess.PIPE, stderr=subprocess.STDOUT)
        return done.stdout.decode("utf-8", "replace")

    with ThreadPoolExecutor(workers) as pool:
        texts = list(pool.map(lane, range(workers)))
    for text in texts:
        for m in re.finditer(r"PROBE round .*?assign_us=(\d+) .*?left=(\d+)(.*)", text):
            totals["starts"] += 1
            assign.append(int(m.group(1)))
            if int(m.group(2)):
                totals["left a process"] += 1
                if shown < 5:
                    shown += 1
                    say("    left: " + m.group(0)[:300])
        for m in re.finditer(r"(panicked.*|PROBE never up.*)", text):
            totals["other"] += 1
            if totals["other"] <= 3:
                say("    other: " + m.group(0)[:300])
    assign.sort()
    pick = lambda q: assign[min(len(assign) - 1, int(len(assign) * q))] if assign else -1
    say(f"RESULT {label}: starts={totals['starts']} left a process={totals['left a process']} other={totals['other']} | "
        f"spawn to assignment, us: median={pick(0.5)} p99={pick(0.99)} max={pick(1.0)}")


def part_tests(suite: str, seconds: int) -> int:
    say("=== B: the two tests, many times")
    for label, cpu, disk in (("alone", 0, 0), ("beside 4 busy and 2 writing", 4, 2), ("beside 8 busy and 4 writing", 8, 4)):
        with Load(cpu, disk):
            many(suite, f"B {label}", seconds, 4, {})
    return 0


def part_race(probe: str, seconds: int) -> int:
    say("=== C: the start race in the product")
    race(probe, "C control: assigned 300 ms late", 5, 4, 300)
    for label, cpu, disk in (("alone", 0, 0), ("beside 4 busy and 2 writing", 4, 2), ("beside 12 busy and 4 writing", 12, 4)):
        with Load(cpu, disk):
            race(probe, f"C {label}", seconds, 8, 0)
    return 0


def main() -> int:
    parser = argparse.ArgumentParser()
    parser.add_argument("--part", choices=("seen", "tests", "race"), required=True)
    parser.add_argument("--seconds", type=int, default=100)
    args = parser.parse_args()
    say(subprocess.run(["rustc", "--version"], capture_output=True, text=True).stdout.strip())
    begun = time.monotonic()
    programs = build()
    say(f"built in {time.monotonic() - begun:.0f} s: {programs}")
    suite, probe = programs["failure_suite"], programs["zz_alive_probe"]

    if args.part == "tests":
        return part_tests(suite, args.seconds)
    if args.part == "race":
        return part_race(probe, args.seconds)

    say("=== A: what main's check sees while the process is up")
    done = subprocess.run([probe, "--exact", "what_ps_sees", "--nocapture", "--ignored"], stdout=subprocess.PIPE,
                          stderr=subprocess.STDOUT, env=dict(os.environ, AX_PROBE_MARKER=suffix()), timeout=120)
    for line in done.stdout.decode("utf-8", "replace").splitlines():
        if "PROBE" in line or "test result" in line or "panicked" in line:
            say("    " + line[:400])

    say("=== D: the two tests with the job object left out (they must fail)")
    many(suite, "D no job object", 25, 4, {"AX_PROBE_NO_JOB": "1"})
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
