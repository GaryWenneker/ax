import { useEffect, useMemo, useState } from 'react';
import { useActiveConnection } from '../activeConnection';
import { callTool } from '../api';
import Code from '../components/Code';
import { Cites } from '../components/GroundedAnswer';
import CodeEditor from '../components/CodeEditor';
import ConfirmDialog from '../components/ConfirmDialog';
import Markdown from '../components/Markdown';
import { useModelReply } from '../components/ModelAnswer';
import { checkAnswer } from '../groundedAnswer';
import { parseModelAnswer, validModelLines } from '../historyEvidence';
import { UI_LOCALE } from '../locale';
import {
  askedNotes, budgetUse, explainPicks, filterNotes, indexChars, isNoteQuestion, noteEvidence, noteFacts, parseNote, parseNoteList, parsePreflight,
  picksEvidence, picksEvidenceText, questionLang, type NoteSummary, type PreflightPreview,
} from '../projectMemoryModel';
import { useQuery, useToast } from '../store/hooks';
import Blade from '../ui/Blade';
import Icon from '../ui/Icon';
import { useGrowing } from '../ui/InfiniteScroll';
import { PageCard, PageEmpty, PageHero, PageShell, Skeleton } from '../ui/Layout';
import Thinking from '../ui/Thinking';
import '../styles/answer.css';
import '../styles/pages/projectMemory.css';

const count = (n: number) => n.toLocaleString(UI_LOCALE);

type Open = { kind: 'view'; topic: string } | { kind: 'edit'; topic: string } | { kind: 'new' } | null;

/**
 * Project memory: the index and one note per topic in `.ax/memory/`, which every
 * preflight shows (the notes the prompt is about, within a budget). Notes are
 * per person and stay out of git. A note opens in a blade, rendered; it is
 * edited or written there too.
 */
