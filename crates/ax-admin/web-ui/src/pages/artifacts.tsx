import { useCallback, useEffect, useMemo, useState, type FormEvent } from 'react';
import { useActiveConnection } from '../activeConnection';
import { callTool } from '../api';
import Code from '../components/Code';
import Tabs from '../components/Tabs';
import { ARTIFACT_KINDS, defaultDiffPair, exportName, fileSize, parseArtifactPage, parseArtifactText, shortTime, type Artifact } from '../intelModel';
import type { PageId } from '../pages';
import { useNavigation, useQuery, useToast } from '../store/hooks';
import { useSessionLinks } from '../useSessionLinks';
import Blade from '../ui/Blade';
import { FormField, FormFooter, FormGrid } from '../ui/Form';
import Icon from '../ui/Icon';
import { PlaceholderBar, RangeError, useRangeSource, useVirtualWindow, virtualAttrs } from '../ui/VirtualList';
import { rangeOf } from '../virtualModel';
import { PageCard, PageCardBody, PageEmpty, PageHero, PageShell, Skeleton } from '../ui/Layout';
import '../styles/pages/intel.css';

const PAGE = 50;

/**
 * Artifacts: versioned documents (plans, reports, overviews) an agent or ax
 * wrote for this project, kept in `.ax/artifacts/<slug>/`. A row opens the
 * artifact in a blade with its versions, the changes between two of them,
 * restore and share (a link to this view, or the version as a file).
 */
