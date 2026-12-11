import { useCallback, useEffect, useId, useState, type FormEvent } from 'react';
import Badge from '../components/Badge';
import ConfirmDialog from '../components/ConfirmDialog';
import Markdown from '../components/Markdown';
import {
  deleteArgs, deleteAsk, draftOf, draftProblem, emptyDraft, grantAsk, LEVELS, listSummary, parseCapability, parseItem, parseList,
  parseManagers, revokeAsk, saveArgs, saveAsk,
  type Capability, type Draft, type GlobalItem, type GlobalKind, type GlobalRow, type Managers, type Question,
} from '../globalPolicyModel';
import { useToast } from '../store/hooks';
import { CheckRow, FormField, FormFooter, FormGrid, FormSection, OptionRows, TagInput } from '../ui/Form';
import Icon from '../ui/Icon';
import { Head, Problem, useAccess, type Ask } from './settingsAccess';
import { Growing } from '../ui/InfiniteScroll';

export const GLOBAL_POLICY_SECTION = 'global-policy';

/** A list field of the draft, one value per line or separated by commas, as values. */
const lines = (text: string): string[] => text.split(/[\n,]/).map((part) => part.trim()).filter(Boolean);

interface Editing {
  draft: Draft;
  /** The item as it was read; `null` for a new one. */
  item: GlobalItem | null;
}

/**
 * The rules and skills that apply to every project of the machine, and who
 * may change them: `ax_global_policy`. The server decides who changes and who
 * appoints; this panel shows what it said and is read-only for the rest.
 */
