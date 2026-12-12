import { useCallback, useMemo, useState, type FormEvent } from 'react';
import { useActiveConnection } from '../activeConnection';
import { callTool } from '../api';
import Code from '../components/Code';
import { parseNote } from '../projectMemoryModel';
import { parseOverview, parseProposals, parseTopicView, parseTurns, shortTime, turnSummary, type Proposal, type TurnDigest } from '../intelModel';
import type { PageId } from '../pages';
import { useNavigation, useQuery, useToast } from '../store/hooks';
import { useSessionLinks, type SessionLinks } from '../useSessionLinks';
import Blade from '../ui/Blade';
import { FormField, FormFooter, FormGrid } from '../ui/Form';
import Icon from '../ui/Icon';
import { PlaceholderBar, RangeError, useRangeSource, useVirtualItems, useVirtualWindow, virtualAttrs } from '../ui/VirtualList';
import { rangeOf } from '../virtualModel';
import { PageCard, PageCardBody, PageEmpty, PageHero, PageShell, Skeleton } from '../ui/Layout';
import '../styles/pages/intel.css';

const TURNS_PAGE = 30;

/**
 * Project intelligence: per topic what ax knows (the note, memories, artifacts
 * and the turns about it), the memories ax proposes after a turn, and the
 * turns it kept. Everything lives in the project's `.ax/` folder, per person.
 */
