import { useEffect, useRef, useState, type KeyboardEvent } from 'react';
import Icon from '../../ui/Icon';
import { moreItems, type MessageActionHandlers, type MoreItem } from './actionsModel';

export type { MessageActionHandlers };

/** The menu under More: arrow keys move, Enter or a click runs, Escape closes. */
function MoreMenu({ items, onClose }: { items: MoreItem[]; onClose: (refocus: boolean) => void }) {
  const [at, setAt] = useState(0);
  const list = useRef<HTMLUListElement>(null);
  useEffect(() => { list.current?.querySelector<HTMLElement>(`[data-index="${at}"]`)?.focus(); }, [at]);
  useEffect(() => {
    const down = (e: MouseEvent) => { if (list.current && !list.current.contains(e.target as Node)) onClose(false); };
    document.addEventListener('mousedown', down);
    return () => document.removeEventListener('mousedown', down);
  }, [onClose]);
  const onKey = (e: KeyboardEvent) => {
    if (e.key === 'ArrowDown') { e.preventDefault(); setAt((i) => (i + 1) % items.length); }
    else if (e.key === 'ArrowUp') { e.preventDefault(); setAt((i) => (i - 1 + items.length) % items.length); }
    else if (e.key === 'Home') { e.preventDefault(); setAt(0); }
    else if (e.key === 'End') { e.preventDefault(); setAt(items.length - 1); }
    else if (e.key === 'Escape' || e.key === 'Tab') { e.preventDefault(); e.stopPropagation(); onClose(true); }
  };
  return (
    <ul ref={list} className="chat-menu" role="menu" aria-label="More actions" onKeyDown={onKey} data-testid="chat-more-menu">
      {items.map((item, i) => (
        <li key={item.id} role="none">
          <button type="button" role="menuitem" data-index={i} tabIndex={i === at ? 0 : -1} className={`chat-menu-item${item.danger ? ' is-danger' : ''}`} onClick={() => { onClose(false); item.run(); }}>
            <Icon name={item.icon} /> {item.label}
          </button>
        </li>
      ))}
    </ul>
  );
}

/**
 * The small bar on a hovered or focused message: Add reaction, Reply (quote it in
 * the composer), Copy, and More. Every button has a tooltip and a label.
 */
export default function MessageActions({ handlers, forceOpen = false }: { handlers: MessageActionHandlers; forceOpen?: boolean }) {
  const [menu, setMenu] = useState(false);
  const more = useRef<HTMLButtonElement>(null);
  const closeMenu = (refocus: boolean) => { setMenu(false); if (refocus) more.current?.focus(); };
  return (
    <div className={`chat-actions${menu || forceOpen ? ' is-open' : ''}`} role="toolbar" aria-label="Message actions" data-testid="chat-actions">
      <button type="button" className="chat-action" aria-label="Add reaction" data-tip="Add reaction" onClick={(e) => handlers.onReact(e.currentTarget)}>
        <Icon name="reactions" />
      </button>
      <button type="button" className="chat-action" aria-label="Reply with a quote" data-tip="Reply" onClick={handlers.onReply}>
        <Icon name="quote" />
      </button>
      <button type="button" className="chat-action" aria-label="Copy text" data-tip="Copy" onClick={handlers.onCopy}>
        <Icon name="copy" />
      </button>
      <button ref={more} type="button" className="chat-action" aria-label="More actions" aria-haspopup="menu" aria-expanded={menu} data-tip="More" onClick={() => setMenu((m) => !m)}>
        <Icon name="kebab-vertical" />
      </button>
      {menu && <MoreMenu items={moreItems(handlers)} onClose={closeMenu} />}
    </div>
  );
}
