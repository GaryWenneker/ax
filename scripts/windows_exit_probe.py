#!/usr/bin/env python3
"""EXPERIMENT ONLY, not for main.

Measures two things on a Windows runner:

A. The restart tests of ax-orchestrator with the old process check (PowerShell
   and WMI) and the new one (read in the test's own process): how long each
   look at the process list takes and what it returns.

B. Whether a test process that has passed fails to exit. Test processes are
   started again and again, several at a time, each as nextest starts them
   (`<binary> <test> --exact --nocapture`). A process that is still there long
   after it should be gets its threads and stacks written down, then it is
   ended.

Everything goes to standard output and to the folder given by --out.
"""

from __future__ import annotations

import argparse
import collections
import itertools
import json
import os
import random
import re
import shutil
import statistics
import subprocess
import sys
import tempfile
import threading
import time
from pathlib import Path

WINDOWS = os.name == "nt"
ROOT = Path(__file__).resolve().parents[1]
CRATE = ROOT / "crates" / "ax-orchestrator"

RESTART_TESTS = [
    "a_graceful_restart_retries_the_running_node_and_the_approval_still_waits",
    "a_graceful_restart_fails_a_node_without_retries_with_the_reason",
    "after_a_crash_the_running_node_retries_and_the_approval_still_waits",
]

# Probe test -> how often it is run, relative to the others.
PROBE_WEIGHTS = {
    "p1_small_pool_left_open": 8,
    "p2_small_pool_closed": 8,
    "p3_two_wal_pools_left_open": 8,
    "p4_two_wal_pools_closed": 8,
    "p5_sixteen_threads_end_with_the_test": 4,
    "p6_nothing": 4,
    "p7_sixteen_connections_left_open": 12,
    "p8_sixteen_connections_closed": 8,
}
# All schema tests together.
SCHEMA_WEIGHT = 40

print_lock = threading.Lock()


def log(*parts: object) -> None:
    with print_lock:
        print(*parts, flush=True)


def run_text(args: list[str], timeout: float) -> str:
    """Output of a helper command, or a line that says why there is none."""
    try:
        done = subprocess.run(
            args,
            stdin=subprocess.DEVNULL,
            stdout=subprocess.PIPE,
            stderr=subprocess.STDOUT,
            timeout=timeout,
        )
        return done.stdout.decode("utf-8", "replace") + f"\n[exit {done.returncode}]"
    except subprocess.TimeoutExpired as error:
        text = (error.stdout or b"").decode("utf-8", "replace")
        return text + f"\n[no answer after {timeout:.0f} s: {args[0]}]"
    except OSError as error:
        return f"[cannot run {args[0]}: {error}]"


def build(release: bool) -> dict[str, str]:
    """Build the three test binaries; return test target name -> executable."""
    command = [
        "cargo", "test", "--locked", "--no-run", "--message-format=json",
        "-p", "ax-orchestrator",
        "--test", "schema", "--test", "workflows_restart", "--test", "zz_exit_probe",
    ]
    if release:
        command.insert(2, "--release")
    log("+", " ".join(command))
    proc = subprocess.Popen(command, cwd=ROOT, stdout=subprocess.PIPE)
    found: dict[str, str] = {}
    assert proc.stdout is not None
    for raw in proc.stdout:
        try:
            message = json.loads(raw.decode("utf-8", "replace"))
        except ValueError:
            continue
        if message.get("reason") != "compiler-artifact" or not message.get("executable"):
            continue
        if message.get("profile", {}).get("test"):
            found[message["target"]["name"]] = message["executable"]
    if proc.wait() != 0:
        sys.exit("the build failed")
    for name in ("schema", "workflows_restart", "zz_exit_probe"):
        if name not in found:
            sys.exit(f"no executable for test target {name}: {found}")
        log(f"built {name}: {found[name]}")
    return found


