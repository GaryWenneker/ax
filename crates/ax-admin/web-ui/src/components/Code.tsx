import { forwardRef, useEffect, useMemo, useState, type HTMLAttributes } from 'react';
import { shownText } from '../codeFormat';
import { guessLanguage, highlightBlock, languageReady, loadLanguage } from '../graph/sourceHighlight';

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
  const lang = useMemo(() => named || guessLanguage(text), [named, text]);
  const ready = useLanguageReady(lang);
  return useMemo(() => (ready ? highlightBlock(text, lang) : null), [ready, text, lang]);
}

interface Props extends Omit<HTMLAttributes<HTMLPreElement>, 'children' | 'dangerouslySetInnerHTML'> {
  /** The code. This is also exactly what the element's text is, so copying it gives `text`. */
  text: string;
  /** An ax language id, a highlight.js name or a fence name. Left out: JSON and front matter are recognised. */
  language?: string | undefined;
  /**
   * Put the text on lines first: JSON pretty-printed, also a slice of a larger JSON that does
   * not parse on its own (indented and coloured by a tolerant tokenizer), and XML on one long
   * line one element per line. The element's text is then the formatted text.
   */
  pretty?: boolean;
}

/**
 * Code, config, JSON or a shell line in colour: the one place the interface
 * turns code text into a `<pre>`. Colours come from the theme (see `.hl` in
 * admin.css), so they follow light, dark and the accent.
 */
const Code = forwardRef<HTMLPreElement, Props>(function Code({ text, language, pretty = false, className, ...rest }, ref) {
  const shown = useMemo(() => (pretty && !language ? shownText(text) : null), [pretty, language, text]);
  const body = shown?.text ?? text;
  const lang = shown?.kind === 'json' ? 'json' : shown?.kind === 'xml' ? 'xml' : shown?.kind === 'json-fragment' ? 'plain' : language;
  const highlighted = useHighlighted(body, lang);
  // A JSON fragment is coloured by its own tokenizer, which escapes every piece it shows.
  const html = shown?.html ?? highlighted;
  const cls = `hl${className ? ` ${className}` : ''}`;
  // highlight.js escapes the text it colours; the markup holds only its own spans.
  if (html !== null) return <pre ref={ref} {...rest} className={cls} dangerouslySetInnerHTML={{ __html: html }} />;
  return <pre ref={ref} {...rest} className={cls}>{body}</pre>;
});

export default Code;