export function ProjectMemoryPage() {
  const list = useQuery('ax_project_memory', { action: 'list' }, { maxAgeMs: 10_000 });
  const parsed = parseNoteList(list.result?.structuredContent);
  const notes = useMemo(() => parsed?.notes ?? [], [parsed]);
  const indexMarkdown = list.result && !list.result.isError ? list.result.text : '';
  const [filter, setFilter] = useState('');
  // A question in the box asks the memory: the notes come from the preflight choice, not from the words.
  const question = useSettled(isNoteQuestion(filter) ? filter.trim() : '', 600);
  const ask = useQuery('ax_project_memory', question ? { action: 'preflight', prompt: question } : null, { maxAgeMs: 10_000 });
  const asked = question ? parsePreflight(ask.result?.structuredContent) : null;
  const shown = useMemo(() => {
    if (!asked) return filterNotes(notes, filter);
    const byTopic = new Map(notes.map((n) => [n.topic, n]));
    return askedNotes(asked.picks).map((p) => byTopic.get(p.topic)).filter((n): n is NoteSummary => Boolean(n));
  }, [notes, filter, asked]);
  const grow = useGrowing(shown, 'notes');
  const [open, setOpen] = useState<Open>(null);
  const budget = parsed?.budgetChars || 6000;
  const total = useMemo(() => notes.reduce((n, note) => n + note.chars, 0), [notes]);
  const always = useMemo(() => indexChars(notes), [notes]);
  const meter = budgetUse(always, budget);
  const latest = useMemo(() => notes.map((n) => n.updated).filter(Boolean).sort().at(-1) ?? null, [notes]);

  return (
    <PageShell className="pm-page">
      <PageHero
        eyebrow="Persistent Memory"
        title="Project memory"
        subtitle="A short index and one note per topic that every agent reads at the start of a chat in this project. The notes are Markdown in .ax/memory: yours, on this machine, outside git."
        actions={<button type="button" className="btn btn-sm" onClick={() => setOpen({ kind: 'new' })} data-testid="pm-new"><Icon name="add" /> New note</button>}
      />
      <section className="pm-stats" aria-label="Project memory in numbers" data-testid="pm-stats">
        <div className="pm-stat"><span className="pm-stat-value">{count(notes.length)}</span><span className="pm-stat-label">{notes.length === 1 ? 'note' : 'notes'}</span></div>
        <div className="pm-stat"><span className="pm-stat-value">{count(total)}</span><span className="pm-stat-label">characters in notes</span></div>
        <div className="pm-stat"><span className="pm-stat-value">{latest ?? '—'}</span><span className="pm-stat-label">last updated</span></div>
        <div className="pm-stat pm-stat--meter">
          <div className="pm-meter-head">
            <span className="pm-stat-label">Index in every preflight</span>
            <span className="pm-meter-nums"><strong>{count(meter.used)}</strong> of {count(meter.budget)} characters</span>
          </div>
          <div className={`pm-meter pm-meter--${meter.tone}`} role="meter" aria-label="Preflight budget used by the index" aria-valuemin={0} aria-valuemax={meter.budget} aria-valuenow={meter.used}>
            <span style={{ width: `${Math.max(meter.share * 100, meter.used > 0 ? 1 : 0)}%` }} />
          </div>
          <span className="hint">The rest of the {count(budget)} goes to the notes a prompt is about.</span>
        </div>
      </section>

      <PageCard
        className="pm-notes"
        title="Notes"
        description="One per topic. Click a note to read it; decisions stored with a topic (ax remember --topic) add a dated line."
        actions={notes.length > 0 ? (
          <div className="search-field pm-filter">
            <Icon name="search" />
            <input type="search" className="search-input" aria-label="Filter notes" placeholder="Filter, or ask a question" value={filter} onChange={(e) => setFilter(e.target.value)} />
          </div>
        ) : undefined}
      >
        {list.loading && !parsed ? <Skeleton lines={4} /> : list.error ? <PageEmpty title="Project memory could not be read">{list.error}</PageEmpty> : notes.length === 0 ? (
          <PageEmpty title="No project memory yet">Add a note for what every chat should know: how to release, where things run, decisions that hold.</PageEmpty>
        ) : question && !asked ? <Skeleton lines={3} /> : shown.length === 0 ? (
          asked ? <PageEmpty title="Nothing found in the notes">No note is about “{question}”.</PageEmpty>
            : <PageEmpty title="No note matches">No topic or description holds “{filter}”.</PageEmpty>
        ) : (
          <>
          {asked && <MemoryAnswer key={question} question={question} preview={asked} onOpen={(topic) => setOpen({ kind: 'view', topic })} />}
          <ul className="pm-list" data-testid="project-notes">
            {grow.grown.map((note) => <NoteRow key={note.topic} note={note} budget={budget} onOpen={() => setOpen({ kind: 'view', topic: note.topic })} />)}
          </ul>
          </>
        )}
        {grow.end}
      </PageCard>

      {indexMarkdown && notes.length > 0 && (
        <details className="pm-index card" data-testid="pm-index">
          <summary><Icon name="chevron-right" className="pm-chev" /><span className="pm-index-title">MEMORY.md</span><span className="hint">The index ax writes from the notes: what every preflight starts with.</span></summary>
          <div className="pm-index-body"><Markdown text={indexMarkdown} /></div>
        </details>
      )}

      <AgentPreview />

      {open?.kind === 'view' && <NoteBlade topic={open.topic} onEdit={() => setOpen({ kind: 'edit', topic: open.topic })} onClose={() => setOpen(null)} onDeleted={() => { setOpen(null); void list.refetch(); }} />}
      {(open?.kind === 'edit' || open?.kind === 'new') && (
        <NoteEditor topic={open.kind === 'edit' ? open.topic : null} onClose={() => setOpen(open.kind === 'edit' ? { kind: 'view', topic: open.topic } : null)} onSaved={(topic) => { void list.refetch(); setOpen({ kind: 'view', topic }); }} />
      )}
    </PageShell>
  );
}

function NoteRow({ note, budget, onOpen }: { note: NoteSummary; budget: number; onOpen: () => void }) {
  const share = budget > 0 ? note.chars / budget : 0;
  return (
    <li>
      <button type="button" className="pm-row" onClick={onOpen} data-testid="pm-note" title={`Open ${note.topic}`}>
        <Icon name="notebook" className="pm-row-icon" />
        <span className="pm-row-main">
          <span className="pm-topic mono">{note.topic}</span>
          <span className="pm-desc">{note.description || <em className="hint">No description</em>}</span>
        </span>
        <span className="pm-row-meta">
          <span className={`pm-size${share > 0.5 ? ' pm-size--big' : ''}`} title={`${count(note.chars)} characters, ${Math.round(share * 100)}% of the preflight budget`}>{count(note.chars)} chars</span>
          <span className="pm-updated">{note.updated ? `updated ${note.updated}` : 'never updated'}</span>
          <Icon name="chevron-right" className="pm-row-go" />
        </span>
      </button>
    </li>
  );
}

