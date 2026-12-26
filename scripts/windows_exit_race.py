#!/usr/bin/env python3
"""EXPERIMENT, not for main: does a process stay when its threads end as it exits?

It builds scripts/exit_race.rs with rustc alone, reads how this Windows ends a
thread and a process (the code of ntdll, through the debugger), and then starts
the program again and again in each of its modes. A process that has printed
`done` and is still there after --stay-seconds counts as stayed: its threads and
stacks are written out, and it is ended.

    python scripts/windows_exit_race.py --seconds 75 --workers 8 --out race-out
"""

from __future__ import annotations

import argparse
import collections
import os
import random
import re
import shutil
import subprocess
import sys
import threading
import time
from pathlib import Path

WINDOWS = os.name == "nt"
ROOT = Path(__file__).resolve().parent.parent
PRINT_LOCK = threading.Lock()

# The functions that end a thread and a process, and the ones that take the lock
# around per-thread (fiber-local) data.
NTDLL_FUNCTIONS = [
    "RtlExitUserProcess",
    "LdrShutdownProcess",
    "LdrShutdownThread",
    "RtlExitUserThread",
    "RtlpFlsDataCleanup",
    "RtlProcessFlsData",
    "RtlFlsSetValue",
    "RtlFlsAlloc",
    "RtlFlsFree",
    "RtlpWaitCouldDeadlock",
    "RtlDllShutdownInProgress",
    "RtlpFlsFree",
    "RtlpFlsAlloc",
    "RtlpFlsSetValue",
    "RtlpHpEnvFlsSetValue",
    "RtlpHpLfhTlsCleanup",
    "RtlLockProcessHeapOnProcessTerminate",
    "RtlUnlockProcessHeapOnProcessTerminate",
    "LdrpDrainWorkQueue",
    "LdrpDropLastInProgressCount",
    "LdrpAcquireLoaderLock",
    "RtlAcquireSRWLockExclusive",
    "RtlAcquireSRWLockShared",
    "RtlpWaitOnCriticalSection",
    "RtlpWaitOnAddress",
    "RtlWaitOnAddress",
    "RtlSleepConditionVariableSRW",
]

# mode, threads, nanoseconds a thread's destructor runs, further arguments
VARIANTS = [
    # A thread is often inside the lock around per-thread data when it is stopped.
    ("fls", 2, 0, []),
    # Control: a lock held by a stopped thread, wanted by a main-thread destructor.
    ("orphan", 1, 0, []),
    ("storm", 16, 0, ["e", "return"]),
    ("storm", 0, 0, ["s", "return"]),
    ("storm", 0, 0, ["h", "return"]),
    ("storm", 0, 0, ["l", "return"]),
    ("storm", 16, 0, ["eshln", "return"]),
    ("storm", 16, 0, ["eshln", "exit"]),
]

# The variants that run again with the older toolchain.
OLD_VARIANTS = [
    ("fls", 2, 0, []),
    ("storm", 0, 0, ["s", "return"]),
    ("storm", 16, 0, ["eshln", "return"]),
]

WINDOWS_ONLY = {"raw", "rawfls", "fls", "orphan"}

DELAYS_NS = [0, 0, 0, 5_000, 20_000, 50_000, 100_000, 200_000, 500_000, 1_000_000, 2_000_000]


def log(*parts: object) -> None:
    with PRINT_LOCK:
        print(*parts, flush=True)


def run_text(args: list[str], timeout: float) -> str:
    try:
        done = subprocess.run(args, capture_output=True, timeout=timeout)
    except subprocess.TimeoutExpired as error:
        return f"(timed out after {timeout} s) " + (error.stdout or b"").decode("utf-8", "replace")
    except OSError as error:
        return f"(could not run {args[0]}: {error})"
    return (done.stdout + done.stderr).decode("utf-8", "replace")


def find_cdb() -> str | None:
    for candidate in (
        r"C:\Program Files (x86)\Windows Kits\10\Debuggers\x64\cdb.exe",
        r"C:\Program Files\Windows Kits\10\Debuggers\x64\cdb.exe",
    ):
        if os.path.exists(candidate):
            return candidate
    return shutil.which("cdb")


