#!/usr/bin/env python3
"""Hand-written mutants for the ax-admin focus lap (docs/specs/admin-focus-lap/SPEC.md).

The lap is CSS only, so the browser story is the test. Each mutant changes
design.css, ax-admin is rebuilt (it embeds the web UI) and the story runs. A
mutant is killed only when a "focus lap" step fails; any other outcome,
including a build that fails or a story that stops earlier, is an error.

    python3 tools/admin_focus_lap_mutants.py AX_BINARY ADMIN_BINARY

Takes about 1 minute per mutant. AX_E2E_ADMIN_PORT picks the test port.
"""
import pathlib
import re
import subprocess
import sys

ROOT = pathlib.Path(__file__).resolve().parent.parent
CSS = ROOT / "crates" / "ax-admin" / "web-ui" / "src" / "styles" / "design.css"
FIELDS = ":is(.search-field, .stg-filter, .pillar-ask, .code-search, .code-open, .ex-ask-form, .palette)"

MUTANTS = [
    ("plain text boxes get no lap", "textarea):focus:not(", "textarea):focus:is(.never):not("),
    ("bordered fields get no lap", FIELDS + ":focus-within {\n", ".never:focus-within {\n"),
    ("an input inside a bordered field laps too", ":focus:not(" + FIELDS + " *)", ":focus"),
    ("selects lap as well", "[type='image']), textarea):focus", "[type='image']), textarea, select):focus"),
    ("the lap never ends", "  animation: focus-lap var(--focus-lap-time) 1;\n}", "  animation: focus-lap var(--focus-lap-time) infinite;\n}"),
    ("the light is not the accent color", "        var(--accent) 345deg,", "        var(--info) 345deg,"),
    ("a lap under reduced motion", ":focus-within { animation: none !important; }", ":focus-within { animation-delay: 0s; }"),
    ("the border does not step aside", "    border-color: transparent;\n    background-origin", "    background-origin"),
]


def build() -> None:
    subprocess.run(["cargo", "build", "-p", "ax-admin"], cwd=ROOT, check=True, capture_output=True)


def story(ax: str, admin: str) -> str:
    done = subprocess.run(["tools/ax-admin-e2e.sh", ax, admin], cwd=ROOT, capture_output=True, text=True)
    return done.stdout + done.stderr


def main() -> int:
    if len(sys.argv) != 3:
        print(__doc__)
        return 2
    ax, admin = sys.argv[1], sys.argv[2]
    original = CSS.read_text(encoding="utf-8")
    for name, old, _ in MUTANTS:
        if original.count(old) != 1:
            print(f"ERROR  {name}: the text to change occurs {original.count(old)} times")
            return 1
    # A story that already fails would make every mutant look killed.
    build()
    baseline = story(ax, admin)
    if "✘" in baseline or re.search(r"\d+ passed", baseline) is None or re.search(r"\d+ failed", baseline):
        print("ERROR  the story does not pass before any mutant")
        print("\n".join(baseline.splitlines()[-15:]))
        return 1
    print("baseline: the story passes without a mutant")
    survived = 0
    try:
        for name, old, new in MUTANTS:
            CSS.write_text(original.replace(old, new), encoding="utf-8")
            build()
            log = story(ax, admin)
            ran = re.search(r"\d+ (passed|failed)", log) is not None
            lap_failed = re.search(r"✘\s+\d+ .*focus lap", log) is not None
            other_failed = [line for line in log.splitlines() if "✘" in line and "focus lap" not in line]
            if not ran or other_failed:
                print(f"ERROR  {name}: the story did not run as expected")
                print("\n".join(log.splitlines()[-15:]))
                return 1
            print(f"{'killed  ' if lap_failed else 'SURVIVED'}  {name}")
            survived += 0 if lap_failed else 1
    finally:
        CSS.write_text(original, encoding="utf-8")
        build()
    print(f"{len(MUTANTS) - survived}/{len(MUTANTS)} mutants killed; design.css restored and ax-admin rebuilt")
    return 1 if survived else 0


if __name__ == "__main__":
    sys.exit(main())
