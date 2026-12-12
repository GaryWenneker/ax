#!/usr/bin/env python3
"""Write the changes of one ax release as a short, readable changelog.

The Chocolatey packages carry it in <releaseNotes>, so a moderator can see
what changed in the version under review. The list comes from the commit
subjects between the previous release tag and this one; release chores
(version bumps, template and pointer moves, merges) are left out.

Usage:
  python3 scripts/release_notes.py --tag v2026.11.0 [--previous v2026.10.1] \
      [--out RELEASE_NOTES.md]
"""

from __future__ import annotations

import argparse
import re
import subprocess
import sys
from pathlib import Path

REPO_ROOT = Path(__file__).resolve().parents[1]
DEFAULT_REPO = "GaryWenneker/ax"
MAX_ITEMS = 60
TAG_RE = re.compile(r"^v\d+\.\d+\.\d+$")

# Commit subjects that are release bookkeeping, not a change a user sees.
CHORE = re.compile(
    r"^(version \d|move the deployment templates|point the release pointer|"
    r"merge (pull request|branch|remote)|bump |release v?\d)",
    re.IGNORECASE,
)
DOCS = re.compile(r"^(docs?|site|screenshots?)\b", re.IGNORECASE)
DOCS_PREFIX = re.compile(r"^docs?:\s*", re.IGNORECASE)
TEST_ONLY = re.compile(r"^[^:]*\btests?:", re.IGNORECASE)
FIX = re.compile(r"\b(fix(es|ed)?|bug|crash|regression|no longer|repair)\b", re.IGNORECASE)
CONVENTIONAL = re.compile(r"^(feat|fix|docs|chore|refactor|perf|test|ci|build)(\([^)]*\))?!?:\s*", re.IGNORECASE)

SECTIONS = ("New and changed", "Fixes", "Documentation")


def git(*args: str) -> str:
    return subprocess.run(
        ["git", *args], cwd=REPO_ROOT, check=True, capture_output=True, text=True
    ).stdout


def version_key(tag: str) -> tuple[int, ...]:
    return tuple(int(p) for p in tag.lstrip("v").split("."))


def previous_tag(tag: str, tags: list[str]) -> str | None:
    """The highest vX.Y.Z tag below `tag`, or None for the first release."""
    older = [t for t in tags if TAG_RE.match(t) and version_key(t) < version_key(tag)]
    return max(older, key=version_key) if older else None


def classify(subject: str) -> tuple[str, str] | None:
    """Return (section, cleaned subject), or None for a release chore."""
    text = subject.strip()
    if not text or CHORE.match(text) or TEST_ONLY.match(text):
        return None
    conv = CONVENTIONAL.match(text)
    kind = conv.group(1).lower() if conv else ""
    if conv:
        text = text[conv.end():]
    if kind in {"chore", "ci", "build", "test"}:
        return None
    first = text.split(" ", 1)[0]
    # Leave command and identifier names (ax, ax_recall) as they are written.
    if first.islower() and "_" not in first and first != "ax":
        text = text[:1].upper() + text[1:]
    if kind == "docs" or DOCS.match(text):
        return "Documentation", DOCS_PREFIX.sub("", text, count=1).strip() or text
    if kind == "fix" or FIX.search(text):
        return "Fixes", text
    return "New and changed", text


def render(tag: str, previous: str | None, subjects: list[str], repo: str) -> str:
    grouped: dict[str, list[str]] = {name: [] for name in SECTIONS}
    seen: set[str] = set()
    for subject in subjects:
        item = classify(subject)
        if not item:
            continue
        section, text = item
        key = text.lower().rstrip(".")
        if key in seen:
            continue
        seen.add(key)
        grouped[section].append(text.rstrip("."))
    lines = [f"## ax {tag.lstrip('v')}", ""]
    shown = 0
    total = sum(len(v) for v in grouped.values())
    for section in SECTIONS:
        items = grouped[section]
        if not items:
            continue
        lines += [f"### {section}", ""]
        for text in items:
            if shown >= MAX_ITEMS:
                break
            lines.append(f"- {text}")
            shown += 1
        lines.append("")
    if total == 0:
        lines += ["- Maintenance release: packaging and build changes only.", ""]
    elif shown < total:
        lines += [f"…and {total - shown} more changes.", ""]
    base = f"https://github.com/{repo}"
    if previous:
        lines.append(f"Full list of changes: {base}/compare/{previous}...{tag}")
    lines.append(f"Release page: {base}/releases/tag/{tag}")
    return "\n".join(lines).rstrip() + "\n"


def notes_for(tag: str, previous: str | None = None, repo: str = DEFAULT_REPO) -> str:
    if not TAG_RE.match(tag):
        raise ValueError(f"expected a vX.Y.Z tag, got {tag!r}")
    if previous is None:
        previous = previous_tag(tag, git("tag", "--list", "v*").split())
    span = f"{previous}..{tag}" if previous else tag
    subjects = git("log", "--no-merges", "--format=%s", span).splitlines()
    return render(tag, previous, subjects, repo)


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--tag", required=True)
    parser.add_argument("--previous", help="Previous release tag (default: the highest lower tag)")
    parser.add_argument("--repo", default=DEFAULT_REPO)
    parser.add_argument("--out", type=Path, help="Write here instead of stdout")
    args = parser.parse_args(argv)
    tag = args.tag if args.tag.startswith("v") else f"v{args.tag}"
    text = notes_for(tag, args.previous, args.repo)
    if args.out:
        args.out.parent.mkdir(parents=True, exist_ok=True)
        args.out.write_text(text, encoding="utf-8", newline="\n")
    else:
        sys.stdout.write(text)
    return 0


if __name__ == "__main__":
    sys.exit(main())
