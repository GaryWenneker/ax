import assert from 'node:assert/strict';
import { test } from 'node:test';
import {
  highlightLine, highlightSource, impactFrom, neighbourhood, nodeFrom, pickEntry, pushTrail, relatedFrom, sourceFrom, type Token,
} from './symbolModel.ts';

const NODE_TEXT = `# Node: crates/a/src/lib.rs::node_line

## Summary
Found 1 entry point(s) for 'crates/a/src/lib.rs::node_line'

## Blast radius
3 entry point(s); 5 caller(s), 8 callee(s) across 8 file(s)

## Entry 1: crates/a/src/lib.rs::node_line (Method) — crates/a/src/lib.rs:3490-3493 [score: 9.000]
Signature: fn node_line(n: &Node) -> String

### Callers (17)
- crates/a/src/lib.rs::format_subgraph_text @ crates/a/src/lib.rs:3527-3544 (Method) [calls · extracted]
- crates/a/src/lib.rs::format_nodes_text @ crates/a/src/lib.rs:3498-3508 (Method) [calls]
- crates/a/src/lib.rs::call_tool @ crates/a/src/lib.rs:54-403 (Method)
_+14 more; call \`ax_callers\` on this symbol for the full list._

### Callees (0)
(none)

### Source
(stale: crates/a/src/lib.rs changed since indexing; run ax_sync to refresh)
3490\tfn node_line(n: &Node) -> String {
3491\t    format!("- {}", n.name)
3492\t
3493\t}
...(truncated to 4 lines; call ax_node on this symbol for the full body, not Read)

---

## Entry 2: web/x.ts::nodeLine (Function) — web/x.ts:1-2 [score: 2.000]

### Callers (0)
(none)

### Callees (0)
(none)

---
`;

test('the ax_node text gives each entry with its source, callers and callees', () => {
  const answer = nodeFrom(undefined, NODE_TEXT);
  assert.equal(answer.summary, "Found 1 entry point(s) for 'crates/a/src/lib.rs::node_line'");
  assert.match(answer.blastRadius, /5 caller/);
  assert.equal(answer.entries.length, 2);
  const [first, second] = answer.entries;
  assert.ok(first && second);
  assert.equal(first.hit.name, 'node_line');
  assert.equal(first.hit.kind, 'method');
  assert.equal(first.hit.startLine, 3490);
  assert.equal(first.signature, 'fn node_line(n: &Node) -> String');
  assert.equal(first.callerCount, 17);
  assert.equal(first.callers.length, 3);
  assert.deepEqual([first.callers[0]?.edge, first.callers[0]?.confidence], ['calls', 'extracted']);
  assert.deepEqual([first.callers[1]?.edge, first.callers[1]?.confidence], ['calls', null]);
  assert.equal(first.callers[2]?.edge, null);
  assert.equal(first.callees.length, 0);
  assert.deepEqual(first.source?.lines.map((l) => l.n), [3490, 3491, 3492, 3493]);
  assert.equal(first.source?.lines[2]?.code, '');
  assert.equal(first.source?.notes.length, 1);
  assert.match(first.source?.truncated ?? '', /truncated to 4 lines/);
  assert.equal(second.source, null);
  assert.equal(pickEntry(answer, 'web/x.ts::nodeLine')?.hit.name, 'nodeLine');
  assert.equal(pickEntry(answer, 'other')?.hit.name, 'node_line');
  assert.equal(pickEntry(nodeFrom(null, 'No matching symbols.'), 'x'), null);
});

test('structured ax_node entries win over the text', () => {
  const answer = nodeFrom({
    summary: 's',
    blastRadius: 'b',
    entries: [{
      node: { id: 'id1', name: 'run', qualifiedName: 'a.rs::run', kind: 'function', language: 'rust', filePath: 'a.rs', startLine: 5, endLine: 6, signature: 'fn run()' },
      score: 1,
      source: '5\tfn run() {\n6\t}',
      callers: [{ id: 'c', name: 'main', qualifiedName: 'a.rs::main', kind: 'function', filePath: 'a.rs', startLine: 1, endLine: 3, edgeKind: 'calls', confidence: 'inferred' }],
      callees: [],
    }],
  }, NODE_TEXT);
  assert.equal(answer.entries.length, 1);
  const entry = answer.entries[0];
  assert.equal(entry?.hit.id, 'id1');
  assert.equal(entry?.signature, 'fn run()');
  assert.equal(entry?.callers[0]?.confidence, 'inferred');
  assert.equal(entry?.source?.lines.length, 2);
});

