#!/usr/bin/env python3
"""Unit tests for scripts/chocolatey_prepare.py (no Chocolatey needed)."""

from __future__ import annotations

import re
import tempfile
import unittest
from pathlib import Path

from chocolatey_prepare import (
    PACKAGES,
    REPO_ROOT,
    TEMPLATES,
    PLACEHOLDER,
    build_package,
    release_notes_text,
    normalize_tag,
    parse_sha256sums,
    required_checksums,
)

SUMS = {
    "ax-slim-win32-x64.zip": "a" * 64,
    "ax-slim-win32-arm64.zip": "b" * 64,
    "ax-admin-win32-x64.zip": "c" * 64,
    "ax-admin-win32-arm64.zip": "d" * 64,
}
NOTES = "## ax 2026.3.0\n\n### Fixes\n\n- Index lock on Windows\n"
SAMPLE = "".join(f"{digest}  {name}\n" for name, digest in SUMS.items())


class ChocolateyPrepareTests(unittest.TestCase):
    def test_parse_sha256sums(self) -> None:
        self.assertEqual(parse_sha256sums(SAMPLE), SUMS)
        self.assertEqual(parse_sha256sums(f"{'A' * 64} *x.zip\n"), {"x.zip": "a" * 64})
        with self.assertRaises(ValueError):
            parse_sha256sums("not a checksum line\n")

    def test_normalize_tag(self) -> None:
        self.assertEqual(normalize_tag("v2026.3.0"), ("v2026.3.0", "2026.3.0"))
        self.assertEqual(normalize_tag("2026.3.0"), ("v2026.3.0", "2026.3.0"))
        with self.assertRaises(ValueError):
            normalize_tag("v2026.3")

    def test_missing_asset_fails(self) -> None:
        with self.assertRaises(KeyError):
            required_checksums(PACKAGES["ax-admin"], {"ax-admin-win32-x64.zip": "c" * 64})

    def test_build_every_package(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            out = Path(tmp)
            for package in PACKAGES.values():
                dest = build_package(package, "2026.3.0", SUMS, out, NOTES)
                nuspec = (dest / f"{package.id}.nuspec").read_text(encoding="utf-8")
                install = (dest / "tools" / "chocolateyInstall.ps1").read_text(encoding="utf-8")
                verification = (dest / "tools" / "VERIFICATION.txt").read_text(encoding="utf-8")
                self.assertIn(f"<id>{package.id}</id>", nuspec)
                self.assertIn("<version>2026.3.0</version>", nuspec)
                self.assertIn("<releaseNotes><![CDATA[## ax 2026.3.0", nuspec)
                self.assertIn("- Index lock on Windows", nuspec)
                self.assertIn("releases/tag/v2026.3.0]]></releaseNotes>", nuspec)
                x64, arm64 = required_checksums(package, SUMS)
                for text in (install, verification):
                    self.assertIn(x64, text)
                    self.assertIn(arm64, text)
                self.assertIn(f"$bundle = '{package.bundle}'", install)
                self.assertIn(f"$exeName = '{package.exe}.exe'", install)
                for path in dest.rglob("*"):
                    if path.is_file():
                        text = path.read_text(encoding="utf-8")
                        self.assertEqual(PLACEHOLDER.findall(text), [], path)
                        self.assertFalse(text.startswith("﻿"), path)

    def test_templates_stay_unstamped(self) -> None:
        root = Path(__file__).resolve().parents[1] / "packaging" / "chocolatey"
        with tempfile.TemporaryDirectory() as tmp:
            build_package(PACKAGES["ax-agent"], "2026.3.0", SUMS, Path(tmp), NOTES)
        install = (root / "common" / "tools" / "chocolateyInstall.ps1").read_text(encoding="utf-8")
        self.assertIn("__AX_SHA256_X64__", install)


    def test_release_notes_are_required_and_safe(self) -> None:
        with self.assertRaises(ValueError):
            release_notes_text("  ", "2026.3.0")
        text = release_notes_text("- ends ]]> here\n- keeps __AX_VERSION__ as text", "2026.3.0")
        self.assertNotIn("]]>", text)
        self.assertEqual(PLACEHOLDER.findall(text), [])
        self.assertTrue(text.endswith("Release page: https://github.com/GaryWenneker/ax/releases/tag/v2026.3.0"))

    def test_icon_is_a_file_on_main(self) -> None:
        # The icon URL serves a file from main. Not jsDelivr: for this repository
        # it answers @main with "Package size exceeded" now and then.
        for package_id in PACKAGES:
            nuspec = (TEMPLATES / package_id / f"{package_id}.nuspec").read_text(encoding="utf-8")
            m = re.search(r"<iconUrl>https://raw\.githubusercontent\.com/GaryWenneker/ax/main/([^<]+)</iconUrl>", nuspec)
            self.assertIsNotNone(m, package_id)
            icon = REPO_ROOT / m.group(1)
            self.assertTrue(icon.is_file(), f"{package_id}: {icon}")
            self.assertEqual(icon.read_bytes()[:8], b"\x89PNG\r\n\x1a\n", package_id)

if __name__ == "__main__":
    unittest.main()