export function ArtifactsPage({ pages }: { pages: readonly PageId[] }) {
  const connection = useActiveConnection();
  const nav = useNavigation();
  const links = useSessionLinks(pages);
  const [query, setQuery] = useState('');
  const [kind, setKind] = useState('');
  const [creating, setCreating] = useState(false);
  const args = useMemo(() => ({ action: 'list', query: query.trim(), kind, limit: PAGE }), [query, kind]);
  const first = useQuery('ax_artifact', args, { maxAgeMs: 10_000 });
  const page = parseArtifactPage(first.result?.structuredContent);
  // Every artifact that matches is one virtual list: only the window in view is read.
  const listKey = JSON.stringify(args);
  const seed = useMemo(() => (page ? { key: listKey, rows: page.artifacts, total: page.total } : null), [page, listKey]);
  const source = useRangeSource<Artifact>({
    key: listKey,
    pageSize: PAGE,
    seed,
    enabled: page !== null,
    load: async (offset, limit) => {
      const result = await callTool(connection.id, 'ax_artifact', { ...args, limit, offset });
      const next = parseArtifactPage(result.structuredContent);
      if (result.isError || !next) throw new Error(result.text || 'The artifacts could not be read');
      return { rows: next.artifacts, total: next.total };
    },
  });
  const count = source.total ?? page?.total ?? 0;
  const win = useVirtualWindow({ count, estimate: 62, measure: true, onRange: source.request, resetKey: listKey });
  const open = nav.item;
  const reload = source.reload;
  const refresh = useCallback(async () => { await first.refetch(); reload(); }, [first, reload]);

  return (
    <PageShell className="intel-page">
      <PageHero
        eyebrow="Persistent Memory"
        title="Artifacts"
        subtitle="Plans, reports and overviews that agents and ax wrote for this project. Every change is a new version; nothing is overwritten. Kept in .ax/artifacts, outside git."
        actions={<button type="button" className="btn btn-sm" onClick={() => setCreating(true)}><Icon name="add" /> New artifact</button>}
      />
      <PageCard
        title="All artifacts"
        description={page ? `${page.total} artifact(s). Preflight lists the artifacts of a prompt's topic under Earlier work.` : 'Preflight lists the artifacts of a prompt\'s topic under Earlier work.'}
      ><PageCardBody>
        <form className="filter-row" onSubmit={(e) => e.preventDefault()}>
          <div className="search-field search-field--grow">
            <Icon name="search" />
            <input type="search" className="search-input" aria-label="Search artifacts" placeholder="Search titles, topics and text" value={query} onChange={(e) => setQuery(e.target.value)} data-escape-clears />
          </div>
          <select className="settings-input intel-kind" aria-label="Kind" value={kind} onChange={(e) => setKind(e.target.value)}>
            <option value="">Every kind</option>
            {/* fixed-list: the seven artifact kinds */}
            {ARTIFACT_KINDS.map((k) => <option key={k} value={k}>{k}</option>)}
          </select>
        </form>
        {first.loading && !page ? <Skeleton lines={5} /> : first.error ? (
          <PageEmpty title="The artifacts could not be read">{first.error}</PageEmpty>
        ) : count === 0 ? (
          <PageEmpty title={query || kind ? 'No artifact matches' : 'No artifacts yet'}>
            {query || kind ? 'Try other words or every kind.' : 'An agent creates one with ax_artifact action=create, or start one here with New artifact.'}
          </PageEmpty>
        ) : (
          <>
          <ul ref={win.scrollerRef as (el: HTMLUListElement | null) => void} className="intel-list vlist" data-testid="artifact-list" {...virtualAttrs(source, win)}>
            <li ref={win.topRef} className="vlist-spacer" role="presentation" style={{ height: win.before }} />
            {/* virtual-list: only the artifacts in view */}
            {rangeOf(win.start, win.end).map((index) => {
              const a = source.row(index);
              if (!a) return <li key={`p${index}`} data-vindex={index} role="presentation"><PlaceholderBar width={50} /></li>;
              return (
              <li key={a.slug} data-vindex={index} className={open === a.slug ? 'is-open' : ''}>
                <button type="button" className="intel-row" onClick={() => nav.setItem(a.slug)} aria-label={`Open ${a.title}`}>
                  <span className="intel-row-icon"><Icon name={kindIcon(a.kind)} /></span>
                  <span className="intel-row-main">
                    <strong>{a.title}</strong>
                    <span className="hint mono">{a.slug}</span>
                  </span>
                  <span className={`intel-kind-badge kind-${a.kind}`}>{a.kind}</span>
                  {a.topic ? <span className="chip">{a.topic}</span> : <span />}
                  <span className="intel-version">v{a.latest}</span>
                  <span className="hint">{shortTime(a.updated)}</span>
                </button>
                {a.session && (
                  <button type="button" className="chip chip--button intel-session" title={`Open the session ${a.session}`} disabled={!links.canSession} onClick={() => links.toSession(a.session)}>
                    <Icon name="comment-discussion" /> <span className="intel-session-name">{links.label(a.session)}</span>
                  </button>
                )}
              </li>
              );
            })}
            <li className="vlist-spacer" role="presentation" style={{ height: win.after }} />
          </ul>
          <RangeError source={source} what="artifacts" />
          </>
        )}
      </PageCardBody></PageCard>
      {open && <ArtifactBlade slug={open} pages={pages} onClose={() => nav.setItem(null)} onChanged={refresh} />}
      {creating && <CreateBlade onClose={() => setCreating(false)} onCreated={(slug) => { setCreating(false); void refresh(); nav.setItem(slug); }} />}
    </PageShell>
  );
}

function kindIcon(kind: string): string {
  switch (kind) {
    case 'plan': return 'checklist';
    case 'report': return 'graph';
    case 'overview': return 'book';
    case 'spec': return 'file-code';
    case 'review': return 'eye';
    case 'notes': return 'notebook';
    default: return 'file';
  }
}

