import assert from 'node:assert/strict';
import { test } from 'node:test';
import { guessLanguage, highlightBlock, highlightLine, loadLanguage, mapLanguage } from './sourceHighlight.ts';
import { entryFor } from '../connectModel.ts';

/** The text of highlighted HTML: tags removed until none is left, then entities decoded. */
const stripTags = (html: string): string => {
  let previous = '';
  let text = html;
  while (text !== previous) {
    previous = text;
    text = text.replace(/<[^>]*>/g, '');
  }
  return text;
};
const plain = (html: string) => stripTags(html).replace(/&quot;/g, '"').replace(/&lt;/g, '<').replace(/&gt;/g, '>').replace(/&#x27;/g, "'").replace(/&amp;/g, '&');

test('config and fence names map to a grammar, unknown names to none', () => {
  assert.equal(mapLanguage('json'), 'json');
  assert.equal(mapLanguage('JSONC'), 'json');
  assert.equal(mapLanguage('sh'), 'bash');
  assert.equal(mapLanguage('toml'), 'ini');
  assert.equal(mapLanguage('yml'), 'yaml');
  assert.equal(mapLanguage('tsx'), 'typescript');
  assert.equal(mapLanguage('unknown'), '');
  assert.equal(mapLanguage('source'), '');
});

test('a text without a named language is JSON or front matter, else plain', () => {
  assert.equal(guessLanguage(entryFor('cursor', 'https://ax.example/projects/demo/mcp')), 'json');
  assert.equal(guessLanguage('[1, 2]'), 'json');
  assert.equal(guessLanguage('{ not json'), '');
  assert.equal(guessLanguage('---\nname: reviewer\n---\nBody'), 'yaml');
  assert.equal(guessLanguage('No payload.'), '');
});

test('XML, also wrapped around plain text, is recognised and coloured', async () => {
  assert.equal(guessLanguage('<?xml version="1.0"?><a/>'), 'xml');
  assert.equal(guessLanguage('<relay from="coordinator">\n  <note>Fix it</note>\n</relay>'), 'xml');
  assert.equal(guessLanguage('Context first.\n<ax_policy note="x">\nRules\n</ax_policy>'), 'xml');
  assert.equal(guessLanguage('a < b and c > d'), '');
  assert.equal(guessLanguage('Use <T> here'), '');
  assert.equal(await loadLanguage('xml'), true);
  const html = highlightBlock('<note kind="a">Fix</note>', 'xml');
  assert.ok(html?.includes('hljs-tag'), html ?? 'null');
});

test('an MCP entry is coloured as JSON and its text stays exactly the entry', async () => {
  const entry = entryFor('claude-code', 'https://ax.example/projects/demo/mcp');
  assert.equal(highlightBlock(entry, 'json'), null, 'plain until the grammar is loaded');
  assert.equal(await loadLanguage('json'), true);
  const html = highlightBlock(entry, 'json') ?? '';
  assert.match(html, /<span class="hljs-attr">&quot;mcpServers&quot;<\/span>/);
  assert.match(html, /<span class="hljs-string">&quot;https:\/\/ax\.example\/projects\/demo\/mcp&quot;<\/span>/);
  assert.equal(plain(html), entry);
});

test('markup in code is escaped, with and without a grammar', async () => {
  const text = '{"a": "<img src=x onerror=alert(1)>"}';
  await loadLanguage('json');
  assert.ok(!(highlightBlock(text, 'json') ?? '').includes('<img'));
  assert.ok(!highlightLine('<script>x</script>', '').includes('<script'));
  assert.equal(highlightBlock(text, 'nothing'), null);
});

test('yaml, shell, markdown and diff each load their grammar', async () => {
  for (const language of ['yaml', 'bash', 'markdown', 'diff', 'toml']) assert.equal(await loadLanguage(language), true, language);
  assert.match(highlightBlock('name: reviewer\n', 'yaml') ?? '', /hljs-attr/);
});

test('TOML, YAML and Markdown are recognised without a language', () => {
  assert.equal(guessLanguage('[package]\nname = "ax"\nversion = "1.0"'), 'toml');
  assert.equal(guessLanguage('name: reviewer\nmodel: fast\ntools:\n  - read'), 'yaml');
  assert.equal(guessLanguage('## Steps\n\nDo this.'), 'markdown');
  assert.equal(guessLanguage('Just a sentence: with a colon.'), '');
});
