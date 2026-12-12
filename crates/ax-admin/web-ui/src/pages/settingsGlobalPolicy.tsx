import { useCallback, useEffect, useId, useMemo, useState, type FormEvent, type ReactNode } from 'react';
import Badge from '../components/Badge';
import CodeEditor from '../components/CodeEditor';
import ConfirmDialog from '../components/ConfirmDialog';
import Markdown from '../components/Markdown';
import {
  deleteArgs, deleteAsk, draftChanged, draftOf, draftProblem, emptyDraft, emptyFilterText, filterRows, grantAsk, kindCounts, KIND_FILTERS, LEVELS,
  levelTone, listSummary, parseCapability, parseItem, parseList, parseManagers, revokeAsk, saveArgs, saveAsk, versionLabel,
  type Capability, type Draft, type GlobalItem, type GlobalKind, type GlobalRow, type KindFilter, type Managers, type Question,
} from '../globalPolicyModel';
import { ago } from '../memoryModel';
import { useToast } from '../store/hooks';
import Blade from '../ui/Blade';
import { Segmented } from '../ui/Controls';
import { CheckRow, FormField, FormFooter, FormGroup, FormGrid, OptionRows, TagInput } from '../ui/Form';
import Icon from '../ui/Icon';
import { Head, Problem, useAccess, type Ask } from './settingsAccess';
import { VirtualItems } from '../ui/VirtualList';
import '../styles/pages/global-policy.css';
import { UI_LOCALE } from '../locale.ts';

export const GLOBAL_POLICY_SECTION = 'global-policy';

/** A list field of the draft, one value per line or separated by commas, as values. */
const lines = (text: string): string[] => text.split(/[\n,]/).map((part) => part.trim()).filter(Boolean);
const levelName = (level: string): string => level.charAt(0) + level.slice(1).toLowerCase();

interface Editing {
  draft: Draft;
  /** The item as it was read; `null` for a new one. */
  item: GlobalItem | null;
  /** When the item last changed, from the list; 0 for a new one. */
  changedMs: number;
}

function KindBadge({ kind }: { kind: GlobalKind }) {
  return <Badge icon={kind === 'skill' ? 'mortar-board' : 'law'} label={kind} tone="muted" />;
}

function LevelBadge({ level }: { level: string }) {
  if (!level) return null;
  const tone = levelTone(level);
  return <Badge icon={tone === 'danger' ? 'shield' : tone === 'warn' ? 'warning' : 'info'} label={level.toUpperCase()} tone={tone} />;
}

function State({ enabled }: { enabled: boolean }) {
  return <span className={`gp-state${enabled ? ' is-on' : ''}`}><span className="gp-dot" aria-hidden="true" />{enabled ? 'Active' : 'Off'}</span>;
}

/**
 * The rules and skills that apply to every project of the machine, and who
 * may change them: `ax_global_policy`. The server decides who changes and who
 * appoints; this panel shows what it said and is read-only for the rest.
 * The list stays in view; one item opens in a blade over it.
 */
