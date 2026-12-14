// New agents from templates, and a copy of an agent (agent-orchestration-overhaul
// SPEC-08 U7, scenario 6): search, a read-only preview of the definition, install
// under a chosen id, install and open the editor, and duplicate. Both are
// orchestration actions: they are offered only while the module is on.
import { useMemo, useRef, useState } from 'react';
import { callTool } from '../api';
import { useActiveConnection } from '../activeConnection';
import { toSource } from '../agentDraft';
import { freeId, idProblem, installNote, searchTemplates, templatesFrom } from '../agentTemplatesModel';
import { keptRead, readSaysOff } from '../orchestrationModel';
import { useQuery } from '../store/hooks';
import { useOnce } from '../useOnce';
import { failureOf } from '../viewState';
import { ErrorState } from '../components/QueryView';
import Dialog from '../ui/Dialog';
import { Skeleton } from '../ui/Layout';
import Code from '../components/Code';
import { VirtualItems } from '../ui/VirtualList';

/** Calls one `ax_orchestration` change; a refusal is thrown with the server's words. */
function useOrchestration() {
  const connection = useActiveConnection();
  return async (args: Record<string, unknown>): Promise<unknown> => {
    const result = await callTool(connection.id, 'ax_orchestration', args);
    if (result.isError) throw new Error(result.text || 'The environment refused the change');
    return result.structuredContent;
  };
}

/** The server's refusal, with a taken id said as such. */
function refusalText(error: unknown): string {
  const message = error instanceof Error ? error.message : String(error);
  return /\bexists\b|already/i.test(message) ? `That name is taken: ${message}` : message;
}

export function TemplatesDialog({ taken, defaultRuntime, onClose, onInstalled }: {
  taken: readonly string[];
  defaultRuntime: string | null;
  onClose: () => void;
  /** The new agent's id; `customize` opens it in the editor. */
  onInstalled: (id: string, customize: boolean) => void;
}) {
  // Read again every 10 s: the answer carries the module state, so a switch elsewhere is seen.
  const query = useQuery('ax_orchestration', { action: 'templates' }, { refreshMs: 10_000 });
  const good = useRef<unknown>(null);
  good.current = keptRead(good.current, query.result);
  const list = templatesFrom(good.current);
  const failed = failureOf(query);
  const off = readSaysOff(good.current);
  const [search, setSearch] = useState('');
  const [chosen, setChosen] = useState<string | null>(null);
  const [newId, setNewId] = useState('');
  const [refusal, setRefusal] = useState<string | null>(null);
  const installing = useOnce();
  const call = useOrchestration();
  const shown = useMemo(() => (list ? searchTemplates(list, search) : []), [list, search]);
  const template = list?.find((item) => item.id === chosen) ?? null;
  const problem = template ? idProblem(newId, taken) : null;

  const choose = (id: string) => {
    setChosen(id);
    setNewId(freeId(id, taken));
    setRefusal(null);
  };
  const install = (customize: boolean) => void installing.run(async () => {
    if (!template || problem) return;
    try {
      await call({ action: 'templateInstall', id: template.id, newId });
      onInstalled(newId, customize);
    } catch (e) {
      setRefusal(refusalText(e));
    }
  });

  // While Install is in flight the dialog stays open, as the run dialog does: its late answer would
  // otherwise close or replace an editor opened after it, with that editor's draft (review 08-4).
  const close = installing.busy ? () => {} : onClose;

  return (
    <Dialog variant="drawer" title="New agent from a template" subtitle={installNote(defaultRuntime)} onClose={close}>
      <div className="drawer-editor agent-templates">
        {list === null ? (
          failed ? <ErrorState title="The templates could not be read" message={failed} onRetry={query.refetch} /> : <Skeleton lines={8} />
        ) : (
          <>
            {failed && <p className="orch-error" role="alert">The templates could not be read again: {failed}. The list is the last one read.</p>}
            {off && <p className="orch-degraded" role="note">Agent orchestration is off: a template can be installed once it is on again.</p>}
            <div className="agent-templates-layout">
              <div className="agent-templates-list">
                <label className="sr-only" htmlFor="template-search">Search templates</label>
                {/* Escape with text clears the search, as a picker search does; it does not close the dialog (review 08-5). */}
                <input id="template-search" className="settings-input" type="search" data-escape-clears placeholder="Search name, description and tags" value={search} onChange={(e) => setSearch(e.target.value)}
                  onKeyDown={(e) => { if (e.key === 'Escape' && search !== '') { e.preventDefault(); setSearch(''); } }} />
                <VirtualItems items={shown} what="templates">{(shown) => (<ul aria-label="Templates">
                  {shown.length === 0 && <li className="hint">Nothing matches.</li>}
                  {shown.map((item) => (
                    <li key={item.id}>
                      <button type="button" className="agent-template" aria-pressed={item.id === chosen} onClick={() => choose(item.id)}>
                        <strong>{item.name}</strong>
                        <span className="hint">{item.description}</span>
                        {item.tags.length > 0 && <span className="hint mono">{item.tags.join(', ')}</span>}
                      </button>
                    </li>
                  ))}
                </ul>)}</VirtualItems>
              </div>
              <section className="agent-template-preview" aria-label="Template preview">
                {!template ? <p className="hint">Choose a template to read its definition.</p> : (
                  <>
                    <h3>{template.name}</h3>
                    <Code className="orch-log" tabIndex={0} aria-label={`Definition of ${template.name}`} text={toSource(template.definition, 'yaml')} language="yaml" />
                    <div className="admin-field">
                      <label htmlFor="template-new-id">New agent's name <span className="admin-field-hint">(a-z, 0-9 and -)</span></label>
                      <input id="template-new-id" className="settings-input settings-input--mono" value={newId} aria-invalid={problem !== null} onChange={(e) => { setNewId(e.target.value.trim()); setRefusal(null); }} />
                      {problem && <span className="admin-field-hint agent-field-error" role="alert">{problem}</span>}
                    </div>
                    {refusal && <div className="orch-error" role="alert"><strong>The install was refused</strong><p>{refusal}</p></div>}
                    <div className="orch-facts">
                      <button type="button" className="btn" disabled={off || problem !== null || installing.busy} aria-busy={installing.busy} onClick={() => install(true)}>Install and customize</button>
                      <button type="button" className="btn btn-secondary" disabled={off || problem !== null || installing.busy} onClick={() => install(false)}>{installing.busy ? 'Installing…' : 'Install'}</button>
                    </div>
                  </>
                )}
              </section>
            </div>
          </>
        )}
      </div>
    </Dialog>
  );
}

