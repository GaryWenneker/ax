import hljs from 'highlight.js/lib/core';
import type { LanguageFn } from 'highlight.js';

type GrammarModule = { default: LanguageFn };

// Each grammar is its own chunk, fetched the first time a file in that language is shown.
const LANGUAGE_LOADERS: Record<string, () => Promise<GrammarModule>> = {
  bash: () => import('highlight.js/lib/languages/bash'),
  c: () => import('highlight.js/lib/languages/c'),
  cpp: () => import('highlight.js/lib/languages/cpp'),
  csharp: () => import('highlight.js/lib/languages/csharp'),
  dart: () => import('highlight.js/lib/languages/dart'),
  delphi: () => import('highlight.js/lib/languages/delphi'),
  diff: () => import('highlight.js/lib/languages/diff'),
  go: () => import('highlight.js/lib/languages/go'),
  ini: () => import('highlight.js/lib/languages/ini'),
  java: () => import('highlight.js/lib/languages/java'),
  javascript: () => import('highlight.js/lib/languages/javascript'),
  json: () => import('highlight.js/lib/languages/json'),
  kotlin: () => import('highlight.js/lib/languages/kotlin'),
  lua: () => import('highlight.js/lib/languages/lua'),
  markdown: () => import('highlight.js/lib/languages/markdown'),
  objectivec: () => import('highlight.js/lib/languages/objectivec'),
  php: () => import('highlight.js/lib/languages/php'),
  python: () => import('highlight.js/lib/languages/python'),
  r: () => import('highlight.js/lib/languages/r'),
  ruby: () => import('highlight.js/lib/languages/ruby'),
  rust: () => import('highlight.js/lib/languages/rust'),
  scala: () => import('highlight.js/lib/languages/scala'),
  swift: () => import('highlight.js/lib/languages/swift'),
  typescript: () => import('highlight.js/lib/languages/typescript'),
  xml: () => import('highlight.js/lib/languages/xml'),
  yaml: () => import('highlight.js/lib/languages/yaml'),
};

const registered = new Set<string>();
const pending = new Map<string, Promise<boolean>>();

function ensureLanguage(language: string): Promise<boolean> {
  if (registered.has(language)) return Promise.resolve(true);
  const load = LANGUAGE_LOADERS[language];
  if (!load) return Promise.resolve(false);
  let loading = pending.get(language);
  if (!loading) {
    loading = load()
      .then((grammar) => {
        hljs.registerLanguage(language, grammar.default);
        registered.add(language);
        return true;
      })
      .catch(() => false)
      .finally(() => pending.delete(language));
    pending.set(language, loading);
  }
  return loading;
}

/** Load the grammar for an ax language id. Resolves true once highlightLine can color it. */
export function loadLanguage(axLang: string): Promise<boolean> {
  const language = mapLanguage(axLang);
  return language ? ensureLanguage(language) : Promise.resolve(false);
}

/** True when the grammar for an ax language id is already loaded. */
export function languageReady(axLang: string): boolean {
  return registered.has(mapLanguage(axLang));
}

const AX_LANGUAGE_MAP: Record<string, string> = {
  typescript: 'typescript',
  tsx: 'typescript',
  javascript: 'javascript',
  jsx: 'javascript',
  rust: 'rust',
  python: 'python',
  go: 'go',
  java: 'java',
  c: 'c',
  cpp: 'cpp',
  csharp: 'csharp',
  razor: 'csharp',
  php: 'php',
  ruby: 'ruby',
  swift: 'swift',
  kotlin: 'kotlin',
  dart: 'dart',
  scala: 'scala',
  lua: 'lua',
  luau: 'lua',
  r: 'r',
  objc: 'objectivec',
  yaml: 'yaml',
  xml: 'xml',
  twig: 'xml',
  vue: 'xml',
  svelte: 'xml',
  astro: 'xml',
  liquid: 'xml',
  pascal: 'delphi',
  properties: 'ini',
  // Names a fenced block or a config file goes by.
  ts: 'typescript',
  js: 'javascript',
  mjs: 'javascript',
  py: 'python',
  rs: 'rust',
  rb: 'ruby',
  cs: 'csharp',
  kt: 'kotlin',
  html: 'xml',
  yml: 'yaml',
  jsonc: 'json',
  json5: 'json',
  toml: 'ini',
  sh: 'bash',
  shell: 'bash',
  zsh: 'bash',
  console: 'bash',
  md: 'markdown',
  patch: 'diff',
};

