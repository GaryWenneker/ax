import { useEffect, useState } from 'react';
import { revealed } from '../historyAnswer';

// Reduced motion, or a page that is not on screen (where animation frames never come): all at once.
const reduced = () => typeof window !== 'undefined' && (window.matchMedia?.('(prefers-reduced-motion: reduce)').matches || document.visibilityState === 'hidden');

/** Paragraphs that appear word by word, the way a chat answer streams in. */
export default function Typewriter({ paragraphs, wordsPerSecond = 45 }: { paragraphs: readonly string[]; wordsPerSecond?: number }) {
  const key = paragraphs.join('\n');
  const [shown, setShown] = useState(() => (reduced() ? Number.MAX_SAFE_INTEGER : 0));
  useEffect(() => {
    if (reduced()) { setShown(Number.MAX_SAFE_INTEGER); return; }
    setShown(0);
    const began = performance.now();
    // A timer, not animation frames: those stop in a hidden tab or pane and left the answer empty.
    let timer = 0;
    const step = () => {
      const words = document.visibilityState === 'hidden' ? Number.MAX_SAFE_INTEGER : Math.floor(((performance.now() - began) / 1000) * wordsPerSecond);
      setShown(words);
      if (revealed(paragraphs, words).done) return;
      timer = window.setTimeout(step, 33);
    };
    timer = window.setTimeout(step, 0);
    return () => window.clearTimeout(timer);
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
