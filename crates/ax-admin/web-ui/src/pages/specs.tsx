import { useCallback, useMemo, useState, type FormEvent } from 'react';
import type { Tool } from '../api';
import { callTool } from '../api';
import { useActiveConnection } from '../activeConnection';
import Badge from '../components/Badge';
import ConfirmDialog from '../components/ConfirmDialog';
import Markdown from '../components/Markdown';
import { ago } from '../memoryModel';
import {
  diffCounts, lineDiff, revisionsFrom, specState, specsFrom, toMs,
  type Revision, type SpecState, type SpecSummary,
} from '../specModel';
import { useModeAllows, useNavigation, usePersistentState, useQuery, useStore, useToast } from '../store/hooks';
import { Segmented } from '../ui/Controls';
import CountUp from '../ui/CountUp';
import Dialog from '../ui/Dialog';
import Icon from '../ui/Icon';
import { PageCard, PageEmpty, PageHero, PageShell, Skeleton } from '../ui/Layout';

const LIST_ARGS = { action: 'list' };

const STATE: Record<SpecState, { label: string; icon: string; tone: 'ok' | 'warn' | undefined }> = {
  approved: { label: 'approved', icon: 'verified', tone: 'ok' },
  changed: { label: 'changed since approval', icon: 'diff', tone: 'warn' },
  draft: { label: 'not approved', icon: 'circle-large-outline', tone: undefined },
};

type Tab = 'read' | 'changes' | 'history' | 'plans';