def list_tests(executable: str) -> list[str]:
    done = subprocess.run(
        [executable, "--list", "--format", "terse"],
        stdout=subprocess.PIPE, stderr=subprocess.STDOUT, timeout=120, cwd=CRATE,
    )
    names = []
    for line in done.stdout.decode("utf-8", "replace").splitlines():
        if line.endswith(": test"):
            names.append(line[: -len(": test")])
    return names


class Outcome:
    def __init__(self) -> None:
        self.code: int | None = None
        self.hung = False
        self.unkillable = False
        self.elapsed = 0.0
        self.result_at: float | None = None
        self.output = ""


def run_one(executable: str, test: str, timeout: float, env: dict[str, str] | None = None,
            on_hang=None) -> Outcome:
    """Run one test in its own process, as nextest does."""
    outcome = Outcome()
    started = time.monotonic()
    proc = subprocess.Popen(
        [executable, test, "--exact", "--nocapture"],
        stdin=subprocess.DEVNULL, stdout=subprocess.PIPE, stderr=subprocess.STDOUT,
        cwd=CRATE, env=env,
    )
    chunks: list[bytes] = []
    seen: list[float] = []

    def read() -> None:
        assert proc.stdout is not None
        tail = b""
        while True:
            data = proc.stdout.read1(65536)
            if not data:
                return
            chunks.append(data)
            if not seen:
                tail = (tail + data)[-131072:]
                if b"test result:" in tail:
                    seen.append(time.monotonic() - started)

    reader = threading.Thread(target=read, daemon=True)
    reader.start()
    try:
        outcome.code = proc.wait(timeout=timeout)
    except subprocess.TimeoutExpired:
        outcome.hung = True
        if on_hang is not None:
            try:
                on_hang(proc, b"".join(chunks), seen[0] if seen else None)
            except Exception as error:  # the run goes on whatever the capture does
                log(f"capture failed: {error!r}")
        proc.kill()
        try:
            outcome.code = proc.wait(timeout=30)
        except subprocess.TimeoutExpired:
            outcome.unkillable = True
    outcome.elapsed = time.monotonic() - started
    reader.join(timeout=5)
    outcome.result_at = seen[0] if seen else None
    outcome.output = b"".join(chunks).decode("utf-8", "replace")
    return outcome


# --------------------------------------------------------------------------
# What a process that stays looks like.

def find_cdb() -> str | None:
    candidates = [
        r"C:\Program Files (x86)\Windows Kits\10\Debuggers\x64\cdb.exe",
        r"C:\Program Files\Windows Kits\10\Debuggers\x64\cdb.exe",
    ]
    for candidate in candidates:
        if os.path.exists(candidate):
            return candidate
    return shutil.which("cdb")


class Capture:
    def __init__(self, out: Path, symbols: list[str], limit: int, dumps: int) -> None:
        self.out = out
        self.limit = limit
        self.dumps = dumps
        self.count = 0
        self.lock = threading.Lock()
        self.cdb = find_cdb() if WINDOWS else None
        self.symbol_path = ";".join(
            [r"srv*C:\symcache*https://msdl.microsoft.com/download/symbols", *symbols]
        )
        if WINDOWS and self.cdb is None:
            log("cdb not found; trying to install the Windows debuggers with choco")
            log(run_text(["choco", "install", "windbg", "-y", "--no-progress"], 900)[-3000:])
            self.cdb = find_cdb()
        log(f"cdb: {self.cdb}")

    def take(self, label: str, proc: subprocess.Popen, output: bytes, result_at: float | None) -> None:
        with self.lock:
            self.count += 1
            number = self.count
            if number > self.limit:
                log(f"=== STAYED {number} {label} pid={proc.pid} result_at={result_at} (not captured: limit reached)")
                return
            parts = [
                f"=== STAYED {number} {label} pid={proc.pid} "
                f"'test result' printed after {result_at} s ===",
                "--- its output so far (the end of it) ---",
                output.decode("utf-8", "replace")[-3000:],
            ]
            if WINDOWS:
                script = (
                    f"$p = Get-Process -Id {proc.pid}; "
                    "$p | Format-List Id,ProcessName,HandleCount,StartTime,HasExited | Out-String -Width 200; "
                    "$p.Threads | Sort-Object Id | "
                    "Format-Table Id,ThreadState,WaitReason,StartTime,TotalProcessorTime -AutoSize | "
                    "Out-String -Width 200"
                )
                parts.append("--- threads (Get-Process) ---")
                parts.append(run_text(
                    ["powershell", "-NoProfile", "-NonInteractive", "-Command", script], 180))
                if self.cdb:
                    commands = "~*kn 60; !locks"
                    if number <= self.dumps:
                        commands += f"; .dump /ma {self.out / f'stayed-{number:02d}.dmp'}"
                    commands += "; qd"
                    parts.append("--- stacks (cdb, not attached) ---")
                    parts.append(run_text(
                        [self.cdb, "-pv", "-p", str(proc.pid), "-lines",
                         "-y", self.symbol_path, "-c", commands], 600))
            else:
                parts.append("(no thread capture on this system)")
            text = "\n".join(parts)
            (self.out / f"stayed-{number:02d}-{label}.txt").write_text(text, encoding="utf-8")
            log(text)


