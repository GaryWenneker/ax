#!/usr/bin/env python3
"""Hand-written mutants for multi-select in ax-admin (docs/specs/admin-multiselect/SPEC.md).

Each mutant changes one place in selectionModel.ts or bulkModel.ts and runs the
three unit test files. A mutant is killed when the tests ran and at least one
failed. A mutant whose text is not found exactly once, a baseline that does not
pass, or a test run that reports no counts is an error, never a kill.

    python3 tools/admin_multiselect_mutants.py

Needs no build. Takes a few seconds.
"""
import pathlib
import re
import subprocess
import sys

ROOT = pathlib.Path(__file__).resolve().parent.parent
UI = ROOT / "crates" / "ax-admin" / "web-ui"
SEL = UI / "src" / "selectionModel.ts"
BULK = UI / "src" / "bulkModel.ts"
FIRST = UI / "src" / "firstRowModel.ts"
TESTS = ["src/selectionModel.test.ts", "src/bulkModel.test.ts", "src/firstRowModel.test.ts"]

MUTANTS = [
    (SEL, "toggle never unticks", "if (!next.delete(id)) next.add(id);", "next.add(id);"),
    (SEL, "a range takes read-only rows too", "    if (row.selectable) next.add(row.id);\n  }\n  return next;\n}\n\n/** Every", "    next.add(row.id);\n  }\n  return next;\n}\n\n/** Every"),
    (SEL, "a range stops one row short", "Math.max(from, to) + 1)", "Math.max(from, to))"),
    (SEL, "a range only runs downwards", "rows.slice(Math.min(from, to),", "rows.slice(from,"),
    (SEL, "a missing anchor starts at the top", "const from = found < 0 ? to : found;", "const from = found < 0 ? 0 : found;"),
    (SEL, "a clicked row that is not on screen selects the last row", "=== id);\n  if (to < 0) return selection;", "=== id);\n  if (to < -1) return selection;"),
    (SEL, "select all takes read-only rows", "return new Set(rows.filter((row) => row.selectable).map((row) => row.id));\n}\n\n/** How much", "return new Set(rows.map((row) => row.id));\n}\n\n/** How much"),
    (SEL, "nothing to select reads as all", "if (ticked === 0) return 'none';", "if (ticked < 0) return 'none';"),
    (SEL, "some reads as all", "return ticked === selectable.length ? 'all' : 'some';", "return 'all';"),
    (SEL, "the three states count read-only rows", "const selectable = rows.filter((row) => row.selectable);", "const selectable = rows;"),
    (SEL, "toggle-all on a full section clears every row", "for (const row of rows) next.delete(row.id);", "next.clear();"),
    (SEL, "toggle-all from the mixed state clears", "if (triState(selection, rows) === 'all') {", "if (triState(selection, rows) !== 'none') {"),
    (SEL, "toggle-all ticks read-only rows", "for (const row of rows) if (row.selectable) next.add(row.id);", "for (const row of rows) next.add(row.id);"),
    (SEL, "hidden rows stay selected", "const next = new Set([...selection].filter((id) => allowed.has(id)));", "const next = new Set(selection);"),
    (SEL, "a read-only row stays selected", "const allowed = new Set(rows.filter((row) => row.selectable).map((row) => row.id));", "const allowed = new Set(rows.map((row) => row.id));"),
    (SEL, "prune always makes a new set", "return next.size === selection.size ? selection : next;", "return next;"),
    (SEL, "an anchor that left the screen is still used", "return onScreen(anchor) ? anchor : onScreen(open) ? open : null;", "return anchor !== null ? anchor : onScreen(open) ? open : null;"),
    (SEL, "the open row wins over the anchor", "return onScreen(anchor) ? anchor : onScreen(open) ? open : null;", "return onScreen(open) ? open : onScreen(anchor) ? anchor : null;"),
    (SEL, "an open row that left the screen is the anchor", "onScreen(anchor) ? anchor : onScreen(open) ? open : null;", "onScreen(anchor) ? anchor : open;"),
    (SEL, "a key range never shrinks", "  if (was >= 0) for (const row of between(from, was)) next.delete(row.id);\n", ""),
    (SEL, "shrinking a key range clears everything", "for (const row of between(from, was)) next.delete(row.id);", "next.clear();"),
    (SEL, "a key range ticks read-only rows", "for (const row of between(from, to)) if (row.selectable) next.add(row.id);", "for (const row of between(from, to)) next.add(row.id);"),
    (SEL, "a key range without an anchor starts at the top", "const from = at(anchor) < 0 ? to : at(anchor);", "const from = at(anchor) < 0 ? 0 : at(anchor);"),
    (SEL, "a key target that is not on screen is accepted", "  const to = at(id);\n  if (to < 0) return selection;", "  const to = at(id);\n  if (to < -1) return selection;"),
    (SEL, "a key range stops one row short", "const between = (a: number, b: number) => rows.slice(Math.min(a, b), Math.max(a, b) + 1);", "const between = (a: number, b: number) => rows.slice(Math.min(a, b), Math.max(a, b));"),
    (SEL, "a key range only runs downwards", "const between = (a: number, b: number) => rows.slice(Math.min(a, b),", "const between = (a: number, b: number) => rows.slice(a,"),
    (BULK, "rows already in the wanted state are sent", "return items.filter((item) => item.enabled !== enabled);", "return [...items];"),
    (BULK, "a switch sends the rows that need no change", "item.enabled !== enabled", "item.enabled === enabled"),
    (BULK, "the run stops at the first failure", "      outcome.failed.push({ item, error: e instanceof Error && e.message ? e.message : 'The change was refused' });\n", "      outcome.failed.push({ item, error: e instanceof Error && e.message ? e.message : 'The change was refused' });\n      break;\n"),
    (BULK, "all calls start at once", "      await action(item);\n", "      void action(item);\n"),
    (BULK, "a failed item counts as done", "      outcome.done.push(item);\n    } catch (e) {\n", "    } catch (e) {\n      outcome.done.push(item);\n"),
    (BULK, "the reason of a failure is lost", "e instanceof Error && e.message ? e.message : 'The change was refused'", "'The change was refused'"),
    (BULK, "a failure without a message gets none", ": 'The change was refused' });", ": '' });"),
    (BULK, "progress is not reported after a failure", "    }\n    onProgress?.(index + 1, items.length);", "      onProgress?.(index + 1, items.length);\n    }"),
    (BULK, "progress starts at zero", "onProgress?.(index + 1, items.length);", "onProgress?.(index, items.length);"),
    (BULK, "one is plural", "n === 1 ? one : many", "n === 0 ? one : many"),
    (BULK, "a partial run reports ok", "return { tone: 'err',", "return { tone: 'ok',"),
    (BULK, "the total leaves out the failures", "${ok} of ${ok + failed.length} ${text.verb}", "${ok} of ${ok} ${text.verb}"),
    (BULK, "a failed run uses the all-done text", "if (!first) return { tone: 'ok', text: text.all(ok) };", "if (first) return { tone: 'ok', text: text.all(ok) };"),
    (BULK, "the confirm list shows eleven names", "export function confirmList(labels: readonly string[], max = 10)", "export function confirmList(labels: readonly string[], max = 11)"),
    (BULK, "the rest is counted wrong", "and ${labels.length - max} more", "and ${labels.length} more"),
    (BULK, "ten names already get 'and more'", "labels.length > max ?", "labels.length >= max ?"),
    (FIRST, "a hidden page opens its first row", "if (!input.active) return { state: FIRST_ROW_START, open: null };", "if (!input.active && !input.loaded) return { state: FIRST_ROW_START, open: null };"),
    (FIRST, "leaving does not end the visit", "if (!input.active) return { state: FIRST_ROW_START, open: null };", "if (!input.active) return { state, open: null };"),
    (FIRST, "an arrival is never noticed", "const pending = state.pending || !state.wasActive;", "const pending = state.pending;"),
    (FIRST, "every look is an arrival", "const pending = state.pending || !state.wasActive;", "const pending = true;"),
    (FIRST, "the first row opens before the list loaded", "    if (!input.loaded) return { state: { ...FIRST_ROW_START, wasActive: true, pending: true }, open: null };\n", ""),
    (FIRST, "an unloaded look settles the arrival", "if (!input.loaded) return { state: { ...FIRST_ROW_START, wasActive: true, pending: true }, open: null };", "if (!input.loaded) return { state: { ...FIRST_ROW_START, wasActive: true, pending: false }, open: null };"),
    (FIRST, "the first row replaces an open row", "const open = input.openItem === null ? input.rows[0] ?? null : null;", "const open = input.rows[0] ?? null;"),
    (FIRST, "the second row opens", "const open = input.openItem === null ? input.rows[0] ?? null : null;", "const open = input.openItem === null ? input.rows[1] ?? null : null;"),
    (FIRST, "a settled arrival stays pending", "return { state: { ...FIRST_ROW_START, wasActive: true, following: input.follow === true ? open : null }, open };", "return { state: { ...FIRST_ROW_START, wasActive: true, pending: true, following: input.follow === true ? open : null }, open };"),
    (FIRST, "nothing ever opens on arrival", "following: input.follow === true ? open : null }, open };", "following: input.follow === true ? open : null }, open: null };"),
    (FIRST, "every page follows", "following: input.follow === true ? open : null }", "following: open }"),
    (FIRST, "no page follows", "following: input.follow === true ? open : null }", "following: null }"),
    (FIRST, "a row the user chose is followed away from", "    return { state: { ...state, following: null }, open: null };\n  }\n  const seen", "    return { state, open: null };\n  }\n  const seen"),
    (FIRST, "a look that does not show the row yet ends following", "    if (!state.shown && input.openItem === state.from) return { state, open: null };\n", ""),
    (FIRST, "a closed detail is waited out for ever", "if (!state.shown && input.openItem === state.from) return { state, open: null };", "if (input.openItem === state.from) return { state, open: null };"),
    (FIRST, "any other row is waited out", "if (!state.shown && input.openItem === state.from) return { state, open: null };", "if (!state.shown) return { state, open: null };"),
    (FIRST, "the row is never marked as shown", "const seen = state.shown ? state : { ...state, shown: true };", "const seen = state;"),
    (FIRST, "a followed row counts as shown at once", "return { state: { ...seen, following: top, shown: false, from: state.following }, open: top };", "return { state: { ...seen, following: top, shown: true, from: state.following }, open: top };"),
    (FIRST, "a followed row forgets what was open before", "return { state: { ...seen, following: top, shown: false, from: state.following }, open: top };", "return { state: { ...seen, following: top, shown: false, from: null }, open: top };"),
    (FIRST, "a refresh in progress is followed", "const top = input.loaded ? input.rows[0] ?? null : null;", "const top = input.rows[0] ?? null;"),
    (FIRST, "following takes the second row", "const top = input.loaded ? input.rows[0] ?? null : null;", "const top = input.loaded ? input.rows[1] ?? null : null;"),
    (FIRST, "an empty list ends following", "if (top === null || top === state.following) return { state: seen, open: null };", "if (top === null) return { state: { ...seen, following: null }, open: null };\n  if (top === state.following) return { state: seen, open: null };"),
    (FIRST, "following opens the row but forgets it did", "return { state: { ...seen, following: top, shown: false, from: state.following }, open: top };", "return { state: seen, open: top };"),
    (FIRST, "following never opens", "return { state: { ...seen, following: top, shown: false, from: state.following }, open: top };", "return { state: { ...seen, following: top, shown: false, from: state.following }, open: null };"),
    (FIRST, "stop does nothing", "return state.following === null ? state : { ...state, following: null };", "return state;"),
    (FIRST, "stop ends the whole visit", "return state.following === null ? state : { ...state, following: null };", "return FIRST_ROW_START;"),
    (FIRST, "refollow also restarts a pinned page", "return state.following === null ? state : { ...state, pending: true, following: null };", "return { ...state, pending: true, following: null };"),
    (FIRST, "refollow does nothing", "return state.following === null ? state : { ...state, pending: true, following: null };", "return state;"),
]