/** The agreements agents build against: specs, their revisions, approval and plans. */
export function SpecsPage({ tools }: { tools: readonly Tool[] }) {
  const nav = useNavigation();
  const store = useStore();
  const toast = useToast();
  const connection = useActiveConnection();
  const canManage = tools.some((t) => t.name === 'ax_specs');
  const canEdit = useModeAllows('pro') && canManage;

  const list = useQuery('ax_specs', canManage ? LIST_ARGS : null, { maxAgeMs: 20_000, refreshMs: 60_000 });
  const specs = useMemo(() => specsFrom(list.result?.structuredContent) ?? [], [list.result]);
  const [text, setText] = usePersistentState('specs:filter', '');
  const [state, setState] = usePersistentState<'all' | SpecState>('specs:state', 'all');
  const shown = useMemo(() => {
    const needle = text.trim().toLowerCase();
    return specs.filter((s) => (state === 'all' || specState(s) === state) && (!needle || `${s.id} ${s.title} ${s.path}`.toLowerCase().includes(needle)));
  }, [specs, text, state]);
  const counts = useMemo(() => ({
    total: specs.length,
    approved: specs.filter((s) => specState(s) === 'approved').length,
    changed: specs.filter((s) => specState(s) === 'changed').length,
    draft: specs.filter((s) => specState(s) === 'draft').length,
    plans: specs.reduce((n, s) => n + s.plans.length, 0),
  }), [specs]);

  const selected = specs.find((s) => s.id === nav.item) ?? null;
  const [importing, setImporting] = useState(false);
  const importPlans = async () => {
    setImporting(true);
    try {
      const result = await manage({ action: 'import' });
      const count = (result.structuredContent as { imported?: unknown } | null)?.imported;
      toast('ok', typeof count === 'number' ? `${count} plan files registered from this project.` : 'Plans registered.');
      store.invalidate(['ax_specs']);
    } catch (e) {
      toast('err', e instanceof Error ? e.message : 'The import was refused');
    } finally {
      setImporting(false);
    }
  };

  const manage = useCallback(async (args: Record<string, unknown>) => {
    const result = await callTool(connection.id, 'ax_specs', args);
    if (result.isError) throw new Error(result.text || 'The environment refused the change');
    return result;
  }, [connection.id]);
  const changed = (id: string) => {
    store.invalidate(['ax_specs']);
    void store.fetch('ax_specs', { action: 'get', id }, { force: true }).catch(() => {});
  };

  if (!canManage) {
    return (
      <PageShell>
        <PageHero eyebrow="Spec-Driven Development" title="Specs & plans" subtitle="The agreements agents build against." />
        <PageEmpty title="This connection cannot read specs">
          <span>Specs need a key with the admin grant, on an Ax version that has the <span className="mono">ax_specs</span> tool.</span>
        </PageEmpty>
      </PageShell>
    );
  }

  return (
    <PageShell className="page--wide page--fill">
      <PageHero
        eyebrow="Spec-Driven Development"
        title="Specs & plans"
        subtitle="The agreements agents build against. A person approves a revision; agents get the approved one with every turn and are told when it changed."
        actions={canEdit ? (
          <button type="button" className="btn btn-secondary" onClick={() => void importPlans()} disabled={importing} title="Registers the finished plans in this project's .claude, .cursor, .codex, .gemini and .kiro plan folders">
            <Icon name="cloud-download" /> {importing ? 'Importing…' : 'Import project plans'}
          </button>
        ) : undefined}
      />

      <div className="stat-strip" aria-label="Specs in numbers">
        <span className="stat"><span className="stat-value num"><CountUp value={counts.total} /></span><span className="stat-label">specs</span></span>
        <span className="stat"><span className="stat-value num">{counts.approved}</span><span className="stat-label">approved</span></span>
        <span className={`stat${counts.changed ? ' stat--warn' : ''}`}><span className="stat-value num">{counts.changed}</span><span className="stat-label">waiting for approval</span></span>
        <span className="stat"><span className="stat-value num">{counts.draft}</span><span className="stat-label">never approved</span></span>
        <span className="stat"><span className="stat-value num">{counts.plans}</span><span className="stat-label">plans</span></span>
        {list.refreshing && <span className="stat-refresh"><span className="spinner" /> refreshing</span>}
      </div>

      <div className="master-detail">
        <PageCard className="master">
          <div className="filter-stack">
            <div className="search-field">
              <Icon name="search" />
              <input type="search" className="search-input" aria-label="Filter specs" placeholder="Filter specs by name or path" value={text} onChange={(e) => setText(e.target.value)} />
            </div>
            <div className="filter-row">
              <Segmented label="State" value={state} options={['all', 'changed', 'approved', 'draft'] as const} onChange={setState} render={(v) => (v === 'all' ? 'All' : v === 'changed' ? 'Waiting' : v === 'approved' ? 'Approved' : 'Never approved')} />
            </div>
          </div>
          {list.loading ? <Skeleton lines={6} /> : list.result?.isError ? (
            <PageEmpty title="The specs could not be read"><span className="hint">{list.result.text}</span></PageEmpty>
          ) : shown.length === 0 ? (
            <PageEmpty title={specs.length === 0 ? 'No specs registered yet' : 'No specs match'}>
              {specs.length === 0 && <span className="hint">Agents register specs while they plan. {canEdit ? 'Import project plans registers the finished plans in this project\'s agent plan folders.' : ''}</span>}
            </PageEmpty>
          ) : (
            <ul className="policy-list" role="listbox" aria-label="Specs">
              {shown.map((spec, index) => {
                const st = STATE[specState(spec)];
                return (
                  <li
                    key={spec.id}
                    role="option"
                    aria-selected={spec.id === nav.item}
                    tabIndex={spec.id === nav.item || (!nav.item && index === 0) ? 0 : -1}
                    className="policy-row spec-row"
                    style={{ animationDelay: `${Math.min(index, 14) * 16}ms` }}
                    onClick={() => nav.setItem(spec.id)}
                    onKeyDown={(e) => { if (e.key === 'Enter' || e.key === ' ') { e.preventDefault(); nav.setItem(spec.id); } }}
                  >
                    <span className={`spec-dot spec-dot--${specState(spec)}`} aria-hidden="true" />
                    <span className="policy-row-main">
                      <span className="policy-row-title">{spec.title}</span>
                      <span className="policy-row-sub mono">{spec.id} · v{spec.latestVersion}{spec.updatedAt ? ` · ${ago(toMs(spec.updatedAt))}` : ''}</span>
                    </span>
                    <span className="policy-row-badges">
                      <Badge icon={st.icon} label={spec.approvedVersion === null ? 'draft' : `v${spec.approvedVersion}`} tone={st.tone} />
                      {spec.plans.length > 0 && <Badge icon="checklist" label={`${spec.plans.length}`} />}
                    </span>
                  </li>
                );
              })}
            </ul>
          )}
        </PageCard>

        <div className="detail">
          {selected ? (
            <SpecDetail key={selected.id} spec={selected} canEdit={canEdit} manage={manage} onChanged={() => changed(selected.id)} onClose={() => nav.setItem(null)} toast={toast} />
          ) : (
            <PageCard className="detail-empty">
              <div className="detail-placeholder">
                <Icon name="checklist" />
                <p>Choose a spec to read it, see what changed since it was approved{canEdit ? ', edit it or approve it' : ''}.</p>
              </div>
            </PageCard>
          )}
        </div>
      </div>
    </PageShell>
  );
}