# --------------------------------------------------------------------------
# Part A: the restart tests, old check against new.

def summary(values: list[float], unit: str = "") -> str:
    if not values:
        return "none"
    return (f"n={len(values)} min={min(values):.0f}{unit} "
            f"median={statistics.median(values):.0f}{unit} max={max(values):.0f}{unit}")


def part_a(executable: str, rounds: int) -> None:
    log("\n######## Part A: the restart tests, new check (list) against old (wmi)")
    for implementation, hogs in itertools.product(["list", "wmi"], [0, 4]):
        busy = [subprocess.Popen([sys.executable, "-c", "while True: pass"]) for _ in range(hogs)]
        tests: list[tuple[str, Outcome]] = []
        try:
            for _ in range(rounds):
                results: dict[str, Outcome] = {}

                def one(test: str) -> None:
                    env = dict(os.environ, AX_PROBE_ALIVE=implementation)
                    results[test] = run_one(executable, test, 240, env)

                threads = [threading.Thread(target=one, args=(test,)) for test in RESTART_TESTS]
                for thread in threads:
                    thread.start()
                for thread in threads:
                    thread.join()
                tests.extend(results.items())
        finally:
            for proc in busy:
                proc.kill()
        looks: list[float] = []
        missed = 0
        up_waits: list[float] = []
        failures = 0
        for test, outcome in tests:
            if outcome.code != 0 or outcome.hung:
                failures += 1
            stopping = False
            for line in outcome.output.splitlines():
                if "PROBE" not in line:
                    continue
                if "stop begins" in line:
                    stopping = True
                look = re.search(r" alive impl=\w+ marker=\S+ found=(true|false) ms=(\d+)", line)
                if look:
                    looks.append(float(look.group(2)))
                    if look.group(1) == "false" and not stopping:
                        missed += 1
                wait = re.search(r'until what="the runtime up" waited_ms=(\d+)', line)
                if wait:
                    up_waits.append(float(wait.group(1)))
        log(f"\n=== check={implementation} busy_processes={hogs}: {len(tests)} test runs, "
            f"{failures} failed")
        log("  test time:        " + summary([o.elapsed * 1000 for _, o in tests], " ms"))
        log("  one look:         " + summary(looks, " ms"))
        log(f"  looks that did not find the marker (before the stop): {missed}")
        log('  wait "the runtime up": ' + summary(up_waits, " ms"))
        shown = 0
        for test, outcome in tests:
            failed = outcome.code != 0 or outcome.hung
            if failed or shown < 3:
                shown += 1
                log(f"  --- {test} exit={outcome.code} hung={outcome.hung} "
                    f"{outcome.elapsed:.1f} s")
                lines = outcome.output.splitlines()
                wanted = lines[-60:] if failed else [l for l in lines if "PROBE" in l]
                for line in wanted:
                    log("      " + line[:600])


