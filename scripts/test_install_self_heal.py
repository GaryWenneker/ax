#!/usr/bin/env python3
"""Contract tests for the legacy install addresses (install.sh, install.ps1).

The full ax is no longer distributed. The old install commands stay valid: install.sh and
install.ps1 download install-slim and run it, so a machine that still runs the full ax moves
to the headless ax. The self-heal logic of the old full installer now lives in install-slim.
"""

from __future__ import annotations

import os
import re
import shutil
import subprocess
import tempfile
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
INSTALL_PS1 = ROOT / "install.ps1"
INSTALL_SH = ROOT / "install.sh"
SITE_PS1 = ROOT / "site" / "public" / "install.ps1"
SITE_SH = ROOT / "site" / "public" / "install.sh"
SLIM_SH = "https://getax.wenneker.io/install-slim.sh"
SLIM_PS1 = "https://getax.wenneker.io/install-slim.ps1"


def _read(path: Path) -> str:
    return path.read_text(encoding="utf-8")


def _code_lines(text: str) -> list[str]:
    """Lines without comments, so a comment that names a command does not count."""
    return [line for line in text.splitlines() if not line.lstrip().startswith("#")]


class InstallRedirectContract(unittest.TestCase):
    def test_public_copies_match_root(self) -> None:
        self.assertEqual(_read(INSTALL_PS1), _read(SITE_PS1))
        self.assertEqual(_read(INSTALL_SH), _read(SITE_SH))

    def test_sh_is_posix_and_stops_on_errors(self) -> None:
        text = _read(INSTALL_SH)
        self.assertTrue(text.startswith("#!/bin/sh\n"))
        self.assertIn("set -eu", _code_lines(text))

    def test_sh_runs_install_slim_with_the_same_options(self) -> None:
        text = _read(INSTALL_SH)
        self.assertIn(f'URL="${{AX_INSTALL_SLIM_URL:-{SLIM_SH}}}"', text)
        self.assertRegex(text, r'(?m)^sh "\$TMP/install-slim\.sh" "\$@"$')

    def test_sh_removes_its_download_on_exit_and_signals(self) -> None:
        self.assertRegex(_read(INSTALL_SH), r"(?m)^trap 'rm -rf \"\$TMP\"' EXIT INT TERM$")

    def test_ps1_runs_install_slim(self) -> None:
        text = _read(INSTALL_PS1)
        self.assertIn("$env:AX_INSTALL_SLIM_URL", text)
        self.assertIn(f"'{SLIM_PS1}'", text)
        self.assertIn("& ([ScriptBlock]::Create($axInstallSlim))", text)

    def test_ps1_never_exits(self) -> None:
        # Under `irm | iex` an exit closes the caller's PowerShell window.
        for line in _code_lines(_read(INSTALL_PS1)):
            self.assertIsNone(re.search(r"\bexit\b", line, re.I), line)


@unittest.skipUnless(shutil.which("curl"), "curl is not installed")
class InstallRedirectRun(unittest.TestCase):
    """install.sh against a local install-slim.sh served through a file:// URL."""

    def _run(self, slim_body: str, *args: str) -> tuple[subprocess.CompletedProcess, Path]:
        tmp = Path(tempfile.mkdtemp())
        self.addCleanup(shutil.rmtree, tmp, ignore_errors=True)
        slim = tmp / "install-slim.sh"
        slim.write_text(slim_body)
        work = tmp / "work"
        work.mkdir()
        env = dict(os.environ, AX_INSTALL_SLIM_URL=slim.as_uri(), TMPDIR=str(work), OUT=str(tmp / "out"))
        run = subprocess.run(["sh", str(INSTALL_SH), *args], env=env, capture_output=True, text=True,
                             timeout=60)
        return run, tmp

    def test_forwards_every_option_to_install_slim(self) -> None:
        run, tmp = self._run('printf "%s\\n" "$@" > "$OUT"\n', "--version", "2026.1.0", "a b")
        self.assertEqual(run.returncode, 0, run.stderr)
        self.assertEqual((tmp / "out").read_text().splitlines(), ["--version", "2026.1.0", "a b"])
        self.assertIn("installing the headless ax", run.stderr)
        self.assertIn("install-admin.sh", run.stderr)

    def test_leaves_no_download_behind(self) -> None:
        run, tmp = self._run(": > \"$OUT\"\n")
        self.assertEqual(run.returncode, 0, run.stderr)
        self.assertEqual(list((tmp / "work").iterdir()), [])

    def test_a_failing_install_slim_fails_the_install(self) -> None:
        run, tmp = self._run("exit 3\n")
        self.assertEqual(run.returncode, 3)
        self.assertEqual(list((tmp / "work").iterdir()), [])

    def test_a_failed_download_fails_the_install(self) -> None:
        tmp = Path(tempfile.mkdtemp())
        self.addCleanup(shutil.rmtree, tmp, ignore_errors=True)
        env = dict(os.environ, AX_INSTALL_SLIM_URL=(tmp / "missing.sh").as_uri(), TMPDIR=str(tmp))
        run = subprocess.run(["sh", str(INSTALL_SH)], env=env, capture_output=True, text=True, timeout=60)
        self.assertNotEqual(run.returncode, 0)
        self.assertIn("download failed", run.stderr)


if __name__ == "__main__":
    unittest.main()
