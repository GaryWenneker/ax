#!/usr/bin/env python3
"""Stamp the winget manifest of headless ax for one release.

The templates in packaging/winget hold placeholders. This script fills them
from the SHA256SUMS and the changelog of the release, and writes the three
files in the folder the winget-pkgs repository keeps them in:

  <out>/manifests/g/GaryWenneker/ax/<version>/

  python scripts/winget_prepare.py --tag v2026.14.0 --out out/winget

It prints that folder. `winget validate --manifest <folder>` checks it and
`wingetcreate submit <folder>` sends it to winget-pkgs.

A test of the packaging has no release to point at. `--archives <folder>` takes
the checksums from the two archives in a folder, and `--download-base <address>`
names where that folder is served (scripts/winget-local-release.sh uses both).
"""

from __future__ import annotations

import argparse
import hashlib
import re
import shutil
import sys
from pathlib import Path

from chocolatey_prepare import (
    DEFAULT_REPO,
    PLACEHOLDER,
    REPO_ROOT,
    fetch_sums,
    normalize_tag,
    parse_sha256sums,
    stamp_text,
)

TEMPLATES = REPO_ROOT / "packaging" / "winget"
PACKAGE_ID = "GaryWenneker.ax"
# The Windows archives of headless ax, by winget architecture.
ASSETS = {"x64": "ax-slim-win32-x64.zip", "arm64": "ax-slim-win32-arm64.zip"}
# The schema allows 10,000 characters of release notes.
MAX_NOTES = 10_000
# What a YAML file may not hold as text: C0 controls other than tab and newline,
# DEL and the C1 controls.
CONTROL = re.compile(r"[\x00-\x08\x0b-\x1f\x7f-\x9f]")
# Where the archives are downloaded from: a plain http(s) address without a query.
DOWNLOAD_BASE = re.compile(r"https?://[A-Za-z0-9.\-]+(:\d+)?(/[A-Za-z0-9._~/\-]*)?")


def release_download_base(version: str, repo: str = DEFAULT_REPO) -> str:
    """The folder of a GitHub release's assets."""
    return f"https://github.com/{repo}/releases/download/v{version}"


def manifest_dir(out_dir: Path, version: str) -> Path:
    """Where winget-pkgs keeps this version: manifests/<letter>/<publisher>/<package>/<version>."""
    publisher, package = PACKAGE_ID.split(".", 1)
    return out_dir / "manifests" / publisher[0].lower() / publisher / package / version


def required_checksums(sums: dict[str, str]) -> dict[str, str]:
    missing = [name for name in ASSETS.values() if name not in sums]
    if missing:
        raise KeyError(f"SHA256SUMS is missing {missing} for {PACKAGE_ID}")
    return {arch: sums[name].upper() for arch, name in ASSETS.items()}


def archive_checksums(folder: Path) -> dict[str, str]:
    """The SHA-256 of each Windows archive in `folder`, by file name."""
    sums = {}
    for name in ASSETS.values():
        path = folder / name
        if path.is_file():
            sums[name] = hashlib.sha256(path.read_bytes()).hexdigest()
    return sums


def release_notes_block(notes: str | None, version: str, repo: str = DEFAULT_REPO) -> str:
    """The changelog as the lines of a YAML block scalar, indented two spaces."""
    text = CONTROL.sub("", (notes or "").replace("\r\n", "\n").replace("\r", "\n")).strip()
    if not text:
        raise ValueError(f"no release notes for {version}: the package needs a changelog")
    # A placeholder-shaped word would fail the stamp check.
    text = PLACEHOLDER.sub(lambda m: m.group(0).replace("_", "\\_"), text)
    if len(text) > MAX_NOTES:
        more = f"\n\nThe rest is on https://github.com/{repo}/releases/tag/v{version}"
        kept = text[: MAX_NOTES - len(more)]
        # Cut at the end of a line, so that no entry stops halfway.
        text = kept[: kept.rfind("\n")].rstrip() + more
    return "\n".join(f"  {line.rstrip()}" if line.strip() else "" for line in text.split("\n"))


def build_manifest(
    version: str,
    sums: dict[str, str],
    out_dir: Path,
    notes: str,
    repo: str = DEFAULT_REPO,
    download_base: str | None = None,
) -> Path:
    """Write the stamped manifest of `version` under out_dir. Returns its folder.

    `download_base` is the address the two archives are served from. Without it
    that is the GitHub release of `version`; a test serves them from its own machine.
    """
    checksums = required_checksums(sums)
    base = (download_base or release_download_base(version, repo)).rstrip("/")
    if not DOWNLOAD_BASE.fullmatch(base):
        raise ValueError(f"not an address to download the archives from: {base}")
    values = {
        "__AX_VERSION__": version,
        "__AX_REPO__": repo,
        "__AX_DOWNLOAD_BASE__": base,
        "__AX_SHA256_X64__": checksums["x64"],
        "__AX_SHA256_ARM64__": checksums["arm64"],
        "__AX_RELEASE_NOTES__": release_notes_block(notes, version, repo),
    }
    dest = manifest_dir(out_dir, version)
    if dest.exists():
        shutil.rmtree(dest)
    dest.mkdir(parents=True)
    for src in sorted(TEMPLATES.glob(f"{PACKAGE_ID}*.yaml")):
        text = stamp_text(src.read_text(encoding="utf-8"), values, str(src))
        # winget-pkgs keeps its manifests in UTF-8 without a BOM, with CRLF line ends.
        (dest / src.name).write_text(text, encoding="utf-8", newline="\r\n")
    return dest


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--tag", required=True, help="Release tag, e.g. v2026.14.0")
    parser.add_argument("--out", type=Path, required=True, help="Folder to write manifests/... in")
    parser.add_argument("--repo", default=DEFAULT_REPO)
    source = parser.add_mutually_exclusive_group()
    source.add_argument("--sums-file", type=Path, help="Local SHA256SUMS instead of downloading")
    source.add_argument("--archives", type=Path, help="Folder with the two archives, to take the checksums from")
    parser.add_argument(
        "--download-base",
        help="Address the two archives are served from (default: the GitHub release of the tag)",
    )
    parser.add_argument(
        "--notes-file",
        type=Path,
        help="Changelog for this version (default: scripts/release_notes.py from git history)",
    )
    args = parser.parse_args(argv)

    tag, version = normalize_tag(args.tag)
    if args.archives:
        sums = archive_checksums(args.archives)
    else:
        raw = args.sums_file.read_text(encoding="utf-8") if args.sums_file else fetch_sums(tag, args.repo)
        sums = parse_sha256sums(raw)
    if args.notes_file:
        notes = args.notes_file.read_text(encoding="utf-8")
    else:
        from release_notes import notes_for

        notes = notes_for(tag, repo=args.repo)
    args.out.mkdir(parents=True, exist_ok=True)
    try:
        print(build_manifest(version, sums, args.out, notes, args.repo, args.download_base))
    except (KeyError, ValueError) as err:
        print(f"winget_prepare: {err.args[0] if err.args else err}", file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main())