export function GlobalPolicyPanel() {
  const { call, busy, error, environment } = useAccess('ax_global_policy');
  const toast = useToast();
  const [can, setCan] = useState<Capability | null>(null);
  const [rows, setRows] = useState<GlobalRow[] | null>(null);
  const [people, setPeople] = useState<Managers | null>(null);
  const [editing, setEditing] = useState<Editing | null>(null);
  const [formProblem, setFormProblem] = useState<string | null>(null);
  const [saveFailed, setSaveFailed] = useState(false);
  const [candidate, setCandidate] = useState('');
  const [ask, setAsk] = useState<Ask | null>(null);
  const [kind, setKind] = useState<KindFilter>('all');
  const [query, setQuery] = useState('');
  const ids = { id: useId(), description: useId(), triggers: useId(), globs: useId(), body: useId(), candidate: useId(), form: useId(), search: useId() };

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
  const counts = useMemo(() => kindCounts(rows ?? []), [rows]);
  const shown = useMemo(() => filterRows(rows ?? [], kind, query), [rows, kind, query]);

  const open = async (row: GlobalRow) => {
    if (busy || row.problem) return;
    const item = parseItem(await call({ action: 'get', kind: row.kind, id: row.id }));
    setFormProblem(null);
    setSaveFailed(false);
    if (item) setEditing({ draft: draftOf(item), item, changedMs: row.changedMs });
    else void load();
  };
  const create = (kind: GlobalKind) => { setFormProblem(null); setSaveFailed(false); setEditing({ draft: emptyDraft(kind), item: null, changedMs: 0 }); };
  const change = (patch: Partial<Draft>) => { setFormProblem(null); setSaveFailed(false); setEditing((now) => (now ? { ...now, draft: { ...now.draft, ...patch } } : now)); };
  const showList = (answer: unknown) => { const parsed = parseList(answer); if (parsed) setRows(parsed); };

  const submit = (event: FormEvent) => {
    event.preventDefault();
    if (!editing || !rows) return;
    const problem = draftProblem(editing.draft, rows, editing.item);
    setFormProblem(problem);
    if (problem) return;
    const { draft, item } = editing;
    confirm(saveAsk(environment, draft, item), async () => {
      const answer = await call(saveArgs(draft, item));
      // A refusal (somebody changed it meanwhile, say) is said in the blade; the draft stays.
      if (answer === null) { setSaveFailed(true); return; }
      setEditing(null);
      toast('ok', `${item ? 'Saved' : 'Created'} the global ${draft.kind} ${item ? item.id : draft.id.trim()} on ${environment}.`);
      await load();
    });
  };
  const remove = (row: Pick<GlobalRow, 'kind' | 'id' | 'version' | 'copies'>, fromBlade: boolean) => confirm(deleteAsk(environment, row), async () => {
    const answer = await call(deleteArgs(row));
    // A refusal can mean that somebody changed it: show the list as it is now.
    if (answer === null) { if (fromBlade) setSaveFailed(true); void call({ action: 'list' }).then(showList); return; }
    showList(answer);
    if (fromBlade) setEditing(null);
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

  const chosen = people?.candidates.some((m) => m.memberId === candidate) ? candidate : people?.candidates[0]?.memberId ?? '';

  return (
    <section aria-label="Global policy">
      <Head icon="globe" title="Global policy" about={`Rules and skills that apply to every project on the machine behind ${environment}, not only to this one. An owner or a manager that an owner appointed changes them; agents and everybody else read them.`} />
      {!editing && <Problem message={error} />}
      {can && !manage && (
        <div className="stg-banner stg-banner--warn" role="note" data-testid="global-policy-readonly">
          <Icon name="lock" />
          <span>You can read these but not change them. {can.reason}</span>
        </div>
      )}

      {rows && (
        <div className="gp-list">
          <div className="gp-toolbar">
            <label className="stg-filter gp-search" htmlFor={ids.search}>
              <Icon name="search" />
              <input id={ids.search} type="search" placeholder="Filter by name, level or description" aria-label="Filter global rules and skills" value={query} onChange={(e) => setQuery(e.target.value)} data-escape-clears />
            </label>
            <div className="gp-kinds" role="group" aria-label="Show">
              {KIND_FILTERS.map((filter) => (
                <button key={filter.id} type="button" className="gp-kind" aria-pressed={kind === filter.id} onClick={() => setKind(filter.id)}>
                  {filter.label}<span className="gp-kind-count">{counts[filter.id]}</span>
                </button>
              ))}
            </div>
            <div className="gp-new">
              <button type="button" className="stg-btn stg-btn--primary" disabled={busy || !manage} title={why} onClick={() => create('rule')}><Icon name="add" /> New global rule</button>
              <button type="button" className="stg-btn" disabled={busy || !manage} title={why} onClick={() => create('skill')}><Icon name="add" /> New global skill</button>
            </div>
          </div>
          <p className="gp-summary" data-testid="global-policy-summary">{listSummary(rows)}</p>
          {shown.length === 0 ? (
            <p className="gp-empty" data-testid="global-policy-empty">{emptyFilterText(kind, query)}</p>
          ) : (
            <VirtualItems items={shown} what="rules and skills">{(shown) => (
              <table className="gp-table" data-testid="global-policy-items">
                <colgroup><col className="gp-col-item" /><col className="gp-col-level" /><col className="gp-col-state" /><col className="gp-col-version" /><col className="gp-col-updated" /><col className="gp-col-actions" /></colgroup>
                <thead><tr><th scope="col">Name</th><th scope="col">Level</th><th scope="col">State</th><th scope="col">Version</th><th scope="col">Updated</th><th scope="col"><span className="sr-only">Actions</span></th></tr></thead>
                <tbody>
                  {shown.map((row) => (
                    <tr key={`${row.kind}:${row.id}`} className={`gp-row${row.problem ? ' has-problem' : ''}`} onClick={() => void open(row)}>
                      <th scope="row" className="gp-item">
                        <div className="gp-item-line">
                          <KindBadge kind={row.kind} />
                          <code className="gp-name" title={row.id}>{row.id}</code>
                          {row.alwaysApply && <Badge icon="pinned" label="always" tone="info" />}
                          {row.copies > 1 && <Badge icon="copy" label={`${row.copies} copies`} tone="info" />}
                        </div>
                        {row.problem
                          ? <p className="gp-desc gp-desc--problem"><Icon name="error" /> {row.problem}</p>
                          : row.description && <p className="gp-desc" title={row.description}>{row.description}</p>}
                      </th>
                      <td>{row.kind === 'rule' ? <LevelBadge level={row.level} /> : <span className="gp-none">-</span>}</td>
                      <td><State enabled={row.enabled} /></td>
                      <td className="gp-version">{versionLabel(row.version)}</td>
                      <td className="gp-updated" title={row.changedMs ? new Date(row.changedMs).toLocaleString(UI_LOCALE) : undefined}>{row.changedMs ? ago(row.changedMs) : <span className="gp-none">-</span>}</td>
                      <td className="gp-actions" onClick={(e) => e.stopPropagation()}>
                        <button type="button" className="icon-btn gp-act" disabled={busy || Boolean(row.problem)} onClick={() => void open(row)} aria-label={`${manage ? 'Edit' : 'View'} the global ${row.kind} ${row.id}`} title={manage ? 'Edit' : 'View'}><Icon name={manage ? 'edit' : 'eye'} /></button>
                        <button type="button" className="icon-btn gp-act gp-act--danger" disabled={busy || !manage} onClick={() => remove(row, false)} aria-label={`Delete the global ${row.kind} ${row.id}`} title={why ?? 'Delete'}><Icon name="trash" /></button>
                      </td>
                    </tr>
                  ))}
                </tbody>
              </table>
            )}</VirtualItems>
          )}
        </div>
      )}

      {editing && (
        <PolicyBlade
          editing={editing}
          manage={manage}
          environment={environment}
          busy={busy}
          problem={formProblem ?? (saveFailed ? error : null)}
          ids={ids}
          onChange={change}
          onSubmit={submit}
          onDelete={() => editing.item && remove({ kind: editing.item.kind, id: editing.item.id, version: editing.item.version, copies: editing.item.copies }, true)}
          onClose={() => setEditing(null)}
        />
      )}

      {people && (
        <>
          <h3 className="stg-sub">Who can change global policy</h3>
          <p className="stg-panel-about">
            {people.owners.length === 0 ? 'No active owner is listed.' : <>Every owner can: {people.owners.map((owner) => owner.name).join(', ')}.</>}
            {' '}An owner appoints managers below. A member's token also needs the scope <code>admin:global-policy</code>, which only owners and appointed managers can carry.
          </p>
          {people.managers.length === 0 ? <p className="stg-panel-about" data-testid="global-policy-no-managers">No manager is appointed.</p> : (
            <VirtualItems items={people.managers} what="managers">{(shown) => (<table className="stg-table" data-testid="global-policy-managers">
              <thead><tr><th scope="col">Manager</th><th scope="col">Role</th><th scope="col">Appointed</th><th scope="col"><span className="sr-only">Actions</span></th></tr></thead>
              <tbody>
                {shown.map((m) => (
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
            </table>)}</VirtualItems>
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

interface BladeIds { id: string; description: string; triggers: string; globs: string; body: string; form: string }

/** One global rule or skill in a blade: its settings and text beside a preview, to read, create or change. */
function PolicyBlade({ editing, manage, environment, busy, problem, ids, onChange, onSubmit, onDelete, onClose }: {
  editing: Editing;
  manage: boolean;
  environment: string;
  busy: boolean;
  problem: string | null;
  ids: BladeIds;
  onChange: (patch: Partial<Draft>) => void;
  onSubmit: (event: FormEvent) => void;
  onDelete: () => void;
  onClose: () => void;
}) {
  const { draft, item } = editing;
  const noun = draft.kind;
  const changed = manage && draftChanged(draft, item);
  const title = item ? `${manage ? 'Edit' : 'View'} global ${noun} ${item.id}` : `New global ${noun}`;
  const meta: ReactNode = (
    <>
      <KindBadge kind={noun} />
      {noun === 'rule' && <LevelBadge level={draft.level} />}
      {item && <span className="gp-meta-version">{versionLabel(item.version)}</span>}
      {item && <State enabled={item.frontmatter.enabled !== false} />}
      {editing.changedMs > 0 && <span className="gp-meta-updated" title={new Date(editing.changedMs).toLocaleString(UI_LOCALE)}>Updated {ago(editing.changedMs)}</span>}
      {item && item.copies > 1 && <Badge icon="copy" label={`${item.copies} copies`} tone="info" />}
      {!manage && <Badge icon="lock" label="read-only" tone="muted" />}
    </>
  );
  const footer = (close: () => void) => (
    <div className="blade-foot">
      {item && manage && (
        <button type="button" className="btn btn-danger-subtle gp-delete" disabled={busy} onClick={onDelete}><Icon name="trash" /> Delete</button>
      )}
      {manage
        ? <FormFooter changed={changed} problem={problem} problemRole="alert" busy={busy} onCancel={close} form={ids.form} saveLabel={item ? 'Save' : 'Create'} />
        : <div className="form-footer"><div className="form-footer-state" /><div className="form-footer-actions"><button type="button" className="btn btn-secondary" onClick={close}>Close</button></div></div>}
    </div>
  );
  return (
    <Blade
      title={title}
      subtitle={`Applies to every project on the machine behind ${environment}.`}
      meta={meta}
      dirty={changed}
      busy={busy}
      what={item ? `the global ${noun} ${item.id}` : `the new global ${noun}`}
      onClose={onClose}
      footer={footer}
      width="lg"
      testId="global-policy-editor"
    >
      <form id={ids.form} className="gp-form" onSubmit={onSubmit} noValidate>
        <div className="gp-settings">
          <FormGrid cols={2}>
            <FormField id={ids.id} label={noun === 'rule' ? 'Id' : 'Name'} help={item ? 'It cannot change after it is created.' : 'Lower case with dashes. It cannot change later.'}>
              <input id={ids.id} className="stg-input stg-input--mono" type="text" autoComplete="off" spellCheck={false} readOnly={item !== null || !manage} autoFocus={!item} placeholder={noun === 'rule' ? 'no-secrets-in-code' : 'release-checklist'} value={draft.id} onChange={(e) => onChange({ id: e.target.value })} aria-describedby={`${ids.id}-help`} />
            </FormField>
            {noun === 'rule' ? (
              <FormGroup label="Level" help="Critical rules can stop a write; warnings and info only inform.">
                <Segmented label="Level" value={draft.level as typeof LEVELS[number]} options={LEVELS} disabled={!manage} onChange={(level) => onChange({ level })} render={levelName} />
              </FormGroup>
            ) : (
              <FormField id={ids.description} label="Description" help="One sentence that tells an agent when to use the skill.">
                <input id={ids.description} className="stg-input" type="text" readOnly={!manage} placeholder="When agents should use this skill" value={draft.description} onChange={(e) => onChange({ description: e.target.value })} aria-describedby={`${ids.description}-help`} />
              </FormField>
            )}
            <FormField id={ids.triggers} label="Triggers" help="Words in a prompt that bring it in. Enter or a comma adds one." wide={noun !== 'rule'}>
              <TagInput id={ids.triggers} values={lines(draft.triggers)} onChange={(values) => onChange({ triggers: values.join('\n') })} disabled={!manage} itemName="trigger" placeholder="release, changelog" aria-describedby={`${ids.triggers}-help`} />
            </FormField>
            {noun === 'rule' && (
              <FormField id={ids.globs} label="File patterns" help="Files that bring the rule in when they are open or changed.">
                <TagInput id={ids.globs} values={lines(draft.globs)} onChange={(values) => onChange({ globs: values.join('\n') })} disabled={!manage} mono itemName="file pattern" placeholder="**/*.rs" aria-describedby={`${ids.globs}-help`} />
              </FormField>
            )}
          </FormGrid>
          <OptionRows>
            <CheckRow label="Always apply, whatever the prompt or file" description="Given to agents on every turn, also when no trigger or file pattern matches." checked={draft.alwaysApply} disabled={!manage} onChange={(alwaysApply) => onChange({ alwaysApply })} />
          </OptionRows>
        </div>
        <div className="gp-body">
          <div className="gp-pane">
            <label htmlFor={ids.body} className="drawer-pane-label">Text <span className="admin-field-hint">Markdown</span></label>
            <CodeEditor id={ids.body} value={draft.body} readOnly={!manage} onChange={(body) => onChange({ body })} placeholder={`What agents get from this ${noun}, in Markdown.`} />
          </div>
          <div className="gp-pane" aria-label="Preview" role="region">
            <span className="drawer-pane-label">Preview</span>
            <div className="drawer-preview-body gp-preview">{draft.body.trim() ? <Markdown text={draft.body} /> : <p className="hint">Nothing to preview yet.</p>}</div>
          </div>
        </div>
        {item && manage && <p className="form-help gp-note">The save names {versionLabel(item.version)}, the version you opened. When somebody else changed the {noun} in the meantime, it is refused and nothing is overwritten.{item.copies > 1 ? ` ${item.copies} projects hold a global copy of this name; the save changes the one agents receive.` : ''}</p>}
      </form>
    </Blade>
  );
}