def run_tests() -> tuple[bool, int, int]:
    """(ran, passed, failed). `ran` is False when the runner printed no counts."""
    done = subprocess.run(["node", "--experimental-strip-types", "--test", *TESTS], cwd=UI, capture_output=True, text=True)
    out = done.stdout + done.stderr
    passed = re.search(r"^ℹ pass (\d+)$", out, re.M)
    failed = re.search(r"^ℹ fail (\d+)$", out, re.M)
    if passed is None or failed is None:
        return False, 0, 0
    return True, int(passed.group(1)), int(failed.group(1))


def main() -> int:
    originals = {path: path.read_text(encoding="utf-8") for path in (SEL, BULK, FIRST)}
    for path, name, old, _ in MUTANTS:
        if originals[path].count(old) != 1:
            print(f"ERROR  {name}: the text to change occurs {originals[path].count(old)} times in {path.name}")
            return 1
    ran, passed, failed = run_tests()
    if not ran or failed != 0 or passed == 0:
        print(f"ERROR  the tests do not pass before any mutant (ran={ran} pass={passed} fail={failed})")
        return 1
    print(f"baseline: {passed} tests pass without a mutant")
    survived = 0
    try:
        for path, name, old, new in MUTANTS:
            mutated = originals[path].replace(old, new)
            if mutated == originals[path]:
                print(f"ERROR  {name}: the mutant changes nothing")
                return 1
            path.write_text(mutated, encoding="utf-8")
            try:
                ran, passed, failed = run_tests()
            finally:
                path.write_text(originals[path], encoding="utf-8")
            if not ran:
                print(f"ERROR  {name}: the test run reported no counts")
                return 1
            # A mutant that does not parse fails every test; that is still a kill of nothing real.
            if passed == 0:
                print(f"ERROR  {name}: no test passed, the mutant probably does not parse")
                return 1
            print(f"{'killed  ' if failed > 0 else 'SURVIVED'}  {path.name}: {name} ({failed} failed)")
            survived += 0 if failed > 0 else 1
    finally:
        for path, text in originals.items():
            path.write_text(text, encoding="utf-8")
    ran, passed, failed = run_tests()
    if not ran or failed != 0:
        print("ERROR  the tests do not pass after the files were restored")
        return 1
    print(f"{len(MUTANTS) - survived}/{len(MUTANTS)} mutants killed; files restored, {passed} tests pass")
    return 1 if survived else 0


if __name__ == "__main__":
    sys.exit(main())