function NoteBlade({ topic, onEdit, onClose, onDeleted }: { topic: string; onEdit: () => void; onClose: () => void; onDeleted: () => void }) {
  const connection = useActiveConnection();
  const toast = useToast();
  const q = useQuery('ax_project_memory', { action: 'get', topic }, { maxAgeMs: 5_000 });
  const note = parseNote(q.result?.structuredContent);
  const [confirm, setConfirm] = useState(false);
  const [busy, setBusy] = useState(false);
  const remove = async () => {
    setBusy(true);
    try {
      const r = await callTool(connection.id, 'ax_project_memory', { action: 'delete', topic });
      if (r.isError) throw new Error(r.text || 'The note was not deleted');
      toast('ok', `Deleted the note “${topic}”.`);
      onDeleted();
    } catch (e) {
      toast('err', e instanceof Error ? e.message : String(e));
    } finally {
      setBusy(false);
      setConfirm(false);
    }
  };
  return (
    <Blade
      title={topic}
      subtitle={note ? note.description || 'No description' : 'Project memory note'}
      meta={note ? <><span className="chip mono">.ax/memory/{note.topic}.md</span><span className="chip">{count(note.chars)} chars</span>{note.updated && <span className="chip">updated {note.updated}</span>}</> : undefined}
      onClose={onClose}
      testId="pm-note-blade"
      footer={(close) => (
        <div className="blade-foot">
          <button type="button" className="btn btn-danger-subtle btn-sm" onClick={() => setConfirm(true)} disabled={!note}><Icon name="trash" /> Delete</button>
          <span className="pm-spacer" />
          <button type="button" className="btn btn-subtle btn-sm" onClick={close}>Close</button>
          <button type="button" className="btn btn-sm" onClick={onEdit} disabled={!note} data-testid="pm-edit"><Icon name="edit" /> Edit</button>
        </div>
      )}
    >
      <div className="pm-blade-body">
        {q.loading && !note ? <Skeleton lines={6} /> : !note ? <PageEmpty title="The note could not be read">{q.error ?? ''}</PageEmpty> : (
          <div className="pm-note-text"><Markdown text={note.body} /></div>
        )}
      </div>
      {confirm && (
        <ConfirmDialog title={`Delete “${topic}”?`} message={`The note is removed from .ax/memory and from the index; agents no longer get it. It is not in git, so it cannot be restored.`} confirmLabel="Delete note" busy={busy} onConfirm={() => void remove()} onCancel={() => setConfirm(false)} />
      )}
    </Blade>
  );
}

function NoteEditor({ topic, onClose, onSaved }: { topic: string | null; onClose: () => void; onSaved: (topic: string) => void }) {
  const connection = useActiveConnection();
  const toast = useToast();
  const q = useQuery('ax_project_memory', topic ? { action: 'get', topic } : null, { maxAgeMs: 5_000 });
  const note = parseNote(q.result?.structuredContent);
  const [draft, setDraft] = useState<{ topic: string; description: string; body: string } | null>(topic ? null : { topic: '', description: '', body: '' });
  const value = draft ?? (note ? { topic: note.topic, description: note.description, body: note.body } : null);
  const dirty = draft !== null && (topic === null ? Boolean(draft.topic || draft.description || draft.body) : draft.body !== note?.body || draft.description !== note?.description);
  const [busy, setBusy] = useState(false);
  const save = async () => {
    if (!value) return;
    setBusy(true);
    try {
      const r = await callTool(connection.id, 'ax_project_memory', { action: 'set', topic: value.topic, description: value.description, body: value.body });
      if (r.isError) throw new Error(r.text || 'The note was not saved');
      const saved = parseNote(r.structuredContent)?.topic ?? value.topic;
      toast('ok', `Saved the note “${saved}”.`);
      onSaved(saved);
    } catch (e) {
      toast('err', e instanceof Error ? e.message : String(e));
    } finally {
      setBusy(false);
    }
  };
  return (
    <Blade
      title={topic ? `Edit ${topic}` : 'New note'}
      subtitle="The description is the note's line in the index."
      dirty={dirty}
      busy={busy}
      what="this note"
      width="lg"
      onClose={onClose}
      testId="pm-editor"
      footer={(close) => (
        <div className="blade-foot">
          <span className="hint">{value ? `${count(value.body.length)} characters` : ''}</span>
          <span className="pm-spacer" />
          <button type="button" className="btn btn-subtle btn-sm" onClick={close}>Cancel</button>
          <button type="button" className="btn btn-sm" disabled={busy || !value || !value.topic.trim() || !value.body.trim()} onClick={() => void save()}>{busy ? 'Saving…' : 'Save'}</button>
        </div>
      )}
    >
      <div className="pm-blade-body pm-form">
        {!value ? <Skeleton lines={6} /> : (
          <>
            <label className="pm-field">Topic<input value={value.topic} disabled={topic !== null} placeholder="release-flow" onChange={(e) => setDraft({ ...value, topic: e.target.value })} /></label>
            <label className="pm-field">Description<input value={value.description} placeholder="One line on what the note holds" onChange={(e) => setDraft({ ...value, description: e.target.value })} /></label>
            <label className="pm-field pm-field--grow">Note (Markdown)<CodeEditor value={value.body} language="markdown" rows={18} onChange={(body) => setDraft({ ...value, body })} aria-label="Note" /></label>
          </>
        )}
      </div>
    </Blade>
  );
}

