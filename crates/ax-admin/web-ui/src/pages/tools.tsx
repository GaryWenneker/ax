import { useMemo, useState } from 'react';
import { PageCard, PageEmpty } from '../ui/Layout';
import Icon from '../ui/Icon';
import type { Tool } from '../api';
import Badge from '../components/Badge';
import { Frame, SchemaForm } from '../components/cards';
import OptionList from '../components/OptionList';
import { CHANGING_TOOLS } from './management';

export function ToolsPage({ tools }: { tools: readonly Tool[] }) {
  const sorted = useMemo(() => [...tools].sort((a, b) => a.name.localeCompare(b.name)), [tools]);
  const [selected, setSelected] = useState<string | null>(null);
  const [text, setText] = useState('');
  const shown = useMemo(() => {
    const words = text.trim().toLowerCase().split(/\s+/).filter(Boolean);
    return words.length === 0 ? sorted : sorted.filter((t) => words.every((w) => `${t.name} ${t.description ?? ''}`.toLowerCase().includes(w)));
  }, [sorted, text]);
  const tool = sorted.find((t) => t.name === selected) ?? shown[0] ?? sorted[0];
  const confirm = tool ? CHANGING_TOOLS[tool.name] : undefined;
  return (
    <Frame title="Tools" about="Every tool the environment offers to this connection, including tools this application has no page for.">
      <PageCard title={`${sorted.length} tools`} description="Choose a tool to see its input and run it.">
        {!tool ? (
          <PageEmpty title="The environment offers no tools to this connection" />
        ) : (
          <div className="admin-split">
            <div className="admin-split-side">
            <div className="filter-stack">
              <div className="search-field">
                <Icon name="search" />
                <input type="search" className="search-input" placeholder="Filter tools by name or description" aria-label="Filter tools" value={text} onChange={(e) => setText(e.target.value)} />
              </div>
            </div>
            {shown.length === 0 && <p className="admin-split-none" role="status">No tool matches “{text.trim()}”.</p>}
            {/* fixed-list: the environment offers a bounded set of tools (about 70), all read at once. */}
            <OptionList label="Tools" items={shown} keyOf={(t) => t.name} selected={tool.name} onSelect={setSelected}>
              {(t) => (
                <>
                  <span className="admin-row-main">
                    <span className="admin-row-title">{t.name}</span>
                    <span className="admin-row-sub">{t.description}</span>
                  </span>
                  {!t.readOnly && <span className="admin-row-badges"><Badge icon="warning" label="changes data" tone="warn" /></span>}
                </>
              )}
            </OptionList>
            </div>
            <section aria-label={tool.name}>
              <header className="admin-tool-head">
                <h3>{tool.name}</h3>
                {tool.description && <p>{tool.description}</p>}
              </header>
              {/* The key gives every tool its own empty form and result. */}
              <SchemaForm key={tool.name} tool={tool} {...(confirm ? { confirm } : {})} />
            </section>
          </div>
        )}
      </PageCard>
    </Frame>
  );
}
