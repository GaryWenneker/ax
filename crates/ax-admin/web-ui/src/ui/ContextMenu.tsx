import { useCallback, useEffect, useLayoutEffect, useRef, useState, type KeyboardEvent, type MouseEvent, type ReactNode } from 'react';
import { createPortal } from 'react-dom';
import { placeMenu, stepIndex, typeAhead, type MenuEntry } from '../contextMenuModel';
import Icon from './Icon';

interface Open {
  /** What the menu is about, for assistive technology: "Actions for english-only". */
  label: string;
  entries: readonly MenuEntry[];
  at: { x: number; y: number };
  onPick: (id: string) => void;
  /** Gets the focus back when the menu closes. */
  returnTo: HTMLElement | null;
}

export interface ContextMenuControl {
  /** Render this once in the page. */
  menu: ReactNode;
  /** For `onContextMenu` of a row: opens the menu at the pointer. */
  openAt: (event: MouseEvent<HTMLElement>, label: string, entries: readonly MenuEntry[], onPick: (id: string) => void) => void;
  /**
   * For `onKeyDown` of a row: the Menu key and Shift+F10 open the menu at the
   * row. Returns true when it took the key.
   */
  openByKey: (event: KeyboardEvent<HTMLElement>, label: string, entries: readonly MenuEntry[], onPick: (id: string) => void) => boolean;
}

/**
 * A menu of actions for one row: right click, the Menu key or Shift+F10 opens
 * it. Arrow keys, Home, End and a first letter move; Enter and Space run;
 * Escape, Tab, a click elsewhere, a scroll and a resize close it. An action
 * that cannot run is listed, disabled, with the reason under its name.
 */
export function useContextMenu(): ContextMenuControl {
  const [open, setOpen] = useState<Open | null>(null);
  const close = useCallback((restore: boolean) => {
    setOpen((was) => {
      if (restore && was?.returnTo?.isConnected) was.returnTo.focus({ preventScroll: true });
      return null;
    });
  }, []);

  const openAt = useCallback<ContextMenuControl['openAt']>((event, label, entries, onPick) => {
    // A field or a link keeps the browser's own menu (paste, open in a new tab).
    if ((event.target as HTMLElement).closest('input, textarea, select, a[href]')) return;
    event.preventDefault();
    event.stopPropagation();
    setOpen({ label, entries, at: { x: event.clientX, y: event.clientY }, onPick, returnTo: event.currentTarget });
  }, []);

  const openByKey = useCallback<ContextMenuControl['openByKey']>((event, label, entries, onPick) => {
    if (!(event.key === 'ContextMenu' || (event.key === 'F10' && event.shiftKey))) return false;
    event.preventDefault();
    event.stopPropagation();
    const box = event.currentTarget.getBoundingClientRect();
    setOpen({ label, entries, at: { x: box.left + Math.min(32, box.width / 2), y: box.bottom - 4 }, onPick, returnTo: event.currentTarget });
    return true;
  }, []);

  return { menu: open ? <Menu open={open} onClose={close} /> : null, openAt, openByKey };
}

function Menu({ open, onClose }: { open: Open; onClose: (restore: boolean) => void }) {
  const panel = useRef<HTMLDivElement>(null);
  const [place, setPlace] = useState<{ left: number; top: number } | null>(null);
  const [active, setActive] = useState(0);

  // Measured before the first paint, so the menu never jumps.
  useLayoutEffect(() => {
    const el = panel.current;
    if (!el) return;
    const box = el.getBoundingClientRect();
    setPlace(placeMenu(open.at, { width: box.width, height: box.height }, { width: window.innerWidth, height: window.innerHeight }));
    setActive(0);
  }, [open]);

  useEffect(() => {
    if (place) panel.current?.querySelectorAll<HTMLElement>('[role="menuitem"]')[active]?.focus({ preventScroll: true });
  }, [active, place]);

  useEffect(() => {
    const away = (event: Event) => { if (!panel.current?.contains(event.target as Node)) onClose(false); };
    const gone = () => onClose(false);
    document.addEventListener('pointerdown', away, true);
    document.addEventListener('contextmenu', away, true);
    // A scroll the person makes; a list that settles after the click does not close it.
    document.addEventListener('wheel', away, true);
    document.addEventListener('touchmove', away, true);
    window.addEventListener('resize', gone);
    window.addEventListener('blur', gone);
    return () => {
      document.removeEventListener('pointerdown', away, true);
      document.removeEventListener('contextmenu', away, true);
      document.removeEventListener('wheel', away, true);
    document.removeEventListener('touchmove', away, true);
      window.removeEventListener('resize', gone);
      window.removeEventListener('blur', gone);
    };
  }, [onClose]);

  const run = (entry: MenuEntry) => {
    if (entry.blocked) return;
    onClose(true);
    open.onPick(entry.id);
  };

  const onKeyDown = (event: KeyboardEvent<HTMLDivElement>) => {
    const { key } = event;
    if (key === 'Escape') { event.preventDefault(); event.stopPropagation(); onClose(true); return; }
    if (key === 'Tab') { event.preventDefault(); onClose(true); return; }
    if (key === 'ArrowDown' || key === 'ArrowUp' || key === 'Home' || key === 'End') {
      event.preventDefault();
      event.stopPropagation();
      setActive((from) => stepIndex(open.entries.length, from, key));
      return;
    }
    if (key.length === 1 && key !== ' ' && !event.ctrlKey && !event.metaKey && !event.altKey) {
      const found = typeAhead(open.entries, active, key);
      if (found >= 0) { event.preventDefault(); setActive(found); }
    }
    // The page under the menu has shortcuts of its own; none of them fires from here.
    event.stopPropagation();
  };

  return createPortal(
    <div
      ref={panel}
      className="ctx-menu"
      role="menu"
      aria-label={open.label}
      style={place ? { left: place.left, top: place.top } : { left: 0, top: 0, opacity: 0, pointerEvents: 'none' }}
      onKeyDown={onKeyDown}
      onContextMenu={(event) => event.preventDefault()}
    >
      {open.entries.map((entry, index) => (
        <button
          key={entry.id}
          type="button"
          role="menuitem"
          data-menu-id={entry.id}
          tabIndex={index === active ? 0 : -1}
          aria-disabled={entry.blocked ? true : undefined}
          className={`ctx-item${entry.danger ? ' ctx-item--danger' : ''}${entry.blocked ? ' ctx-item--blocked' : ''}${index > 0 && open.entries[index - 1]?.group !== entry.group ? ' ctx-item--first' : ''}`}
          onClick={() => run(entry)}
          // A pointer that moves, not a menu that opens under a resting one.
          onMouseMove={() => { if (index !== active) setActive(index); }}
        >
          <Icon name={entry.icon} />
          <span className="ctx-item-text">
            <span className="ctx-item-label">{entry.label}</span>
            {entry.blocked && <span className="ctx-item-why">{entry.blocked}</span>}
          </span>
        </button>
      ))}
    </div>,
    document.body,
  );
}
