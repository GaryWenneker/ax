#!/usr/bin/env python3
"""Hand-written mutants for nested plans in ax-admin (docs/specs/admin-nested-plans/SPEC.md).

Each mutant is one plausible bug. It is applied, its test runs, and the file is
restored. A mutant its test does not catch fails this script. A mutant whose
original text is not found exactly once is an error, never a kill.

    python3 tools/admin_nested_plans_mutants.py                         # the model mutants (unit tests)
    python3 tools/admin_nested_plans_mutants.py AX_BINARY ADMIN_BINARY  # also the page mutants

A page mutant rebuilds ax-admin (it embeds the web UI) and runs the browser
story up to the nested plans step; it is killed only when that step fails.
About 1 minute per page mutant. AX_E2E_ADMIN_PORT picks the test port.
"""
import os
import pathlib
import re
import subprocess
import sys

ROOT = pathlib.Path(__file__).resolve().parent.parent
UI = ROOT / "crates" / "ax-admin" / "web-ui"
MODEL = "src/specModel.ts"
PAGE = "src/pages/specs.tsx"
UNIT = ["node", "--experimental-strip-types", "--test", "src/specModel.test.ts"]
STORY = '--grep "A3:|A6, E9|nested plans"'

MODEL_MUTANTS = [
    ("a plan item has no /plan/ part", "return `${specId}${PLAN_PART}${planId}`;", "return `${specId}/${planId}`;"),
    ("a spec id that reads like a plan item is taken for a plan", "  if (exact) return { spec: exact, plan: null };\n", ""),
    ("an unknown plan opens the first plan", "spec.plans.find((p) => p.id === item.slice(prefix.length));", "spec.plans[0];"),
    ("no item is not handled", "  if (!item) return { spec: null, plan: null };\n", ""),
    ("the state filter is ignored", "    if (options.state !== 'all' && specState(spec) !== options.state) continue;\n", ""),
    ("the filter is case sensitive", "options.needle.trim().toLowerCase();", "options.needle.trim();"),
    ("spaces around the filter text count", "options.needle.trim().toLowerCase();", "options.needle.toLowerCase();"),
    ("the filter skips plan titles", "`${p.id} ${p.title}`.toLowerCase()", "`${p.id}`.toLowerCase()"),
    ("the filter skips plan ids", "`${p.id} ${p.title}`.toLowerCase()", "`${p.title}`.toLowerCase()"),
    ("the filter skips the spec path", "`${spec.id} ${spec.title} ${spec.path}`.toLowerCase()", "`${spec.id} ${spec.title}`.toLowerCase()"),
    ("a spec found through a plan shows all its plans", "specMatches ? spec.plans : spec.plans.filter(", "specMatches || spec.plans.some((p) => `${p.id} ${p.title}`.toLowerCase().includes(needle)) ? spec.plans : spec.plans.filter("),
    ("a spec found through a plan can stay collapsed", "const open = !specMatches || options", "const open = options"),
    ("an open plan does not expand its spec", "options.openPlanSpecId === spec.id || !options", "!options"),
    ("any open plan expands every spec", "options.openPlanSpecId === spec.id ||", "options.openPlanSpecId !== null ||"),
    ("collapsing does nothing", "!options.collapsed.includes(spec.id);", "true;"),
    ("a spec without plans counts as expanded", "const expanded = plans.length > 0 && open;", "const expanded = open;"),
    ("the filter never locks a chevron", "locked: !specMatches });", "locked: false });"),
    ("plans come before their spec", "    rows.push({ kind: 'spec', spec, expanded, locked: !specMatches });\n    if (expanded) for (const plan of plans) rows.push({ kind: 'plan', spec, plan });\n", "    if (expanded) for (const plan of plans) rows.push({ kind: 'plan', spec, plan });\n    rows.push({ kind: 'spec', spec, expanded, locked: !specMatches });\n"),
]

PAGE_MUTANTS = [
    ("the count badge is a bare number", "label={`${plans} ${plans === 1 ? 'plan' : 'plans'}`}", "label={`${plans}`}"),
    ("an open plan's row is not selected", "aria-selected={item === openItem}", "aria-selected={false}"),
    ("the spec row stays selected while its plan is open", "aria-selected={spec.id === openItem}", "aria-selected={spec.id === openSpecId}"),
    ("the chevron also opens the spec", "onClick={(e) => { e.stopPropagation(); if (canToggle) setExpanded(spec, !row.expanded); }}", "onClick={() => { if (canToggle) setExpanded(spec, !row.expanded); }}"),
    ("a locked chevron is not marked as switched off", "                        aria-disabled={row.locked}\n", ""),
    ("the arrow keys collapse a spec the filter holds open", "const canToggle = plans > 0 && !row.locked;", "const canToggle = plans > 0;"),
    ("collapsing leaves a hidden plan open", "    if (!open && openPlanId && openSpecId === spec.id) nav.setItem(spec.id);\n", ""),
    ("a plan opened by address leaves its spec collapsed", "if (openPlanId && openSpecId) setCollapsed(", "if (openPlanId && openSpecId && nav.item === null) setCollapsed("),
    ("ArrowRight does not expand", "e.key === 'ArrowRight' && !row.expanded", "e.key === 'ArrowDown' && !row.expanded"),
    ("Enter does not open a plan", "onKeyDown={(e) => { if (opens(e)) { e.preventDefault(); nav.setItem(item); } }}", "onKeyDown={() => undefined}"),
    ("a plan can be approved", "onRead={(r) => { setShownVersion(r.version); setTab('read'); }} />", "onRead={(r) => { setShownVersion(r.version); setTab('read'); }} onApprove={() => undefined} />"),
    ("a plan shows its spec's text", "{ action: 'plan', id: plan.id }", "{ action: 'get', id: spec.id }"),
    ("an older plan revision cannot be read", "<ReadRevision shown={shown} latest={latest} onLatest={() => setShownVersion(null)} />", "<ReadRevision shown={latest} latest={latest} onLatest={() => setShownVersion(null)} />"),
    ("the link in the plan header closes the details", "onOpenSpec={() => nav.setItem(openSpec.id)}", "onOpenSpec={() => nav.setItem(null)}"),
]


