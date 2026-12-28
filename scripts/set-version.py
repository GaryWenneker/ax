#!/usr/bin/env python3
"""Sets the release version of headless ax and ax-admin.

Versions follow the year: YEAR.BUILD.0. Each year starts at build 1, and every
release in that year raises the build number by one (2026.1.0, 2026.2.0, ...).
A fix on top of a released build may raise the last part (2026.4.1).

  python3 scripts/set-version.py --next      # the next build: 2026.4.0 -> 2026.5.0, or YEAR.1.0 in a new year
  python3 scripts/set-version.py --show      # print the current version
  python3 scripts/set-version.py 2026.5.0    # an explicit version

The version goes on every workspace crate, on the ax-admin web UI package, on
those crates' entries in Cargo.lock and on the agent plugin manifests. The old ax
(ax-web, ax-desktop-client and the Command Center web UI) is left as it is.
Fails when a file does not carry exactly one version declaration in the expected place.
"""

import datetime
import json
import pathlib
import re
import sys

ROOT = pathlib.Path(__file__).resolve().parent.parent
PACKAGE_VERSION = re.compile(r'(?m)^(\[package\]\n(?:[^\[\n].*\n)*?)version = "([^"]+)"')
PACKAGE_NAME = re.compile(r'(?m)^\[package\]\n(?:[^\[\n].*\n)*?name = "([^"]+)"')
# The old ax: frozen, never written (see the slim-ax-only rule).
OLD_AX_CRATES = {"ax-web", "ax-desktop-client"}
VERSION_RE = re.compile(r"\d+\.\d+\.\d+")
# The plugins that install ax in an agent are released with it: Gemini CLI takes
# an update from the release tag and expects the manifest to name the same version.
PLUGIN_MANIFESTS = (
    "packaging/claude-code-plugin/.claude-plugin/plugin.json",
    "packaging/codex-plugin/.codex-plugin/plugin.json",
    "gemini-extension.json",
)


def crate_name(text: str, path: pathlib.Path) -> str:
    m = PACKAGE_NAME.search(text)
    if not m:
        sys.exit(f"FAIL: no [package] name in {path}")
    return m.group(1)


def current_version() -> str:
    text = (ROOT / "crates/ax-cli/Cargo.toml").read_text(encoding="utf-8")
    m = PACKAGE_VERSION.search(text)
    if not m:
        sys.exit("FAIL: no [package] version in crates/ax-cli/Cargo.toml")
    return m.group(2)


def next_version(current: str, year: int) -> str:
    """The next build of `year`; a new year starts again at build 1."""
    parts = [int(p) for p in current.split(".")]
    if parts[0] == year:
        return f"{year}.{parts[1] + 1}.0"
    if parts[0] > year:
        sys.exit(f"FAIL: current version {current} is ahead of the year {year}")
    return f"{year}.1.0"


def set_crate(path: pathlib.Path, text: str, version: str) -> None:
    updated, count = PACKAGE_VERSION.subn(rf'\g<1>version = "{version}"', text, count=1)
    if count != 1:
        sys.exit(f"FAIL: no [package] version in {path}")
    path.write_text(updated, encoding="utf-8")


def set_package(path: pathlib.Path, version: str, lock: bool) -> None:
    data = json.loads(path.read_text(encoding="utf-8"))
    data["version"] = version
    if lock:
        data["packages"][""]["version"] = version
    path.write_text(json.dumps(data, indent=2, ensure_ascii=False) + "\n", encoding="utf-8")


def set_lock(names: set[str], version: str) -> int:
    path = ROOT / "Cargo.lock"
    text = path.read_text(encoding="utf-8")
    changed = 0

    def repl(m: re.Match) -> str:
        nonlocal changed
        if m.group(2) not in names:
            return m.group(0)
        changed += 1
        return f'{m.group(1)}version = "{version}"'

    updated = re.sub(
        r'(?m)^(\[\[package\]\]\nname = "([^"]+)"\n)version = "[^"]+"', repl, text
    )
    path.write_text(updated, encoding="utf-8")
    return changed


def main() -> None:
    args = sys.argv[1:]
    if args == ["--show"]:
        print(current_version())
        return
    if args == ["--next"]:
        version = next_version(current_version(), datetime.date.today().year)
    elif len(args) == 1 and VERSION_RE.fullmatch(args[0]):
        version = args[0]
    else:
        sys.exit("usage: set-version.py --next | --show | YEAR.BUILD.PATCH")

    crates = sorted((ROOT / "crates").glob("*/Cargo.toml"))
    if not crates:
        sys.exit("FAIL: no crates found")
    names = set()
    for path in crates:
        text = path.read_text(encoding="utf-8")
        name = crate_name(text, path)
        if name in OLD_AX_CRATES:
            continue
        set_crate(path, text, version)
        names.add(name)
    # ax-admin is released together with ax and carries the same version.
    ui = ROOT / "crates/ax-admin/web-ui"
    set_package(ui / "package.json", version, lock=False)
    set_package(ui / "package-lock.json", version, lock=True)
    for manifest in PLUGIN_MANIFESTS:
        set_package(ROOT / manifest, version, lock=False)
    locked = set_lock(names, version)
    print(
        f"set {version} on {len(names)} crates ({locked} in Cargo.lock), the ax-admin web UI package "
        f"and {len(PLUGIN_MANIFESTS)} agent plugin manifests"
    )


if __name__ == "__main__":
    main()