export function GlobalPolicyPanel() {
  const { call, busy, error, environment } = useAccess('ax_global_policy');
  const toast = useToast();
  const [can, setCan] = useState<Capability | null>(null);
  const [rows, setRows] = useState<GlobalRow[] | null>(null);
  const [people, setPeople] = useState<Managers | null>(null);
  const [editing, setEditing] = useState<Editing | null>(null);
  const [formProblem, setFormProblem] = useState<string | null>(null);
  const [candidate, setCandidate] = useState('');
  const [ask, setAsk] = useState<Ask | null>(null);
  const ids = { id: useId(), level: useId(), description: useId(), always: useId(), triggers: useId(), globs: useId(), body: useId(), candidate: useId(), form: useId() };

  const load = useCallback(async () => {
    const described = await call({ action: 'describe' });
    if (described === null) return;
    setCan(parseCapability(described));
    const list = parseList(await call({ action: 'list' }));
    if (list) setRows(list);
    const managers = parseManagers(await call({ action: 'managers.list' }));
    if (managers) setPeople(managers);
  }, [call]);
  useEffect(() => { void load(); }, [load]);

  const confirm = (question: Question, run: () => Promise<void>) => setAsk({ title: question.title, message: question.message, label: question.confirm, run });
  const manage = can?.manage === true;
  const why = manage ? undefined : can?.reason;

  const open = async (row: GlobalRow) => {
    const item = parseItem(await call({ action: 'get', kind: row.kind, id: row.id }));
    setFormProblem(null);
    if (item) setEditing({ draft: draftOf(item), item });
    else void load();
  };
  const create = (kind: GlobalKind) => { setFormProblem(null); setEditing({ draft: emptyDraft(kind), item: null }); };
  const change = (patch: Partial<Draft>) => { setFormProblem(null); setEditing((now) => (now ? { ...now, draft: { ...now.draft, ...patch } } : now)); };

  const submit = (event: FormEvent) => {
    event.preventDefault();
    if (!editing || !rows) return;
    const problem = draftProblem(editing.draft, rows, editing.item);
    setFormProblem(problem);
    if (problem) return;
    const { draft, item } = editing;
    confirm(saveAsk(environment, draft, item), async () => {
      const answer = await call(saveArgs(draft, item));
      if (answer === null) return;
      setEditing(null);
      toast('ok', `${item ? 'Saved' : 'Created'} the global ${draft.kind} ${item ? item.id : draft.id.trim()} on ${environment}.`);
      await load();
    });
  };
  const remove = (row: GlobalRow) => confirm(deleteAsk(environment, row), async () => {
    const answer = await call(deleteArgs(row));
    // A refusal can mean that somebody changed it: show the list as it is now.
    if (answer === null) { void call({ action: 'list' }).then((list) => { const parsed = parseList(list); if (parsed) setRows(parsed); }); return; }
    const list = parseList(answer);
    if (list) setRows(list);
    toast('ok', `Deleted the global ${row.kind} ${row.id} on ${environment}.`);
  });
  const appoint = (memberId: string, grant: boolean) => {
    const member = (grant ? people?.candidates : people?.managers)?.find((m) => m.memberId === memberId);
    if (!member) return;
    confirm(grant ? grantAsk(environment, member) : revokeAsk(environment, member), async () => {
      const managers = parseManagers(await call({ action: grant ? 'managers.grant' : 'managers.revoke', member_id: memberId }));
      if (!managers) return;
      setPeople(managers);
      setCandidate('');
      toast('ok', grant ? `${member.name} is now a global policy manager on ${environment}.` : `${member.name} is no longer a global policy manager on ${environment}.`);
    });
  };

  const draft = editing?.draft;
  const changed = editing ? JSON.stringify(editing.draft) !== JSON.stringify(editing.item ? draftOf(editing.item) : emptyDraft(editing.draft.kind)) : false;
  const noun = draft?.kind === 'skill' ? 'skill' : 'rule';
  const chosen = people?.candidates.some((m) => m.memberId === candidate) ? candidate : people?.candidates[0]?.memberId ?? '';

  return (
    <section aria-label="Global policy">
      <Head icon="globe" title="Global policy" about={`Rules and skills that apply to every project on the machine behind ${environment}, not only to this one. An owner or a manager that an owner appointed changes them; agents and everybody else read them.`} />
      <Problem message={error} />
      {can && !manage && (
        <div className="stg-banner stg-banner--warn" role="note" data-testid="global-policy-readonly">
          <Icon name="lock" />
          <span>You can read these but not change them. {can.reason}</span>
        </div>
      )}

      {rows && !editing && (
        <>
          <p className="stg-panel-about" data-testid="global-policy-summary">{listSummary(rows)}</p>
          <div className="acc-actions">
            <button type="button" className="stg-btn stg-btn--primary" disabled={busy || !manage} title={why} onClick={() => create('rule')}><Icon name="add" /> New global rule</button>
            <button type="button" className="stg-btn" disabled={busy || !manage} title={why} onClick={() => create('skill')}><Icon name="add" /> New global skill</button>
          </div>
          {rows.length > 0 && (
            <Growing items={rows} what="rules and skills">{(grown) => (<table className="stg-table" data-testid="global-policy-items">
              <thead><tr><th scope="col">Item</th><th scope="col">Level or description</th><th scope="col">State</th><th scope="col">Version</th><th scope="col"><span className="sr-only">Actions</span></th></tr></thead>
              <tbody>
                {grown.map((row) => (
                  <tr key={`${row.kind}:${row.id}`}>
                    <th scope="row"><Badge icon={row.kind === 'skill' ? 'mortar-board' : 'law'} label={row.kind} /> <code>{row.id}</code></th>
                    <td>{row.problem ? <span className="stg-row-problem"><Icon name="error" /> {row.problem}</span> : row.summary || <span className="stg-cap-detail">none</span>}</td>
                    <td>
                      {row.enabled ? <Badge icon="check" label="active" tone="ok" /> : <Badge icon="circle-slash" label="switched off" />}
                      {row.copies > 1 && <> <Badge icon="copy" label={`${row.copies} copies`} tone="info" /></>}
                    </td>
                    <td className="mono">{row.version}</td>
                    <td className="stg-row-actions">
                      <button type="button" className="stg-btn" disabled={busy || Boolean(row.problem)} onClick={() => void open(row)} aria-label={`${manage ? 'Edit' : 'View'} the global ${row.kind} ${row.id}`}><Icon name={manage ? 'edit' : 'eye'} /> {manage ? 'Edit' : 'View'}</button>
                      <button type="button" className="stg-btn" disabled={busy || !manage} title={why} onClick={() => remove(row)} aria-label={`Delete the global ${row.kind} ${row.id}`}><Icon name="trash" /> Delete</button>
                    </td>
                  </tr>
                ))}
              </tbody>
            </table>)}</Growing>
          )}
        </>
      )}

      {editing && draft && (
        <div className="gp-editor" data-testid="global-policy-editor">
          <div className="gp-editor-head">
            <button type="button" className="stg-btn" onClick={() => setEditing(null)}><Icon name="arrow-left" /> Back to the list</button>
            <div className="gp-editor-title">
              <h3>{editing.item ? (manage ? 'Edit global' : 'Global') : 'New global'} {noun} {editing.item && <code>{editing.item.id}</code>}</h3>
              <p className="gp-editor-meta">
                <Badge icon="globe" label={`every project on ${environment}`} tone="info" />
                {editing.item && <> <Badge icon="versions" label={`version ${editing.item.version}`} /></>}
                {editing.item && editing.item.copies > 1 && <> <Badge icon="copy" label={`${editing.item.copies} copies`} tone="info" /></>}
                {!manage && <> <Badge icon="lock" label="read-only" /></>}
              </p>
            </div>
          </div>
          <form id={ids.form} className="gp-form" onSubmit={submit} noValidate>
            <FormSection title="Settings" description={noun === 'rule' ? 'When agents get this rule, and how much weight it has.' : 'When agents are offered this skill.'}>
              <FormGrid cols={2}>
                <FormField id={ids.id} label={noun === 'rule' ? 'Id' : 'Name'} help={editing.item ? 'The name cannot change after it is created.' : 'Lower case with dashes. It cannot change later.'}>
                  <input id={ids.id} className="stg-input stg-input--mono" type="text" autoComplete="off" spellCheck={false} readOnly={editing.item !== null || !manage} placeholder={noun === 'rule' ? 'no-secrets-in-code' : 'release-checklist'} value={draft.id} onChange={(e) => change({ id: e.target.value })} aria-describedby={`${ids.id}-help`} />
                </FormField>
                {noun === 'rule' ? (
                  <FormField id={ids.level} label="Level" help="Critical rules can stop a write; warnings and info only inform.">
                    <select id={ids.level} className="stg-input stg-select" disabled={!manage} value={draft.level} onChange={(e) => change({ level: e.target.value })} aria-describedby={`${ids.level}-help`}>
                      {LEVELS.map((level) => <option key={level} value={level}>{level}</option>)}
                    </select>
                  </FormField>
                ) : (
                  <FormField id={ids.description} label="Description" help="One sentence that tells an agent when to use the skill.">
                    <input id={ids.description} className="stg-input" type="text" readOnly={!manage} placeholder="When agents should use this skill" value={draft.description} onChange={(e) => change({ description: e.target.value })} aria-describedby={`${ids.description}-help`} />
                  </FormField>
                )}
                <FormField id={ids.triggers} label="Triggers" help="Words or phrases in a prompt that bring it in. Enter or a comma adds one." wide={noun !== 'rule'}>
                  <TagInput id={ids.triggers} values={lines(draft.triggers)} onChange={(values) => change({ triggers: values.join('\n') })} disabled={!manage} itemName="trigger" placeholder="release, changelog" aria-describedby={`${ids.triggers}-help`} />
                </FormField>
                {noun === 'rule' && (
                  <FormField id={ids.globs} label="File patterns" help="Files that bring the rule in when they are open or changed.">
                    <TagInput id={ids.globs} values={lines(draft.globs)} onChange={(values) => change({ globs: values.join('\n') })} disabled={!manage} mono itemName="file pattern" placeholder="**/*.rs" aria-describedby={`${ids.globs}-help`} />
                  </FormField>
                )}
                <OptionRows>
                  <CheckRow label="Always apply, whatever the prompt or file" description="Given to agents on every turn, also when no trigger or file pattern matches." checked={draft.alwaysApply} disabled={!manage} onChange={(alwaysApply) => change({ alwaysApply })} />
                </OptionRows>
              </FormGrid>
            </FormSection>
            <FormSection title="Content" description="Markdown. The preview shows it as agents and readers get it.">
              <div className="gp-body">
                <div className="drawer-pane">
                  <label htmlFor={ids.body} className="drawer-pane-label">Text <span className="admin-field-hint">Markdown</span></label>
                  <textarea id={ids.body} className="drawer-textarea" readOnly={!manage} value={draft.body} onChange={(e) => change({ body: e.target.value })} spellCheck />
                </div>
                <div className="drawer-pane drawer-preview" aria-label="Preview">
                  <span className="drawer-pane-label">Preview</span>
                  <div className="drawer-preview-body">{draft.body.trim() ? <Markdown text={draft.body} /> : <p className="hint">Nothing to preview yet.</p>}</div>
                </div>
              </div>
            </FormSection>
          </form>
          {editing.item && manage && <p className="form-help gp-note">The save names the version you opened. When somebody else changed the {noun} in the meantime, it is refused and nothing is overwritten.{editing.item.copies > 1 ? ` ${editing.item.copies} projects hold a global copy of this name; the save changes the one agents receive.` : ''}</p>}
          {manage && (
            <div className="gp-savebar">
              <FormFooter changed={changed} problem={formProblem} problemRole="alert" busy={busy} onCancel={() => setEditing(null)} form={ids.form} saveLabel={editing.item ? 'Save' : 'Create'} />
            </div>
          )}
        </div>
      )}

      {people && !editing && (
        <>
          <h3 className="stg-sub">Who can change global policy</h3>
          <p className="stg-panel-about">
            {people.owners.length === 0 ? 'No active owner is listed.' : <>Every owner can: {people.owners.map((owner) => owner.name).join(', ')}.</>}
            {' '}An owner appoints managers below. A member's token also needs the scope <code>admin:global-policy</code>, which only owners and appointed managers can carry.
          </p>
          {people.managers.length === 0 ? <p className="stg-panel-about" data-testid="global-policy-no-managers">No manager is appointed.</p> : (
            <Growing items={people.managers} what="managers">{(grown) => (<table className="stg-table" data-testid="global-policy-managers">
              <thead><tr><th scope="col">Manager</th><th scope="col">Role</th><th scope="col">Appointed</th><th scope="col"><span className="sr-only">Actions</span></th></tr></thead>
              <tbody>
                {grown.map((m) => (
                  <tr key={m.memberId}>
                    <th scope="row">{m.name}{!m.active && <> <Badge icon="warning" label="disabled or read-only: cannot change" tone="warn" /></>}</th>
                    <td>{m.role}</td>
                    <td>{m.grantedAt || <span className="stg-cap-detail">not recorded</span>}{m.grantedBy && <span className="stg-cap-detail"> by {m.grantedBy}</span>}</td>
                    <td className="stg-row-actions">
                      <button type="button" className="stg-btn" disabled={busy || !can?.appoint} title={can?.appoint ? undefined : 'Only an owner can revoke a manager'} onClick={() => appoint(m.memberId, false)} aria-label={`Revoke ${m.name} as global policy manager`}><Icon name="close" /> Revoke</button>
                    </td>
                  </tr>
                ))}
              </tbody>
            </table>)}</Growing>
          )}
          {can?.appoint ? (
            people.candidates.length === 0 ? <p className="stg-panel-about">Every active member who is not read-only is an owner or a manager already. Add members under Users & roles.</p> : (
              <form className="stg-vault-form" onSubmit={(e) => { e.preventDefault(); appoint(chosen, true); }}>
                <label htmlFor={ids.candidate}>Appoint a member</label>
                <select id={ids.candidate} className="stg-input stg-select" value={chosen} onChange={(e) => setCandidate(e.target.value)}>
                  {people.candidates.map((m) => <option key={m.memberId} value={m.memberId}>{m.name} ({m.role})</option>)}
                </select>
                <div className="acc-actions"><button type="submit" className="stg-btn stg-btn--primary" disabled={busy || !chosen}><Icon name="add" /> Appoint as manager</button></div>
              </form>
            )
          ) : <p className="stg-panel-about" data-testid="global-policy-owner-only">Only an owner can appoint or revoke a manager.</p>}
        </>
      )}
      {ask && <ConfirmDialog title={ask.title} message={ask.message} confirmLabel={ask.label} onCancel={() => setAsk(null)} onConfirm={() => { const run = ask.run; setAsk(null); void run(); }} />}
    </section>
  );
}
