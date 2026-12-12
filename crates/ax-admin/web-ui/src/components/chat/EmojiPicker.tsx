import { useEffect, useLayoutEffect, useMemo, useRef, useState, type KeyboardEvent } from 'react';
import { createPortal } from 'react-dom';
import Icon from '../../ui/Icon';
import { emojiName, moveInGrid, pushRecent, readRecent, searchEmoji, type Emoji, type EmojiCategory } from './emojiModel';

const COLUMNS = 9;
const WIDTH = 352;
const HEIGHT = 420;

/** The built-in set, loaded once on first use (its own chunk). */
let loading: Promise<readonly EmojiCategory[]> | null = null;
function loadEmoji(): Promise<readonly EmojiCategory[]> {
  loading ??= import('./emojiData').then((m) => m.EMOJI_CATEGORIES);
  return loading;
}

function storage() {
  try { return window.localStorage; } catch { return null; }
}

interface Section { id: string; label: string; icon: string; emoji: Emoji[] }

/** The bar the anchor sits in, so the picker leaves it in view; else the anchor itself. */
const rectOf = (anchor: HTMLElement) => (anchor.closest('[role=toolbar]') ?? anchor).getBoundingClientRect();

/**
 * Where the popover goes: beside the anchor on its right when there is room (so the
 * message stays readable), else under it, or above it when there is no room below;
 * always on screen.
 */
function place(anchor: DOMRect): { left: number; top: number } {
  const vw = window.innerWidth;
  const vh = window.innerHeight;
  const clampTop = (t: number) => Math.max(8, Math.min(vh - HEIGHT - 8, t));
  if (vw - anchor.right - 12 >= WIDTH) return { left: anchor.right + 8, top: clampTop(anchor.top - 8) };
  const left = Math.max(8, Math.min(vw - WIDTH - 8, anchor.right - WIDTH));
  const below = anchor.bottom + 6;
  const top = below + HEIGHT <= vh - 8 ? below : Math.max(8, anchor.top - HEIGHT - 6);
  return { left, top };
}

/**
 * The reaction picker: a search field, the Recent row, every category with a bar
 * of categories at the bottom, and the hovered emoji with its name. The arrow keys
 * move through the emoji from the search field, Enter picks, Escape closes.
 */
