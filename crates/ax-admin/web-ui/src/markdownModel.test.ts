import assert from 'node:assert/strict';
import { test } from 'node:test';
import { parseInline, parseMarkdown, safeHref } from './markdownModel.ts';

test('inline code and strong text are separated from plain text', () => {
  assert.deepEqual(parseInline('call `ax_sync` then **wait** here'), [
    { kind: 'text', text: 'call ' },
    { kind: 'code', text: 'ax_sync' },
    { kind: 'text', text: ' then ' },
    { kind: 'strong', text: 'wait' },
    { kind: 'text', text: ' here' },
  ]);
  assert.deepEqual(parseInline(''), []);
  assert.deepEqual(parseInline('a * b ` c'), [{ kind: 'text', text: 'a * b ` c' }]);
});

test('markup in tool output stays text', () => {
  const blocks = parseMarkdown('<script>alert(1)</script>\n<ax_policy note="x">');
  assert.deepEqual(blocks, [
    { type: 'text', inline: [{ kind: 'text', text: '<script>alert(1)</script>\n<ax_policy note="x">' }] },
  ]);
});

test('headings, lists and paragraphs', () => {
  const blocks = parseMarkdown('# Status\n\nIndexed 12 files.\nUp to date.\n\n- one\n- two `x`\n\n1. first\n2) second\n');
  assert.deepEqual(blocks.map((b) => b.type), ['heading', 'text', 'list', 'list']);
  assert.deepEqual(blocks[0], { type: 'heading', level: 1, inline: [{ kind: 'text', text: 'Status' }] });
  assert.deepEqual(blocks[1], { type: 'text', inline: [{ kind: 'text', text: 'Indexed 12 files.\nUp to date.' }] });
  assert.deepEqual(blocks[2], {
    type: 'list',
    ordered: false,
    items: [[{ kind: 'text', text: 'one' }], [{ kind: 'text', text: 'two ' }, { kind: 'code', text: 'x' }]],
  });
  assert.deepEqual(blocks[3], {
    type: 'list',
    ordered: true,
    items: [[{ kind: 'text', text: 'first' }], [{ kind: 'text', text: 'second' }]],
  });
});

test('fenced code keeps its text, also when the fence is never closed', () => {
  assert.deepEqual(parseMarkdown('before\n```rust\nfn a() {}\n# not a heading\n```\nafter'), [
    { type: 'text', inline: [{ kind: 'text', text: 'before' }] },
    { type: 'code', language: 'rust', text: 'fn a() {}\n# not a heading' },
    { type: 'text', inline: [{ kind: 'text', text: 'after' }] },
  ]);
  assert.deepEqual(parseMarkdown('```\nopen'), [{ type: 'code', language: '', text: 'open' }]);
});

test('numbered source lines become one source block', () => {
  const blocks = parseMarkdown('crates/a.rs\n  10 | fn a() {\n  11 |     b();\n  12 | }\ndone');
  assert.deepEqual(blocks, [
    { type: 'text', inline: [{ kind: 'text', text: 'crates/a.rs' }] },
    { type: 'code', language: 'source', text: '  10 | fn a() {\n  11 |     b();\n  12 | }' },
    { type: 'text', inline: [{ kind: 'text', text: 'done' }] },
  ]);
  // One numbered line alone is ordinary text ("3: see below").
  assert.equal(parseMarkdown('3: see below\nnext')[0]?.type, 'text');
});

test('tables need a rule line under the header', () => {
  const blocks = parseMarkdown('| Tool | ms |\n|---|---|\n| ax_sync | 12 |\n| `ax_index` | 900 |\n\ntail');
  assert.equal(blocks.length, 2);
  assert.deepEqual(blocks[0], {
    type: 'table',
    header: [[{ kind: 'text', text: 'Tool' }], [{ kind: 'text', text: 'ms' }]],
    rows: [
      [[{ kind: 'text', text: 'ax_sync' }], [{ kind: 'text', text: '12' }]],
      [[{ kind: 'code', text: 'ax_index' }], [{ kind: 'text', text: '900' }]],
    ],
  });
  assert.equal(parseMarkdown('| not | a table |')[0]?.type, 'text');
});