function SpecDetail({ spec, canEdit, manage, onChanged, onClose, toast }: {
  spec: SpecSummary;
  canEdit: boolean;
  manage: (args: Record<string, unknown>) => Promise<unknown>;
  onChanged: () => void;
  onClose: () => void;
  toast: (kind: 'ok' | 'err' | 'warn', text: string) => void;
}) {
  const history = useQuery('ax_specs', { action: 'get', id: spec.id }, { maxAgeMs: 20_000 });
  const revisions = useMemo(() => revisionsFrom(history.result?.structuredContent), [history.result]);
  const latest = revisions[revisions.length - 1] ?? null;
  const approved = revisions.find((r) => r.version === spec.approvedVersion) ?? null;
  const [tab, setTab] = usePersistentState<Tab>('specs:tab', 'read');
  const [shownVersion, setShownVersion] = useState<number | null>(null);
  const shown = revisions.find((r) => r.version === shownVersion) ?? latest;
  const [editing, setEditing] = useState(false);
  const [approving, setApproving] = useState<Revision | null>(null);
  const st = specState(spec);
  const tabs: readonly Tab[] = spec.plans.length > 0 ? ['read', 'changes', 'history', 'plans'] : ['read', 'changes', 'history'];

  const approve = async (revision: Revision) => {
    setApproving(null);
    try {
      await manage({ action: 'approve', id: spec.id, version: revision.version });
      toast('ok', `${spec.title} v${revision.version} is approved. Agents build against it from their next turn.`);
      onChanged();
    } catch (e) {
      toast('err', e instanceof Error ? e.message : 'The approval was refused');
    }
  };

  return (
    <PageCard className="detail-card spec-detail">
      <div className="detail-head">
        <div className="detail-title-row">
          <h2 className="detail-title">{spec.title}</h2>
          <button type="button" className="icon-btn" aria-label="Close details" onClick={onClose}><Icon name="close" /></button>
        </div>
        <div className="detail-badges">
          <Badge icon={STATE[st].icon} label={STATE[st].label} tone={STATE[st].tone} />
          <Badge icon="versions" label={`latest v${spec.latestVersion}`} />
          {spec.approvedVersion !== null && <Badge icon="verified" label={`approved v${spec.approvedVersion}`} tone="ok" />}
          <Badge icon="symbol-file" label={spec.kind} />
          {spec.latestSource && <Badge icon="person" label={spec.latestSource} />}
        </div>
        {spec.path && <p className="hint mono spec-path" title={spec.path}>{spec.path}</p>}
        <div className="detail-actions">
          {canEdit && latest && st !== 'approved' && (
            <button type="button" className="btn btn-sm" onClick={() => setApproving(latest)}><Icon name="verified" /> Approve v{latest.version}</button>
          )}
          {canEdit && latest && <button type="button" className="btn btn-secondary btn-sm" onClick={() => setEditing(true)}><Icon name="edit" /> Edit</button>}
        </div>
        <Segmented label="View" value={tab} options={tabs} onChange={setTab} render={(v) => (v === 'read' ? 'Read' : v === 'changes' ? 'Since approval' : v === 'history' ? `History (${revisions.length})` : `Plans (${spec.plans.length})`)} />
      </div>

      <div className="detail-body">
        {history.loading ? <Skeleton lines={10} /> : !latest ? <p className="hint">{history.result?.text || 'No revisions.'}</p> : tab === 'read' ? (
          <>
            {shown && shown.version !== latest.version && (
              <div className="settings-toast settings-toast--warn edit-note" role="note">
                <Icon name="history" /> <span>You are reading v{shown.version}, not the latest.</span>
                <button type="button" className="btn btn-subtle btn-sm" onClick={() => setShownVersion(null)}>Show latest</button>
              </div>
            )}
            <Markdown text={shown?.body ?? ''} />
          </>
        ) : tab === 'changes' ? (
          <Changes before={approved} after={latest} />
        ) : tab === 'history' ? (
          <ol className="spec-timeline">
            {[...revisions].reverse().map((r, index) => (
              <li key={r.version} className={`spec-tick${r.version === spec.approvedVersion ? ' spec-tick--approved' : ''}`} style={{ animationDelay: `${index * 30}ms` }}>
                <span className="spec-tick-dot" aria-hidden="true" />
                <span className="spec-tick-main">
                  <span className="spec-tick-title">v{r.version} <span className="hint">{r.status}{r.source ? ` · ${r.source}` : ''}{r.basedOn !== null ? ` · from v${r.basedOn}` : ''}</span></span>
                  <span className="hint">{r.createdAt ? new Date(toMs(r.createdAt)).toLocaleString() : ''}{r.hash ? ` · ${r.hash.slice(0, 10)}` : ''}</span>
                </span>
                <span className="spec-tick-actions">
                  <button type="button" className="btn btn-subtle btn-sm" onClick={() => { setShownVersion(r.version); setTab('read'); }}>Read</button>
                  {canEdit && r.version !== spec.approvedVersion && <button type="button" className="btn btn-subtle btn-sm" onClick={() => setApproving(r)}>Approve</button>}
                </span>
              </li>
            ))}
          </ol>
        ) : (
          <Plans spec={spec} />
        )}
      </div>

      {editing && latest && (
        <SpecEditor
          spec={spec}
          base={latest}
          onClose={() => setEditing(false)}
          onSaved={(version) => {
            setEditing(false);
            toast('ok', `Saved as draft v${version}. Approve it to make agents build against it.`);
            onChanged();
          }}
          manage={manage}
        />
      )}
      {approving && (
        <ConfirmDialog
          title={`Approve ${spec.title} v${approving.version}?`}
          message="This becomes the agreement agents build against. They get it with every turn from their next one."
          confirmLabel={`Approve v${approving.version}`}
          onCancel={() => setApproving(null)}
          onConfirm={() => void approve(approving)}
        />
      )}
    </PageCard>
  );
}

