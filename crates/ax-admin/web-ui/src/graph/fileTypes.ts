// File and document nodes wear a badge for their file type (TS, RS, MD, …)
// instead of the plain page shape, so a TypeScript file reads as one at a
// glance. Colours follow the colours the languages are commonly shown in.

export interface FileType {
  /** Stable id, also the legend key. */
  id: string;
  /** Short badge text, at most 4 characters. */
  label: string;
  /** Full name for the legend and tooltips. */
  name: string;
  /** Badge fill. */
  color: string;
}

const T = (id: string, label: string, name: string, color: string): FileType => ({ id, label, name, color });

const TYPES = {
  ts: T('ts', 'TS', 'TypeScript', '#3178c6'),
  tsx: T('tsx', 'TSX', 'TypeScript React', '#2f74c0'),
  js: T('js', 'JS', 'JavaScript', '#f1e05a'),
  jsx: T('jsx', 'JSX', 'JavaScript React', '#e8d44d'),
  rs: T('rs', 'RS', 'Rust', '#dea584'),
  py: T('py', 'PY', 'Python', '#3572a5'),
  go: T('go', 'GO', 'Go', '#00add8'),
  java: T('java', 'JAVA', 'Java', '#b07219'),
  kt: T('kt', 'KT', 'Kotlin', '#a97bff'),
  swift: T('swift', 'SWFT', 'Swift', '#f05138'),
  c: T('c', 'C', 'C', '#8a8a8a'),
  cpp: T('cpp', 'C++', 'C++', '#f34b7d'),
  cs: T('cs', 'C#', 'C#', '#178600'),
  rb: T('rb', 'RB', 'Ruby', '#cc342d'),
  php: T('php', 'PHP', 'PHP', '#4f5d95'),
  dart: T('dart', 'DART', 'Dart', '#00b4ab'),
  scala: T('scala', 'SC', 'Scala', '#c22d40'),
  ex: T('ex', 'EX', 'Elixir', '#6e4a7e'),
  lua: T('lua', 'LUA', 'Lua', '#000080'),
  zig: T('zig', 'ZIG', 'Zig', '#ec915c'),
  vue: T('vue', 'VUE', 'Vue', '#41b883'),
  svelte: T('svelte', 'SV', 'Svelte', '#ff3e00'),
  html: T('html', 'HTML', 'HTML', '#e34c26'),
  css: T('css', 'CSS', 'CSS', '#663399'),
  scss: T('scss', 'SCSS', 'Sass', '#c6538c'),
  sh: T('sh', 'SH', 'Shell', '#89e051'),
  ps1: T('ps1', 'PS', 'PowerShell', '#012456'),
  sql: T('sql', 'SQL', 'SQL', '#e38c00'),
  md: T('md', 'MD', 'Markdown', '#519aba'),
  json: T('json', '{ }', 'JSON', '#cbcb41'),
  yaml: T('yaml', 'YML', 'YAML', '#cb171e'),
  toml: T('toml', 'TOML', 'TOML', '#9c4221'),
  xml: T('xml', 'XML', 'XML', '#0060ac'),
  txt: T('txt', 'TXT', 'Text', '#9da5b4'),
  docker: T('docker', 'DOCK', 'Dockerfile', '#384d54'),
  make: T('make', 'MAKE', 'Makefile', '#427819'),
} as const satisfies Record<string, FileType>;

const BY_EXT: Readonly<Record<string, FileType>> = {
  ts: TYPES.ts, mts: TYPES.ts, cts: TYPES.ts,
  tsx: TYPES.tsx,
  js: TYPES.js, mjs: TYPES.js, cjs: TYPES.js,
  jsx: TYPES.jsx,
  rs: TYPES.rs,
  py: TYPES.py, pyi: TYPES.py,
  go: TYPES.go,
  java: TYPES.java,
  kt: TYPES.kt, kts: TYPES.kt,
  swift: TYPES.swift,
  c: TYPES.c, h: TYPES.c,
  cc: TYPES.cpp, cpp: TYPES.cpp, cxx: TYPES.cpp, hpp: TYPES.cpp, hh: TYPES.cpp,
  cs: TYPES.cs,
  rb: TYPES.rb,
  php: TYPES.php,
  dart: TYPES.dart,
  scala: TYPES.scala,
  ex: TYPES.ex, exs: TYPES.ex,
  lua: TYPES.lua,
  zig: TYPES.zig,
  vue: TYPES.vue,
  svelte: TYPES.svelte,
  html: TYPES.html, htm: TYPES.html,
  css: TYPES.css,
  scss: TYPES.scss, sass: TYPES.scss,
  sh: TYPES.sh, bash: TYPES.sh, zsh: TYPES.sh,
  ps1: TYPES.ps1,
  sql: TYPES.sql,
  md: TYPES.md, mdx: TYPES.md, markdown: TYPES.md,
  json: TYPES.json, jsonc: TYPES.json,
  yaml: TYPES.yaml, yml: TYPES.yaml,
  toml: TYPES.toml,
  xml: TYPES.xml,
  txt: TYPES.txt,
};

const BY_NAME: Readonly<Record<string, FileType>> = {
  dockerfile: TYPES.docker,
  makefile: TYPES.make,
};

/** Node kinds that stand for a whole file and so get a file-type badge. */
export const FILE_KINDS: ReadonlySet<string> = new Set(['file', 'doc']);

/**
 * The file type of `path` (falling back to `name` when the path is empty), or
 * null when it is not one we have a badge for.
 */
export function fileTypeFor(path: string, name = ''): FileType | null {
  const src = path || name;
  const base = src.split(/[\\/]/).pop()?.toLowerCase() ?? '';
  if (!base) return null;
  const named = BY_NAME[base];
  if (named) return named;
  const dot = base.lastIndexOf('.');
  if (dot <= 0 || dot === base.length - 1) return null;
  return BY_EXT[base.slice(dot + 1)] ?? null;
}

/** The badge of a node, or null when the node is no file or its type is unknown. */
export function fileTypeOfNode(n: { kind: string; file_path: string; name: string }): FileType | null {
  return FILE_KINDS.has(n.kind) ? fileTypeFor(n.file_path, n.name) : null;
}

/** Dark or light badge text, whichever reads better on `hex`. */
export function badgeInk(hex: string): string {
  const m = /^#?([0-9a-f]{6})$/i.exec(hex);
  if (!m) return '#ffffff';
  const v = parseInt(m[1]!, 16);
  const lin = (c: number) => {
    const s = c / 255;
    return s <= 0.03928 ? s / 12.92 : ((s + 0.055) / 1.055) ** 2.4;
  };
  const L = 0.2126 * lin((v >> 16) & 255) + 0.7152 * lin((v >> 8) & 255) + 0.0722 * lin(v & 255);
  // White while it holds 3:1 (the badge text is bold and short), else dark.
  return 1.05 / (L + 0.05) >= 3 ? '#ffffff' : '#111111';
}