export default function EmojiPicker({ anchor, onPick, onClose, label = 'Add reaction' }: { anchor: HTMLElement; onPick: (emoji: string) => void; onClose: () => void; label?: string }) {
  const [categories, setCategories] = useState<readonly EmojiCategory[] | null>(null);
  const [query, setQuery] = useState('');
  const [recent] = useState(() => readRecent(storage()));
  const [active, setActive] = useState(0);
  const [current, setCurrent] = useState('recent');
  const [pos, setPos] = useState(() => place(rectOf(anchor)));
  const body = useRef<HTMLDivElement>(null);
  const input = useRef<HTMLInputElement>(null);
  const panel = useRef<HTMLDivElement>(null);

  useEffect(() => { let live = true; void loadEmoji().then((c) => { if (live) setCategories(c); }); return () => { live = false; }; }, []);
  useLayoutEffect(() => {
    const again = () => setPos(place(rectOf(anchor)));
    window.addEventListener('resize', again);
    window.addEventListener('scroll', again, true);
    return () => { window.removeEventListener('resize', again); window.removeEventListener('scroll', again, true); };
  }, [anchor]);
  // A click outside closes it; the focus goes back to what opened it.
  useEffect(() => {
    const down = (e: MouseEvent) => {
      if (panel.current && !panel.current.contains(e.target as Node) && !anchor.contains(e.target as Node)) onClose();
    };
    document.addEventListener('mousedown', down);
    return () => document.removeEventListener('mousedown', down);
  }, [anchor, onClose]);
  useEffect(() => () => { if (anchor.isConnected) anchor.focus({ preventScroll: true }); }, [anchor]);

  const sections: Section[] = useMemo(() => {
    if (!categories) return [{ id: 'recent', label: 'Recent', icon: 'history', emoji: recent.map((e) => ({ e, n: e })) }];
    if (query.trim()) return [{ id: 'results', label: 'Search results', icon: 'search', emoji: searchEmoji(categories, query) }];
    return [
      { id: 'recent', label: 'Recent', icon: 'history', emoji: recent.map((e) => ({ e, n: emojiName(categories, e) })) },
      ...categories.map((c) => ({ id: c.id, label: c.label, icon: c.icon, emoji: [...c.emoji] })),
    ];
  }, [categories, query, recent]);
  const flat = useMemo(() => sections.flatMap((s) => s.emoji), [sections]);
  const starts = useMemo(() => { let n = 0; return sections.map((s) => { const at = n; n += s.emoji.length; return at; }); }, [sections]);
  useEffect(() => setActive(0), [query]);
  useEffect(() => {
    body.current?.querySelector<HTMLElement>(`[data-cell="${active}"]`)?.scrollIntoView({ block: 'nearest' });
  }, [active]);

  const pick = (e: Emoji | undefined) => {
    if (!e) return;
    pushRecent(storage(), e.e);
    onPick(e.e);
    onClose();
  };
  const jump = (id: string) => {
    setQuery('');
    window.requestAnimationFrame(() => {
      const el = body.current?.querySelector<HTMLElement>(`[data-section="${id}"]`);
      if (el && body.current) body.current.scrollTop = el.offsetTop - 4;
      setCurrent(id);
      input.current?.focus();
    });
  };
  // The category in view lights up in the bar.
  const onScroll = () => {
    const box = body.current;
    if (!box || query) return;
    let seen = sections[0]?.id ?? 'recent';
    for (const el of box.querySelectorAll<HTMLElement>('[data-section]')) if (el.offsetTop - box.scrollTop <= 24) seen = el.dataset.section ?? seen;
    setCurrent(seen);
  };
  const shown = flat[active];
  const columnsOf = (index: number) => {
    // Up and down stay within a section's own rows.
    let s = 0;
    starts.forEach((at, i) => { if (at <= index && (sections[i]?.emoji.length ?? 0) > 0) s = i; });
    return { start: starts[s] ?? 0, count: sections[s]?.emoji.length ?? 0 };
  };
  const onKey = (e: KeyboardEvent) => {
    if (e.key === 'Escape') { e.preventDefault(); e.stopPropagation(); onClose(); return; }
    if (e.key === 'Enter') { e.preventDefault(); pick(shown); return; }
    // With text in the search field, left and right move its caret.
    if ((e.key === 'ArrowLeft' || e.key === 'ArrowRight') && e.target === input.current && query !== '') return;
    if (!['ArrowLeft', 'ArrowRight', 'ArrowUp', 'ArrowDown'].includes(e.key)) return;
    e.preventDefault();
    if (e.key === 'ArrowUp' || e.key === 'ArrowDown') {
      const { start, count } = columnsOf(active);
      const local = active - start;
      const next = moveInGrid(local, e.key, count, COLUMNS);
      if (next === local) {
        // Past the edge of a section: into the next or previous one.
        const s = starts.indexOf(start);
        if (e.key === 'ArrowDown' && s + 1 < sections.length) setActive(starts[s + 1] ?? active);
        else if (e.key === 'ArrowUp' && s > 0) setActive((starts[s - 1] ?? 0) + Math.max(0, (sections[s - 1]?.emoji.length ?? 1) - 1));
        return;
      }
      setActive(start + next);
      return;
    }
    setActive(moveInGrid(active, e.key, flat.length, COLUMNS));
  };

  return createPortal(
    <div ref={panel} className="emoji-picker" role="dialog" aria-label={label} style={{ left: pos.left, top: pos.top }} onKeyDown={onKey} data-testid="emoji-picker">
      <div className="emoji-search">
        <Icon name="search" />
        <input
          ref={input}
          autoFocus
          value={query}
          onChange={(e) => setQuery(e.target.value)}
          placeholder="Search emoji"
          aria-label="Search emoji"
          aria-controls="emoji-grid"
          aria-activedescendant={shown ? `emoji-cell-${active}` : undefined}
        />
      </div>
      <div ref={body} className="emoji-body" id="emoji-grid" role="listbox" aria-label="Emoji" onScroll={onScroll}>
        {!categories && <p className="emoji-empty">Loading emoji…</p>}
        {categories && flat.length === 0 && <p className="emoji-empty">No emoji match “{query}”.</p>}
        {/* fixed-list: a bounded built-in set of about 800 emoji */}
        {sections.map((s, si) => s.emoji.length > 0 && (
          <section key={s.id} data-section={s.id} className="emoji-section" aria-label={s.label}>
            <h3 className="emoji-section-title">{s.label}</h3>
            <div className="emoji-grid">
              {s.emoji.map((e, i) => {
                const index = (starts[si] ?? 0) + i;
                return (
                  <button
                    key={`${s.id}-${e.e}`}
                    type="button"
                    id={`emoji-cell-${index}`}
                    data-cell={index}
                    role="option"
                    aria-selected={index === active}
                    aria-label={e.n}
                    title={`:${e.n.replace(/\s+/g, '_')}:`}
                    tabIndex={-1}
                    className={`emoji-cell${index === active ? ' is-active' : ''}`}
                    onMouseEnter={() => setActive(index)}
                    onClick={() => pick(e)}
                  >{e.e}</button>
                );
              })}
            </div>
          </section>
        ))}
      </div>
      <div className="emoji-preview" aria-hidden="true">
        {shown ? <><span className="emoji-preview-glyph">{shown.e}</span><span className="emoji-preview-name">:{shown.n.replace(/\s+/g, '_')}:</span></> : <span className="emoji-preview-name">Pick a reaction</span>}
      </div>
      <nav className="emoji-cats" aria-label="Emoji categories">
        {/* fixed-list: the eight categories */}
        {[{ id: 'recent', label: 'Recent', icon: 'history' }, ...(categories ?? [])].map((c) => (
          <button key={c.id} type="button" className={`emoji-cat${current === c.id && !query ? ' is-current' : ''}`} aria-label={c.label} title={c.label} aria-pressed={current === c.id && !query} onClick={() => jump(c.id)}>
            <Icon name={c.icon} />
          </button>
        ))}
      </nav>
    </div>,
    document.body,
  );
}
