#!/usr/bin/env python3
"""Write a folder as a zip whose entry names use forward slashes, or check one.

  python scripts/zip_folder.py <folder> <out.zip>
  python scripts/zip_folder.py --check <archive.zip>...
  python scripts/zip_folder.py --extract <archive.zip> <folder>

The release packs the Windows programs with this on every host. Windows
PowerShell's Compress-Archive names an entry `folder\\file`. The ZIP format asks
for forward slashes, and winget's archive scan refuses a zip that has a
backslash in an entry name, so such a release cannot be installed through a
winget manifest.

`<folder> <out.zip>` writes every file of the folder as `<folder name>/<path>`
and no entry for a directory. `--check` prints each entry name a strict reader
refuses and ends with status 1 when there is one. `--extract` unpacks an archive
under a folder and reads an entry named with a backslash as a path, so an
archive of a release up to 2026.13.14 unpacks the same on every host.
Standard library only.
"""

from __future__ import annotations

import re
import shutil
import sys
import zipfile
from pathlib import Path

# The longest file name and the longest part of one that winget's scan accepts.
MAX_NAME = 4096
MAX_PART = 255
CONTROL = re.compile(r"[\x00-\x1f\x7f]")
DRIVE = re.compile(r"^[A-Za-z]:")


def entry_problem(name: str) -> str | None:
    """Why a strict reader refuses this entry name, or None when it does not."""
    if "\\" in name:
        return "is named with a backslash; the ZIP format asks for forward slashes"
    if CONTROL.search(name):
        return "has a control character in its name"
    if name.startswith("/") or DRIVE.match(name):
        return "has an absolute path as its name"
    parts = name.split("/")
    if ".." in parts:
        return "has `..` in its name"
    if len(name.encode("utf-8")) > MAX_NAME or any(len(part.encode("utf-8")) > MAX_PART for part in parts):
        return "has a name that is too long"
    return None


def raw_names(archive: Path) -> list[str]:
    """The entry names as the file stores them.

    On Windows `ZipInfo.filename` already has its backslashes replaced, which
    would hide the very thing this looks for; `orig_filename` has not.
    """
    with zipfile.ZipFile(archive) as z:
        return [info.orig_filename for info in z.infolist()]


def check_zip(archive: Path) -> list[str]:
    """One line for each entry of the archive that a strict reader refuses."""
    names = raw_names(archive)
    if not names:
        return [f"{archive.name}: holds no entry"]
    problems = []
    for name in names:
        problem = entry_problem(name)
        if problem:
            problems.append(f"{archive.name}: the entry {name!r} {problem}")
    return problems


def zip_folder(folder: Path, out: Path) -> list[str]:
    """Write the files of `folder` to the zip `out`. Returns the entry names."""
    if not folder.name:
        raise ValueError(f"{folder} has no name to pack its files under")
    files = sorted(path for path in folder.rglob("*") if path.is_file())
    if not files:
        raise ValueError(f"{folder} holds no file to pack")
    names = [f"{folder.name}/{path.relative_to(folder).as_posix()}" for path in files]
    for name in names:
        problem = entry_problem(name)
        if problem:
            raise ValueError(f"the entry {name!r} {problem}")
    part = out.with_name(out.name + ".part")
    try:
        with zipfile.ZipFile(part, "w", zipfile.ZIP_DEFLATED) as z:
            for path, name in zip(files, names):
                z.write(path, name)
        written = raw_names(part)
        if written != names:
            raise ValueError(f"{out.name} was written with the entries {written}, not {names}")
        part.replace(out)
    finally:
        part.unlink(missing_ok=True)
    return names


def extract_zip(archive: Path, dest: Path) -> list[str]:
    """Unpack the files of `archive` under `dest`. Returns their paths, with forward slashes.

    A backslash in an entry name is read as a path separator, as the program
    that wrote it meant it. A name that would leave `dest` is refused.
    """
    written = []
    with zipfile.ZipFile(archive) as z:
        for info in z.infolist():
            name = info.orig_filename.replace("\\", "/")
            if name.endswith("/"):
                continue
            problem = entry_problem(name)
            if problem:
                raise ValueError(f"{archive.name}: the entry {info.orig_filename!r} {problem}")
            target = dest.joinpath(*name.split("/"))
            target.parent.mkdir(parents=True, exist_ok=True)
            with z.open(info) as source, target.open("wb") as out:
                shutil.copyfileobj(source, out)
            written.append(name)
    if not written:
        raise ValueError(f"{archive.name}: holds no file")
    return written


def main(argv: list[str] | None = None) -> int:
    args = sys.argv[1:] if argv is None else argv
    if args[:1] == ["--check"] and len(args) > 1:
        problems = [line for archive in args[1:] for line in check_zip(Path(archive))]
        for line in problems:
            print(line, file=sys.stderr)
        return 1 if problems else 0
    if args[:1] == ["--extract"] and len(args) == 3:
        try:
            extract_zip(Path(args[1]), Path(args[2]))
        except (ValueError, OSError, zipfile.BadZipFile) as err:
            print(f"zip_folder: {err}", file=sys.stderr)
            return 1
        return 0
    if len(args) != 2 or args[0].startswith("-"):
        print(__doc__, file=sys.stderr)
        return 2
    folder, out = Path(args[0]), Path(args[1])
    if not folder.is_dir():
        print(f"not a folder: {folder}", file=sys.stderr)
        return 2
    try:
        zip_folder(folder, out)
    except ValueError as err:
        print(f"zip_folder: {err}", file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main())
