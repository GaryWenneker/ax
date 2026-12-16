import { useState } from 'react';
import { contextShares, tokenLabel, type Breakdown } from '../memoryModel';
import Icon from '../ui/Icon';
import { VirtualItems } from '../ui/VirtualList';

/**
 * Tokens split into parts: a total, one stacked bar and a row per part that opens
 * to show what the part is made of. Sessions, the Call log and the Vault use it.
 */
export default function ContextBreakdown({ breakdown, title, icon = 'layers', count, totalHint, note, itemsMono = true, unit = ['call', 'calls'], highlight }: {
  breakdown: Breakdown;
  /** An item name (a tool) to mark: its part opens and is marked, and the item too. */
  highlight?: string | undefined;
  /** What an item inside a part counts, singular and plural. */
  unit?: readonly [string, string];
  title: string;
  icon?: string;
  /** Beside the title, for example "120 calls". */
  count: string;
  /** Beside the total, for example "tokens put into the agent's context". */
  totalHint: string;
  note?: string | undefined;
  /** Show the names inside a part in a monospace font (tool names). */
  itemsMono?: boolean;
}) {
  const marked = highlight ? breakdown.parts.find((part) => part.items.some((item) => item.name === highlight))?.id ?? null : null;
  const [open, setOpen] = useState<string | null>(marked);
  const shares = contextShares(breakdown.parts);
  const spoken = breakdown.parts.map((part, i) => `${part.label} ${shares[i]!.percent.toFixed(1)}%`).join(', ');
  return (
    <section className="session-section ctx">
      <h3 className="session-section-title"><Icon name={icon} /> {title} <span className="hint">{count}</span></h3>
      <p className="ctx-total"><span className="ctx-total-value num">{tokenLabel(breakdown.totalTokens)}</span> <span className="hint">{totalHint}</span></p>
      <div className="ctx-bar" role="img" aria-label={`${title} by part: ${spoken}`}>
        {breakdown.parts.map((part, i) => shares[i]!.grow > 0 && (
          <span key={part.id} className={`ctx-seg ctx-tone--${part.tone}`} style={{ flexGrow: shares[i]!.grow, minWidth: shares[i]!.minPx }} />
        ))}
      </div>
      <ul className="ctx-parts">
        {/* fixed-list: the parts of one context, a fixed set */}
        {breakdown.parts.map((part, i) => {
          const expanded = open === part.id;
          return (
            <li key={part.id} className={`ctx-tone--${part.tone}${part.id === marked ? ' is-current' : ''}`}>
              <button type="button" className="ctx-row" aria-expanded={expanded} disabled={part.items.length === 0} onClick={() => setOpen(expanded ? null : part.id)}>
                <span className="ctx-swatch" aria-hidden="true" />
                <span className="ctx-label">{part.label}</span>
                <span className="ctx-tokens num">{tokenLabel(part.tokens)}</span>
                <span className="ctx-share num">{shares[i]!.percent.toFixed(1)}%</span>
                <Icon name={expanded ? 'chevron-up' : 'chevron-down'} className="turn-caret" />
              </button>
              {expanded && (
                <VirtualItems items={part.items} what="tools">{(shown) => (<ul className="calm-list ctx-tools">
                  {shown.map((item) => (
                    <li key={item.name} className={item.name === highlight ? 'is-current' : undefined} title={item.name === highlight ? 'This call' : undefined}><span className={itemsMono ? 'mono' : undefined}>{item.name}</span><span className="num hint">{item.count} {item.count === 1 ? unit[0] : unit[1]}</span><span className="ctx-tokens num">{tokenLabel(item.tokens)}</span></li>
                  ))}
                </ul>)}</VirtualItems>
              )}
            </li>
          );
        })}
      </ul>
      {note && <p className="hint ctx-note">{note}</p>}
    </section>
  );
}
