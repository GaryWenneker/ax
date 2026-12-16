import { useMemo } from 'react';
import { shownText } from '../codeFormat';
import { isPreflightText } from '../preflightViewModel';
import { hasTagLines } from '../taggedTextModel';
import Code from './Code';
import Markdown from './Markdown';
import PreflightView from './PreflightView';
import TaggedText from './TaggedText';

/**
 * Text a call sent or ax answered, shown as what it is: JSON (whole or a slice
 * of it) pretty-printed and coloured, XML coloured, Markdown mixed with tag
 * lines (a preflight answer) as framed tag blocks, Markdown formatted with
 * links that open in a new tab, anything else as plain text in a code block.
 */
export default function CallText({ text, label, className }: { text: string; label: string; className?: string }) {
  // JSON and XML win over Markdown; Code shows those.
  const kind = useMemo(() => {
    const shown = shownText(text).kind;
    if (isPreflightText(text) && shown !== 'json' && shown !== 'json-fragment') return 'preflight';
    if (shown === 'markdown' || shown === 'plain') return hasTagLines(text) ? 'tagged' : shown;
    return shown;
  }, [text]);
  if (kind === 'preflight') {
    return (
      <div className={`call-text call-text--md call-text--preflight${className ? ` ${className}` : ''}`} role="region" aria-label={label} tabIndex={0}>
        <PreflightView text={text} />
      </div>
    );
  }
  if (kind === 'markdown' || kind === 'tagged') {
    return (
      <div className={`call-text call-text--md${className ? ` ${className}` : ''}`} role="region" aria-label={label} tabIndex={0}>
        {kind === 'tagged' ? <TaggedText text={text} urls /> : <Markdown text={text} urls />}
      </div>
    );
  }
  return <Code pretty className={className} text={text} aria-label={label} tabIndex={0} />;
}
