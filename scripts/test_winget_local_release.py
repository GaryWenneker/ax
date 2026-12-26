#!/usr/bin/env python3
"""Tests scripts/winget-local-release.sh on stand-in archives (no winget needed)."""

from __future__ import annotations

import hashlib
import os
import shutil
import subprocess
import tempfile
import unittest
import zipfile
from pathlib import Path

from zip_folder import raw_names

ROOT = Path(__file__).resolve().parent.parent
SCRIPT = ROOT / "scripts" / "winget-local-release.sh"
ADDRESS = "http://127.0.0.1:8765"


# On Windows a bare `bash` can be the launcher of WSL instead of Git Bash; the
# winget workflow runs the script there in a Git Bash step.
@unittest.skipIf(os.name == "nt" or shutil.which("bash") is None, "needs a POSIX bash")
class LocalRelease(unittest.TestCase):
    def setUp(self) -> None:
        self.tmp = tempfile.TemporaryDirectory()
        self.addCleanup(self.tmp.cleanup)
        self.release = Path(self.tmp.name) / "release"
        self.out = Path(self.tmp.name) / "out"
        self.release.mkdir()
        for arch in ("x64", "arm64"):
            # Named with a backslash, as Compress-Archive wrote the releases up to 2026.13.14.
            with zipfile.ZipFile(self.release / f"ax-slim-win32-{arch}.zip", "w", zipfile.ZIP_DEFLATED) as z:
                z.writestr(f"ax-slim-win32-{arch}\\ax.exe", f"MZ stand-in {arch}")

    def run_script(self, *args: str) -> subprocess.CompletedProcess[str]:
        return subprocess.run(["bash", str(SCRIPT), *args], capture_output=True, text=True, check=False)

    def test_the_programs_are_packed_again_and_the_manifest_points_at_the_address(self) -> None:
        self.assertEqual(raw_names(self.release / "ax-slim-win32-x64.zip"), ["ax-slim-win32-x64\\ax.exe"])
        # Twice: a second run replaces what the first one wrote.
        for _ in range(2):
            done = self.run_script(str(self.release), str(self.out), "2026.3.0", ADDRESS)
            self.assertEqual(done.returncode, 0, done.stderr)
        manifest = Path(done.stdout.strip())
        self.assertEqual(manifest, (self.out / "winget/manifests/g/GaryWenneker/ax/2026.3.0").resolve())
        installer = (manifest / "GaryWenneker.ax.installer.yaml").read_bytes().decode("utf-8").replace("\r\n", "\n")
        for arch in ("x64", "arm64"):
            name = f"ax-slim-win32-{arch}"
            served = self.out / "served" / f"{name}.zip"
            self.assertEqual(raw_names(served), [f"{name}/ax.exe"])
            with zipfile.ZipFile(served) as z:
                self.assertEqual(z.read(f"{name}/ax.exe"), f"MZ stand-in {arch}".encode())
            sha = hashlib.sha256(served.read_bytes()).hexdigest().upper()
            self.assertIn(
                f"  - RelativeFilePath: {name}\\ax.exe\n"
                "    PortableCommandAlias: ax\n"
                f"  InstallerUrl: {ADDRESS}/{name}.zip\n"
                f"  InstallerSha256: {sha}\n",
                installer,
            )
        self.assertEqual(sorted(p.name for p in (self.out / "served").iterdir()), ["ax-slim-win32-arm64.zip", "ax-slim-win32-x64.zip"])
        self.assertFalse((self.out / "programs").exists())

    def test_a_release_without_both_archives_is_refused(self) -> None:
        (self.release / "ax-slim-win32-arm64.zip").unlink()
        done = self.run_script(str(self.release), str(self.out), "2026.3.0", ADDRESS)
        self.assertEqual(done.returncode, 1)
        self.assertIn("ax-slim-win32-arm64.zip", done.stderr)
        self.assertEqual(done.stdout, "")

    def test_an_archive_that_holds_another_file_is_refused(self) -> None:
        with zipfile.ZipFile(self.release / "ax-slim-win32-x64.zip", "w") as z:
            z.writestr("something-else/ax.exe", "MZ")
        done = self.run_script(str(self.release), str(self.out), "2026.3.0", ADDRESS)
        self.assertEqual(done.returncode, 1)
        self.assertIn("holds no ax-slim-win32-x64/ax.exe", done.stderr)

    def test_a_wrong_version_or_address_is_refused(self) -> None:
        done = self.run_script(str(self.release), str(self.out), "v2026.3", ADDRESS)
        self.assertEqual(done.returncode, 1)
        self.assertIn("not a version", done.stderr)
        done = self.run_script(str(self.release), str(self.out), "2026.3.0", "ftp://example.org")
        self.assertEqual(done.returncode, 1)
        self.assertIn("not an address", done.stderr)
        self.assertEqual(done.stdout, "")


if __name__ == "__main__":
    unittest.main()
