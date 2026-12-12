import { useEffect, useId, useRef, useState, type ReactNode } from 'react';

/**
 * A card that shows while its trigger is hovered or has focus (keyboard reaches it the
 * same way), and closes on Escape or when the pointer and focus leave. `card` renders
 * only while open, so data it needs is read then.
 */
export default function HoverCard({ trigger, card, label }: { trigger: ReactNode; card: () => ReactNode; label: string }) {
  const [open, setOpen] = useState(false);
  const id = useId();
  const box = useRef<HTMLSpanElement>(null);
  const timer = useRef<number | null>(null);
  const show = () => { if (timer.current) window.clearTimeout(timer.current); timer.current = window.setTimeout(() => setOpen(true), 250); };
  const hide = () => { if (timer.current) window.clearTimeout(timer.current); timer.current = window.setTimeout(() => setOpen(false), 120); };
  useEffect(() => () => { if (timer.current) window.clearTimeout(timer.current); }, []);
  useEffect(() => {
    if (!open) return undefined;
    const key = (e: KeyboardEvent) => { if (e.key === 'Escape') { e.stopPropagation(); setOpen(false); } };
    document.addEventListener('keydown', key, true);
    return () => document.removeEventListener('keydown', key, true);
  }, [open]);
  return (
    <span
      ref={box}
      className="hcard-anchor"
      onMouseEnter={show}
      onMouseLeave={hide}
      onFocus={() => { if (timer.current) window.clearTimeout(timer.current); setOpen(true); }}
      onBlur={(e) => { if (!box.current?.contains(e.relatedTarget as Node | null)) setOpen(false); }}
      aria-describedby={open ? id : undefined}
    >
      {trigger}
      {open && (
        <span id={id} role="tooltip" aria-label={label} className="hcard" data-testid="hover-card" onMouseEnter={show} onMouseLeave={hide}>
          {card()}
        </span>
      )}
    </span>
  );
}