/**
 * What an agent gets for a prompt: the exact project memory block of its
 * preflight, why each note is in or out, and, with an answer model on, that
 * explanation in words, checked against the same picks.
 */
function AgentPreview() {
  const connection = useActiveConnection();
  const [prompt, setPrompt] = useState('');
  const [asked, setAsked] = useState<{ prompt: string; preview: PreflightPreview } | null>(null);
  const [busy, setBusy] = useState(false);
  const show = async () => {
    setBusy(true);
    try {
      const r = await callTool(connection.id, 'ax_project_memory', { action: 'preflight', prompt });
      const preview = parsePreflight(r.structuredContent);
      if (preview) setAsked({ prompt, preview });
    } finally {
      setBusy(false);
    }
  };
  return (
    <PageCard className="pm-preview" title="What an agent gets" description="The project memory block a preflight with this prompt shows, exactly, and why each note is in it or not.">
      <div className="card-body">
      <form className="pm-preview-form" onSubmit={(e) => { e.preventDefault(); void show(); }}>
        <div className="search-field search-field--grow">
          <Icon name="comment" />
          <input type="search" className="search-input" aria-label="Prompt" placeholder="A request an agent might receive, such as: fix the blade in the admin" value={prompt} onChange={(e) => setPrompt(e.target.value)} />
        </div>
        <button type="submit" className="btn btn-sm" disabled={busy}>Show</button>
      </form>
      {asked && <PreviewResult key={asked.prompt} prompt={asked.prompt} preview={asked.preview} />}
      </div>
    </PageCard>
  );
}

function PreviewResult({ prompt, preview }: { prompt: string; preview: PreflightPreview }) {
  const { block, budgetChars, picks } = preview;
  const meter = budgetUse(block.length, budgetChars);
  const lines = explainPicks(picks, budgetChars);
  const question = `Explain in two or three bullets why these project memory notes are or are not given to an agent for the prompt "${prompt}".`;
  const model = useModelReply(question, picks.length > 0, picksEvidence(prompt, picks, budgetChars), null);
  const checked = useMemo(() => (model.phase === 'done' && model.text ? checkAnswer(model.text, picksEvidenceText(prompt, picks, budgetChars), prompt, 'en') : null), [model.phase, model.text, prompt, picks, budgetChars]);
  return (
    <div className="pm-preview-result" data-testid="notes-preview">
      <div className="pm-preview-head">
        <span className="pm-stat-label">Block</span>
        <span className="pm-meter-nums"><strong>{count(block.length)}</strong> of {count(budgetChars)} characters</span>
        <div className={`pm-meter pm-meter--${meter.tone} pm-meter--inline`} role="meter" aria-label="Preflight budget used by this block" aria-valuemin={0} aria-valuemax={budgetChars} aria-valuenow={block.length}><span style={{ width: `${meter.share * 100}%` }} /></div>
      </div>
      <Code className="pm-block" language="markdown" text={block || 'No project memory yet.'} />
      {picks.length > 0 && (
        <div className="pm-why" data-testid="pm-why">
          <h3 className="pm-why-title">Why these notes</h3>
          {model.phase === 'thinking' || model.phase === 'streaming' ? <Thinking label="ax's model is explaining" />
            : checked && !checked.empty ? (
              <div className="pm-why-model" data-testid="pm-why-model"><Markdown text={checked.text.replace(/\s*\[\d+(?:,\s*\d+)*\]/g, '')} /><p className="hint"><Icon name="sparkle" /> Worded by ax's local model, checked against the picks below{checked.dropped > 0 ? `; ${checked.dropped} line(s) it could not back were left out` : ''}.</p></div>
            ) : null}
          <ul className="pm-picks">
            {/* fixed-list: one line per note of the project, a handful */}
            {picks.map((p, i) => (
              <li key={p.topic} className={`pm-pick pm-pick--${p.reason}`}>
                <span className="pm-pick-badge">{p.reason === 'match' ? 'shown' : p.reason === 'over_budget' ? 'left out' : 'index only'}</span>
                <span>{lines[i]}</span>
              </li>
            ))}
          </ul>
        </div>
      )}
    </div>
  );
}

