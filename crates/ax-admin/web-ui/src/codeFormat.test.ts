import assert from 'node:assert/strict';
import { test } from 'node:test';
import { formatJson, formatJsonFragment, formatXml, looksLikeMarkdown, looksLikeXml, shownText } from './codeFormat.ts';

test('whole JSON is pretty-printed through JSON.parse', () => {
  assert.equal(formatJson('{"a":1,"b":[true,null]}'), '{\n  "a": 1,\n  "b": [\n    true,\n    null\n  ]\n}');
  assert.equal(formatJson('not json'), null);
  assert.equal(shownText('{"a":1}').kind, 'json');
});

test('a slice of JSON that starts inside a string is indented and coloured', () => {
  const slice = 'hoco-headless"},{"atMs":1796312476000,"folder":"/Users/x/ax","hash":"40c49d77","ok":true},{"atMs":179';
  const shown = shownText(slice);
  assert.equal(shown.kind, 'json-fragment');
  assert.equal(shown.text, [
    '  hoco-headless"',
    '},',
    '{',
    '  "atMs": 1796312476000,',
    '  "folder": "/Users/x/ax",',
    '  "hash": "40c49d77",',
    '  "ok": true',
    '},',
    '{',
    '  "atMs": 179',
  ].join('\n'));
  assert.ok(shown.html?.includes('<span class="hljs-attr">&quot;atMs&quot;</span>') || shown.html?.includes('<span class="hljs-attr">"atMs"</span>'));
  assert.ok(shown.html?.includes('<span class="hljs-number">1796312476000</span>'));
  assert.ok(shown.html?.includes('<span class="hljs-literal">true</span>'));
  assert.ok(shown.html?.includes('<span class="hljs-string">"40c49d77"</span>'));
});

test('a slice cut off inside a string or after a key still formats', () => {
  const out = formatJsonFragment('{"entries":[{"title":"Fix the ledger","body":"Charged in cen');
  assert.ok(out);
  assert.equal(out.text, '{\n  "entries": [\n    {\n      "title": "Fix the ledger",\n      "body": "Charged in cen');
});

test('the fragment colouring escapes markup in strings', () => {
  const out = formatJsonFragment('{"a":"<script>alert(1)</script>","b":2');
  assert.ok(out);
  assert.ok(!out.html.includes('<script>'));
  assert.ok(out.html.includes('&lt;script&gt;'));
});

test('empty objects and arrays stay on one line', () => {
  const out = formatJsonFragment('{"a":{},"b":[],"c":1');
  assert.equal(out?.text, '{\n  "a": {},\n  "b": [],\n  "c": 1');
});

test('prose with a brace or a colon is not JSON', () => {
  assert.equal(formatJsonFragment('Fixed the {bug} in the parser: it now reads every line'), null);
  assert.equal(formatJsonFragment('hello world'), null);
  assert.equal(shownText('The answer is: yes, and {that} is all.').kind, 'plain');
});

test('XML fragments are recognised and one long line is put on lines', () => {
  assert.ok(looksLikeXml('<a>x</a>'));
  assert.ok(looksLikeXml('ext">foo</item><item id="2">bar'));
  assert.ok(!looksLikeXml('a < b and c > d'));
  const long = `</rule><rule name="one"><body>${'x'.repeat(40)}</body></rule><rule name="two"><body>short</body></rule>`;
  const shown = shownText(long);
  assert.equal(shown.kind, 'xml');
  assert.equal(shown.text, [
    '</rule>',
    `<rule name="one">`,
    `  <body>${'x'.repeat(40)}</body>`,
    '</rule>',
    '<rule name="two">',
    '  <body>short</body>',
    '</rule>',
  ].join('\n'));
});

test('XML with line breaks or a short line is left as written', () => {
  assert.equal(formatXml('<a>\n  <b/>\n</a>'), '<a>\n  <b/>\n</a>');
  assert.equal(formatXml('<a><b/></a>'), '<a><b/></a>');
});

test('markdown is recognised by its markers, plain text is not', () => {
  assert.ok(looksLikeMarkdown('## Plan\nDo it'));
  assert.ok(looksLikeMarkdown('See [the docs](https://example.com/x) first'));
  assert.ok(looksLikeMarkdown('- one\n- two'));
  assert.ok(looksLikeMarkdown('Run `ax sync` and then **check** it'));
  assert.ok(!looksLikeMarkdown('Just a sentence - with a dash.'));
  assert.equal(shownText('# Title\n\n1. first\n2. second').kind, 'markdown');
  assert.equal(shownText('sync --quiet').kind, 'plain');
});

test('the order is JSON, then XML, then Markdown', () => {
  assert.equal(shownText('[1,2]').kind, 'json');
  assert.equal(shownText('<note><to>A</to></note>').kind, 'xml');
  assert.equal(shownText('## Heading with <b>bold</b>\n- a\n- b').kind, 'markdown');
});