def unit_pass() -> bool:
    # A run that does not end is a failed run.
    try:
        return subprocess.run(UNIT, cwd=UI, capture_output=True, timeout=60).returncode == 0
    except subprocess.TimeoutExpired:
        return False


def build() -> None:
    subprocess.run(["cargo", "build", "-p", "ax-admin"], cwd=ROOT, check=True, capture_output=True)


def story(ax: str, admin: str) -> str:
    """The story log. The two steps before the nested plans step sometimes fail on a busy
    machine (a focus check in the Connections dialog); such a run says nothing about the
    mutant, so it is run again, three times at most. The last log is judged as it is."""
    env = dict(os.environ, AX_E2E_PLAYWRIGHT_ARGS=STORY)
    log = ""
    for _ in range(3):
        done = subprocess.run(["tools/ax-admin-e2e.sh", ax, admin], cwd=ROOT, capture_output=True, text=True, env=env)
        log = done.stdout + done.stderr
        if not [line for line in log.splitlines() if "✘" in line and "nested plans" not in line]:
            break
        print("        (an earlier step failed; running the story again)")
    return log


def check_texts(rel: str, mutants) -> bool:
    text = (UI / rel).read_text(encoding="utf-8")
    ok = True
    for name, old, _ in mutants:
        if text.count(old) != 1:
            print(f"ERROR  {name}: the text to change occurs {text.count(old)} times in {rel}")
            ok = False
    return ok


def model_mutants() -> int:
    if not unit_pass():
        print("ERROR  the unit tests do not pass before any mutant")
        return -1
    path = UI / MODEL
    original = path.read_text(encoding="utf-8")
    survived = 0
    try:
        for name, old, new in MODEL_MUTANTS:
            path.write_text(original.replace(old, new), encoding="utf-8")
            killed = not unit_pass()
            print(f"{'killed  ' if killed else 'SURVIVED'}  model: {name}")
            survived += 0 if killed else 1
    finally:
        path.write_text(original, encoding="utf-8")
    if not unit_pass():
        print("ERROR  the unit tests do not pass after restoring")
        return -1
    return survived


def page_mutants(ax: str, admin: str) -> int:
    path = UI / PAGE
    original = path.read_text(encoding="utf-8")
    # A story that already fails would make every mutant look killed.
    build()
    baseline = story(ax, admin)
    if "✘" in baseline or re.search(r"\b3 passed", baseline) is None or re.search(r"\d+ failed", baseline):
        print("ERROR  the story does not pass before any mutant")
        print("\n".join(baseline.splitlines()[-15:]))
        return -1
    print("baseline: the three story steps pass without a mutant")
    survived = 0
    try:
        for name, old, new in PAGE_MUTANTS:
            path.write_text(original.replace(old, new), encoding="utf-8")
            build()
            log = story(ax, admin)
            ran = re.search(r"\d+ (passed|failed)", log) is not None
            nested_failed = re.search(r"✘\s+\d+ .*nested plans", log) is not None
            other_failed = [line for line in log.splitlines() if "✘" in line and "nested plans" not in line]
            if not ran or other_failed:
                print(f"ERROR  {name}: the story did not run as expected")
                print("\n".join(log.splitlines()[-15:]))
                return -1
            print(f"{'killed  ' if nested_failed else 'SURVIVED'}  page: {name}")
            survived += 0 if nested_failed else 1
    finally:
        path.write_text(original, encoding="utf-8")
        build()
    print("specs.tsx restored and ax-admin rebuilt")
    return survived


def main() -> int:
    if len(sys.argv) not in (1, 3):
        print(__doc__)
        return 2
    if not (check_texts(MODEL, MODEL_MUTANTS) and check_texts(PAGE, PAGE_MUTANTS)):
        return 1
    total = len(MODEL_MUTANTS)
    survived = model_mutants()
    if survived < 0:
        return 1
    if len(sys.argv) == 3:
        total += len(PAGE_MUTANTS)
        page = page_mutants(sys.argv[1], sys.argv[2])
        if page < 0:
            return 1
        survived += page
    else:
        print("page mutants: skipped (pass the ax and ax-admin binaries)")
    print(f"{total - survived}/{total} mutants killed")
    return 1 if survived else 0


if __name__ == "__main__":
    sys.exit(main())
