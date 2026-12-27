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