export function mapLanguage(axLang: string): string {
  const name = axLang.toLowerCase();
  return AX_LANGUAGE_MAP[name] ?? (name in LANGUAGE_LOADERS ? name : '');
}

/**
 * The language of a text nobody named one for: JSON when it parses as an object
 * or array, YAML when it opens with front matter, else none (shown plain).
 */
export function guessLanguage(text: string): string {
  const body = text.trim();
  if (/^[{[]/.test(body)) {
    try {
      JSON.parse(body);
      return 'json';
    } catch {
      // A TOML table header also opens with a bracket.
      if (!/^\[\[?[\w.\-" ]+\]\]?\s*$/m.test(body)) return '';
    }
  }
  if (/^---\r?\n/.test(body)) return 'yaml';
  if (looksLikeXml(body)) return 'xml';
  const lines = body.split(/\r?\n/).filter((l) => l.trim() && !/^\s*#(?!#)/.test(l));
  // TOML: a [table] header and key = value lines.
  if (lines.some((l) => /^\[\[?[\w.\-" ]+\]\]?\s*$/.test(l)) && lines.some((l) => /^[\w.\-"]+\s*=\s*\S/.test(l))) return 'toml';
  // YAML: most lines are `key: value` or `- item`, at least two keys.
  const yamlish = lines.filter((l) => /^\s*(- )?[\w.\-"]+:(\s|$)/.test(l) || /^\s*- \S/.test(l)).length;
  if (lines.length >= 2 && yamlish >= Math.max(2, Math.ceil(lines.length * 0.8)) && lines.filter((l) => /^\s*[\w.\-"]+:(\s|$)/.test(l)).length >= 2) return 'yaml';
  // Markdown: a heading, a fence or a list.
  if (body.split(/\r?\n/).some((l) => /^#{1,6}\s+\S/.test(l) || /^\s*```/.test(l))) return 'markdown';
  return '';
}

/**
 * XML or HTML, also mixed with plain text (a prompt wrapped in `<relay>` or
 * `<system-reminder>` tags): a tag that is closed again, or a document that
 * starts with a tag or an XML declaration.
 */
function looksLikeXml(body: string): boolean {
  if (/^<\?xml[\s?]/.test(body) || /^<!DOCTYPE\s/i.test(body)) return true;
  return /<([A-Za-z][\w:.-]*)(\s[^<>]*)?>[\s\S]*?<\/\1\s*>/.test(body) || /^<[A-Za-z][\w:.-]*(\s[^<>]*)?\/>/.test(body);
}

function escapeHtml(text: string): string {
  return text
    .replace(/&/g, '&amp;')
    .replace(/</g, '&lt;')
    .replace(/>/g, '&gt;');
}

/** A whole text as highlighted HTML, or null while its grammar is unknown or not loaded. */
export function highlightBlock(text: string, axLang: string): string | null {
  const language = mapLanguage(axLang);
  if (!language || !registered.has(language)) return null;
  try {
    return hljs.highlight(text, { language, ignoreIllegals: true }).value;
  } catch {
    return null;
  }
}

export function highlightLine(text: string, axLang: string): string {
  if (!text) return ' ';

  const language = mapLanguage(axLang);
  if (!language) return escapeHtml(text);

  // Until the grammar has loaded (see loadLanguage) the line is shown as plain text.
  if (!registered.has(language)) return escapeHtml(text);

  try {
    return hljs.highlight(text, { language, ignoreIllegals: true }).value;
  } catch {
    return escapeHtml(text);
  }
}
