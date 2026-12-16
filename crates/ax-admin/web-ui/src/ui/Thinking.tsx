import { useEffect, useMemo, useState } from 'react';
import { SPINNER_TICKS, SPINNER_VERBS, spinnerVerb } from '../spinnerVerbs';

const reduced = () => typeof window !== 'undefined' && window.matchMedia?.('(prefers-reduced-motion: reduce)').matches;

/**
 * While an answer is on its way: the CLI's spinner, one of its words (a new one
 * every few seconds, with a shimmer running through it) and the seconds so far.
 */
export default function Thinking({ label }: { label?: string }) {
  const start = useMemo(() => Math.floor(Math.random() * SPINNER_VERBS.length), []);
  const [began] = useState(() => Date.now());
  const [now, setNow] = useState(began);
  useEffect(() => {
    const id = window.setInterval(() => setNow(Date.now()), reduced() ? 1_000 : 80);
    return () => window.clearInterval(id);
  }, []);
  const elapsed = now - began;
  const tick = SPINNER_TICKS[Math.floor(elapsed / 80) % SPINNER_TICKS.length];
  const verb = spinnerVerb(start, elapsed);
  return (
    <div className="thinking" role="status" aria-live="polite" data-testid="thinking">
      <span className="thinking-tick" aria-hidden="true">{reduced() ? '…' : tick}</span>
      <span className="thinking-verb" key={verb}>{verb}…</span>
      <span className="thinking-time num">{Math.floor(elapsed / 1000)}s</span>
      {label && <span className="thinking-label">{label}</span>}
    </div>
  );
}
