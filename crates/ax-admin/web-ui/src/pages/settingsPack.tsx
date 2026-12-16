import { useCallback, useEffect, useId, useRef, useState, type ChangeEvent, type FormEvent } from 'react';
import { callTool } from '../api';
import { useActiveConnection } from '../activeConnection';
import ConfirmDialog from '../components/ConfirmDialog';
import {
  createProblem, decisionsFor, defaultChoice, fromBase64, importAsk, importSummary, keyOf, namesFrom, parseCreated, parsePackStatus, parsePreview, parseRestore,
  restoreAsk, restoreSummary, statusFacts, toBase64, uploadProblem,
  type Choice, type PackStatus, type Preview,
} from '../packModel';
import { rulesFrom, skillsFrom } from '../policyModel';
import { useToast } from '../store/hooks';
import Icon from '../ui/Icon';
import { Head, Problem, useAccess, type Ask } from './settingsAccess';
import { VirtualItems } from '../ui/VirtualList';

export const PACK_SECTION = 'policy-pack';

/** The policy pack of this project and zip packages of rules and skills: `ax_policy_pack`. */
export function PackPanel() {
  const { call, busy, error, environment } = useAccess('ax_policy_pack');
  const { id: connectionId } = useActiveConnection();
  const toast = useToast();
  const [status, setStatus] = useState<PackStatus | null>(null);
  const [result, setResult] = useState<string | null>(null);
  const [ask, setAsk] = useState<Ask | null>(null);
  const [force, setForce] = useState(false);
  const [name, setName] = useState('');
  const [description, setDescription] = useState('');
  const [rules, setRules] = useState('');
  const [skills, setSkills] = useState('');
  const [formProblem, setFormProblem] = useState<string | null>(null);
  const [upload, setUpload] = useState<{ file: string; base64: string; preview: Preview } | null>(null);
  const [uploadIssue, setUploadIssue] = useState<string | null>(null);
  const [choices, setChoices] = useState<Record<string, Choice>>({});
  const picker = useRef<HTMLInputElement>(null);
  const ids = { force: useId(), name: useId(), description: useId(), rules: useId(), skills: useId(), file: useId() };

  const refresh = useCallback(async () => {
    const parsed = parsePackStatus(await call({}));
    if (parsed) setStatus(parsed);
  }, [call]);
  useEffect(() => { void refresh(); }, [refresh]);

  const exportPack = async () => {
    const answer = await call({ action: 'export' });
    if (answer === null) return;
    setResult('The shared rules and skills were written to the pack folder.');
    toast('ok', `Exported the policy pack of ${environment}.`);
    await refresh();
  };
  const importPack = () => {
    const question = importAsk(environment, force);
    setAsk({
      title: question.title,
      message: question.message,
      label: question.confirm,
      run: async () => {
        const summary = importSummary(await call(force ? { action: 'import', force: true } : { action: 'import' }));
        if (summary) {
          setResult(summary);
          toast('ok', `Imported the policy pack into ${environment}.`);
          await refresh();
        }
      },
    });
  };

  // Every rule and skill of the project, for a package of all of them.
  const fillAll = async () => {
    try {
      const [ruleList, skillList] = await Promise.all([callTool(connectionId, 'ax_rules', {}), callTool(connectionId, 'ax_skill', {})]);
      setRules(rulesFrom(ruleList.structuredContent).map((item) => item.id).join('\n'));
      setSkills(skillsFrom(skillList.structuredContent).map((item) => item.id).join('\n'));
      setFormProblem(null);
    } catch {
      setFormProblem('The rules and skills of this environment could not be listed.');
    }
  };
  const create = async (event: FormEvent) => {
    event.preventDefault();
    const ruleIds = namesFrom(rules);
    const skillNames = namesFrom(skills);
    const problem = createProblem(name, ruleIds, skillNames);
    setFormProblem(problem);
    if (problem) return;
    const created = parseCreated(await call({ action: 'package_create', name: name.trim(), description: description.trim(), rule_ids: ruleIds, skill_names: skillNames }));
    if (!created) return;
    // The package comes back in the answer; hand it to the browser as a file.
    const url = URL.createObjectURL(new Blob([fromBase64(created.base64).buffer as ArrayBuffer], { type: 'application/zip' }));
    const link = document.createElement('a');
    link.href = url;
    link.download = created.filename;
    link.click();
    URL.revokeObjectURL(url);
    setResult(`Package ${created.filename} was downloaded.`);
  };

  const choose = async (event: ChangeEvent<HTMLInputElement>) => {
    const file = event.target.files?.[0];
    setUpload(null);
    setUploadIssue(null);
    if (!file) return;
    const issue = uploadProblem(file.size);
    if (issue) {
      setUploadIssue(issue);
      return;
    }
    const base64 = toBase64(new Uint8Array(await file.arrayBuffer()));
    const preview = parsePreview(await call({ action: 'package_preview', zip_base64: base64 }));
    if (!preview) return;
    setUpload({ file: file.name, base64, preview });
    setChoices(Object.fromEntries(preview.items.map((item) => [keyOf(item), defaultChoice(item)])));
  };
  const restore = () => {
    if (!upload) return;
    const question = restoreAsk(environment, upload.preview.items, choices);
    if (!question) {
      setUploadIssue('Choose at least one item to restore.');
      return;
    }
    setAsk({
      title: question.title,
      message: question.message,
      label: question.confirm,
      run: async () => {
        const restored = parseRestore(await call({ action: 'package_restore', zip_base64: upload.base64, decisions: decisionsFor(upload.preview.items, choices) }));
        if (!restored) return;
        setResult(restoreSummary(restored));
        setUpload(null);
        if (picker.current) picker.current.value = '';
        toast('ok', `Restored a package into ${environment}.`);
      },
    });
  };

  return (
    <section aria-label="Policy pack">
      <Head icon="package" title="Policy pack" about={`Share the rules and skills of ${environment}: through the pack folder that travels with the repository, or as a zip package.`} />
      <Problem message={error} />
      {status && (
        <>
          <dl className="stg-server" data-testid="pack-status">
            {statusFacts(status).map(([label, value]) => <div key={label}><dt>{label}</dt><dd>{value}</dd></div>)}
          </dl>
          <div className="acc-actions">
            <button type="button" className="stg-btn" disabled={busy} onClick={() => void exportPack()}><Icon name="export" /> Export to the pack</button>
            <button type="button" className="stg-btn" disabled={busy || !status.hasManifest} onClick={importPack}><Icon name="cloud-download" /> Import from the pack</button>
            <label className="stg-check" htmlFor={ids.force}>
              <input id={ids.force} type="checkbox" checked={force} onChange={(e) => setForce(e.target.checked)} />
              <span>Overwrite items that differ, without review</span>
            </label>
          </div>
        </>
      )}
      {result && <div className="stg-result" role="status" data-testid="pack-result"><strong>{result}</strong></div>}

      <h3 className="stg-sub">Create a package</h3>
      <p className="stg-panel-about">A zip file with the rules and skills you name. It is built on the server and downloaded here.</p>
      <form className="stg-vault-form" onSubmit={(e) => void create(e)} noValidate>
        <label htmlFor={ids.name}>Name</label>
        <input id={ids.name} className="stg-input" type="text" autoComplete="off" value={name} onChange={(e) => { setName(e.target.value); setFormProblem(null); }} />
        <label htmlFor={ids.description}>Description</label>
        <input id={ids.description} className="stg-input" type="text" autoComplete="off" value={description} onChange={(e) => setDescription(e.target.value)} />
        <label htmlFor={ids.rules}>Rules, one per line</label>
        <textarea id={ids.rules} className="stg-input stg-input--mono stg-names" rows={4} spellCheck={false} value={rules} onChange={(e) => { setRules(e.target.value); setFormProblem(null); }} />
        <label htmlFor={ids.skills}>Skills, one per line</label>
        <textarea id={ids.skills} className="stg-input stg-input--mono stg-names" rows={3} spellCheck={false} value={skills} onChange={(e) => { setSkills(e.target.value); setFormProblem(null); }} />
        {formProblem && <p className="stg-row-problem" role="alert"><Icon name="error" /> {formProblem}</p>}
        <div className="acc-actions">
          <button type="submit" className="stg-btn stg-btn--primary" disabled={busy}><Icon name="desktop-download" /> Create and download</button>
          <button type="button" className="stg-btn" disabled={busy} onClick={() => void fillAll()}>Fill in every rule and skill</button>
        </div>
      </form>

      <h3 className="stg-sub">Restore a package</h3>
      <p className="stg-panel-about">Choose a package file. You see what it would change before anything is written.</p>
      <label className="sr-only" htmlFor={ids.file}>Package file</label>
      <input id={ids.file} ref={picker} className="stg-file" type="file" accept=".zip,application/zip" onChange={(e) => void choose(e)} />
      {uploadIssue && <p className="stg-row-problem" role="alert"><Icon name="error" /> {uploadIssue}</p>}
      {upload && (
        <div data-testid="pack-preview">
          <p className="stg-panel-about"><strong>{upload.preview.name || upload.file}</strong>: {upload.preview.items.length} items.</p>
          <VirtualItems items={upload.preview.items} what="items">{(shown) => (<table className="stg-table">
            <thead><tr><th scope="col">Item</th><th scope="col">Compared with the project</th><th scope="col">Do</th></tr></thead>
            <tbody>
              {shown.map((item) => (
                <tr key={keyOf(item)}>
                  <th scope="row"><span className="stg-cap-detail">{item.kind}</span> <code>{item.id}</code></th>
                  <td>{item.compare}{item.summary && <span className="stg-cap-detail"> · {item.summary}</span>}</td>
                  <td>
                    <select className="stg-input stg-select" aria-label={`What to do with the ${item.kind} ${item.id}`} value={choices[keyOf(item)] ?? 'skip'} onChange={(e) => setChoices((old) => ({ ...old, [keyOf(item)]: e.target.value === 'overwrite' ? 'overwrite' : 'skip' }))}>
                      <option value="skip">Leave as it is</option>
                      <option value="overwrite">{item.status === 'new' ? 'Add' : 'Overwrite'}</option>
                    </select>
                  </td>
                </tr>
              ))}
            </tbody>
          </table>)}</VirtualItems>
          <div className="acc-actions"><button type="button" className="stg-btn stg-btn--primary" disabled={busy} onClick={restore}><Icon name="history" /> Restore the chosen items</button></div>
        </div>
      )}
      {ask && <ConfirmDialog title={ask.title} message={ask.message} confirmLabel={ask.label} onCancel={() => setAsk(null)} onConfirm={() => { const run = ask.run; setAsk(null); void run(); }} />}
    </section>
  );
}
