import { useCallback, useEffect, useId, useState, type FormEvent } from 'react';
import Badge from '../components/Badge';
import ConfirmDialog from '../components/ConfirmDialog';
import { useToast } from '../store/hooks';
import Icon from '../ui/Icon';
import {
  addAsk, indexOffAsk, nameProblem, parseFolders, parseReport, pathProblem, removeAsk, reportSummary,
  type Question, type VaultFolder,
} from '../vaultModel';
import { Head, Problem, useAccess, type Ask } from './settingsAccess';
import { VirtualItems } from '../ui/VirtualList';

export const VAULT_SECTION = 'vault-folders';

/** The vault folders of this project: `ax_vault_folders`. */
export function VaultPanel() {
  const { call, busy, error, environment } = useAccess('ax_vault_folders');
  const toast = useToast();
  const [folders, setFolders] = useState<VaultFolder[] | null>(null);
  const [result, setResult] = useState<string | null>(null);
  const [ask, setAsk] = useState<Ask | null>(null);
  const [name, setName] = useState('');
  const [path, setPath] = useState('');
  const [index, setIndex] = useState(false);
  const [formProblem, setFormProblem] = useState<string | null>(null);
  const nameId = useId();
  const pathId = useId();
  const indexId = useId();

  const apply = useCallback(async (args: Record<string, unknown>, done?: string) => {
    const answer = await call(args);
    if (answer === null) return false;
    const parsed = parseFolders(answer);
    if (parsed) setFolders(parsed);
    const report = parseReport(answer);
    setResult(report ? reportSummary(report) : null);
    if (done) toast('ok', done);
    return true;
  }, [call, toast]);
  useEffect(() => { void apply({}); }, [apply]);

  const confirm = (question: Question, run: () => Promise<void>) => setAsk({ title: question.title, message: question.message, label: question.confirm, run });

  const submit = (event: FormEvent) => {
    event.preventDefault();
    if (!folders) return;
    const problem = nameProblem(name, folders) ?? pathProblem(path);
    setFormProblem(problem);
    if (problem) return;
    const add = async () => {
      const added = await apply({ action: 'add', name: name.trim(), path: path.trim(), index }, `Added ${name.trim()} on ${environment}.`);
      if (added) {
        setName('');
        setPath('');
        setIndex(false);
      }
    };
    if (index) confirm(addAsk(environment, name.trim(), path.trim()), add);
    else void add();
  };

  return (
    <section aria-label="Vault folders">
      <Head icon="folder-library" title="Vault folders" about={`Folders of the machine that runs ${environment}. With importing on, the text files in a folder become memories that agents find with an archive recall.`} />
      <Problem message={error} />
      {folders && (
        <>
          {folders.length === 0 ? <p className="stg-panel-about" data-testid="vault-empty">No folder is listed yet.</p> : (
            <VirtualItems items={folders} what="folders">{(shown) => (<table className="stg-table" data-testid="vault-folders">
              <thead><tr><th scope="col">Folder</th><th scope="col">Path on the server</th><th scope="col">Import</th><th scope="col"><span className="sr-only">Actions</span></th></tr></thead>
              <tbody>
                {shown.map((folder) => (
                  <tr key={folder.name}>
                    <th scope="row">{folder.name}</th>
                    <td><code className="stg-path">{folder.path}</code>{!folder.exists && <> <Badge icon="warning" label="not found" tone="warn" /></>}</td>
                    <td>
                      <button
                        type="button"
                        role="switch"
                        aria-checked={folder.index}
                        aria-label={`Import ${folder.name}`}
                        className="stg-switch"
                        disabled={busy}
                        onClick={() => {
                          if (folder.index) confirm(indexOffAsk(environment, folder), async () => { await apply({ action: 'set_index', name: folder.name, index: false }, `Stopped importing ${folder.name}.`); });
                          else confirm(addAsk(environment, folder.name, folder.path), async () => { await apply({ action: 'set_index', name: folder.name, index: true }, `Imported ${folder.name}.`); });
                        }}
                      >
                        <span className="stg-switch-track" aria-hidden="true"><span className="stg-switch-thumb" /></span>
                        <span className="stg-switch-text">{folder.index ? 'On' : 'Off'}</span>
                      </button>
                    </td>
                    <td className="stg-row-actions">
                      <button type="button" className="stg-btn" disabled={busy || !folder.index} title={folder.index ? undefined : 'Switch importing on first'} onClick={() => void apply({ action: 'sync', name: folder.name }, `Synced ${folder.name}.`)}><Icon name="sync" /> Sync</button>
                      <button type="button" className="stg-btn" disabled={busy} onClick={() => confirm(removeAsk(environment, folder), async () => { await apply({ action: 'remove', name: folder.name }, `Removed ${folder.name}.`); })}><Icon name="trash" /> Remove</button>
                    </td>
                  </tr>
                ))}
              </tbody>
            </table>)}</VirtualItems>
          )}
          {result && <div className="stg-result" role="status" data-testid="vault-result"><strong>{result}</strong></div>}

          <h3 className="stg-sub">Add a folder</h3>
          <form className="stg-vault-form" onSubmit={submit} noValidate>
            <label htmlFor={nameId}>Name</label>
            <input id={nameId} className="stg-input" type="text" autoComplete="off" spellCheck={false} placeholder="Team notes" value={name} onChange={(e) => { setName(e.target.value); setFormProblem(null); }} />
            <label htmlFor={pathId}>Path on the server machine</label>
            <input id={pathId} className="stg-input stg-input--mono" type="text" autoComplete="off" spellCheck={false} placeholder="/srv/notes" value={path} onChange={(e) => { setPath(e.target.value); setFormProblem(null); }} />
            <label className="stg-check" htmlFor={indexId}>
              <input id={indexId} type="checkbox" checked={index} onChange={(e) => setIndex(e.target.checked)} />
              <span>Import its text files as memories</span>
            </label>
            {formProblem && <p className="stg-row-problem" role="alert"><Icon name="error" /> {formProblem}</p>}
            <div className="acc-actions"><button type="submit" className="stg-btn stg-btn--primary" disabled={busy}><Icon name="add" /> Add folder</button></div>
          </form>
          <p className="stg-panel-about">This is the list the Command Center on that machine shows as well. The vault drive itself is mounted there, not here.</p>
        </>
      )}
      {ask && <ConfirmDialog title={ask.title} message={ask.message} confirmLabel={ask.label} onCancel={() => setAsk(null)} onConfirm={() => { const run = ask.run; setAsk(null); void run(); }} />}
    </section>
  );
}
