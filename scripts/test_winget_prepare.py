#!/usr/bin/env python3
"""Unit tests for scripts/winget_prepare.py (no winget needed)."""

from __future__ import annotations

import tempfile
import unittest
from pathlib import Path

from chocolatey_prepare import PLACEHOLDER
from winget_prepare import (
    ASSETS,
    MAX_NOTES,
    PACKAGE_ID,
    TEMPLATES,
    build_manifest,
    manifest_dir,
    release_notes_block,
    required_checksums,
)

SUMS = {
    "ax-slim-win32-x64.zip": "a" * 64,
    "ax-slim-win32-arm64.zip": "b" * 64,
}
NOTES = "## ax 2026.3.0\n\n### Fixes\n\n- Index lock on Windows\n"
# The newest manifest schema the winget of GitHub's Windows runners knows. With a
# later one, `winget validate` warns that the schema header is not the expected
# one and ends with a non-zero status.
SCHEMA = "1.10.0"
FILES = {
    "version": f"{PACKAGE_ID}.yaml",
    "installer": f"{PACKAGE_ID}.installer.yaml",
    "defaultLocale": f"{PACKAGE_ID}.locale.en-US.yaml",
}


def read(path: Path) -> str:
    """The file's text with its line ends as they are on disk."""
    return path.read_bytes().decode("utf-8")


class WingetPrepareTests(unittest.TestCase):
    def test_the_manifest_sits_where_winget_pkgs_keeps_it(self) -> None:
        self.assertEqual(
            manifest_dir(Path("out"), "2026.3.0"),
            Path("out/manifests/g/GaryWenneker/ax/2026.3.0"),
        )
        with tempfile.TemporaryDirectory() as tmp:
            dest = build_manifest("2026.3.0", SUMS, Path(tmp), NOTES)
            self.assertEqual(dest, manifest_dir(Path(tmp), "2026.3.0"))
            self.assertEqual(sorted(p.name for p in dest.iterdir()), sorted(FILES.values()))

    def test_every_file_is_stamped_and_written_as_winget_pkgs_writes_them(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            dest = build_manifest("2026.3.0", SUMS, Path(tmp), NOTES)
            for kind, name in FILES.items():
                with self.subTest(file=name):
                    text = read(dest / name)
                    header = f"# yaml-language-server: $schema=https://aka.ms/winget-manifest.{kind}.{SCHEMA}.schema.json\r\n"
                    self.assertTrue(text.startswith(header), text[:120])
                    self.assertEqual(PLACEHOLDER.findall(text), [])
                    # CRLF line ends only, and no tab: YAML indents with spaces.
                    self.assertNotIn("\n", text.replace("\r\n", ""))
                    self.assertNotIn("\r", text.replace("\r\n", ""))
                    self.assertNotIn("\t", text)
                    self.assertIn(f"PackageIdentifier: {PACKAGE_ID}\r\n", text)
                    self.assertIn("PackageVersion: 2026.3.0\r\n", text)
                    self.assertIn(f"ManifestType: {kind}\r\n", text)
                    self.assertTrue(text.endswith(f"ManifestVersion: {SCHEMA}\r\n"), text[-60:])

    def test_the_installer_names_both_archives_of_the_release(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            dest = build_manifest("2026.3.0", SUMS, Path(tmp), NOTES)
            text = read(dest / FILES["installer"]).replace("\r\n", "\n")
        self.assertIn("InstallerType: zip\nNestedInstallerType: portable\n", text)
        for arch, sha in (("x64", "A" * 64), ("arm64", "B" * 64)):
            self.assertIn(
                f"- Architecture: {arch}\n"
                "  NestedInstallerFiles:\n"
                f"  - RelativeFilePath: ax-slim-win32-{arch}\\ax.exe\n"
                "    PortableCommandAlias: ax\n"
                f"  InstallerUrl: https://github.com/GaryWenneker/ax/releases/download/v2026.3.0/{ASSETS[arch]}\n"
                f"  InstallerSha256: {sha}\n",
                text,
            )

    def test_the_locale_file_carries_the_changelog(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            dest = build_manifest("2026.3.0", SUMS, Path(tmp), NOTES)
            text = read(dest / FILES["defaultLocale"]).replace("\r\n", "\n")
        self.assertIn(
            "ReleaseNotes: |-\n"
            "  ## ax 2026.3.0\n"
            "\n"
            "  ### Fixes\n"
            "\n"
            "  - Index lock on Windows\n"
            "ReleaseNotesUrl: https://github.com/GaryWenneker/ax/releases/tag/v2026.3.0\n",
            text,
        )

    def test_a_missing_archive_fails(self) -> None:
        with self.assertRaises(KeyError):
            required_checksums({"ax-slim-win32-x64.zip": "a" * 64})

    def test_release_notes_are_required(self) -> None:
        for empty in (None, "", "  \n\t\n"):
            with self.assertRaises(ValueError):
                release_notes_block(empty, "2026.3.0")

    def test_release_notes_cannot_break_the_file(self) -> None:
        block = release_notes_block(
            "  first line\r\n\tkeeps __AX_VERSION__ as text\rbell\x07 and escape\x1b[0m\n\n   \nlast   ",
            "2026.3.0",
        )
        self.assertEqual(
            block.split("\n"),
            ["  first line", "  \tkeeps \\_\\_AX\\_VERSION\\_\\_ as text", "  bell and escape[0m", "", "", "  last"],
        )
        self.assertEqual(PLACEHOLDER.findall(block), [])

    def test_long_release_notes_are_cut_at_a_line_and_point_to_the_release(self) -> None:
        notes = "\n".join(f"- change number {n} of this release" for n in range(1000))
        self.assertGreater(len(notes), MAX_NOTES)
        block = release_notes_block(notes, "2026.3.0")
        text = "\n".join(line[2:] for line in block.split("\n"))
        self.assertLessEqual(len(text), MAX_NOTES)
        lines = text.split("\n")
        self.assertEqual(lines[-1], "The rest is on https://github.com/GaryWenneker/ax/releases/tag/v2026.3.0")
        for line in lines[:-2]:
            self.assertRegex(line, r"^- change number \d+ of this release$")

    def test_templates_stay_unstamped(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            build_manifest("2026.3.0", SUMS, Path(tmp), NOTES)
        installer = (TEMPLATES / FILES["installer"]).read_text(encoding="utf-8")
        self.assertIn("__AX_SHA256_X64__", installer)
        self.assertEqual(sorted(p.name for p in TEMPLATES.glob("*.yaml")), sorted(FILES.values()))


if __name__ == "__main__":
    unittest.main()