test('unnumbered source counts on from the first line', () => {
  const view = sourceFrom('(source not stored: a.rs)', 4);
  assert.deepEqual(view.lines, []);
  assert.deepEqual(view.notes, ['source not stored: a.rs']);
  assert.deepEqual(sourceFrom('a\nb', 7).lines, [{ n: 7, code: 'a' }, { n: 8, code: 'b' }]);
});

test('callers, callees and impact read from text or structure', () => {
  assert.equal(relatedFrom(undefined, "Callers of 'x' (1)\n- a.rs::main — a.rs:1-3 (Function)\n", 'callers')[0]?.name, 'main');
  assert.deepEqual(relatedFrom({ callees: [] }, '- a.rs::main — a.rs:1-3 (Function)', 'callees'), []);
  const impact = impactFrom(undefined, [
    "Impact radius for 'x': 4 node(s), 3 edge(s)",
    '- a.rs — a.rs:1-90 (File)',
    '- a.rs::x — a.rs:3-5 (Function)',
    '- a.rs::y — a.rs:8-9 (Function)',
    '- docs/b.md — docs/b.md:1-20 (Doc)',
  ].join('\n'));
  assert.equal(impact.nodeCount, 4);
  assert.equal(impact.edgeCount, 3);
  assert.deepEqual(impact.files.map((f) => [f.file, f.hits.length]), [['a.rs', 3], ['docs/b.md', 1]]);
  assert.equal(impact.missing, false);
  assert.equal(impactFrom(undefined, "No symbol matching 'zz'").missing, true);
  const structured = impactFrom({ nodes: { a: { id: 'a', name: 'f', qualifiedName: 'b.rs::f', kind: 'function', filePath: 'b.rs', startLine: 2, endLine: 3 } }, edges: [{}, {}] }, '');
  assert.deepEqual([structured.nodeCount, structured.edgeCount, structured.hits[0]?.name], [1, 2, 'f']);
});

test('the trail of visited symbols and the neighbourhood', () => {
  assert.deepEqual(pushTrail([], 'a'), ['a']);
  assert.deepEqual(pushTrail(['a', 'b', 'c'], 'b'), ['a', 'b']);
  assert.deepEqual(pushTrail(['a', 'b'], 'c', 2), ['b', 'c']);
  const callers = nodeFrom(undefined, NODE_TEXT).entries[0]?.callers ?? [];
  const n = neighbourhood([...callers].reverse(), [], { callers: 17, callees: 0 }, 2);
  assert.deepEqual(n.callers.map((c) => c.name), ['format_nodes_text', 'format_subgraph_text']);
  assert.equal(n.moreCallers, 15);
  assert.equal(n.moreCallees, 0);
});

const classes = (tokens: Token[]) => tokens.filter((t) => t.cls !== 'plain').map((t) => `${t.cls}:${t.text}`);

test('syntax colouring', () => {
  assert.deepEqual(classes(highlightLine('pub fn run(x: u32) -> Vec<Item> { // go', 'rust').tokens),
    ['kw:pub', 'kw:fn', 'fn:run', 'type:Vec', 'type:Item', 'com:// go']);
  assert.deepEqual(classes(highlightLine("let s = 'a'; println!(\"{}\", MAX_LEN); &'static str", 'rust').tokens),
    ['kw:let', "str:'a'", 'fn:println', 'str:"{}"', 'const:MAX_LEN', "type:'static"]);
  assert.deepEqual(classes(highlightLine('const n = 0x1f + 2.5e3; `tpl', 'typescript').tokens), ['kw:const', 'num:0x1f', 'num:2.5e3', 'str:`tpl']);
  assert.equal(highlightLine('const n = `tpl', 'typescript').state, 'str`');
  const block = highlightSource(['a /* open', 'still', 'done */ b'], 'go');
  assert.deepEqual(block.map(classes), [['com:/* open'], ['com:still'], ['com:done */']]);
  assert.deepEqual(highlightSource(['def f():', '    """doc', '    """', 'x = 1  # c'], 'python').map(classes),
    [['kw:def', 'fn:f'], ['str:"""doc'], ['str:    """'], ['num:1', 'com:# c']]);
  assert.deepEqual(classes(highlightLine('@Component class X {}', 'typescript').tokens), ['attr:@Component', 'kw:class', 'type:X']);
  assert.deepEqual(highlightLine('plain words', 'unknown').tokens, [{ text: 'plain words', cls: 'plain' }]);
  const joined = highlightLine('"esc \\" quote" + x', 'c').tokens.map((t) => t.text).join('');
  assert.equal(joined, '"esc \\" quote" + x', 'no text is lost');
});