def build(out: Path, toolchain: str = "") -> str:
    """Builds the program, with the default toolchain or with the one named."""
    suffix = "_" + re.sub(r"[^0-9a-z]", "_", toolchain) if toolchain else ""
    name = f"exit_race{suffix}.exe" if WINDOWS else f"exit_race{suffix}"
    target = out / name
    args = ["rustc", *([f"+{toolchain}"] if toolchain else []), "--edition", "2024", "-O", "-C", "debuginfo=1",
            str(ROOT / "scripts" / "exit_race.rs"), "-o", str(target)]
    log("$", " ".join(args))
    text = run_text(args, 900)
    if text.strip():
        log(text[-4000:])
    if not target.exists():
        raise SystemExit("the build produced no program")
    return str(target)


class Debugger:
    def __init__(self, out: Path, program: str) -> None:
        self.out = out
        self.cdb = find_cdb() if WINDOWS else None
        self.symbols = ";".join(
            [r"srv*C:\symcache*https://msdl.microsoft.com/download/symbols", str(Path(program).parent)]
        )
        if WINDOWS and self.cdb is None:
            log("cdb not found; installing the Windows debuggers with choco")
            log(run_text(["choco", "install", "windbg", "-y", "--no-progress"], 900)[-2000:])
            self.cdb = find_cdb()
        log(f"cdb: {self.cdb}")
        self.lock = threading.Lock()
        self.dumps = 0

    def run(self, pid: int, commands: str, timeout: float = 600) -> str:
        if not self.cdb:
            return "(no debugger)"
        return run_text(
            [self.cdb, "-pv", "-p", str(pid), "-lines", "-y", self.symbols, "-c", commands + "; qd"],
            timeout,
        )

    def run_lines(self, pid: int, lines: list[str], timeout: float = 900) -> str:
        """One command a line on standard input, so one that fails does not stop the rest."""
        if not self.cdb:
            return "(no debugger)"
        text = "\n".join([*lines, "qd", ""]).encode()
        try:
            done = subprocess.run([self.cdb, "-pv", "-p", str(pid), "-lines", "-y", self.symbols],
                                  input=text, capture_output=True, timeout=timeout)
        except subprocess.TimeoutExpired as error:
            return f"(timed out after {timeout} s) " + (error.stdout or b"").decode("utf-8", "replace")
        return (done.stdout + done.stderr).decode("utf-8", "replace")


def read_ntdll(debugger: Debugger, program: str) -> None:
    """How this Windows ends a thread and a process: the code, and its calls in order."""
    if not debugger.cdb:
        log("(no debugger: the code of ntdll is not read)")
        return
    proc = subprocess.Popen([program, "stay"], stdout=subprocess.PIPE, stderr=subprocess.PIPE)
    try:
        proc.stdout.readline()
        lines = [".reload /f ntdll.dll", "lmvm ntdll", "x ntdll!*SRWLock*", "x ntdll!*WaitOnAddress*",
                 "x ntdll!*CouldDeadlock*", "x ntdll!*OnProcessTerminate*",
                 # The first words of the process heap: which kind of heap it is.
                 ".echo ##HEAP", "dd poi(@$peb+30) L8",
                 # Every place that asks whether a wait could deadlock during the shutdown.
                 ".echo ##CALLERS", "# RtlpWaitCouldDeadlock ntdll L180000"]
        for name in NTDLL_FUNCTIONS:
            lines += [f".echo ##FUNCTION {name}", f"uf ntdll!{name}"]
        lines.append(".echo ##END")
        text = debugger.run_lines(proc.pid, lines, 1200)
    finally:
        proc.kill()
        proc.wait()
    (debugger.out / "ntdll.txt").write_text(text, encoding="utf-8")
    log(f"ntdll code: {len(text)} characters in ntdll.txt")
    head, *sections = text.split("##FUNCTION ")
    for line in head.splitlines():
        if re.search(r"Image name|File version|Product version|Timestamp|ntdll!.*(SRWLock|WaitOnAddress|"
                     r"CouldDeadlock|OnProcessTerminate)|RtlpWaitCouldDeadlock|^[0-9a-f`]{17}  [0-9a-f]{8} ", line):
            log("   ", line.strip()[:170])
    interesting = re.compile(
        r"\bcall\b|ShutdownInProgress|LoaderLock|Fls|SRW|CriticalSection|TerminateProcess|PebLock|LockHeap|\bret\b"
    )
    for section in sections:
        lines = section.splitlines()
        name = lines[0].strip() if lines else "?"
        body = [line for line in lines[1:] if re.match(r"^[0-9a-f`]{8,}", line.strip())]
        log(f"--- ntdll!{name}: {len(body)} instructions; its calls and the lines that name a lock or the shutdown flag:")
        shown = 0
        for line in body:
            if interesting.search(line):
                # address, then the instruction without the raw bytes
                parts = line.split(None, 2)
                log("     ", parts[0][-8:], parts[2].strip()[:150] if len(parts) > 2 else line.strip()[:150])
                shown += 1
                if shown >= 140:
                    log("      (more in ntdll.txt)")
                    break


