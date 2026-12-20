import { useMemo, type CSSProperties } from 'react';
import { CopyCode, useLanguageReady } from './Code';
import { highlightLine } from '../graph/sourceHighlight';
import { gutter, gutterWidth, languageOfPath, parseDiff, type DiffRow } from '../diffModel';
import '../styles/diff.css';

/** Lines `index …`, `--- a/x`, `+++ b/x` repeat what the file row already says. */
const REDUNDANT = /^(index [0-9a-f]+\.\.[0-9a-f]+|--- |\+\+\+ )/;

function languagesOf(rows: readonly DiffRow[]): string[] {
  const out = new Set<string>();
  for (const r of rows) if (r.kind === 'file') out.add(languageOfPath(r.path));
  return [...out].filter(Boolean);
}

/** Loads the grammars a diff needs; true once all of them can colour. */
function useLanguagesReady(languages: readonly string[]): boolean {
  // At most a few languages per diff; one hook per slot keeps the hook order fixed.
  // An empty slot has nothing to load and counts as ready.
  const a = useLanguageReady(languages[0] ?? '') || !languages[0];
  const b = useLanguageReady(languages[1] ?? '') || !languages[1];
  const c = useLanguageReady(languages[2] ?? '') || !languages[2];
  return a && b && c;
}

interface Props {
  /** A unified diff (git or `diff -u`). */
  text?: string;
  /** Or rows already made, for instance from `rowsFromLines`. */
  rows?: DiffRow[];
  /** Colour the lines in this language when the diff names no file. */
  language?: string;
  className?: string;
  'aria-label'?: string;
  /** Test id of the outer element; `diff-view` when left out. */
  'data-testid'?: string;
}

/**
 * Every diff in AX Admin: a GitHub-like gutter with the old and the new line number
 * (taken from the `@@` hunk headers), the hunk header as a separator row with the
 * function it is in, added and removed lines tinted, the code coloured in the
 * language of its file. The numbers and +/- markers are drawn by CSS, so selecting
 * and copying lines copies code only; the copy button copies the whole diff.
 */
export default function DiffView({ text, rows: given, language = '', className, 'aria-label': label = 'Diff', 'data-testid': testId = 'diff-view' }: Props) {
  const rows = useMemo(() => given ?? parseDiff(text ?? ''), [given, text]);
  const width = useMemo(() => gutterWidth(rows), [rows]);
  const languages = useMemo(() => (language ? [language] : languagesOf(rows)), [language, rows]);
  const ready = useLanguagesReady(languages);
  const hasFiles = rows.some((r) => r.kind === 'file');
  const lines = useMemo(() => {
    let lang = language;
    return rows.map((row) => {
      if (row.kind === 'file') lang = language || languageOfPath(row.path);
      if (row.kind === 'add' || row.kind === 'del' || row.kind === 'ctx') return highlightLine(row.text, ready ? lang : '');
      return '';
    });
  }, [rows, language, ready]);
  const style = { '--diff-num': `${width}ch` } as CSSProperties;
  return (
    <div className={`code-block diff-view${className ? ` ${className}` : ''}`} data-testid={testId}>
      <div className="diff-rows hl" style={style} role="group" aria-label={label}>
        {rows.map((row, i) => {
          if (row.kind === 'file') {
            return (
              <div key={i} className="diff-row diff-row--file">
                <span className="diff-file-path">{row.path}</span>
                {row.from && <span className="diff-file-from">renamed from {row.from}</span>}
              </div>
            );
          }
          if (row.kind === 'meta') {
            if (hasFiles && REDUNDANT.test(row.text)) return null;
            return <div key={i} className="diff-row diff-row--meta">{row.text}</div>;
          }
          if (row.kind === 'hunk') {
            return (
              <div key={i} className="diff-row diff-row--hunk" data-testid="diff-hunk">
                <span className="diff-hunk-range">{row.text.slice(0, row.text.length - row.context.length).trim()}</span>
                {row.context && <span className="diff-hunk-context">{row.context}</span>}
              </div>
            );
          }
          if (row.kind === 'nonl') return <div key={i} className="diff-row diff-row--nonl">{row.text.replace(/^\\\s*/, '')}</div>;
          const g = gutter(row);
          return (
            <div key={i} className={`diff-row diff-row--${row.kind}`}>
              <span className="diff-num" data-n={g.old ?? ''} aria-hidden="true" />
              <span className="diff-num" data-n={g.new ?? ''} aria-hidden="true" />
              {/* highlightLine escapes the line; the markup holds only its own spans. */}
              <code className="diff-code" dangerouslySetInnerHTML={{ __html: lines[i] || ' ' }} />
            </div>
          );
        })}
      </div>
      {text && text.trim() && <CopyCode text={text} />}
    </div>
  );
}