export function IntelPage({ pages }: { pages: readonly PageId[] }) {
  const connection = useActiveConnection();
  const nav = useNavigation();
  const links = useSessionLinks(pages);
  const toast = useToast();
  const overview = useQuery('ax_intel', { action: 'overview' }, { maxAgeMs: 10_000 });
  const data = parseOverview(overview.result?.structuredContent);
  const proposalsQ = useQuery('ax_intel', { action: 'proposals', status: 'pending', limit: 200 }, { maxAgeMs: 10_000 });
  const proposals = parseProposals(proposalsQ.result?.structuredContent).proposals;
  const topics = useVirtualItems(data?.topics ?? [], 62);
  const pending = useVirtualItems(proposals, 96);
  const [editing, setEditing] = useState<Proposal | null>(null);
  const [busy, setBusy] = useState<string | null>(null);
  const [prompt, setPrompt] = useState('');
  const [preview, setPreview] = useState<string | null>(null);

  const refresh = useCallback(async () => {
    await Promise.all([overview.refetch(), proposalsQ.refetch()]);
  }, [overview, proposalsQ]);

  const act = async (p: Proposal, action: 'accept' | 'dismiss') => {
    setBusy(p.id);
    try {
      const result = await callTool(connection.id, 'ax_intel', { action, id: p.id });
      if (result.isError) throw new Error(result.text || 'The environment refused the change');
      toast('ok', result.text || (action === 'accept' ? 'Saved as a memory' : 'Dismissed'));
      await refresh();
    } catch (e) {
      toast('err', e instanceof Error ? e.message : String(e));
    } finally {
      setBusy(null);
    }
  };

  const showPreview = async (e: FormEvent) => {
    e.preventDefault();
    const result = await callTool(connection.id, 'ax_intel', { action: 'earlier_work', prompt });
    setPreview(result.text || 'Nothing earlier matches this prompt.');
  };

  const counts = data?.counts;
  return (
    <PageShell className="intel-page">
      <PageHero
        eyebrow="Persistent Memory"
        title="Project intelligence"
        subtitle="What ax knows per topic: the note, memories, artifacts and the turns about it. ax keeps every finished turn with a summary and proposes what to remember. Kept in .ax, outside git, per person."
      />
      <div className="intel-stats" data-testid="intel-stats">
        <Stat icon="symbol-namespace" label="Topics" value={counts?.topics} />
        <Stat icon="files" label="Artifacts" value={counts?.artifacts} onClick={pages.includes('memory-artifacts') ? () => nav.go('memory-artifacts') : undefined} />
        <Stat icon="history" label="Kept turns" value={counts?.turns} />
        <Stat icon="lightbulb" label="Proposed memories" value={counts?.pending} tone={counts?.pending ? 'accent' : undefined} />
      </div>

      <PageCard title="Proposed memories" description="After a turn, ax (or the agent) proposes decisions, fixes and conventions worth keeping. Accept saves one with its trigger; one that repeats a memory is merged into it."><PageCardBody>
        {proposalsQ.loading && !proposalsQ.result ? <Skeleton lines={3} /> : proposals.length === 0 ? (
          <PageEmpty title="Nothing to review">New proposals appear here after turns, when the local answer model is on or an agent calls ax_intel action=propose.</PageEmpty>
        ) : (
          <ul className="intel-proposals" data-testid="intel-proposals" {...pending.box}>
            {pending.shown.map((p) => (
              <li key={p.id}>
                <span className={`intel-kind-badge kind-${p.kind}`}>{p.kind}</span>
                <div className="intel-proposal-main">
                  <strong>{p.title}</strong>
                  <span className="intel-proposal-body">{p.body}</span>
                  <span className="hint">
                    {p.trigger && <><Icon name="key" /> {p.trigger} · </>}
                    {p.topic && <>topic {p.topic} · </>}
                    {p.origin === 'model' ? 'proposed by the answer model' : 'proposed by an agent'}
                    {p.sessionId && <> · <SessionChip links={links} session={p.sessionId} /></>}
                  </span>
                </div>
                <span className="notes-buttons">
                  <button type="button" className="btn btn-sm" disabled={busy !== null} onClick={() => void act(p, 'accept')}><Icon name="check" /> Accept</button>
                  <button type="button" className="btn btn-subtle btn-sm" disabled={busy !== null} onClick={() => setEditing(p)}><Icon name="edit" /> Edit</button>
                  <button type="button" className="btn btn-subtle btn-sm" disabled={busy !== null} onClick={() => void act(p, 'dismiss')}>Dismiss</button>
                </span>
              </li>
            ))}
          </ul>
        )}
      </PageCardBody></PageCard>

      <PageCard title="Topics" description="Every topic with a project note, an artifact or a proposal. Open one to see and edit what agents get about it."><PageCardBody>
        {overview.loading && !data ? <Skeleton lines={4} /> : overview.error ? <PageEmpty title="Project intelligence could not be read">{overview.error}</PageEmpty> : !data || data.topics.length === 0 ? (
          <PageEmpty title="No topics yet">A topic starts with a project note (Project memory) or an artifact filed under it.</PageEmpty>
        ) : (
          <ul className="intel-list" data-testid="intel-topics" {...topics.box}>
            {topics.shown.map((t) => (
              <li key={t.topic} className={nav.item === t.topic ? 'is-open' : ''}>
                <button type="button" className="intel-row intel-row--topic" onClick={() => nav.setItem(t.topic)} aria-label={`Open the topic ${t.topic}`}>
                  <span className="intel-row-icon"><Icon name="symbol-namespace" /></span>
                  <span className="intel-row-main"><strong>{t.topic}</strong><span className="hint">{t.description || (t.hasNote ? '(no description)' : 'No note yet')}</span></span>
                  <span className="hint">{t.hasNote ? 'note' : ''}</span>
                  <span className="hint">{t.artifacts ? `${t.artifacts} artifact(s)` : ''}</span>
                  <span className={t.pending ? 'intel-pending' : 'hint'}>{t.pending ? `${t.pending} to review` : ''}</span>
                  <span className="hint">{t.updated}</span>
                </button>
              </li>
            ))}
          </ul>
        )}
      </PageCardBody></PageCard>

      <RecentTurns links={links} />

      <PageCard title="What an agent gets" description="The Earlier work section a preflight with this prompt would show: turns, commits, decisions, the note and artifacts of its topic."><PageCardBody>
        <form className="filter-row" onSubmit={(e) => void showPreview(e)}>
          <div className="search-field search-field--grow">
            <Icon name="search" />
            <input type="search" className="search-input" aria-label="Prompt" placeholder="A request an agent might receive" value={prompt} onChange={(e) => setPrompt(e.target.value)} />
          </div>
          <button type="submit" className="btn btn-sm">Show</button>
        </form>
        {preview !== null && <Code className="intel-doc" language="text" text={preview} data-testid="intel-preview" />}
      </PageCardBody></PageCard>

      {nav.item && <TopicBlade topic={nav.item} links={links} pages={pages} onClose={() => nav.setItem(null)} onChanged={refresh} />}
      {editing && <ProposalBlade proposal={editing} onClose={() => setEditing(null)} onSaved={async () => { setEditing(null); await refresh(); }} />}
    </PageShell>
  );
}

