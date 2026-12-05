#!/usr/bin/env python3
"""Hand-written mutants for related links in ax-admin (docs/specs/admin-related-links/SPEC.md).

Each mutant is one plausible bug. It is applied, the link and Markdown unit
tests run, and the file is restored. A mutant the tests do not catch fails this
script. A mutant whose original text is not found is an error, never a kill.

    python3 tools/admin_related_links_mutants.py
"""
import pathlib
import subprocess
import sys

UI = pathlib.Path(__file__).resolve().parent.parent / "crates" / "ax-admin" / "web-ui"
MODEL = "src/linkModel.ts"
MARKDOWN = "src/markdownModel.ts"
TEST = ["node", "--experimental-strip-types", "--test", "src/linkModel.test.ts", "src/markdownModel.test.ts"]

MUTANTS = [
    ("nested [[ accepted", MODEL, "  if (inner.includes('[[')) return null;\n", ""),
    ("empty target accepted", MODEL, "  if (!target) return null;\n", ""),
    ("label ignored", MODEL, "label: label || null };", "label: null };"),
    ("heading ignored", MODEL, "heading: heading || null,", "heading: null,"),
    ("inline code is searched for links", MODEL, "if (skipCode && line[i] === '`') {", "if (false && line[i] === '`') {"),
    ("fenced code is searched for links", MODEL, "    if (!fence) visit(line, index);", "    visit(line, index);"),
    ("a shorter fence closes a longer one", MODEL, "marker.length >= fence.length", "marker.length >= 3"),
    ("skill wins over a project rule", MODEL, "return isGlobal(item) ? 4 : 0;", "return isGlobal(item) ? 4 : 3;"),
    ("another scope's rule wins over a project skill", MODEL, "return isGlobal(item) ? 4 : 0;", "return 0;"),
    ("folder prefix ignores the kind", MODEL, "item.kind === folder.kind && isGlobal(item) === folder.global &&", "isGlobal(item) === folder.global &&"),
    ("a project folder reaches another scope", MODEL, "item.kind === folder.kind && isGlobal(item) === folder.global &&", "item.kind === folder.kind &&"),
    ("every other scope is global", MODEL, "item.scope === 'company' || item.scope === 'global' || item.scope === 'private_user';", "item.scope !== 'project';"),
    ("a link runs over a line end", MODEL, "if (end >= 0 && (lineEnd < 0 || end < lineEnd)) {", "if (end >= 0) {"),
    ("an item in a policy root is written to", MODEL, "  if (skipLocked && inPolicyRoot(doc)) return false;\n", ""),
    ("an existing link back in a policy root counts as none", MODEL, "  if (linksTo(doc.body, to, items)) return true;\n  if (skipLocked && inPolicyRoot(doc)) return false;\n", "  if (skipLocked && inPolicyRoot(doc)) return false;\n  if (linksTo(doc.body, to, items)) return true;\n"),
    (".md is kept", MODEL, "if (t.endsWith('.md')) t = t.slice(0, -3);", ""),
    ("names are case sensitive", MODEL, "let t = target.trim().toLowerCase();", "let t = target.trim();"),
    ("label shows the folder", MODEL, ".split('/').pop() ?? link.target;", " ?? link.target;"),
    ("ambiguous name written bare", MODEL, "if (bare && bare.kind === item.kind && bare.scope === item.scope) return item.id;", "if (bare) return item.id;"),
    ("global folder never written", MODEL, "`${isGlobal(item) ? 'global/' : ''}", "`${''}"),
    ("bullet goes after the next section", MODEL, "} else if (index < end && HEADING.test(line)) end = index;", "}"),
    ("bullet goes first in the section", MODEL, "else lines.splice(last + 1, 0, bullet);", "else lines.splice(start + 1, 0, bullet);"),
    ("a second Related section is always added", MODEL, "      if (RELATED.test(line)) start = index;\n", ""),
    ("existing link is not seen", MODEL, "  if (linksTo(doc.body, to, items)) return true;\n", ""),
    ("link back to a read-only item is tried", MODEL, "  if (to.scope !== 'project') return { kind: 'one' };\n", ""),
    ("no link back", MODEL, "    if (!(await addLink(manage, to, from, items, true))) return { kind: 'one' };\n", ""),
    ("frontmatter replaced on save", MODEL, "item: { frontmatter: doc.frontmatter, body } });", "item: { frontmatter: { id: from.id }, body } });"),
    ("a malformed answer is saved as empty text", MODEL, " || typeof body !== 'string') {", ") {"),
    ("links run at the same time", MODEL, "const run = Promise.race([before.done, limit]).then(() => {", "const run = Promise.resolve().then(() => {"),
    ("a failed link blocks the next", MODEL, "done: run.catch(() => undefined) };", "done: run };"),
    ("the wait limit counts from queueing", MODEL, "const limit = before.started.then(() => new Promise<void>(", "const limit = Promise.resolve().then(() => new Promise<void>("),
    ("a hung link blocks the next for ever", MODEL, "const run = Promise.race([before.done, limit]).then(() => {", "const run = before.done.then(() => {"),
    ("links read in every Markdown text", MARKDOWN, "    if (options.wikilinks) parts.push(...splitWikiLinks(text));", "    if (true) parts.push(...splitWikiLinks(text));"),
    ("links not read in list items", MARKDOWN, "items.push(parseInline(item[1] ?? '', options));", "items.push(parseInline(item[1] ?? ''));"),
    ("rule text keeps the narrow fence", MARKDOWN, "  if (!options.wikilinks) {\n    const fence = FENCE.exec(line);", "  if (true) {\n    const fence = FENCE.exec(line);"),
    ("tool output gets the wide fence", MARKDOWN, "  if (!options.wikilinks) {\n    const fence = FENCE.exec(line);", "  if (false) {\n    const fence = FENCE.exec(line);"),
    ("a shorter fence closes a block in rule text", MARKDOWN, "marker.char === open.char && marker.length >= open.length", "marker.char === open.char"),
    ("a label bar splits a table cell", MARKDOWN, "const pieces = part.kind === 'link' ? [part.link.text] : part.text.split('|');", "const pieces = (part.kind === 'link' ? part.link.text : part.text).split('|');"),
    ("tool output tables skip bars inside brackets", MARKDOWN, "  if (!options.wikilinks) return row.split('|');", ""),
    ("code inside bold becomes a link", MARKDOWN, "splitWikiLinks(text, true) : [];", "splitWikiLinks(text) : [];"),
    ("a prose line of backticks opens a code block", MODEL, "  if (char === '`' && t.includes('`', length)) return null;\n", ""),
    ("a tilde fence with a backtick after it is prose", MODEL, "  if (char === '`' && t.includes('`', length)) return null;\n", "  if (t.includes('`', length)) return null;\n"),
    ("brackets in a code span join table cells", MARKDOWN, "for (const part of splitWikiLinks(row, true)) {", "for (const part of splitWikiLinks(row)) {"),
    ("a policy root is not seen on the source", MODEL, "return { body: doc.body, locked: inPolicyRoot(doc) };", "return { body: doc.body, locked: false };"),
    ("root_id is not read", MODEL, "doc.frontmatter.rootId ?? doc.frontmatter.root_id;", "doc.frontmatter.rootId;"),
    ("an empty root id locks the item", MODEL, "return typeof root === 'string' && root !== '';", "return typeof root === 'string';"),
    ("split never skips code", MODEL, "  return scanLine(text, skipCode);", "  return scanLine(text, false);"),
    ("bold text loses its links", MARKDOWN, "inner.some((part) => part.kind === 'link') ? { kind: 'strong', text, inline: inner } : { kind: 'strong', text }", "{ kind: 'strong', text }"),
    ("links not read in table cells", MARKDOWN, "map((cell) => parseInline(cell.trim(), options));", "map((cell) => parseInline(cell.trim()));"),
]


def tests_pass() -> bool:
    # A run that does not end is a failed run.
    try:
        return subprocess.run(TEST, cwd=UI, capture_output=True, timeout=60).returncode == 0
    except subprocess.TimeoutExpired:
        return False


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