/** A copy of an agent under a new id: new, off, its history not copied (`agentClone`). */
export function DuplicateDialog({ id, taken, onClose, onDuplicated }: { id: string; taken: readonly string[]; onClose: () => void; onDuplicated: (newId: string) => void }) {
  const [newId, setNewId] = useState(() => freeId(`${id}-copy`, taken));
  const [refusal, setRefusal] = useState<string | null>(null);
  const copying = useOnce();
  const call = useOrchestration();
  const problem = idProblem(newId, taken);
  const duplicate = () => void copying.run(async () => {
    if (problem) return;
    try {
      await call({ action: 'agentClone', id, newId });
      onDuplicated(newId);
    } catch (e) {
      setRefusal(refusalText(e));
    }
  });
  // While the copy is in flight the dialog stays open and Cancel is disabled (review 08-4).
  const close = copying.busy ? () => {} : onClose;
  return (
    <Dialog
      title={`Duplicate ${id}`}
      subtitle="The copy is a new agent, off, with the same definition. Its history starts at v1."
      onClose={close}
      footer={
        <div className="admin-actions admin-actions--end">
          <button type="button" className="btn btn-subtle" onClick={close} disabled={copying.busy}>Cancel</button>
          <button type="button" className="btn" disabled={problem !== null || copying.busy} aria-busy={copying.busy} onClick={duplicate}>{copying.busy ? 'Duplicating…' : 'Duplicate'}</button>
        </div>
      }
    >
      <div className="admin-field">
        <label htmlFor="duplicate-id">Name of the copy <span className="admin-field-hint">(a-z, 0-9 and -)</span></label>
        <input id="duplicate-id" className="settings-input settings-input--mono" value={newId} aria-invalid={problem !== null} onChange={(e) => { setNewId(e.target.value.trim()); setRefusal(null); }} />
        {problem && <span className="admin-field-hint agent-field-error" role="alert">{problem}</span>}
      </div>
      {refusal && <div className="orch-error" role="alert"><strong>The copy was refused</strong><p>{refusal}</p></div>}
    </Dialog>
  );
}
