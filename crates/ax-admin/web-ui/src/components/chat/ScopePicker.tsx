import { useEffect, useRef } from 'react';
import Icon from '../../ui/Icon';
import { KIND_ICON, type ScopeOption } from './scopeModel';

/**
 * The "/" picker above the composer: what the chat question is about (period, source, folder,
 * agent, session, file). The text box keeps the focus; arrows move, Enter picks, Escape closes,
 * typing filters. Opening it asks nothing of the server.
 */
export default function ScopePicker({ id, options, active, onPick, onHover, loading }: {
  id: string;
  options: readonly ScopeOption[];
  active: number;
  onPick: (o: ScopeOption) => void;
  onHover: (i: number) => void;
  loading: boolean;
}) {
  const list = useRef<HTMLUListElement>(null);
  useEffect(() => {
    list.current?.querySelector<HTMLElement>(`[data-index="${active}"]`)?.scrollIntoView({ block: 'nearest' });
  }, [active]);
  let last = '';
  return (
    <div className="scope-picker" data-testid="scope-picker">
      <ul ref={list} id={id} role="listbox" aria-label="What the question is about">
        {options.length === 0 && <li className="scope-empty" role="presentation">{loading ? 'Loading agents, folders and sessions…' : 'Nothing matches. Type a path for a file or folder.'}</li>}
        {/* fixed-list: at most 40 options, filtered as you type */}
        {options.map((o, i) => {
          const head = o.group !== last ? o.group : null;
          last = o.group;
          return (
            <li key={o.key} role="presentation">
              {head && <span className="scope-group" aria-hidden="true">{head}</span>}
              <button
                type="button"
                role="option"
                id={`${id}-${i}`}
                data-index={i}
                aria-selected={i === active}
                className={`scope-option${i === active ? ' is-active' : ''}`}
                tabIndex={-1}
                onMouseDown={(e) => e.preventDefault()}
                onMouseEnter={() => onHover(i)}
                onClick={() => onPick(o)}
                data-testid="scope-option"
              >
                <Icon name={KIND_ICON[o.scope.kind]} />
                <span className="scope-label">{o.scope.label}</span>
                {o.scope.kind === 'folder' || o.scope.kind === 'session' ? <span className="scope-value mono">{o.scope.value}</span> : null}
              </button>
            </li>
          );
        })}
      </ul>
      <p className="scope-hint"><kbd>↑</kbd><kbd>↓</kbd> choose · <kbd>Enter</kbd> add · <kbd>Esc</kbd> close</p>
    </div>
  );
}
