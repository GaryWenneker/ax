import { useEffect, useState } from 'react';
import { revealed } from '../historyAnswer';

const reduced = () => typeof window !== 'undefined' && window.matchMedia?.('(prefers-reduced-motion: reduce)').matches;

/** Paragraphs that appear word by word, the way a chat answer streams in. */
export default function Typewriter({ paragraphs, wordsPerSecond = 45 }: { paragraphs: readonly string[]; wordsPerSecond?: number }) {
  const key = paragraphs.join('\n');
  const [shown, setShown] = useState(() => (reduced() ? Number.MAX_SAFE_INTEGER : 0));
  useEffect(() => {
    if (reduced()) { setShown(Number.MAX_SAFE_INTEGER); return; }
    setShown(0);
    const began = performance.now();
    let frame = 0;
    const step = () => {
      const words = Math.floor(((performance.now() - began) / 1000) * wordsPerSecond);
      setShown(words);
      if (revealed(paragraphs, words).done) return;
      frame = window.requestAnimationFrame(step);
    };
    frame = window.requestAnimationFrame(step);
    return () => window.cancelAnimationFrame(frame);
  }, [key, wordsPerSecond]); // eslint-disable-line react-hooks/exhaustive-deps
  const view = revealed(paragraphs, shown);
  return (
    <div className="typewriter" aria-live="polite" aria-busy={!view.done} data-done={view.done}>
      {/* fixed-list: the few paragraphs of one answer */}
      {view.paragraphs.map((p, i) => (
        <p key={i}>{p}{!view.done && i === view.paragraphs.length - 1 && <span className="typewriter-caret" aria-hidden="true" />}</p>
      ))}
    </div>
  );
}