test('empty and whitespace-only text produce no blocks', () => {
  assert.deepEqual(parseMarkdown(''), []);
  assert.deepEqual(parseMarkdown('\n \n\r\n'), []);
});

test('a long line of blanks under a table row is handled in linear time', () => {
  const started = performance.now();
  const blocks = parseMarkdown(`| a | b |\n${' '.repeat(400_000)}\n| c | d |`);
  assert.ok(performance.now() - started < 500, 'parsing must not backtrack');
  assert.equal(blocks.length, 2);
  assert.ok(blocks.every((block) => block.type === 'text'));
});

test('table rule lines with alignment marks and missing outer bars are recognised', () => {
  for (const rule of ['|---|---|', '| :--- | ---: |', '---|---', ':---:|:---:']) {
    assert.equal(parseMarkdown(`| a | b |\n${rule}\n| 1 | 2 |`)[0]?.type, 'table', rule);
  }
  for (const notRule of ['| -- | -- |', '| a | b |', '|   |   |', '']) {
    assert.notEqual(parseMarkdown(`| a | b |\n${notRule}\n| 1 | 2 |`)[0]?.type, 'table', notRule);
  }
});

test('inline_links_only_with_wikilinks_on', () => {
  const source = '## Related\n\n- [[astro-content]] — condensed rule\n- `[[code]]` stays\n\n```\n[[fenced]]\n```\n\n| a |\n|---|\n| [[cell]] |';
  const link = (text: string, target: string) => ({ kind: 'link', link: { text, target, heading: null, label: null } });
  const on = parseMarkdown(source, { wikilinks: true });
  assert.deepEqual(on[1], {
    type: 'list',
    ordered: false,
    items: [
      [link('[[astro-content]]', 'astro-content'), { kind: 'text', text: ' — condensed rule' }],
      [{ kind: 'code', text: '[[code]]' }, { kind: 'text', text: ' stays' }],
    ],
  });
  assert.deepEqual(on[2], { type: 'code', language: '', text: '[[fenced]]' });
  assert.deepEqual(on[3], { type: 'table', header: [[{ kind: 'text', text: 'a' }]], rows: [[[link('[[cell]]', 'cell')]]] });
  // Without the option nothing changes: tool output keeps its brackets.
  const off = parseMarkdown(source);
  assert.deepEqual(off[1]?.type === 'list' && off[1].items[0], [{ kind: 'text', text: '[[astro-content]] — condensed rule' }]);
  assert.equal(JSON.stringify(off).includes('"link"'), false);
  assert.deepEqual(parseInline('see [[x]]'), [{ kind: 'text', text: 'see [[x]]' }]);
});

test('links_respect_every_fence_tables_bold_and_lines', () => {
  const on = (source: string) => parseMarkdown(source, { wikilinks: true });
  const link = (text: string, target: string, label: string | null = null) => ({ kind: 'link', link: { text, target, heading: null, label } });
  // Shell tests in a tilde fence, a fence with an info string, and a long fence stay code.
  assert.deepEqual(on('~~~bash\nif [[ -f x ]]; then\n~~~\nafter [[a]]'), [
    { type: 'code', language: 'bash', text: 'if [[ -f x ]]; then' },
    { type: 'text', inline: [{ kind: 'text', text: 'after ' }, link('[[a]]', 'a')] },
  ]);
  assert.deepEqual(on('```sh title="x"\n[[ -n y ]]\n```'), [{ type: 'code', language: 'sh', text: '[[ -n y ]]' }]);
  assert.deepEqual(on('````\n```\n[[z]]\n```\n````\n[[a]]'), [
    { type: 'code', language: '', text: '```\n[[z]]\n```' },
    { type: 'text', inline: [link('[[a]]', 'a')] },
  ]);
  // A label bar inside a link does not split the table cell.
  assert.deepEqual(on('| a | b |\n|---|---|\n| [[pr|the PR skill]] | x |')[0], {
    type: 'table',
    header: [[{ kind: 'text', text: 'a' }], [{ kind: 'text', text: 'b' }]],
    rows: [[[link('[[pr|the PR skill]]', 'pr', 'the PR skill')], [{ kind: 'text', text: 'x' }]]],
  });
  // Bold text keeps its links.
  assert.deepEqual(on('**See [[a]]** and **plain**'), [{
    type: 'text',
    inline: [
      { kind: 'strong', text: 'See [[a]]', inline: [{ kind: 'text', text: 'See ' }, link('[[a]]', 'a')] },
      { kind: 'text', text: ' and ' },
      { kind: 'strong', text: 'plain' },
    ],
  }]);
  // A link never runs over a line end.
  assert.deepEqual(on('open [[x\nclose]] then [[a]]'), [
    { type: 'text', inline: [{ kind: 'text', text: 'open [[x\nclose]] then ' }, link('[[a]]', 'a')] },
  ]);
  // Tool output keeps the narrow fence and the plain table split.
  assert.deepEqual(parseMarkdown('~~~\n[[z]]\n~~~').map((b) => b.type), ['text']);
  const plain = parseMarkdown('| a |\n|---|\n| [[p|q]] |')[0];
  assert.equal(plain?.type === 'table' ? plain.rows[0]?.length : -1, 2);
  assert.deepEqual(parseInline('**See [[a]]**'), [{ kind: 'strong', text: 'See [[a]]' }]);
});

