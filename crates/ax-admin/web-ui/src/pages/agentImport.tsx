// Agent files Ax found on the server's computer and policy does not hold yet:
// the Claude Code folders of the project and the user, and other clients'
// agent folders. A person imports one, or all that can be imported at once.
import { useState } from 'react';
import Badge from '../components/Badge';
import { freeAgentName, groupFound, importEffect, type FoundAgent } from '../policyModel';
import Dialog from '../ui/Dialog';
import Icon from '../ui/Icon';
import { PageEmpty } from '../ui/Layout';
import { VirtualItems } from '../ui/VirtualList';

export interface ImportChoice { name?: string; replace?: boolean }

export function ImportAgentsDialog({ found, taken, refreshing, onRefresh, onImport, onClose }: {
  found: readonly FoundAgent[];
  /** The names policy holds. */
  taken: readonly string[];
  refreshing: boolean;
  onRefresh: () => void;
  /** Imports one file; false when the server refused (the page says why). */
  onImport: (file: FoundAgent, choice: ImportChoice) => Promise<boolean>;
  onClose: () => void;
}) {
  // The path being imported, or `all` while every importable file is.
  const [busy, setBusy] = useState<string | null>(null);
  const ready = found.filter((file) => file.state === 'new');
  const groups = groupFound(found);

  const one = async (file: FoundAgent, choice: ImportChoice = {}) => {
    setBusy(file.path);
    try { await onImport(file, choice); } finally { setBusy(null); }
  };
  const all = async () => {
    setBusy('all');
    try {
      // One after the other: each import takes the project's policy lock.
      for (const file of ready) await onImport(file, {});
    } finally { setBusy(null); }
  };

  return (
    <Dialog
      variant="drawer"
      title="Import agents"
      subtitle="Agent files on this computer that Ax does not manage yet."
      onClose={busy ? () => {} : onClose}
      footer={(
        <>
          <button type="button" className="btn btn-subtle" disabled={busy !== null || refreshing} onClick={onRefresh}>
            {refreshing ? <span className="spinner" /> : <Icon name="refresh" />} Look again
          </button>
          <button type="button" className="btn" disabled={busy !== null || ready.length === 0} onClick={() => void all()}>
            {busy === 'all' ? <span className="spinner" /> : <Icon name="cloud-download" />} Import all ({ready.length})
          </button>
        </>
      )}
    >
      <div className="drawer-editor agent-import">
        <p className="hint">
          Ax looks in <span className="mono">.claude/agents</span> of this project (subfolders too), in <span className="mono">~/.claude/agents</span>,
          and in the agent folders of Cursor, GitHub Copilot, Codex, Gemini CLI, OpenCode, Kiro and Qwen Code in this project. Symbolic links are not followed.
        </p>
        {found.length === 0 ? (
          <PageEmpty title="Nothing to import">
            <span>Every agent file Ax found is in policy already.</span>
          </PageEmpty>
        ) : groups.map((group) => (
          <section key={group.source} aria-label={group.label}>
            <h3 className="agent-import-source">{group.label}</h3>
            <VirtualItems items={group.files} what="files">{(shown) => (<ul className="policy-list" aria-label={`Agent files: ${group.label}`}>
              {shown.map((file) => {
                const other = freeAgentName(file.name, taken);
                return (
                  <li key={file.path} className="policy-row agent-import-row">
                    <span className="policy-row-main">
                      <span className="policy-row-title mono">{file.name}</span>
                      <span className="policy-row-sub mono">{file.path}</span>
                      {file.description && <span className="policy-row-sub">{file.description}</span>}
                      {file.declaredName && <span className="policy-row-sub">The file names it “{file.declaredName}”; an agent name is a-z, 0-9 and -.</span>}
                      <span className="policy-row-sub">
                        {file.state === 'new' ? importEffect(file)
                          : file.state === 'conflict' ? `Policy has another agent named ${file.name}. Replace it with this file, or import the file as ${other}.`
                            : `Cannot be imported: ${file.reason || 'the file could not be read'}.`}
                      </span>
                    </span>
                    <span className="agent-import-actions">
                      {file.state === 'new' && (
                        <button type="button" className="btn btn-secondary btn-sm" disabled={busy !== null} aria-label={`Import ${file.name}`} onClick={() => void one(file)}>
                          {busy === file.path ? <span className="spinner" /> : <Icon name="cloud-download" />} Import
                        </button>
                      )}
                      {file.state === 'conflict' && (
                        <>
                          <Badge icon="warning" label="name taken" tone="warn" />
                          <button type="button" className="btn btn-secondary btn-sm" disabled={busy !== null} aria-label={`Import ${file.path} as ${other}`} onClick={() => void one(file, { name: other })}>
                            Import as {other}
                          </button>
                          <button type="button" className="btn btn-subtle btn-sm" disabled={busy !== null} aria-label={`Replace ${file.name} with ${file.path}`} onClick={() => void one(file, { replace: true })}>
                            Replace
                          </button>
                        </>
                      )}
                      {file.state === 'unreadable' && <Badge icon="warning" label="not readable" tone="warn" />}
                    </span>
                  </li>
                );
              })}
            </ul>)}</VirtualItems>
          </section>
        ))}
      </div>
    </Dialog>
  );
}