function Stat({ icon, label, value, tone, onClick }: { icon: string; label: string; value: number | undefined; tone?: 'accent' | undefined; onClick?: (() => void) | undefined }) {
  const body = (
    <>
      <Icon name={icon} />
      <span className="intel-stat-value">{value ?? '–'}</span>
      <span className="intel-stat-label">{label}</span>
    </>
  );
  return onClick
    ? <button type="button" className={`intel-stat${tone ? ' is-accent' : ''}`} onClick={onClick}>{body}</button>
    : <div className={`intel-stat${tone ? ' is-accent' : ''}`}>{body}</div>;
}

function SessionChip({ links, session }: { links: SessionLinks; session: string }) {
  return (
    <button type="button" className="chip chip--button intel-session" title={`Open the session ${session}`} disabled={!links.canSession} onClick={() => links.toSession(session)}>
      <Icon name="comment-discussion" /> <span className="intel-session-name">{links.label(session)}</span>
    </button>
  );
}

function TurnRow({ turn, links }: { turn: TurnDigest; links: SessionLinks }) {
  return (
    <>
      <span className="hint intel-turn-time">{shortTime(turn.atMs)}</span>
      <div className="intel-turn-main">
        <span>{turnSummary(turn)}</span>
        <span className="hint">
          {turn.modelSummary ? <span className="intel-model-tag"><Icon name="sparkle" /> model summary</span> : null}
          {turn.commits.length > 0 && <> {turn.commits.length} commit(s)</>}
          {turn.files.length > 0 && <> · {turn.files.length} file(s)</>}
        </span>
      </div>
      <SessionChip links={links} session={turn.sessionId} />
    </>
  );
}

function RecentTurns({ links }: { links: SessionLinks }) {
  const connection = useActiveConnection();
  const [query, setQuery] = useState('');
  const args = useMemo(() => ({ action: 'turns', query: query.trim(), limit: TURNS_PAGE }), [query]);
  const first = useQuery('ax_intel', args, { maxAgeMs: 15_000 });
  const page = parseTurns(first.result?.structuredContent);
  // Every kept turn is one virtual list: only the window in view is read.
  const listKey = JSON.stringify(args);
  const seed = useMemo(() => (first.result && !first.result.isError ? { key: listKey, rows: page.turns, total: page.total } : null), [first.result, page, listKey]);
  const source = useRangeSource<TurnDigest>({
    key: listKey,
    pageSize: TURNS_PAGE,
    seed,
    enabled: first.result !== null && !first.result.isError,
    load: async (offset, limit) => {
      const result = await callTool(connection.id, 'ax_intel', { ...args, limit, offset });
      if (result.isError) throw new Error(result.text || 'The turns could not be read');
      const next = parseTurns(result.structuredContent);
      return { rows: next.turns, total: next.total };
    },
  });
  const count = source.total ?? page.total;
  const win = useVirtualWindow({ count, estimate: 64, measure: true, onRange: source.request, resetKey: listKey });
  return (
    <PageCard title="Kept turns" description={`Every finished turn with the summary ax wrote (the answer model's when it is on). ${page.total} kept.`}><PageCardBody>
      <form className="filter-row" onSubmit={(e) => e.preventDefault()}>
        <div className="search-field search-field--grow">
          <Icon name="search" />
          <input type="search" className="search-input" aria-label="Search turns" placeholder="Search requests and summaries" value={query} onChange={(e) => setQuery(e.target.value)} data-escape-clears />
        </div>
      </form>
      {first.loading && !first.result ? <Skeleton lines={4} /> : count === 0 ? (
        <PageEmpty title={query ? 'No turn matches' : 'No turns kept yet'}>{query ? 'Try other words.' : 'ax keeps each turn when it finishes (IDE hooks, ax turn finish, or the next preflight).'}</PageEmpty>
      ) : (
        <>
        <ul ref={win.scrollerRef as (el: HTMLUListElement | null) => void} className="intel-turns vlist" data-testid="intel-turns" {...virtualAttrs(source, win)}>
          <li ref={win.topRef} className="vlist-spacer" role="presentation" style={{ height: win.before }} />
          {/* virtual-list: only the kept turns in view */}
          {rangeOf(win.start, win.end).map((index) => {
            const t = source.row(index);
            if (!t) return <li key={`p${index}`} data-vindex={index} role="presentation"><PlaceholderBar width={60} /></li>;
            return <li key={t.turnId} data-vindex={index}><TurnRow turn={t} links={links} /></li>;
          })}
          <li className="vlist-spacer" role="presentation" style={{ height: win.after }} />
        </ul>
        <RangeError source={source} what="turns" />
        </>
      )}
    </PageCardBody></PageCard>
  );
}