function Changes({ before, after }: { before: Revision | null; after: Revision }) {
  const diff = useMemo(() => (before ? lineDiff(before.body, after.body) : []), [before, after]);
  const counts = diffCounts(diff);
  if (!before) return <p className="hint">This spec was never approved, so there is nothing to compare with. Read it, then approve a revision.</p>;
  if (before.version === after.version) return <p className="hint"><Icon name="pass" /> The latest revision is the approved one. Nothing changed.</p>;
  return (
    <div className="spec-diff-wrap">
      <p className="hint">v{before.version} (approved) → v{after.version}: <span className="ok-text">+{counts.added}</span> <span className="danger-text">−{counts.removed}</span> lines</p>
      <pre className="spec-diff" aria-label="Changes since approval">
        {diff.map((line, index) => (
          <span key={index} className={`spec-diff-line spec-diff-line--${line.kind}`}>
            <span className="spec-diff-sign" aria-hidden="true">{line.kind === 'add' ? '+' : line.kind === 'del' ? '−' : ' '}</span>
            {line.text || ' '}
          </span>
        ))}
      </pre>
    </div>
  );
}

function Plans({ spec }: { spec: SpecSummary }) {
  const [open, setOpen] = useState<string | null>(spec.plans[0]?.id ?? null);
  const plan = useQuery('ax_specs', open ? { action: 'plan', id: open } : null, { maxAgeMs: 30_000 });
  const revisions = revisionsFrom(plan.result?.structuredContent);
  const latest = revisions[revisions.length - 1];
  return (
    <div className="spec-plans">
      <div className="chip-list" role="tablist" aria-label="Plans">
        {spec.plans.map((p) => (
          <button key={p.id} type="button" role="tab" aria-selected={p.id === open} className={`chip chip--button${p.id === open ? ' chip--on' : ''}`} onClick={() => setOpen(p.id)}>
            <Icon name="checklist" /> {p.title} <span className="hint">v{p.latestVersion}{p.latestStatus ? ` · ${p.latestStatus}` : ''}</span>
          </button>
        ))}
      </div>
      {plan.loading ? <Skeleton lines={6} /> : latest ? <Markdown text={latest.body} /> : <p className="hint">{plan.result?.text || 'No revisions for this plan.'}</p>}
    </div>
  );
}

