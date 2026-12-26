#!/usr/bin/env python3
"""Windows CI: write down where a test process waits when it does not exit.

nextest ends a test process that is still there after ten minutes, and the log
then shows only what the test printed. In December 2026 that happened twice to
a test that had already printed `test result: ok`, and nothing showed where the
process waited. This script runs beside the tests. Every 20 seconds it looks
for test processes: programs from the build folder that run one test the way
nextest starts it (`<program> --exact <test> --nocapture`). One older than
--first seconds gets its thread stacks written by cdb, the debugger of the
Windows SDK that the runner image has. cdb reads the process without
attaching as its debugger: the threads stand still for the one to four
seconds that takes and then go on. It is read once more after --second
seconds, which shows whether anything moved.

The test job builds without debug info. A frame in Windows or in the prebuilt
Rust standard library still has its exact name. A frame in code this build
compiled (the project and the crates it uses) is named after the nearest
public symbol, which can be a neighbour of the real function, so the program
and its symbol file are copied beside the stacks to look such a frame up.
Nothing else is kept: no memory dump and no environment.

    python scripts/windows_stuck_tests.py --out stuck-tests --log stuck-tests.log

Without --root the build folder is the one cargo names (`cargo metadata`):
this project builds into `target-dev`, not `target`. Where in that folder a
test program lies differs between cargo versions (`debug/deps`, or
`debug/build/<package>/<hash>/out`), so the folders below it are not looked at.

A file appears under --out only when a process was captured. --log gets a line
for each look that sees a test process older than a minute, and a closing
line, so a time-out without a capture still shows whether the process was seen.
"""

from __future__ import annotations

import argparse
import ctypes
import functools
import json
import os
import shutil
import subprocess
import sys
import time
from pathlib import Path
from typing import Callable

LOOK_EVERY = 20.0
STOP_CHECK_EVERY = 2.0
NOTE_AFTER = 60.0
FIRST_CAPTURE = 300.0
SECOND_CAPTURE = 540.0
# 1601-01-01 to 1970-01-01, in seconds.
FILETIME_EPOCH = 11_644_473_600.0

CDB_PATHS = (
    r"C:\Program Files (x86)\Windows Kits\10\Debuggers\x64\cdb.exe",
    r"C:\Program Files\Windows Kits\10\Debuggers\x64\cdb.exe",
)
# One command a line on standard input, so one that fails does not stop the
# rest: every thread's stack without its arguments, the modules, then leave.
CDB_LINES = ("~*kn 60", "lm", "qd")
CDB_SECONDS = 150

# (pid, image path, seconds since 1970 at which it started)
Process = tuple[int, str, float]


def is_built_program(path: str, root: str) -> bool:
    """An executable anywhere under the build folder."""
    path = path.replace("/", "\\").lower()
    root = root.replace("/", "\\").lower().rstrip("\\")
    return path.startswith(root + "\\") and path.endswith(".exe")


def runs_one_test(command_line: str) -> bool:
    """How nextest starts a test: `<program> --exact <test> --nocapture`.

    A build script, or a program that a test starts itself, has neither word.
    """
    words = command_line.split()
    return "--exact" in words and "--nocapture" in words


def capture_due(age: float, taken: int, first: float, second: float) -> bool:
    """Whether a process of this age, captured `taken` times so far, is due again."""
    if taken == 0:
        return age >= first
    if taken == 1:
        return age >= second
    return False


def filetime_seconds(low: int, high: int) -> float:
    """A FILETIME (100 ns steps since 1601) as seconds since 1970."""
    return ((high << 32) | low) / 10_000_000 - FILETIME_EPOCH


def file_name(path: str) -> str:
    return path.replace("/", "\\").rsplit("\\", 1)[-1]


def symbol_file(path: str) -> str:
    """Where the linker writes the symbols of a program: beside it, as `.pdb`."""
    return (path[:-4] if path.lower().endswith(".exe") else path) + ".pdb"