function TopicBlade({ topic, links, pages, onClose, onChanged }: { topic: string; links: SessionLinks; pages: readonly PageId[]; onClose: () => void; onChanged: () => Promise<void> }) {
  const connection = useActiveConnection();
  const nav = useNavigation();
  const toast = useToast();
  const q = useQuery('ax_intel', { action: 'topic', topic }, { maxAgeMs: 5_000 });
  const view = parseTopicView(q.result?.structuredContent);
  const [draft, setDraft] = useState<{ description: string; body: string } | null>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const save = async (e: FormEvent) => {
    e.preventDefault();
    if (!draft) return;
    setBusy(true);
    setError(null);
    try {
      const result = await callTool(connection.id, 'ax_project_memory', { action: 'set', topic, body: draft.body, description: draft.description });
      if (result.isError || !parseNote(result.structuredContent)) throw new Error(result.text || 'The note was not saved');
      toast('ok', `Note ${topic} saved`);
      setDraft(null);
      await q.refetch();
      await onChanged();
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
    } finally {
      setBusy(false);
    }
  };

  const footer = draft
    ? <FormFooter problem={error} problemRole="alert" busy={busy} onCancel={() => setDraft(null)} form="topic-note" saveLabel="Save note" />
    : (
      <div className="intel-blade-actions">
        <span className="intel-spacer" />
        <button type="button" className="btn btn-sm" disabled={!view} onClick={() => setDraft({ description: view?.note?.description ?? '', body: view?.note?.body ?? '' })}>
          <Icon name="edit" /> {view?.note ? 'Edit note' : 'Write note'}
        </button>
      </div>
    );

  return (
    <Blade title={topic} subtitle={`Topic · .ax/memory/${topic}.md`} onClose={onClose} footer={footer} width="lg">
      {!view ? (q.error ? <PageEmpty title="The topic could not be read">{q.error}</PageEmpty> : <Skeleton lines={10} />) : draft ? (
        <form id="topic-note" className="edit-form drawer-editor" onSubmit={(e) => void save(e)}>
          <FormGrid cols={1}>
            <FormField id="topic-description" label="Description" help="The line in the project memory index.">
              <input id="topic-description" className="settings-input" value={draft.description} autoFocus onChange={(e) => setDraft({ ...draft, description: e.target.value })} />
            </FormField>
          </FormGrid>
          <div className="drawer-pane form-fill">
            <label htmlFor="topic-body" className="form-label">Note (Markdown)</label>
            <textarea id="topic-body" className="drawer-textarea" value={draft.body} onChange={(e) => setDraft({ ...draft, body: e.target.value })} />
          </div>
        </form>
      ) : (
        <div className="intel-blade drawer-scroll intel-topic">
          <section>
            <h3><Icon name="notebook" /> Note</h3>
            {view.note ? <Code className="intel-doc" language="markdown" text={view.note.body} data-testid="topic-note" /> : <p className="hint">No note for this topic yet. Write one: every preflight about it shows the note.</p>}
          </section>
          <section>
            <h3><Icon name="database" /> Memories <span className="hint">{view.memories.length}</span></h3>
            {view.memories.length === 0 ? <p className="hint">No memory names this topic in its title or tags.</p> : (
              <ul className="intel-mini">
                {/* fixed-list: at most 30 memories of one topic */}
                {view.memories.map((m) => (
                  <li key={m.id}>
                    <span className={`intel-kind-badge kind-${m.kind}`}>{m.kind}</span>
                    <button type="button" className="link-button" disabled={!links.canVault} onClick={() => links.toMemory(m.id)}>{m.title}</button>
                  </li>
                ))}
              </ul>
            )}
          </section>
          <section>
            <h3><Icon name="files" /> Artifacts <span className="hint">{view.artifacts.length}</span></h3>
            {view.artifacts.length === 0 ? <p className="hint">No artifact is filed under this topic.</p> : (
              <ul className="intel-mini">
                {/* fixed-list: the artifacts of one topic */}
                {view.artifacts.map((a) => (
                  <li key={a.slug}>
                    <span className={`intel-kind-badge kind-${a.kind}`}>{a.kind}</span>
                    <button type="button" className="link-button" disabled={!pages.includes('memory-artifacts')} onClick={() => nav.go('memory-artifacts', a.slug)}>{a.title}</button>
                    <span className="hint">v{a.latest} · {shortTime(a.updated)}</span>
                  </li>
                ))}
              </ul>
            )}
          </section>
          <section>
            <h3><Icon name="history" /> Recent turns <span className="hint">{view.turns.length}</span></h3>
            {view.turns.length === 0 ? <p className="hint">No kept turn is about this topic yet.</p> : (
              <ul className="intel-turns">
                {/* fixed-list: the newest 20 turns of one topic */}
                {view.turns.map((t) => <li key={t.turnId}><TurnRow turn={t} links={links} /></li>)}
              </ul>
            )}
          </section>
        </div>
      )}
    </Blade>
  );
}

