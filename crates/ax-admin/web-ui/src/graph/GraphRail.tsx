import { Fragment, useState } from 'react';
import KindGlyph from './KindGlyph';
import type { CommunityName } from './communityNames';

export interface RailGod {
  id: string;
  name: string;
  kind: string;
  degree: number;
}

interface Props {
  communities: readonly (CommunityName & { color: string; total?: number | undefined })[];
  godNodes: readonly RailGod[];
  questions: readonly string[];
  activeCommunity: string;
  activeNode: string | null;
  palette: 'community' | 'project';
  /** Node kinds on the map, each shown with its shape. */
  kinds: string[];
  onSelectCommunity: (id: string) => void;
  onFocusGod: (id: string) => void;
}

/**
 * The Architecture map's side rail: the communities (named after where their
 * code lives, largest first, click to show one), the hubs everything runs
 * through, questions to ask an agent, and the key to the drawing.
 */
export default function GraphRail({ communities, godNodes, questions, activeCommunity, activeNode, palette, kinds, onSelectCommunity, onFocusGod }: Props) {
  const [copied, setCopied] = useState<string | null>(null);
  const largest = communities.reduce((m, c) => Math.max(m, c.size), 1);
  const active = communities.find((c) => String(c.id) === activeCommunity);
  const noun = palette === 'project' ? 'Projects' : 'Communities';

  async function copy(q: string) {
    try {
      await navigator.clipboard.writeText(q);
      setCopied(q);
      window.setTimeout(() => setCopied((v) => (v === q ? null : v)), 1500);
    } catch {
      /* the browser may block the clipboard */
    }
  }

  return (
    <aside className="graph-rail" aria-label="Communities and hubs" onPointerDown={(e) => e.stopPropagation()}>
      <section className="graph-rail-section graph-rail-section--grow">
        <header className="graph-rail-head">
          <span className="graph-rail-title">{noun}</span>
          <span className="graph-rail-count">{communities.length}</span>
          {active && (
            <button type="button" className="graph-rail-reset" onClick={() => onSelectCommunity('')}>
              Show all
            </button>
          )}
        </header>
        <p className="graph-rail-hint">
          {palette === 'project'
            ? 'Coloured by project. Click one to show only its code.'
            : 'Code that mostly talks to itself, named after the folder it lives in. Click one to show only it.'}
        </p>
        {communities.length === 0 ? (
          <div className="graph-rail-empty">No communities yet. Run <code>ax index</code>.</div>
        ) : (
          <ul className="graph-rail-list" role="list">
            {communities.map((c) => {
              const on = String(c.id) === activeCommunity;
              const dim = !!active && !on;
              return (
                <li key={c.id}>
                  <button
                    type="button"
                    className={`graph-rail-row${on ? ' active' : ''}${dim ? ' dim' : ''}`}
                    aria-pressed={on}
                    title={on ? 'Show every community' : `Show only ${c.name}`}
                    onClick={() => onSelectCommunity(on ? '' : String(c.id))}
                  >
                    <span className="graph-rail-swatch" style={{ background: c.color }} aria-hidden="true" />
                    <span className="graph-rail-text">
                      <span className="graph-rail-name">{c.name}</span>
                      <span className="graph-rail-sub">
                        hub <code>{c.hub}</code>
                      </span>
                    </span>
                    <span className="graph-rail-size" title={c.total ? `${c.size} shown of ${c.total}` : `${c.size} shown`}>
                      {c.total && c.total > c.size ? `${c.size}/${c.total}` : c.size}
                    </span>
                    <span className="graph-rail-bar" aria-hidden="true">
                      <span style={{ width: `${Math.max(4, (c.size / largest) * 100)}%`, background: c.color }} />
                    </span>
                  </button>
                </li>
              );
            })}
          </ul>
        )}
      </section>

      {godNodes.length > 0 && (
        <details className="graph-rail-section">
          <summary className="graph-rail-head">
            <span className="graph-rail-title">Hubs</span>
            <span className="graph-rail-count">{godNodes.length}</span>
          </summary>
          <ul className="graph-rail-list graph-rail-list--short" role="list">
            {godNodes.map((g) => (
              <li key={g.id}>
                <button
                  type="button"
                  className={`graph-rail-row graph-rail-row--flat${activeNode === g.id ? ' active' : ''}`}
                  onClick={() => onFocusGod(g.id)}
                  title={`Select ${g.name} and centre the map on it`}
                >
                  <span className="graph-rail-name"><code>{g.name}</code></span>
                  <span className="graph-rail-size" title="Links">{g.degree}</span>
                </button>
              </li>
            ))}
          </ul>
        </details>
      )}

      {questions.length > 0 && (
        <details className="graph-rail-section">
          <summary className="graph-rail-head">
            <span className="graph-rail-title">Ask an agent</span>
          </summary>
          <ul className="graph-rail-list graph-rail-list--short" role="list">
            {questions.map((q) => (
              <li key={q}>
                <button type="button" className="graph-rail-question" onClick={() => void copy(q)} title="Copy this question">
                  {copied === q ? 'Copied' : q}
                </button>
              </li>
            ))}
          </ul>
        </details>
      )}

      <details className="graph-rail-section graph-rail-key">
        <summary className="graph-rail-head">
          <span className="graph-rail-title">Key</span>
        </summary>
        <div className="graph-rail-keygrid">
          <span className="graph-legend-line solid" /> <span>extracted link</span>
          <span className="graph-legend-line dashed" /> <span>inferred link</span>
          <span className="graph-legend-line dotted" /> <span>ambiguous link</span>
          {kinds.map((k) => (
            <Fragment key={k}>
              <KindGlyph kind={k} color={k === 'doc' ? '#e0b341' : 'var(--text-dim)'} /> <span>{k.replace('_', ' ')}</span>
            </Fragment>
          ))}
          {palette === 'project' && (
            <>
              <span className="graph-rail-shape graph-rail-shape--ring" /> <span>white ring: this workspace</span>
              <span className="graph-rail-shape graph-rail-shape--gold" /> <span>gold ring: shared hash</span>
            </>
          )}
        </div>
      </details>
    </aside>
  );
}

export function suggestedQuestionsFromGraph(godNames: string[], communityLabels: string[]): string[] {
  const qs: string[] = [];
  if (godNames[0]) qs.push(`How does \`${godNames[0]}\` connect to the rest of the system?`);
  if (godNames[1]) qs.push(`What would break if I changed \`${godNames[1]}\`?`);
  if (communityLabels[0] && communityLabels[1]) {
    qs.push(`How do the \`${communityLabels[0]}\` and \`${communityLabels[1]}\` parts interact?`);
  }
  if (communityLabels[0]) qs.push(`What is the responsibility of \`${communityLabels[0]}\`?`);
  return qs;
}