def build_folder(metadata: str) -> str:
    """The folder cargo builds into, from the output of `cargo metadata`."""
    folder = json.loads(metadata)["target_directory"]
    if not isinstance(folder, str) or not folder:
        raise ValueError("cargo metadata names no target_directory")
    return folder


def ask_cargo() -> str:
    done = subprocess.run(["cargo", "metadata", "--format-version", "1", "--no-deps"],
                          capture_output=True, timeout=180)
    if done.returncode != 0:
        raise OSError(done.stderr.decode("utf-8", "replace").strip()[-300:])
    return build_folder(done.stdout.decode("utf-8", "replace"))


class Watch:
    """What was seen and captured so far; `look` is one pass over the process list."""

    def __init__(self, root: str, first: float, second: float, command_line: Callable[[int], str],
                 capture: Callable[[Process, float, int], str], note: Callable[[str], None]) -> None:
        self.root = root
        self.first = first
        self.second = second
        self.command_line = command_line
        self.capture = capture
        self.note = note
        self.taken: dict[tuple[int, float], int] = {}
        # Whether a process from the build folder runs a test, asked once for each.
        self.built: dict[tuple[int, float], bool] = {}
        self.looks = 0
        self.oldest = 0.0
        self.captures = 0

    def look(self, now: float, processes: list[Process]) -> None:
        self.looks += 1
        for process in processes:
            pid, path, started = process
            if not is_built_program(path, self.root):
                continue
            # A process id is used again; with its start time it names one process.
            key = (pid, round(started, 1))
            if key not in self.built:
                self.built[key] = runs_one_test(self.command_line(pid))
            if not self.built[key]:
                continue
            age = now - started
            self.oldest = max(self.oldest, age)
            taken = self.taken.get(key, 0)
            if capture_due(age, taken, self.first, self.second):
                self.taken[key] = taken + 1
                self.captures += 1
                where = self.capture(process, age, taken + 1)
                self.note(f"pid {pid} age {age:.0f} s: stacks written to {where}")
            elif age >= NOTE_AFTER:
                self.note(f"pid {pid} age {age:.0f} s  {file_name(path)}")

    def summary(self) -> str:
        tests = sum(self.built.values())
        return (f"watcher: {self.looks} looks, {len(self.built)} processes from the build folder seen in them, "
                f"{tests} of them a test, the oldest test {self.oldest:.0f} s, {self.captures} captured")


# ---------------------------------------------------------------- Windows only

# PROCESS_QUERY_LIMITED_INFORMATION: enough for the path, the times and the command line.
QUERY_LIMITED = 0x1000
# TH32CS_SNAPPROCESS
SNAP_PROCESSES = 0x2
# ProcessCommandLineInformation
COMMAND_LINE_CLASS = 60


@functools.lru_cache(maxsize=1)
def _windows():  # type: ignore[no-untyped-def]
    from ctypes import wintypes as wt

    kernel32 = ctypes.WinDLL("kernel32", use_last_error=True)  # type: ignore[attr-defined]
    ntdll = ctypes.WinDLL("ntdll")  # type: ignore[attr-defined]
    kernel32.CreateToolhelp32Snapshot.restype = wt.HANDLE
    kernel32.CreateToolhelp32Snapshot.argtypes = [wt.DWORD, wt.DWORD]
    kernel32.Process32FirstW.argtypes = [wt.HANDLE, ctypes.c_void_p]
    kernel32.Process32NextW.argtypes = [wt.HANDLE, ctypes.c_void_p]
    kernel32.OpenProcess.restype = wt.HANDLE
    kernel32.OpenProcess.argtypes = [wt.DWORD, wt.BOOL, wt.DWORD]
    kernel32.QueryFullProcessImageNameW.argtypes = [wt.HANDLE, wt.DWORD, wt.LPWSTR, ctypes.POINTER(wt.DWORD)]
    kernel32.GetProcessTimes.argtypes = [wt.HANDLE] + [ctypes.POINTER(wt.FILETIME)] * 4
    kernel32.CloseHandle.argtypes = [wt.HANDLE]
    ntdll.NtQueryInformationProcess.restype = ctypes.c_long
    ntdll.NtQueryInformationProcess.argtypes = [wt.HANDLE, ctypes.c_int, ctypes.c_void_p, wt.ULONG,
                                                ctypes.POINTER(wt.ULONG)]
    return kernel32, ntdll