function ProposalBlade({ proposal, onClose, onSaved }: { proposal: Proposal; onClose: () => void; onSaved: () => Promise<void> }) {
  const connection = useActiveConnection();
  const [draft, setDraft] = useState({ title: proposal.title, body: proposal.body, trigger: proposal.trigger, topic: proposal.topic });
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const save = async (e: FormEvent) => {
    e.preventDefault();
    setBusy(true);
    setError(null);
    try {
      const result = await callTool(connection.id, 'ax_intel', { action: 'edit', id: proposal.id, ...draft });
      if (result.isError) throw new Error(result.text || 'The proposal was not changed');
      await onSaved();
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
    } finally {
      setBusy(false);
    }
  };
  return (
    <Blade title="Edit proposal" subtitle={`${proposal.kind} · ${proposal.id}`} onClose={onClose}
      footer={<FormFooter problem={error} problemRole="alert" busy={busy} onCancel={onClose} form="proposal-editor" saveLabel="Save" />}>
      <form id="proposal-editor" className="edit-form drawer-editor" onSubmit={(e) => void save(e)}>
        <FormGrid>
          <FormField id="prop-title" label="Title" wide>
            <input id="prop-title" className="settings-input" value={draft.title} autoFocus onChange={(e) => setDraft({ ...draft, title: e.target.value })} />
          </FormField>
          <FormField id="prop-trigger" label="Trigger" help="The name an agent fetches it by (ax_recall cue).">
            <input id="prop-trigger" className="settings-input mono" value={draft.trigger} onChange={(e) => setDraft({ ...draft, trigger: e.target.value })} />
          </FormField>
          <FormField id="prop-topic" label="Topic" note="optional" help="Accepting adds a dated line to this note.">
            <input id="prop-topic" className="settings-input" value={draft.topic} onChange={(e) => setDraft({ ...draft, topic: e.target.value })} />
          </FormField>
        </FormGrid>
        <div className="drawer-pane form-fill">
          <label htmlFor="prop-body" className="form-label">Text</label>
          <textarea id="prop-body" className="drawer-textarea" value={draft.body} onChange={(e) => setDraft({ ...draft, body: e.target.value })} />
        </div>
      </form>
    </Blade>
  );
}
