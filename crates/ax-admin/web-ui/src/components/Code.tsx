import { forwardRef, useEffect, useMemo, useRef, useState, type HTMLAttributes } from 'react';
import { shownText } from '../codeFormat';
import { copiedLabel, isShellLanguage } from '../codeCopy';
import { guessLanguage, highlightBlock, languageReady, loadLanguage } from '../graph/sourceHighlight';
import { looksLikeShell, shellHtml } from '../shellTokens';
import { tagPieces, type TagHead } from '../taggedTextModel';
import { looksLikeDiff } from '../diffModel';
import DiffView from './DiffView';

/**
 * True once the grammar of `language` is loaded. The text is shown plain until
 * then; a language without a grammar stays plain.
 */
export function useLanguageReady(language: string): boolean {
  const [ready, setReady] = useState(() => languageReady(language));
  useEffect(() => {
    let live = true;
    setReady(languageReady(language));
    void loadLanguage(language).then((ok) => {
      if (live && ok) setReady(true);
    });
    return () => {
      live = false;
    };
  }, [language]);
  return ready;
}

/** `text` as highlighted HTML, or null while it can only be shown plain. */
export function useHighlighted(text: string, language?: string | undefined): string | null {
  const named = language && language !== 'unknown' ? language : '';
  // Shell has its own tokenizer: commands, flags, strings and placeholders such as <id>.
  const shell = useMemo(() => (named ? isShellLanguage(named) : looksLikeShell(text)), [named, text]);
  const lang = useMemo(() => (shell ? '' : named || guessLanguage(text)), [shell, named, text]);
  const ready = useLanguageReady(lang);
  return useMemo(() => (shell ? shellHtml(text) : ready ? highlightBlock(text, lang) : null), [shell, ready, text, lang]);
}

interface Props extends Omit<HTMLAttributes<HTMLPreElement>, 'children' | 'dangerouslySetInnerHTML'> {
  /** The code. This is also exactly what the element's text is, so copying it gives `text`. */
  text: string;
  /** An ax language id, a highlight.js name or a fence name. Left out: JSON, XML, YAML, TOML and shell are recognised. */
  language?: string | undefined;
  /**
   * Put the text on lines first: JSON pretty-printed, also a slice of a larger JSON that does
   * not parse on its own (indented and coloured by a tolerant tokenizer), and XML on one long
   * line one element per line. The element's text is then the formatted text.
   */
  pretty?: boolean;
  /** Show the copy button on hover and focus (default). Off for a block that has its own, or an editor's colour layer. */
  copy?: boolean;
}

/** The copy icon in the top-right corner of a code block: copies the exact text shown. */
export function CopyCode({ text }: { text: string }) {
  const [state, setState] = useState<'idle' | 'copied' | 'failed'>('idle');
  const timer = useRef<number | undefined>(undefined);
  useEffect(() => () => window.clearTimeout(timer.current), []);
  const copy = async () => {
    try {
      await navigator.clipboard.writeText(text);
      setState('copied');
    } catch {
      setState('failed');
    }
    window.clearTimeout(timer.current);
    timer.current = window.setTimeout(() => setState('idle'), 1600);
  };
  const label = copiedLabel(state);
  return (
    <button type="button" className={`code-copy${state === 'idle' ? '' : ' code-copy--done'}`} onClick={(ev) => { ev.stopPropagation(); void copy(); }} aria-label={label.aria} title={label.aria}>
      <span className={`codicon codicon-${state === 'copied' ? 'check' : 'copy'}`} aria-hidden="true" />
      {state !== 'idle' && <span className="code-copy-text" role="status">{label.text}</span>}
    </button>
  );
}

/**
 * Code, config, JSON, a shell command or Markdown in colour: the one place the
 * interface turns code text into a `<pre>`. Colours come from the theme (see
 * `.hl` in admin.css), so they follow light, dark and the accent. Hovering or
 * focusing the block shows a copy button in its top-right corner.
 */
const Code = forwardRef<HTMLPreElement, Props>(function Code(props, ref) {
  const { text, language } = props;
  // A diff gets the shared diff view with old and new line numbers, wherever it is shown.
  const lang = language?.toLowerCase();
  if (lang === 'diff' || lang === 'patch' || (!language && looksLikeDiff(text))) {
    const testId = (props as { 'data-testid'?: string })['data-testid'];
    return <DiffView text={text} {...(props.className ? { className: props.className } : {})} {...(testId ? { 'data-testid': testId } : {})} />;
  }
  return <CodeBlock {...props} ref={ref} />;
});

const CodeBlock = forwardRef<HTMLPreElement, Props>(function CodeBlock({ text, language, pretty = false, copy = true, className, ...rest }, ref) {
  const shown = useMemo(() => (pretty && !language ? shownText(text) : null), [pretty, language, text]);
  const body = shown?.text ?? text;
  const lang = shown?.kind === 'json' ? 'json' : shown?.kind === 'xml' ? 'xml' : shown?.kind === 'json-fragment' ? 'plain' : language;
  const highlighted = useHighlighted(body, lang);
  // A JSON fragment is coloured by its own tokenizer, which escapes every piece it shows.
  const html = shown?.html ?? highlighted;
  const cls = `hl${className ? ` ${className}` : ''}`;
  // highlight.js and the shell tokenizer escape the text they colour; the markup holds only their own spans.
  const pre = html !== null
    ? <pre ref={ref} {...rest} className={cls} dangerouslySetInnerHTML={{ __html: html }} />
    : <pre ref={ref} {...rest} className={cls}>{body}</pre>;
  if (!copy || !body.trim()) return pre;
  return <div className="code-block">{pre}<CopyCode text={body} /></div>;
});

export default Code;

/**
 * One XML-like tag in colour, inline: the tag name, attribute names and values
 * each in their own colour, as in a code block.
 */
export function XmlTag({ tag, closing = false, className }: { tag: TagHead; closing?: boolean; className?: string }) {
  return (
    <code className={`hl xml-tag${className ? ` ${className}` : ''}`}>
      {/* fixed-list: the parts of one tag */}
      {tagPieces(tag, closing).map((p, i) => (p.cls ? <span key={i} className={p.cls}>{p.text}</span> : p.text))}
    </code>
  );
}