def processes() -> list[Process]:
    """The processes this user may ask about, each with its path and start time."""
    from ctypes import wintypes as wt

    class Entry(ctypes.Structure):
        _fields_ = [
            ("dwSize", wt.DWORD), ("cntUsage", wt.DWORD), ("th32ProcessID", wt.DWORD),
            ("th32DefaultHeapID", ctypes.c_size_t), ("th32ModuleID", wt.DWORD), ("cntThreads", wt.DWORD),
            ("th32ParentProcessID", wt.DWORD), ("pcPriClassBase", wt.LONG), ("dwFlags", wt.DWORD),
            ("szExeFile", wt.WCHAR * 260),
        ]

    kernel32, _ = _windows()
    snapshot = kernel32.CreateToolhelp32Snapshot(SNAP_PROCESSES, 0)
    if snapshot in (None, ctypes.c_void_p(-1).value):
        return []
    found: list[Process] = []
    try:
        entry = Entry()
        entry.dwSize = ctypes.sizeof(Entry)
        more = kernel32.Process32FirstW(snapshot, ctypes.byref(entry))
        while more:
            pid = int(entry.th32ProcessID)
            handle = kernel32.OpenProcess(QUERY_LIMITED, False, pid) if pid else None
            if handle:
                try:
                    size = wt.DWORD(32768)
                    path = ctypes.create_unicode_buffer(size.value)
                    created, ended, kernel, user = wt.FILETIME(), wt.FILETIME(), wt.FILETIME(), wt.FILETIME()
                    if kernel32.QueryFullProcessImageNameW(handle, 0, path, ctypes.byref(size)) and \
                            kernel32.GetProcessTimes(handle, ctypes.byref(created), ctypes.byref(ended),
                                                     ctypes.byref(kernel), ctypes.byref(user)):
                        started = filetime_seconds(created.dwLowDateTime, created.dwHighDateTime)
                        found.append((pid, path.value, started))
                finally:
                    kernel32.CloseHandle(handle)
            more = kernel32.Process32NextW(snapshot, ctypes.byref(entry))
    finally:
        kernel32.CloseHandle(snapshot)
    return found


