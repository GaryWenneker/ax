"""Tests for scripts/homebrew_formula.py (run: python3 -m unittest discover -s scripts -p 'test_homebrew_formula.py')."""

from __future__ import annotations

import sys
import tempfile
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))

import homebrew_formula as hf  # noqa: E402


def sums_text(skip: str = "") -> str:
    lines = []
    for i, name in enumerate(
        f"{bundle}-{os_name}-{arch}.tar.gz"
        for bundle in ("ax-slim", "ax-admin")
        for os_name, arch in hf.PLATFORMS
    ):
        if name != skip:
            lines.append(f"{i:064x}  {name}")
    lines.append(f"{'f' * 64} *ax-slim-win32-x64.zip")
    return "\n".join(lines) + "\n"


class NormalizeTag(unittest.TestCase):
    def test_accepts_with_and_without_v(self) -> None:
        self.assertEqual(hf.normalize_tag("v2026.3.0"), ("v2026.3.0", "2026.3.0"))
        self.assertEqual(hf.normalize_tag(" 2026.3.0 "), ("v2026.3.0", "2026.3.0"))

    def test_rejects_other_shapes(self) -> None:
        for bad in ("latest", "v2026.3", "v2026.3.0-rc1", ""):
            with self.assertRaises(ValueError):
                hf.normalize_tag(bad)


class Render(unittest.TestCase):
    def test_every_platform_gets_its_url_and_checksum(self) -> None:
        sums = hf.parse_sha256sums(sums_text())
        for formula in hf.FORMULAS.values():
            ruby = hf.render(formula, "v2026.3.0", "2026.3.0", sums, hf.DEFAULT_REPO)
            self.assertIn(f"class {formula.class_name} < Formula", ruby)
            # Homebrew reads the version from the URL; `brew audit --strict` rejects a redundant one.
            self.assertNotIn("  version ", ruby)
            self.assertIn(f'bin.install "{formula.exe}"', ruby)
            for os_name, arch in hf.PLATFORMS:
                asset = formula.asset(os_name, arch)
                self.assertIn(f"/releases/download/v2026.3.0/{asset}\"", ruby)
                self.assertIn(f'sha256 "{sums[asset]}"', ruby)
            self.assertNotIn("win32", ruby)

    def test_headless_ax_installs_the_slim_archive(self) -> None:
        ruby = hf.render(hf.FORMULAS["ax"], "v1.2.3", "1.2.3", hf.parse_sha256sums(sums_text()), "o/r")
        self.assertIn("ax-slim-darwin-arm64.tar.gz", ruby)
        self.assertNotIn("/ax-darwin-arm64.tar.gz", ruby)
        self.assertIn('"(headless)"', ruby)

    def test_missing_asset_fails(self) -> None:
        sums = hf.parse_sha256sums(sums_text(skip="ax-admin-linux-arm64.tar.gz"))
        with self.assertRaisesRegex(ValueError, "ax-admin-linux-arm64.tar.gz"):
            hf.render(hf.FORMULAS["ax-admin"], "v1.2.3", "1.2.3", sums, "o/r")


class Main(unittest.TestCase):
    def test_writes_a_tap_layout(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            sums = Path(tmp) / "SHA256SUMS"
            sums.write_text(sums_text(), encoding="utf-8")
            out = Path(tmp) / "tap"
            self.assertEqual(hf.main(["--tag", "v1.2.3", "--out", str(out), "--sums-file", str(sums)]), 0)
            self.assertEqual(sorted(p.name for p in (out / "Formula").iterdir()), ["ax-admin.rb", "ax.rb"])

    def test_malformed_sums_fails(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            sums = Path(tmp) / "SHA256SUMS"
            sums.write_text("not a checksum line\n", encoding="utf-8")
            self.assertEqual(hf.main(["--tag", "v1.2.3", "--out", tmp, "--sums-file", str(sums)]), 1)


if __name__ == "__main__":
    unittest.main()
