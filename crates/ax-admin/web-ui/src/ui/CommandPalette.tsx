import { useEffect, useMemo, useRef, useState } from 'react';
import { createPortal } from 'react-dom';
import { askPlacement } from '../components/chat/chatModel';
import Icon from './Icon';

export interface Command {
  id: string;
  title: string;
  /** Group shown on the right, e.g. "Page", "Rule", "Skill", "Mode". */
  group: string;
  hint?: string;
  icon: string;
  run: () => void;
}

/** Ranks commands by how well `query` matches (all words must appear). */
export function rank(commands: readonly Command[], query: string): Command[] {
  const words = query.toLowerCase().split(/\s+/).filter(Boolean);
  if (words.length === 0) return commands.slice(0, 60);
  return commands
    .map((command) => {
      const title = command.title.toLowerCase();
      const hay = `${title} ${command.group.toLowerCase()} ${(command.hint ?? '').toLowerCase()}`;
      if (!words.every((w) => hay.includes(w))) return null;
      const first = words[0] ?? '';
      const score = (title.startsWith(first) ? 0 : title.includes(first) ? 1 : 2) * 1000 + title.length;
      return { command, score };
    })
    .filter((x): x is { command: Command; score: number } => x !== null)
    .sort((a, b) => a.score - b.score)
    .slice(0, 60)
    .map((x) => x.command);
}

/** Cmd/Ctrl+K: jump to any page, rule, skill or setting. */
export default function CommandPalette({ commands, onClose, onAsk = null }: { commands: readonly Command[]; onClose: () => void; onAsk?: ((text: string) => void) | null }) {
  const [query, setQuery] = useState('');
  const [at, setAt] = useState(0);
  const list = useRef<HTMLUListElement>(null);
  // With an answer model on, any text can also be asked: "Ask ax" opens it as a new History chat.
  const shown = useMemo(() => {
    const ranked = rank(commands, query);
    const place = onAsk ? askPlacement(query, ranked.map((c) => c.title)) : null;
    if (!place || !onAsk) return ranked;
    const text = query.trim();
    const askCommand: Command = { id: 'ask-ax', title: `Ask ax: ${text}`, group: 'Ask', hint: 'A new chat on History', icon: 'sparkle', run: () => onAsk(text) };
    return place === 'top' ? [askCommand, ...ranked] : [...ranked, askCommand];
  }, [commands, query, onAsk]);
  // What opened it, read on the first render, before the search field takes the focus (as Dialog does).
  const [before] = useState(() => document.activeElement as HTMLElement | null);
  // Closing it (Escape, a click outside, or a command) would leave the focus on <body> (WCAG 2.4.3):
  // it goes back to what opened it, else to the main content. A page change moves it to that page's
  // main content afterwards, as Shell does for any page change; a command that took it elsewhere keeps it.
  useEffect(() => () => {
    const active = document.activeElement;
    if (active !== null && active !== document.body) return;
    if (before && before !== document.body && before.isConnected) {
      before.focus({ preventScroll: true });
      if (document.activeElement === before) return;
    }
    document.querySelector<HTMLElement>('#main-content')?.focus({ preventScroll: true });
  }, [before]);
  useEffect(() => setAt(0), [query]);
  useEffect(() => {
    list.current?.querySelector<HTMLElement>(`[data-index="${at}"]`)?.scrollIntoView({ block: 'nearest' });
  }, [at]);

  const choose = (command: Command | undefined) => {
    if (!command) return;
    onClose();
    command.run();
  };

  return createPortal(
    <div className="palette-overlay" role="presentation" onMouseDown={(e) => { if (e.target === e.currentTarget) onClose(); }}>
      <div className="palette" role="dialog" aria-modal="true" aria-label="Command palette">
        <div className="palette-input">
          <Icon name="search" />
          <input
            autoFocus
            value={query}
            onChange={(e) => setQuery(e.target.value)}
            placeholder={onAsk ? 'Jump to a page, rule, skill or setting, or ask ax…' : 'Jump to a page, rule, skill or setting…'}
            aria-label="Search commands"
            aria-controls="palette-list"
            aria-activedescendant={shown[at] ? `palette-${shown[at]?.id}` : undefined}
            onKeyDown={(e) => {
              if (e.key === 'ArrowDown') { e.preventDefault(); setAt((i) => Math.min(shown.length - 1, i + 1)); }
              else if (e.key === 'ArrowUp') { e.preventDefault(); setAt((i) => Math.max(0, i - 1)); }
              else if (e.key === 'Enter') { e.preventDefault(); choose(shown[at]); }
              else if (e.key === 'Escape') { e.preventDefault(); onClose(); }
            }}
          />
          <kbd>esc</kbd>
        </div>
        <ul ref={list} id="palette-list" className="palette-list" role="listbox">
          {shown.length === 0 && <li className="palette-empty">Nothing matches “{query}”.</li>}
          {/* fixed-list: the pages and commands of the app, ranked; the arrow keys walk all of them */}
          {shown.map((command, index) => (
            <li
              key={command.id}
              id={`palette-${command.id}`}
              data-index={index}
              role="option"
              aria-selected={index === at}
              className={`palette-item${command.id === 'ask-ax' ? ' palette-item--ask' : ''}`}
              data-testid={command.id === 'ask-ax' ? 'palette-ask' : undefined}
              onMouseEnter={() => setAt(index)}
              onMouseDown={(e) => { e.preventDefault(); choose(command); }}
            >
              <Icon name={command.icon} />
              <span className="palette-title">{command.title}</span>
              {command.hint && <span className="palette-hint">{command.hint}</span>}
              {command.id === 'ask-ax' ? <kbd className="palette-enter" aria-label="Enter">↵</kbd> : <span className="palette-group mono">{command.group}</span>}
            </li>
          ))}
        </ul>
      </div>
    </div>,
    document.body,
  );
}