function SpecEditor({ spec, base, onClose, onSaved, manage }: {
  spec: SpecSummary;
  base: Revision;
  onClose: () => void;
  onSaved: (version: number) => void;
  manage: (args: Record<string, unknown>) => Promise<unknown>;
}) {
  const [body, setBody] = useState(base.body);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const counts = useMemo(() => diffCounts(lineDiff(base.body, body)), [base.body, body]);
  const save = async (event: FormEvent) => {
    event.preventDefault();
    if (!body.trim()) { setError('The spec needs text.'); return; }
    setBusy(true);
    setError(null);
    try {
      const result = (await manage({ action: 'save', id: spec.id, basedOn: base.version, body })) as { structuredContent?: unknown };
      const version = (result.structuredContent as { version?: unknown } | undefined)?.version;
      onSaved(typeof version === 'number' ? version : base.version + 1);
    } catch (e) {
      setError(e instanceof Error ? e.message : 'The save was refused');
    } finally {
      setBusy(false);
    }
  };
  return (
    <Dialog
      variant="drawer"
      title={`Edit ${spec.title}`}
      subtitle={`Starts from v${base.version}. Saving makes a new draft; it is not approved until someone approves it.`}
      onClose={onClose}
      footer={
        <>
          {error && <span className="drawer-error" role="alert">{error}</span>}
          <span className="hint"><span className="ok-text">+{counts.added}</span> <span className="danger-text">−{counts.removed}</span></span>
          <button type="button" className="btn btn-secondary" onClick={onClose}>Cancel</button>
          <button type="submit" form="spec-editor" className="btn" disabled={busy || body === base.body}>{busy ? 'Saving…' : 'Save draft'}</button>
        </>
      }
    >
      <form id="spec-editor" className="drawer-editor" onSubmit={(e) => void save(e)} noValidate>
        <section className="drawer-body" aria-label="Text">
          <div className="drawer-pane">
            <label htmlFor="spec-body" className="drawer-pane-label">Text <span className="admin-field-hint">Markdown</span></label>
            <textarea id="spec-body" className="drawer-textarea" value={body} onChange={(e) => setBody(e.target.value)} spellCheck autoFocus />
          </div>
          <div className="drawer-pane drawer-preview" aria-label="Preview">
            <span className="drawer-pane-label">Preview</span>
            <div className="drawer-preview-body"><Markdown text={body} /></div>
          </div>
        </section>
      </form>
    </Dialog>
  );
}
