#!/usr/bin/env python3
"""Hand-written mutants for the ax-admin accent color (docs/specs/admin-accent-color/SPEC.md).

Each mutant is one plausible bug. It is applied, the accent unit tests run, and
the file is restored. A mutant the tests do not catch fails this script. A
mutant whose original text is not found is an error, never a kill.

    python3 tools/admin_accent_mutants.py
"""
import pathlib
import subprocess
import sys

UI = pathlib.Path(__file__).resolve().parent.parent / "crates" / "ax-admin" / "web-ui"
MODEL = "src/accentModel.ts"
CSS = "src/styles/design.css"
TEST = ["node", "--experimental-strip-types", "--test", "src/accentModel.test.ts"]

MUTANTS = [
    ("default is mint", MODEL, "DEFAULT_ACCENT: AccentId = 'lime'", "DEFAULT_ACCENT: AccentId = 'mint'"),
    ("unknown id accepted", MODEL, ")?.id ?? DEFAULT_ACCENT;", ")?.id ?? (value as AccentId);"),
    ("choice not stored", MODEL, "env.storage().setItem(ACCENT_KEY, next);", "void next;"),
    ("stored choice not read", MODEL, "env.storage().getItem(ACCENT_KEY)", "env.storage().getItem('other')"),
    ("root not marked on set", MODEL, "      show(next);\n", ""),
    ("listeners not told", MODEL, "      for (const listener of [...listeners]) listener();\n", ""),
    ("same accent announced again", MODEL, "if (!next || next === current) return;", "if (!next) return;"),
    ("unsubscribe does nothing", MODEL, "return () => { listeners.delete(listener); };", "return () => {};"),
    ("contrast divides by the lighter color", MODEL, "/ (Math.min(la, lb) + 0.05)", "/ (Math.max(la, lb) + 0.05)"),
    ("VS Code blue differs from the stylesheet", MODEL, "accent: '#4daafc'", "accent: '#4daafd'"),
    ("VS Code blue too dark to read", MODEL, "accent: '#4daafc'", "accent: '#007acc'"),
    ("a removed color is still accepted", MODEL, "export function accentFrom(value: unknown): AccentId {\n", "export function accentFrom(value: unknown): AccentId {\n  if (value === 'violet') return value as AccentId;\n"),
    ("sand in the stylesheet differs from the table", CSS, "--accent: #d9cfb8;", "--accent: #d9cfb9;"),
    ("a variant block is missing", CSS, ":root[data-accent='steel']", ":root[data-accent='steal']"),
]


def tests_pass() -> bool:
    return subprocess.run(TEST, cwd=UI, capture_output=True).returncode == 0


def main() -> int:
    if not tests_pass():
        print("FAIL: the tests do not pass before any mutant")
        return 1
    survived = 0
    for name, rel, old, new in MUTANTS:
        path = UI / rel
        original = path.read_text(encoding="utf-8")
        if original.count(old) != 1:
            print(f"ERROR  {name}: the text to change occurs {original.count(old)} times in {rel}")
            return 1
        try:
            path.write_text(original.replace(old, new), encoding="utf-8")
            killed = not tests_pass()
        finally:
            path.write_text(original, encoding="utf-8")
        print(f"{'killed  ' if killed else 'SURVIVED'}  {name}")
        survived += 0 if killed else 1
    if not tests_pass():
        print("FAIL: the tests do not pass after restoring")
        return 1
    print(f"{len(MUTANTS) - survived}/{len(MUTANTS)} mutants killed")
    return 1 if survived else 0


if __name__ == "__main__":
    sys.exit(main())