def command_line(pid: int) -> str:
    """The command line of a process: for a test program, which test it runs."""
    from ctypes import wintypes as wt

    class UnicodeString(ctypes.Structure):
        _fields_ = [("Length", wt.USHORT), ("MaximumLength", wt.USHORT), ("Buffer", ctypes.c_void_p)]

    kernel32, ntdll = _windows()
    handle = kernel32.OpenProcess(QUERY_LIMITED, False, pid)
    if not handle:
        return ""
    try:
        buffer = ctypes.create_string_buffer(70_000)
        size = wt.ULONG(0)
        if ntdll.NtQueryInformationProcess(handle, COMMAND_LINE_CLASS, buffer, len(buffer), ctypes.byref(size)) != 0:
            return ""
        text = UnicodeString.from_buffer(buffer)
        return ctypes.wstring_at(text.Buffer, text.Length // 2) if text.Buffer else ""
    finally:
        kernel32.CloseHandle(handle)


def find_cdb() -> str | None:
    return next((path for path in CDB_PATHS if os.path.exists(path)), None)


def read_stacks(cdb: str, pid: int, symbols: str) -> str:
    text = "\n".join([*CDB_LINES, ""]).encode()
    try:
        done = subprocess.run([cdb, "-pv", "-p", str(pid), "-y", symbols],
                              input=text, capture_output=True, timeout=CDB_SECONDS)
    except subprocess.TimeoutExpired as error:
        return f"cdb did not finish in {CDB_SECONDS} s; what it printed:\n" + \
            (error.stdout or b"").decode("utf-8", "replace")
    except OSError as error:
        return f"cdb could not run: {error}"
    return (done.stdout + done.stderr).decode("utf-8", "replace")


def write_stacks(cdb: str | None, out: Path, symbol_cache: Path, process: Process, age: float, number: int) -> str:
    pid, path, _ = process
    out.mkdir(parents=True, exist_ok=True)
    name = file_name(path)
    stem = name[:-4] if name.lower().endswith(".exe") else name
    target = out / f"{stem}-pid{pid}-{number}.txt"
    lines = [
        f"test process that did not exit: pid {pid}, {age:.0f} s old, look {number}",
        f"program: {path}",
        f"command line: {command_line(pid)}",
        "",
    ]
    if cdb is None:
        lines.append("no cdb on this machine: the stacks were not read")
    else:
        symbols = f"srv*{symbol_cache}*https://msdl.microsoft.com/download/symbols;{path[: -len(name)]}"
        text = read_stacks(cdb, pid, symbols)
        if "Unable to examine" in text:
            time.sleep(2)
            text += "\n---- second try ----\n" + read_stacks(cdb, pid, symbols)
        lines.append(text)
    target.write_text("\n".join(lines), encoding="utf-8")
    for source in (path, symbol_file(path)):
        copy = out / file_name(source)
        if copy.exists() or not os.path.exists(source):
            continue
        try:
            shutil.copy2(source, copy)
        except OSError as error:
            with target.open("a", encoding="utf-8") as text_file:
                text_file.write(f"\n{file_name(source)} was not copied: {error}\n")
    return str(target)


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    parser.add_argument("--root", default="", help="the build folder; without it, the one cargo names")
    parser.add_argument("--out", required=True, help="folder for the stacks; made only when something is captured")
    parser.add_argument("--log", required=True, help="file for one line a slow process and the closing line")
    parser.add_argument("--stop-file", default="", help="the watcher ends when this file exists")
    parser.add_argument("--first", type=float, default=FIRST_CAPTURE, help="age in seconds of the first capture")
    parser.add_argument("--second", type=float, default=SECOND_CAPTURE, help="age in seconds of the second capture")
    parser.add_argument("--max-minutes", type=float, default=150)
    args = parser.parse_args()
    if os.name != "nt":
        print("windows_stuck_tests.py reads Windows processes; nothing to do here", file=sys.stderr)
        return 0

    out = Path(args.out).resolve()
    log_path = Path(args.log).resolve()
    log_path.parent.mkdir(parents=True, exist_ok=True)
    cdb = find_cdb()
    symbol_cache = Path(os.environ.get("RUNNER_TEMP", str(log_path.parent))) / "stuck-tests-symbols"

    def note(text: str) -> None:
        with log_path.open("a", encoding="utf-8") as log:
            log.write(f"{time.strftime('%H:%M:%S', time.gmtime())} {text}\n")

    if args.root:
        root = str(Path(args.root).resolve())
    else:
        try:
            root = ask_cargo()
        except (OSError, ValueError, KeyError, subprocess.TimeoutExpired) as error:
            root = str(Path("target").resolve())
            note(f"cargo did not name its build folder ({error!r}); looking under {root}")
    watch = Watch(
        root, args.first, args.second, command_line,
        lambda process, age, number: write_stacks(cdb, out, symbol_cache, process, age, number), note,
    )
    note(f"watcher: build folder {root}, a look every {LOOK_EVERY:.0f} s, stacks at "
         f"{args.first:.0f} s and {args.second:.0f} s, cdb: {cdb or 'not found'}")
    end = time.monotonic() + args.max_minutes * 60
    next_look = time.monotonic()
    try:
        while time.monotonic() < end and not (args.stop_file and os.path.exists(args.stop_file)):
            if time.monotonic() >= next_look:
                next_look += LOOK_EVERY
                try:
                    watch.look(time.time(), processes())
                except Exception as error:  # noqa: BLE001 - the watcher must never end the job
                    note(f"a look failed: {error!r}")
            time.sleep(STOP_CHECK_EVERY)
    finally:
        note(watch.summary())
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