/** The value once it has not changed for a while, so typing does not ask on every key. */
function useSettled(value: string, ms: number): string {
  const [settled, setSettled] = useState(value);
  useEffect(() => {
    if (!value) { setSettled(''); return undefined; }
    const t = window.setTimeout(() => setSettled(value), ms);
    return () => window.clearTimeout(t);
  }, [value, ms]);
  return settled;
}

/**
 * A short answer from ax's local model, made only from the lines of the notes
 * the preflight picks for the question. checkAnswer drops every line it cannot
 * back with those lines (an invented note, a name or number not in them); each
 * kept line cites the note lines it came from. Without a model, nothing shows
 * here and the matching notes below are the answer.
 */
function MemoryAnswer({ question, preview, onOpen }: { question: string; preview: PreflightPreview; onOpen: (topic: string) => void }) {
  const facts = useMemo(() => noteFacts(preview.block, preview.picks), [preview]);
  const lang = questionLang(question);
  const evidence = useMemo(() => noteEvidence(question, facts), [question, facts]);
  const model = useModelReply(question, facts.length > 0, evidence.history, null);
  const lines = useMemo(() => {
    if (model.phase !== 'done' || !model.text) return null;
    const checked = checkAnswer(model.text, evidence.text, question, lang);
    if (checked.empty) return null;
    const parsed = validModelLines(parseModelAnswer(checked.text, facts.length));
    return parsed ? { lines: parsed, dropped: checked.dropped } : null;
  }, [model.phase, model.text, evidence.text, question, lang, facts.length]);
  if (facts.length === 0 || model.phase === 'none' || model.phase === 'failed' || model.phase === 'checking') return null;
  if (model.phase === 'thinking' || model.phase === 'streaming') return <div className="pm-answer"><Thinking label="ax's model is reading the notes" /></div>;
  if (!lines) return null;
  const cite = (n: number) => { const f = facts[n - 1]; if (f) onOpen(f.topic); };
  const cited = [...new Set(lines.lines.flatMap((l) => l.cites))].sort((a, b) => a - b);
  return (
    <div className="pm-answer" data-testid="pm-answer">
      {/* fixed-list: the one or two intro lines of a short answer */}
      {lines.lines.filter((l) => !l.bullet).map((l, i) => <p key={`p${i}`} className="pm-answer-intro">{l.text}<Cites cites={l.cites} onCite={cite} /></p>)}
      <ul className="pm-answer-items">
        {/* fixed-list: a short answer, a handful of lines */}
        {lines.lines.filter((l) => l.bullet).map((l, i) => <li key={i}>{l.text}<Cites cites={l.cites} onCite={cite} /></li>)}
      </ul>
      <ol className="pm-answer-sources" aria-label="Sources">
        {/* fixed-list: the note lines this answer cites */}
        {cited.map((n) => {
          const f = facts[n - 1]!;
          return (
            <li key={n} value={n}>
              <button type="button" className="pm-source" onClick={() => onOpen(f.topic)} title={`Open note ${f.topic}`}>
                <span className="ga-cite">{n}</span><span className="pm-source-topic">{f.topic}{f.section ? ` › ${f.section}` : ''}</span><span className="pm-source-text">{f.text}</span>
              </button>
            </li>
          );
        })}
      </ol>
      <p className="hint"><Icon name="sparkle" /> Worded by ax's local model, only from the notes below{lines.dropped > 0 ? `; ${lines.dropped} line(s) without a source were left out` : ''}.</p>
    </div>
  );
}
