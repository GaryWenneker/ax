import { useMemo } from 'react';
import { shownText } from '../codeFormat';
import Code from './Code';
import Markdown from './Markdown';

/**
 * Text a call sent or ax answered, shown as what it is: JSON (whole or a slice
 * of it) pretty-printed and coloured, XML coloured, Markdown formatted with
 * links that open in a new tab, anything else as plain text in a code block.
 */
export default function CallText({ text, label, className }: { text: string; label: string; className?: string }) {
  // JSON and XML win over Markdown; Code shows those.
  const markdown = useMemo(() => shownText(text).kind === 'markdown', [text]);
  if (markdown) {
    return (
      <div className={`call-text call-text--md${className ? ` ${className}` : ''}`} role="region" aria-label={label} tabIndex={0}>
        <Markdown text={text} urls />
      </div>
    );
  }
  return <Code pretty className={className} text={text} aria-label={label} tabIndex={0} />;
}