test('links_leave_code_in_bold_prose_backticks_and_syntax_tables_alone', () => {
  const on = (source: string) => parseMarkdown(source, { wikilinks: true });
  const link = (text: string, target: string, label: string | null = null) => ({ kind: 'link', link: { text, target, heading: null, label } });
  // Inline code inside bold is not a link.
  assert.deepEqual(on('**`[[x]]`** and **see `[[x]]` or [[y]]**'), [{
    type: 'text',
    inline: [
      { kind: 'strong', text: '`[[x]]`' },
      { kind: 'text', text: ' and ' },
      { kind: 'strong', text: 'see `[[x]]` or [[y]]', inline: [{ kind: 'text', text: 'see `[[x]]` or ' }, link('[[y]]', 'y')] },
    ],
  }]);
  // A prose line that begins with a code span of three backticks is not a fence.
  const prose = on('```ax sync``` refreshes the index\n\nSee [[a]].');
  assert.deepEqual(prose.map((b) => b.type), ['text', 'text']);
  assert.deepEqual(prose[1], { type: 'text', inline: [{ kind: 'text', text: 'See ' }, link('[[a]]', 'a'), { kind: 'text', text: '.' }] });
  // A real fence with a language still opens a block.
  assert.deepEqual(on('```ts\n[[a]]\n```').map((b) => b.type), ['code']);
  // Only a real link keeps its bar: brackets in code spans or without a target split as before.
  const table = on('| a | b | c | d |\n|---|---|---|---|\n| `[[` | opens | `]]` | closes |\n| [[ | x | ]] | y |\n| [[p|q]] | `[[r|s]]` | t | u |')[0];
  assert.equal(table?.type, 'table');
  if (table?.type !== 'table') return;
  assert.deepEqual(table.rows.map((row) => row.length), [4, 4, 5]);
  assert.deepEqual(table.rows[2]?.[0], [link('[[p|q]]', 'p', 'q')]);
});

test('web links only with urls on, and only with a safe scheme', () => {
  const text = 'See [the docs](https://example.com/a?b=1) or https://ax.dev/x. Not [this](javascript:alert(1)) nor `https://in.code`';
  assert.deepEqual(parseInline(text), [{ kind: 'text', text: text.slice(0, text.indexOf('`')) }, { kind: 'code', text: 'https://in.code' }]);
  const parts = parseInline(text, { urls: true });
  assert.deepEqual(parts.filter((p) => p.kind === 'url'), [
    { kind: 'url', text: 'the docs', href: 'https://example.com/a?b=1' },
    { kind: 'url', text: 'https://ax.dev/x', href: 'https://ax.dev/x' },
  ]);
  assert.ok(parts.some((p) => p.kind === 'text' && p.text.includes('[this](javascript:alert(1))')));
  assert.equal(safeHref('mailto:a@b.c'), 'mailto:a@b.c');
  assert.equal(safeHref('data:text/html,x'), null);
  assert.equal(safeHref('javascript:alert(1)'), null);
});