# --------------------------------------------------------------------------
# Part B: does a process that passed fail to exit?

class Stats:
    def __init__(self) -> None:
        self.runs = 0
        self.stayed = 0
        self.unkillable = 0
        self.failed = 0
        self.no_result = 0
        self.elapsed_sum = 0.0
        self.elapsed_max = 0.0
        self.lag_max = 0.0
        self.lag_over_1s = 0
        self.lag_over_5s = 0


def temp_entries() -> int:
    try:
        return len(os.listdir(tempfile.gettempdir()))
    except OSError:
        return -1


def part_b(binaries: dict[str, str], minutes: float, workers: int, hang_timeout: float,
           capture: Capture, out: Path) -> bool:
    log(f"\n######## Part B: {minutes:g} minutes, {workers} processes at a time, "
        f"a process counts as staying after {hang_timeout:g} s")
    schema = list_tests(binaries["schema"])
    log(f"schema tests: {len(schema)}")
    schedule: list[tuple[str, str, str]] = []
    for name, weight in PROBE_WEIGHTS.items():
        schedule += [("probe", binaries["zz_exit_probe"], name)] * weight
    for index in range(SCHEMA_WEIGHT):
        name = schema[index % len(schema)]
        schedule.append(("schema", binaries["schema"], name))
    random.Random(7).shuffle(schedule)
    stats: dict[str, Stats] = collections.defaultdict(Stats)
    lock = threading.Lock()
    position = itertools.count()
    deadline = time.monotonic() + minutes * 60
    failures_shown = [0]
    temp_before = temp_entries()

    def work() -> None:
        while time.monotonic() < deadline:
            with lock:
                kind, executable, test = schedule[next(position) % len(schedule)]
            label = f"{kind}-{test}"
            outcome = run_one(
                executable, test, hang_timeout,
                on_hang=lambda proc, output, result_at: capture.take(label, proc, output, result_at),
            )
            key = "schema (all)" if kind == "schema" else test
            with lock:
                for name in {key, f"{kind}:{test}"} if kind == "schema" else {key}:
                    entry = stats[name]
                    entry.runs += 1
                    entry.elapsed_sum += outcome.elapsed
                    entry.elapsed_max = max(entry.elapsed_max, outcome.elapsed)
                    if outcome.hung:
                        entry.stayed += 1
                    if outcome.unkillable:
                        entry.unkillable += 1
                    if outcome.result_at is None:
                        entry.no_result += 1
                    else:
                        lag = outcome.elapsed - outcome.result_at
                        entry.lag_max = max(entry.lag_max, lag)
                        entry.lag_over_1s += lag > 1
                        entry.lag_over_5s += lag > 5
                    if not outcome.hung and outcome.code != 0:
                        entry.failed += 1
                show = (not outcome.hung and outcome.code != 0 and failures_shown[0] < 8)
                if show:
                    failures_shown[0] += 1
            if show:
                log(f"--- failed: {label} exit={outcome.code}\n{outcome.output[-2500:]}")

    def report(final: bool) -> None:
        with lock:
            rows = sorted(stats.items())
            total = sum(e.runs for name, e in rows if not name.startswith("schema:"))
            stayed = sum(e.stayed for name, e in rows if not name.startswith("schema:"))
            log(f"\n[{'final' if final else 'so far'}] {total} processes, {stayed} stayed")
            log(f"{'case':58} {'runs':>6} {'stay':>5} {'fail':>5} {'nores':>5} "
                f"{'mean s':>7} {'max s':>6} {'lag max':>8} {'lag>1s':>6} {'lag>5s':>6}")
            for name, e in rows:
                if name.startswith("schema:") and not final:
                    continue
                log(f"{name[:58]:58} {e.runs:6d} {e.stayed:5d} {e.failed:5d} {e.no_result:5d} "
                    f"{e.elapsed_sum / max(e.runs, 1):7.2f} {e.elapsed_max:6.1f} "
                    f"{e.lag_max:8.2f} {e.lag_over_1s:6d} {e.lag_over_5s:6d}")
            if final:
                data = {name: vars(e) for name, e in rows}
                (out / "part-b.json").write_text(json.dumps(data, indent=1), encoding="utf-8")

    threads = [threading.Thread(target=work) for _ in range(workers)]
    for thread in threads:
        thread.start()
    while any(thread.is_alive() for thread in threads):
        time.sleep(60 if minutes >= 3 else 10)
        report(False)
    for thread in threads:
        thread.join()
    report(True)
    log(f"entries in the temp folder: {temp_before} before, {temp_entries()} after")
    return any(e.stayed for e in stats.values())


