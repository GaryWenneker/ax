import { useRef, useState } from 'react';
import { shellTokens } from '../shellTokens';

interface Props {
  label: string;
  value: string;
  /** A shell command: the program name and its flags are shown in colour. */
  shell?: boolean | undefined;
}

/** Text to copy, with its own copy button. The copied text is always `value`. */
export default function CopyBlock({ label, value, shell = false }: Props) {
  const [state, setState] = useState<'idle' | 'copied' | 'select'>('idle');
  const pre = useRef<HTMLPreElement>(null);
  const copy = async () => {
    try {
      await navigator.clipboard.writeText(value);
      setState('copied');
    } catch {
      // No clipboard permission: select the text so it can be copied by hand.
      const range = document.createRange();
      if (pre.current) range.selectNodeContents(pre.current);
      const selection = window.getSelection();
      selection?.removeAllRanges();
      selection?.addRange(range);
      setState('select');
    }
  };
  return (
    <div className="admin-copy">
      <div className="admin-copy-head">
        <span className="admin-field-hint">{label}</span>
        <button type="button" className="btn btn-subtle admin-copy-button" onClick={() => void copy()} aria-label={`Copy ${label}`}>
          <span className={`codicon codicon-${state === 'copied' ? 'check' : 'copy'}`} aria-hidden="true" />
          {state === 'copied' ? 'Copied' : 'Copy'}
        </button>
      </div>
      <pre ref={pre} className="admin-copy-code" tabIndex={0}>
        {shell
          ? shellTokens(value).map((token, i) =>
              token.kind === 'text' ? token.text : <span key={i} className={`admin-sh-${token.kind}`}>{token.text}</span>)
          : value}
      </pre>
      {state === 'select' && <span className="admin-field-hint" role="status">Copying is not allowed here; the text is selected, press Ctrl+C or ⌘C.</span>}
    </div>
  );
}