function ArtifactBlade({ slug, pages, onClose, onChanged }: { slug: string; pages: readonly PageId[]; onClose: () => void; onChanged: () => Promise<void> }) {
  const connection = useActiveConnection();
  const toast = useToast();
  const links = useSessionLinks(pages);
  const [version, setVersion] = useState<number | null>(null);
  const [tab, setTab] = useState('text');
  const [editing, setEditing] = useState<{ body: string; note: string } | null>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const q = useQuery('ax_artifact', { action: 'get', slug, ...(version ? { version } : {}) }, { maxAgeMs: 5_000 });
  const got = parseArtifactText(q.result?.structuredContent);
  const artifact = got?.artifact ?? null;
  const shown = got?.version ?? version ?? 0;
  const pair = artifact ? defaultDiffPair(artifact, shown) : null;
  const [from, setFrom] = useState<number | null>(null);
  const [to, setTo] = useState<number | null>(null);
  const diffFrom = from ?? pair?.from ?? 1;
  const diffTo = to ?? pair?.to ?? 1;
  const diff = useQuery('ax_artifact', tab === 'changes' && artifact && artifact.latest > 1 ? { action: 'diff', slug, from: diffFrom, to: diffTo } : null, { maxAgeMs: 5_000 });
  useEffect(() => { setVersion(null); setEditing(null); setFrom(null); setTo(null); setTab('text'); }, [slug]);

  const run = async (args: Record<string, unknown>, done: string) => {
    setBusy(true);
    setError(null);
    try {
      const result = await callTool(connection.id, 'ax_artifact', { slug, ...args });
      if (result.isError) throw new Error(result.text || 'The environment refused the change');
      toast('ok', done);
      setVersion(null);
      await q.refetch();
      await onChanged();
      return true;
    } catch (e) {
      setError(e instanceof Error ? e.message : String(e));
      return false;
    } finally {
      setBusy(false);
    }
  };

  const copyLink = async () => {
    const url = new URL(window.location.href);
    try {
      await navigator.clipboard.writeText(url.toString());
      toast('ok', 'Link copied: it opens this artifact in AX Admin');
    } catch {
      toast('err', `Copy this link: ${url.toString()}`);
    }
  };
  const download = () => {
    if (!got) return;
    const blob = new Blob([got.body], { type: 'text/markdown;charset=utf-8' });
    const a = document.createElement('a');
    a.href = URL.createObjectURL(blob);
    a.download = exportName(slug, got.version);
    a.click();
    URL.revokeObjectURL(a.href);
  };
  const remove = async () => {
    if (!window.confirm(`Delete "${artifact?.title ?? slug}" with every version? It is removed from .ax/artifacts.`)) return;
    if (await run({ action: 'delete' }, 'Artifact deleted')) onClose();
  };
  const save = async (e: FormEvent) => {
    e.preventDefault();
    if (!editing) return;
    if (await run({ action: 'update', body: editing.body, note: editing.note }, 'Saved as a new version')) setEditing(null);
  };

  const versions = artifact ? [...artifact.versions].reverse() : [];
  const info = artifact?.versions.find((v) => v.version === shown);
  const footer = editing ? (
    <FormFooter problem={error} problemRole="alert" busy={busy} onCancel={() => setEditing(null)} form="artifact-editor" saveLabel="Save as new version" />
  ) : (
    <div className="intel-blade-actions">
      {error && <span className="drawer-error" role="alert"><Icon name="warning" /> {error}</span>}
      <button type="button" className="btn btn-subtle btn-sm" onClick={() => void copyLink()}><Icon name="link" /> Copy link</button>
      <button type="button" className="btn btn-subtle btn-sm" disabled={!got} onClick={download}><Icon name="cloud-download" /> Export .md</button>
      <button type="button" className="btn btn-subtle btn-sm" disabled={busy || !artifact} onClick={() => void remove()}><Icon name="trash" /> Delete</button>
      <span className="intel-spacer" />
      {artifact && shown !== artifact.latest && (
        <button type="button" className="btn btn-secondary btn-sm" disabled={busy} onClick={() => void run({ action: 'restore', version: shown }, `v${shown} restored as the newest version`)}><Icon name="history" /> Restore v{shown}</button>
      )}
      <button type="button" className="btn btn-sm" disabled={!got || busy} onClick={() => got && setEditing({ body: got.body, note: '' })}><Icon name="edit" /> Edit</button>
    </div>
  );

  return (
    <Blade title={artifact?.title ?? slug} subtitle={artifact ? `${artifact.kind}${artifact.topic ? ` · topic ${artifact.topic}` : ''} · ${artifact.latest} version(s) · .ax/artifacts/${artifact.slug}` : `.ax/artifacts/${slug}`} onClose={onClose} footer={footer} width="lg">
      {!got ? (q.error ? <PageEmpty title="The artifact could not be read">{q.error}</PageEmpty> : <Skeleton lines={10} />) : editing ? (
        <form id="artifact-editor" className="edit-form drawer-editor" onSubmit={(e) => void save(e)}>
          <FormGrid cols={1}>
            <FormField id="artifact-note" label="What changed" help="A few words, shown in the version list.">
              <input id="artifact-note" className="settings-input" value={editing.note} placeholder="Add the site deploy step" onChange={(e) => setEditing({ ...editing, note: e.target.value })} autoFocus />
            </FormField>
          </FormGrid>
          <div className="drawer-pane form-fill">
            <label htmlFor="artifact-body" className="form-label">Text (Markdown)</label>
            <textarea id="artifact-body" className="drawer-textarea" value={editing.body} onChange={(e) => setEditing({ ...editing, body: e.target.value })} />
          </div>
        </form>
      ) : (
        <div className="intel-blade drawer-scroll">
          <div className="intel-blade-meta">
            <label className="intel-version-picker">
              <span className="form-label">Version</span>
              <select className="settings-input" value={shown} onChange={(e) => setVersion(Number(e.target.value))} data-testid="artifact-version">
                {/* fixed-list: the versions of one artifact */}
                {versions.map((v) => <option key={v.version} value={v.version}>v{v.version}{v.version === artifact?.latest ? ' (newest)' : ''} · {shortTime(v.at)}{v.note ? ` · ${v.note}` : ''}</option>)}
              </select>
            </label>
            <dl className="intel-facts">
              <dt>Written</dt><dd>{shortTime(info?.at ?? '')}</dd>
              <dt>Size</dt><dd>{info?.chars ?? got.body.length} characters</dd>
              {got.attachments.length > 0 && (
                <><dt>Attachments</dt><dd>
                  <ul className="intel-attachments" aria-label="Attachments of this version">
                    {/* fixed-list: the attachments of one version, at most 200 */}
                    {got.attachments.map((a) => (
                      <li key={a.name} title={`sha256 ${a.sha256}`}><Icon name="file" /> <span className="mono">{a.name}</span> <span className="hint">{a.mime} · {fileSize(a.size)}</span></li>
                    ))}
                  </ul>
                </dd></>
              )}
              {(info?.session || artifact?.session) && (
                <><dt>Session</dt><dd>
                  <button type="button" className="chip chip--button" disabled={!links.canSession} title={`Open the session ${info?.session || artifact?.session}`} onClick={() => links.toSession(info?.session || artifact?.session || '')}>
                    <Icon name="comment-discussion" /> <span className="intel-session-name">{links.label(info?.session || artifact?.session || '')}</span>
                  </button>
                </dd></>
              )}
            </dl>
          </div>
          <Tabs name="artifact" label="Artifact" tabs={[{ id: 'text', label: 'Text' }, { id: 'changes', label: 'Changes' }]} active={tab} onChange={setTab}>
            {tab === 'text' ? (
              <Code className="intel-doc" language="markdown" text={got.body} data-testid="artifact-body" />
            ) : artifact && artifact.latest < 2 ? (
              <PageEmpty title="Only one version">Changes show once the artifact has a second version.</PageEmpty>
            ) : (
              <div className="intel-diff">
                <div className="intel-diff-pick">
                  <label>From <select className="settings-input" value={diffFrom} onChange={(e) => setFrom(Number(e.target.value))}>
                    {/* fixed-list: the versions of one artifact */}
                    {versions.map((v) => <option key={v.version} value={v.version}>v{v.version}</option>)}
                  </select></label>
                  <Icon name="arrow-right" />
                  <label>To <select className="settings-input" value={diffTo} onChange={(e) => setTo(Number(e.target.value))}>
                    {/* fixed-list: the versions of one artifact */}
                    {versions.map((v) => <option key={v.version} value={v.version}>v{v.version}</option>)}
                  </select></label>
                </div>
                {diff.loading ? <Skeleton lines={6} /> : diff.error ? <PageEmpty title="The changes could not be read">{diff.error}</PageEmpty> : (
                  <Code className="intel-doc" language="diff" text={typeof (diff.result?.structuredContent as { diff?: unknown } | undefined)?.diff === 'string' && (diff.result?.structuredContent as { diff: string }).diff ? (diff.result?.structuredContent as { diff: string }).diff : `v${diffFrom} and v${diffTo} are the same.`} data-testid="artifact-diff" />
                )}
              </div>
            )}
          </Tabs>
        </div>
      )}
    </Blade>
  );
}

