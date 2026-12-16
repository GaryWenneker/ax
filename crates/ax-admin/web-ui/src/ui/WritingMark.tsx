import { useEffect, useMemo, useState } from 'react';
import { SPINNER_VERBS, spinnerVerb } from '../spinnerVerbs';

/**
 * At the end of text that is still being written: a tiny ax mark whose strokes draw
 * themselves in turn, with one of the spinner's words ("Befuddling…") beside it. In
 * place of a blinking block cursor. With reduced motion the mark stands still.
 */
export default function WritingMark({ verb = true }: { verb?: boolean }) {
  const start = useMemo(() => Math.floor(Math.random() * SPINNER_VERBS.length), []);
  const [began] = useState(() => Date.now());
  const [now, setNow] = useState(began);
  useEffect(() => {
    if (!verb) return undefined;
    const id = window.setInterval(() => setNow(Date.now()), 1_000);
    return () => window.clearInterval(id);
  }, [verb]);
  const word = spinnerVerb(start, now - began);
  return (
    <span className="typewriter-caret writing-mark" aria-hidden="true" data-testid="writing-mark">
      <svg className="writing-mark-svg" viewBox="0 0 162 100" focusable="false">
        <path className="wm-a" pathLength="1" d="M0 100 60 0l60 100H92L60 46.667 28 100Z" />
        <path className="wm-b" pathLength="1" d="M68 0h28l60 100h-28Z" />
        <path className="wm-c" pathLength="1" d="M134 0h28l-29 48.333L119 25Z" />
      </svg>
      {verb && <span className="writing-mark-verb" key={word}>{word}…</span>}
    </span>
  );
}