class Tally:
    def __init__(self) -> None:
        self.runs = 0
        self.stayed_after_done = 0
        self.stayed_before_done = 0
        self.exit_codes: collections.Counter = collections.Counter()
        self.seconds: list[float] = []
        self.stayed_by_delay: collections.Counter = collections.Counter()
        self.runs_by_delay: collections.Counter = collections.Counter()
        self.kill_ms: list[float] = []


def one_run(program: str, mode: str, threads: int, drop_ns: int, more: list[str], delay_ns: int,
            stay_seconds: float, tally: Tally, tally_lock: threading.Lock, debugger: Debugger, label: str,
            captures: int) -> None:
    started = time.monotonic()
    proc = subprocess.Popen(
        [program, mode, str(threads), str(delay_ns), str(drop_ns), *more],
        stdout=subprocess.PIPE, stderr=subprocess.PIPE,
    )
    chunks: list[bytes] = []

    def read() -> None:
        try:
            for line in proc.stdout:
                chunks.append(line)
        except (OSError, ValueError):
            pass

    reader = threading.Thread(target=read, daemon=True)
    reader.start()
    stayed = False
    try:
        proc.wait(timeout=stay_seconds)
    except subprocess.TimeoutExpired:
        stayed = True
    took = time.monotonic() - started
    output = b"".join(chunks)
    printed_done = b"done" in output
    if stayed:
        with tally_lock:
            tally.runs += 1
            tally.runs_by_delay[delay_ns] += 1
            if printed_done:
                tally.stayed_after_done += 1
                tally.stayed_by_delay[delay_ns] += 1
            else:
                tally.stayed_before_done += 1
            number = tally.stayed_after_done + tally.stayed_before_done
        with debugger.lock:
            header = (f"=== STAYED {label} #{number} pid={proc.pid} delay_ns={delay_ns} "
                      f"printed={output.decode('utf-8', 'replace').split()} ===")
            parts = [header]
            if WINDOWS and number <= captures:
                script = (
                    f"$p = Get-Process -Id {proc.pid}; "
                    "$p | Format-List Id,HandleCount,StartTime,HasExited | Out-String -Width 200; "
                    "$p.Threads | Sort-Object Id | "
                    "Format-Table Id,ThreadState,WaitReason,StartTime,TotalProcessorTime -AutoSize | "
                    "Out-String -Width 200"
                )
                parts.append("--- threads (Get-Process) ---")
                parts.append(run_text(["powershell", "-NoProfile", "-NonInteractive", "-Command", script], 180))
                commands = "~*kn 50; !locks"
                if debugger.dumps < 3:
                    debugger.dumps += 1
                    commands += f"; .dump /ma {debugger.out / f'stayed-{label}-{number:02d}.dmp'}"
                parts.append("--- stacks (debugger, not attached) ---")
                parts.append(debugger.run(proc.pid, commands))
            text = "\n".join(parts)
            (debugger.out / f"stayed-{label}-{number:02d}.txt").write_text(text, encoding="utf-8")
            log(text if number <= 2 else header + (" (stacks in the artifact)" if number <= captures else ""))
        kill_from = time.monotonic()
        proc.kill()
        try:
            proc.wait(timeout=60)
            with tally_lock:
                tally.kill_ms.append((time.monotonic() - kill_from) * 1000)
        except subprocess.TimeoutExpired:
            log(f"!!! {label} pid={proc.pid} did not end 60 s after it was killed")
        return
    reader.join(timeout=5)
    with tally_lock:
        tally.runs += 1
        tally.runs_by_delay[delay_ns] += 1
        tally.exit_codes[proc.returncode] += 1
        tally.seconds.append(took)