function CreateBlade({ onClose, onCreated }: { onClose: () => void; onCreated: (slug: string) => void }) {
  const connection = useActiveConnection();
  const toast = useToast();
  const [draft, setDraft] = useState({ title: '', kind: 'plan', topic: '', body: '' });
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const save = async (e: FormEvent) => {
    e.preventDefault();
    if (!draft.title.trim() || !draft.body.trim()) { setError('Give a title and a text.'); return; }
    setBusy(true);
    setError(null);
    try {
      const result = await callTool(connection.id, 'ax_artifact', { action: 'create', ...draft });
      if (result.isError) throw new Error(result.text || 'The environment refused the artifact');
      const slug = (result.structuredContent as { artifact?: { slug?: string } } | undefined)?.artifact?.slug ?? '';
      toast('ok', 'Artifact created as v1');
      onCreated(slug);
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
    } finally {
      setBusy(false);
    }
  };
  return (
    <Blade title="New artifact" subtitle="Version 1 of a plan, report or overview, in .ax/artifacts." onClose={onClose}
      footer={<FormFooter problem={error} problemRole="alert" busy={busy} onCancel={onClose} form="artifact-create" saveLabel="Create" />}>
      <form id="artifact-create" className="edit-form drawer-editor" onSubmit={(e) => void save(e)} noValidate>
        <FormGrid>
          <FormField id="art-title" label="Title" wide>
            <input id="art-title" className="settings-input" value={draft.title} autoFocus placeholder="Release plan 2026.12" onChange={(e) => setDraft({ ...draft, title: e.target.value })} />
          </FormField>
          <FormField id="art-kind" label="Kind" fit>
            <select id="art-kind" className="settings-input" value={draft.kind} onChange={(e) => setDraft({ ...draft, kind: e.target.value })}>
              {/* fixed-list: the seven artifact kinds */}
              {ARTIFACT_KINDS.map((k) => <option key={k} value={k}>{k}</option>)}
            </select>
          </FormField>
          <FormField id="art-topic" label="Topic" note="optional" help="The project memory topic it belongs to.">
            <input id="art-topic" className="settings-input" value={draft.topic} placeholder="release-flow" onChange={(e) => setDraft({ ...draft, topic: e.target.value })} />
          </FormField>
        </FormGrid>
        <div className="drawer-pane form-fill">
          <label htmlFor="art-body" className="form-label">Text (Markdown)</label>
          <textarea id="art-body" className="drawer-textarea" value={draft.body} placeholder={'# Release plan\n\n1. Tag\n2. Build\n3. Publish'} onChange={(e) => setDraft({ ...draft, body: e.target.value })} />
        </div>
      </form>
    </Blade>
  );
}
