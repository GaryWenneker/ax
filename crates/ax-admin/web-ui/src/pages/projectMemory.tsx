import { useMemo, useState } from 'react';
import { useActiveConnection } from '../activeConnection';
import { callTool } from '../api';
import Code from '../components/Code';
import { parseNoteList, parseNote, type NoteSummary } from '../projectMemoryModel';
import { useQuery } from '../store/hooks';
import { useGrowing } from '../ui/InfiniteScroll';
import Icon from '../ui/Icon';
import { PageCard, PageEmpty, PageHero, PageShell, Skeleton } from '../ui/Layout';
import '../styles/pages/history.css';

/**
 * Project memory: the short index and one note per topic in `.agents/memory/`,
 * which every preflight shows (the notes the prompt is about, within a budget).
 * Read, write and remove notes; decisions stored with a topic add a dated line.
 */
export function ProjectMemoryPage() {
  const connection = useActiveConnection();
  const list = useQuery('ax_project_memory', { action: 'list' }, { maxAgeMs: 10_000 });
  const parsed = parseNoteList(list.result?.structuredContent);
  const notes = parsed?.notes ?? [];
  const grow = useGrowing(notes, 'notes');
  const [open, setOpen] = useState<string | null>(null);
  const [editing, setEditing] = useState<{ topic: string; description: string; body: string; isNew: boolean } | null>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [prompt, setPrompt] = useState('');
  const [preview, setPreview] = useState<string | null>(null);

  const run = async (args: Record<string, unknown>) => {
    setBusy(true);
    setError(null);
    try {
      const result = await callTool(connection.id, 'ax_project_memory', args);
      if (result.isError) throw new Error(result.text || 'The environment refused the change');
      await list.refetch();
      return result;
    } catch (e) {
      setError(e instanceof Error ? e.message : String(e));
      return null;
    } finally {
      setBusy(false);
    }
  };

  const startEdit = async (note: NoteSummary) => {
    const result = await callTool(connection.id, 'ax_project_memory', { action: 'get', topic: note.topic });
    const full = parseNote(result.structuredContent);
    setEditing({ topic: note.topic, description: full?.description ?? note.description, body: full?.body ?? '', isNew: false });
  };

  const save = async () => {
    if (!editing) return;
    const done = await run({ action: 'set', topic: editing.topic, body: editing.body, description: editing.description });
    if (done) { setEditing(null); setOpen(editing.topic); }
  };

  const remove = async (topic: string) => {
    if (!window.confirm(`Delete the project memory note "${topic}"? It is removed from .agents/memory.`)) return;
    await run({ action: 'delete', topic });
    if (open === topic) setOpen(null);
  };

  const showPreview = async () => {
    const result = await callTool(connection.id, 'ax_project_memory', { action: 'preflight', prompt });
    setPreview(result.text);
  };

  const budget = parsed?.budgetChars ?? 0;
  // The folder relative to the project: the full path says little and runs long.
  const folder = '.agents/memory';
  const total = useMemo(() => notes.reduce((n, note) => n + note.chars, 0), [notes]);

  return (
    <PageShell className="history-page">
      <PageHero
        eyebrow="Persistent Memory"
        title="Project memory"
        subtitle="A short index and one note per topic that every agent reads at the start of a chat. Kept as Markdown in the project, so the team shares it through git."
        actions={<button type="button" className="btn btn-sm" onClick={() => setEditing({ topic: '', description: '', body: '', isNew: true })}><Icon name="add" /> New note</button>}
      />
      {error && <PageCard><PageEmpty title="The change was not saved">{error}</PageEmpty></PageCard>}
      {editing && (
        <PageCard title={editing.isNew ? 'New note' : `Edit ${editing.topic}`} description="The description is the line in the index. Decisions stored with this topic (ax remember --topic) add a dated line.">
          <div className="notes-editor">
            <label>Topic<input value={editing.topic} disabled={!editing.isNew} placeholder="release-flow" onChange={(e) => setEditing({ ...editing, topic: e.target.value })} /></label>
            <label>Description<input value={editing.description} placeholder="One line on what the note holds" onChange={(e) => setEditing({ ...editing, description: e.target.value })} /></label>
            <label>Note<textarea rows={14} value={editing.body} onChange={(e) => setEditing({ ...editing, body: e.target.value })} /></label>
            <div className="history-actions">
              <button type="button" className="btn btn-sm" disabled={busy || !editing.topic.trim() || !editing.body.trim()} onClick={() => void save()}>Save</button>
              <button type="button" className="btn btn-subtle btn-sm" onClick={() => setEditing(null)}>Cancel</button>
              <span className="hint">{editing.body.length} characters</span>
            </div>
          </div>
        </PageCard>
      )}
      <PageCard title="Index" description={`${notes.length} note(s), ${total} characters, in ${folder}. A preflight shows the index and the notes a prompt is about within ${budget} characters, and names the notes it leaves out.`}>
        {list.loading ? <Skeleton lines={4} /> : list.error ? <PageEmpty title="Project memory could not be read">{list.error}</PageEmpty> : notes.length === 0 ? (
          <PageEmpty title="No project memory yet">Add a note for what every chat should know: how to release, where things run, decisions that hold.</PageEmpty>
        ) : (
          <ul className="notes-list" data-testid="project-notes">
            {grow.grown.map((note) => (
              <li key={note.topic}>
                <button type="button" className="notes-topic" aria-expanded={open === note.topic} onClick={() => setOpen(open === note.topic ? null : note.topic)}>
                  <Icon name="notebook" /> <strong>{note.topic}</strong>
                </button>
                <span className="notes-description">{note.description || '(no description)'}</span>
                <span className="hint">updated {note.updated || 'never'} · {note.chars} chars</span>
                <span className="notes-buttons">
                  <button type="button" className="btn btn-subtle btn-sm" onClick={() => void startEdit(note)}>Edit</button>
                  <button type="button" className="btn btn-subtle btn-sm" onClick={() => void remove(note.topic)}>Delete</button>
                </span>
                {open === note.topic && <NoteBody topic={note.topic} />}
              </li>
            ))}
          </ul>
        )}
        {grow.end}
      </PageCard>
      <PageCard title="What an agent gets" description="The project memory block a preflight with this prompt would show.">
        <form className="filter-row" onSubmit={(e) => { e.preventDefault(); void showPreview(); }}>
          <div className="search-field search-field--grow">
            <Icon name="search" />
            <input type="search" className="search-input" aria-label="Prompt" placeholder="A request an agent might receive" value={prompt} onChange={(e) => setPrompt(e.target.value)} />
          </div>
          <button type="submit" className="btn btn-sm">Show</button>
        </form>
        {preview !== null && <Code className="history-recall" language="markdown" text={preview} data-testid="notes-preview" />}
      </PageCard>
    </PageShell>
  );
}

function NoteBody({ topic }: { topic: string }) {
  const q = useQuery('ax_project_memory', { action: 'get', topic }, { maxAgeMs: 5_000 });
  const note = parseNote(q.result?.structuredContent);
  if (q.loading) return <Skeleton lines={3} />;
  if (!note) return <PageEmpty title="The note could not be read">{q.error ?? ''}</PageEmpty>;
  return <Code className="history-recall notes-body" language="markdown" text={note.body} />;
}