def variant(program: str, mode: str, threads: int, drop_ns: int, more: list[str], seconds: float,
            workers: int, stay_seconds: float, debugger: Debugger, captures: int, stop_after: int,
            tag: str = "") -> Tally:
    label = "-".join([f"{tag}{mode}", str(threads), str(drop_ns), *more])
    tally = Tally()
    tally_lock = threading.Lock()
    until = time.monotonic() + seconds

    def work(seed: int) -> None:
        rng = random.Random(seed)
        while time.monotonic() < until:
            with tally_lock:
                if tally.stayed_after_done + tally.stayed_before_done >= stop_after:
                    return
            one_run(program, mode, threads, drop_ns, more, rng.choice(DELAYS_NS), stay_seconds,
                    tally, tally_lock, debugger, label, captures)

    pool = [threading.Thread(target=work, args=(index,)) for index in range(workers)]
    for thread in pool:
        thread.start()
    for thread in pool:
        thread.join()
    mean = sum(tally.seconds) / len(tally.seconds) * 1000 if tally.seconds else 0.0
    worst = max(tally.seconds) * 1000 if tally.seconds else 0.0
    codes = ", ".join(f"{code if code is None or code >= 0 else hex(code & 0xFFFFFFFF)}"
                      f"{'' if code is None or code < 0x1000 else ' (' + hex(code) + ')'}: {count}"
                      for code, count in sorted(tally.exit_codes.items(), key=lambda item: -item[1]))
    log(f"RESULT {label:30s} runs={tally.runs:6d} stayed_after_done={tally.stayed_after_done:4d} "
        f"stayed_before_done={tally.stayed_before_done:3d} mean_ms={mean:7.1f} max_ms={worst:8.1f} "
        f"exit codes: {codes}")
    if tally.stayed_after_done:
        by_delay = ", ".join(f"{delay}: {tally.stayed_by_delay[delay]}/{tally.runs_by_delay[delay]}"
                             for delay in sorted(tally.runs_by_delay))
        log(f"       stayed by delay_ns: {by_delay}")
        if tally.kill_ms:
            log(f"       ended {min(tally.kill_ms):.0f} to {max(tally.kill_ms):.0f} ms after it was killed")
    return tally


def main() -> None:
    parser = argparse.ArgumentParser()
    parser.add_argument("--seconds", type=float, default=75, help="per variant")
    parser.add_argument("--workers", type=int, default=8)
    parser.add_argument("--stay-seconds", type=float, default=10)
    parser.add_argument("--captures", type=int, default=4, help="stays captured in full, per variant")
    parser.add_argument("--stop-after", type=int, default=12, help="stays after which a variant stops")
    parser.add_argument("--out", default="race-out")
    parser.add_argument("--only", default="", help="comma-separated modes, for a short run")
    parser.add_argument("--old-toolchain", default="",
                        help="also run three of the variants built with this toolchain, e.g. 1.97.0")
    args = parser.parse_args()
    out = Path(args.out).resolve()
    out.mkdir(parents=True, exist_ok=True)

    log("######## Facts")
    log(run_text(["rustc", "-Vv"], 60).strip())
    if WINDOWS:
        log(run_text(["cmd", "/c", "ver"], 60).strip())
    log(f"cpus: {os.cpu_count()}")
    program = build(out)
    debugger = Debugger(out, program)

    log("######## How this Windows ends a thread and a process")
    if WINDOWS:
        read_ntdll(debugger, program)

    log(f"######## Runs: {args.seconds:.0f} s per variant, {args.workers} at a time, "
        f"a process counts as stayed after {args.stay_seconds:.0f} s")
    only = {mode for mode in args.only.split(",") if mode}
    for mode, threads, drop_ns, more in VARIANTS:
        if only and mode not in only:
            continue
        if not WINDOWS and mode in WINDOWS_ONLY:
            continue
        variant(program, mode, threads, drop_ns, more, args.seconds, args.workers, args.stay_seconds,
                debugger, args.captures, args.stop_after)
    if args.old_toolchain:
        log(f"######## Three of them again, built with {args.old_toolchain}")
        log(run_text(["rustup", "toolchain", "install", args.old_toolchain, "--profile", "minimal",
                      "--no-self-update"], 900)[-600:].strip())
        log(run_text(["rustc", f"+{args.old_toolchain}", "-V"], 60).strip())
        older = build(out, args.old_toolchain)
        for mode, threads, drop_ns, more in OLD_VARIANTS:
            if (not only or mode in only) and (WINDOWS or mode not in WINDOWS_ONLY):
                variant(older, mode, threads, drop_ns, more, args.seconds, args.workers, args.stay_seconds,
                        debugger, args.captures, args.stop_after, tag=f"{args.old_toolchain}_")
    log("######## Done")


if __name__ == "__main__":
    main()
