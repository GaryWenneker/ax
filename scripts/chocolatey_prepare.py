#!/usr/bin/env python3
"""Build stamped Chocolatey package folders from a release's SHA256SUMS.

The templates in packaging/chocolatey stay untouched: every package is copied
to --out, its placeholders are filled in, and `choco pack` runs there.

  ax-agent  -> the headless ax   (ax-slim-win32-{x64,arm64}.zip, ax.exe)
  ax-admin  -> the admin app     (ax-admin-win32-{x64,arm64}.zip, ax-admin.exe)

Runs anywhere Python 3 runs; no Chocolatey needed.

Every package carries the version's changelog in <releaseNotes>, so the
Chocolatey moderator sees what changed. scripts/release_notes.py writes it
from the commits since the previous tag; --notes-file passes one in.

Usage:
  python3 scripts/chocolatey_prepare.py --tag v2026.3.0 --out dist/chocolatey \
      [--sums-file dist/SHA256SUMS] [--notes-file RELEASE_NOTES.md] [--package ax-agent]
"""

from __future__ import annotations

import argparse
import re
import shutil
import sys
import urllib.request
from dataclasses import dataclass
from pathlib import Path

REPO_ROOT = Path(__file__).resolve().parents[1]
TEMPLATES = REPO_ROOT / "packaging" / "chocolatey"
COMMON_TOOLS = TEMPLATES / "common" / "tools"
DEFAULT_REPO = "GaryWenneker/ax"
PLACEHOLDER = re.compile(r"__AX_[A-Z0-9]+(?:_[A-Z0-9]+)*__")
STAMPED_SUFFIXES = {".nuspec", ".ps1", ".txt"}


@dataclass(frozen=True)
class Package:
    id: str
    bundle: str
    exe: str

    def assets(self) -> tuple[str, str]:
        return (f"{self.bundle}-win32-x64.zip", f"{self.bundle}-win32-arm64.zip")


PACKAGES = {
    "ax-agent": Package("ax-agent", "ax-slim", "ax"),
    "ax-admin": Package("ax-admin", "ax-admin", "ax-admin"),
}


def parse_sha256sums(text: str) -> dict[str, str]:
    """Parse `SHA256SUMS` lines into {filename: lowercase hex}."""
    out: dict[str, str] = {}
    for raw in text.splitlines():
        line = raw.strip()
        if not line or line.startswith("#"):
            continue
        # GNU coreutils: "<sha256>  <name>" or "<sha256> *<name>"
        m = re.match(r"^([0-9a-fA-F]{64})\s+\*?(\S+)\s*$", line)
        if not m:
            raise ValueError(f"unrecognized SHA256SUMS line: {line!r}")
        out[Path(m.group(2)).name] = m.group(1).lower()
    return out


def normalize_tag(tag: str) -> tuple[str, str]:
    tag = tag.strip()
    if not tag:
        raise ValueError("tag is empty")
    version = tag[1:] if tag.startswith("v") else tag
    if not re.fullmatch(r"\d+\.\d+\.\d+", version):
        raise ValueError(f"expected a vX.Y.Z tag, got {tag!r}")
    return f"v{version}", version


def fetch_sums(tag: str, repo: str) -> str:
    url = f"https://github.com/{repo}/releases/download/{tag}/SHA256SUMS"
    with urllib.request.urlopen(url, timeout=60) as resp:  # noqa: S310 — fixed GitHub URL
        return resp.read().decode("utf-8")


def required_checksums(package: Package, sums: dict[str, str]) -> tuple[str, str]:
    missing = [name for name in package.assets() if name not in sums]
    if missing:
        raise KeyError(f"SHA256SUMS is missing {missing} for {package.id}")
    x64, arm64 = package.assets()
    return sums[x64], sums[arm64]


def stamp_text(text: str, values: dict[str, str], where: str) -> str:
    for key, value in values.items():
        text = text.replace(key, value)
    leftover = sorted(set(PLACEHOLDER.findall(text)))
    if leftover:
        raise RuntimeError(f"{where} still has placeholders: {leftover}")
    return text


def release_notes_text(notes: str | None, version: str, repo: str = DEFAULT_REPO) -> str:
    """The changelog as it can sit inside the nuspec's CDATA section."""
    text = (notes or "").strip()
    if not text:
        raise ValueError(f"no release notes for {version}: the package needs a changelog")
    # A CDATA section ends at "]]>"; a placeholder-shaped word would fail the stamp check.
    text = text.replace("]]>", "]] >")
    text = PLACEHOLDER.sub(lambda m: m.group(0).replace("_", "\\_"), text)
    link = f"https://github.com/{repo}/releases/tag/v{version}"
    if link not in text:
        text += f"\n\nRelease page: {link}"
    return text


def build_package(
    package: Package, version: str, sums: dict[str, str], out_dir: Path, notes: str
) -> Path:
    """Copy one package template to out_dir/<id>, stamped. Returns that folder."""
    sha_x64, sha_arm64 = required_checksums(package, sums)
    values = {
        "__AX_PACKAGE__": package.id,
        "__AX_BUNDLE__": package.bundle,
        "__AX_EXE__": package.exe,
        "__AX_VERSION__": version,
        "__AX_SHA256_X64__": sha_x64,
        "__AX_SHA256_ARM64__": sha_arm64,
        "__AX_RELEASE_NOTES__": release_notes_text(notes, version),
    }
    dest = out_dir / package.id
    if dest.exists():
        shutil.rmtree(dest)
    (dest / "tools").mkdir(parents=True)
    sources = [(TEMPLATES / package.id / f"{package.id}.nuspec", dest / f"{package.id}.nuspec")]
    sources += [(src, dest / "tools" / src.name) for src in sorted(COMMON_TOOLS.iterdir())]
    for src, target in sources:
        if src.suffix.lower() in STAMPED_SUFFIXES:
            text = stamp_text(src.read_text(encoding="utf-8"), values, str(src))
            target.write_text(text, encoding="utf-8", newline="\n")
        else:
            shutil.copy2(src, target)
    return dest


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--tag", required=True, help="Release tag, e.g. v2026.3.0")
    parser.add_argument("--out", type=Path, required=True, help="Folder for the stamped packages")
    parser.add_argument("--repo", default=DEFAULT_REPO)
    parser.add_argument("--sums-file", type=Path, help="Local SHA256SUMS instead of downloading")
    parser.add_argument(
        "--notes-file",
        type=Path,
        help="Changelog for this version (default: scripts/release_notes.py from git history)",
    )
    parser.add_argument(
        "--package",
        action="append",
        choices=sorted(PACKAGES),
        help="Only this package (repeatable; default: all)",
    )
    args = parser.parse_args(argv)

    tag, version = normalize_tag(args.tag)
    raw = args.sums_file.read_text(encoding="utf-8") if args.sums_file else fetch_sums(tag, args.repo)
    sums = parse_sha256sums(raw)
    if args.notes_file:
        notes = args.notes_file.read_text(encoding="utf-8")
    else:
        from release_notes import notes_for

        notes = notes_for(tag, repo=args.repo)
    args.out.mkdir(parents=True, exist_ok=True)
    for package_id in args.package or sorted(PACKAGES):
        dest = build_package(PACKAGES[package_id], version, sums, args.out, notes)
        print(f"{package_id} {version} -> {dest}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