def temp_folders_left(binaries: dict[str, str]) -> None:
    """Whether a pool that is not closed leaves its temp folder behind."""
    log("\n######## Temp folders left behind (20 runs each, one at a time)")
    for test in ("p1_small_pool_left_open", "p2_small_pool_closed",
                 "p3_two_wal_pools_left_open", "p4_two_wal_pools_closed"):
        before = temp_entries()
        for _ in range(20):
            run_one(binaries["zz_exit_probe"], test, 120)
        time.sleep(1)
        log(f"  {test}: {temp_entries() - before} more entries in {tempfile.gettempdir()}")


def main() -> None:
    parser = argparse.ArgumentParser()
    parser.add_argument("--minutes", type=float, default=35)
    parser.add_argument("--workers", type=int, default=8)
    parser.add_argument("--hang-timeout", type=float, default=45)
    parser.add_argument("--part-a-rounds", type=int, default=4)
    parser.add_argument("--captures", type=int, default=6)
    parser.add_argument("--dumps", type=int, default=2)
    parser.add_argument("--out", default="probe-out")
    parser.add_argument("--release", action="store_true", help="build with --release (local runs)")
    args = parser.parse_args()
    if hasattr(sys.stdout, "reconfigure"):
        sys.stdout.reconfigure(encoding="utf-8", errors="replace")
    out = Path(args.out).resolve()
    out.mkdir(parents=True, exist_ok=True)

    log(f"python {sys.version.split()[0]}, cpus {os.cpu_count()}, temp {tempfile.gettempdir()}")
    if WINDOWS:
        log(run_text(["cmd", "/C", "ver"], 30))
        log(run_text(["powershell", "-NoProfile", "-NonInteractive", "-Command",
                      "Get-MpComputerStatus | Format-List AMServiceEnabled,RealTimeProtectionEnabled,"
                      "OnAccessProtectionEnabled,BehaviorMonitorEnabled | Out-String; "
                      "(Get-MpPreference).ExclusionPath"], 120))
        log("sh: " + str(shutil.which("sh")) + "  sleep: " + str(shutil.which("sleep")))

    binaries = build(args.release)
    capture = Capture(out, [str(Path(binaries["zz_exit_probe"]).parent)], args.captures, args.dumps)

    # The capture check: a process that stays on purpose.
    log("\n######## The capture check (a process that stays on purpose)")
    check = run_one(
        binaries["zz_exit_probe"], "p0_stays_for_the_capture_check", 4,
        on_hang=lambda proc, output, result_at: capture.take("capture-check", proc, output, result_at),
    )
    log(f"capture check: stayed={check.hung} unkillable={check.unkillable}")
    capture.count = 0  # the check does not count against the limit

    if WINDOWS:
        log("\n######## What the process list holds after a process ended")
        listed = run_one(binaries["zz_exit_probe"],
                         "w1_what_the_process_list_holds_after_a_process_ended", 120)
        log(listed.output[-4000:])

    temp_folders_left(binaries)
    part_a(binaries["workflows_restart"], args.part_a_rounds)
    stayed = part_b(binaries, args.minutes, args.workers, args.hang_timeout, capture, out)
    log("\nDone. " + ("At least one process stayed; see above." if stayed
                      else "No process stayed."))


if __name__ == "__main__":
    main()
