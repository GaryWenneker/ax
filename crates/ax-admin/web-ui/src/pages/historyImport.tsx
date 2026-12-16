import { useCallback, useEffect, useId, useMemo, useRef, useState, type ChangeEvent } from 'react';
import { useActiveConnection } from '../activeConnection';
import { callTool } from '../api';
import Code from '../components/Code';
import ModalShell from '../graph/ModalShell';
import {
  exportProblem, jobFraction, jobLine, parseImportReport, parseJob, parsePreviewPage, parseSources, parseUnassigned, previewPlace, reportLines,
  vendorDetail, vendorHeadline, type ImportJob, type ImportReport, type PreviewRow, type SourcesReport, type Unassigned,
} from '../historyImportModel';
import { UI_LOCALE } from '../locale';
import { ago } from '../memoryModel';
import Dialog from '../ui/Dialog';
import { PlaceholderBar, RangeError, useRangeSource, useVirtualItems, useVirtualWindow, virtualAttrs } from '../ui/VirtualList';
import { rangeOf } from '../virtualModel';

type Call = (args: Record<string, unknown>) => Promise<unknown>;

/** How often a running import is asked how far it is. */
const POLL_MS = 700;
/** Preview rows read per call. */
const PREVIEW_PAGE = 100;

/** Follow a job until it is done or failed; `onStep` hears every state. */
async function follow(call: Call, first: ImportJob, onStep: (job: ImportJob) => void, alive: () => boolean): Promise<ImportJob> {
  let job = first;
  onStep(job);
  while (job.status === 'running' && alive()) {
    await new Promise((resolve) => window.setTimeout(resolve, POLL_MS));
    const next = parseJob(await call({ action: 'import_status', jobId: job.jobId }));
    if (!next) throw new Error('The answer was not an import status.');
    job = next;
    onStep(job);
  }
  return job;
}

/** A finished dry run and the first page of its rows (the list starts from them). */
interface Preview { job: ImportJob; first: { rows: PreviewRow[]; total: number } }

/** The chats a dry run found, one virtual list: only the rows in view are read. */
function PreviewModal({ call, preview, onClose, onImport, busy }: { call: Call; preview: Preview; onClose: () => void; onImport: () => void; busy: boolean }) {
  const { job, first } = preview;
  const seed = useMemo(() => ({ key: job.jobId, rows: first.rows, total: first.total }), [job.jobId, first]);
  const source = useRangeSource<PreviewRow>({
    key: job.jobId,
    pageSize: PREVIEW_PAGE,
    seed,
    load: async (offset, limit) => parsePreviewPage(await call({ action: 'import_status', jobId: job.jobId, offset, limit })),
  });
  const count = source.total ?? first.total;
  const win = useVirtualWindow({ count, estimate: 56, measure: 'rows', onRange: source.request, resetKey: job.jobId });
  const footer = (
    <>
      <button type="button" className="btn btn-subtle btn-sm" onClick={onClose}>Close</button>
      <button type="button" className="btn btn-sm" disabled={busy || count === 0} onClick={onImport}>{busy ? 'Importing…' : 'Import these chats'}</button>
    </>
  );
  return (
    <ModalShell title="Preview: chats to import" subtitle={jobLine(job, true)} onClose={onClose} footer={footer} size="lg">
      {count === 0
        ? <p className="hint">Nothing new: every chat on this machine is already in History.</p>
        : (
          <ul ref={win.scrollerRef as (el: HTMLUListElement | null) => void} className="history-import-preview vlist" data-testid="history-import-preview" {...virtualAttrs(source, win)}>
            <li ref={win.topRef} className="vlist-spacer" role="presentation" style={{ height: win.before }} />
            {/* virtual-list: only the preview rows in view */}
            {rangeOf(win.start, win.end).map((index) => {
              const row = source.row(index);
              if (!row) return <li key={`p${index}`} data-vindex={index} role="presentation"><PlaceholderBar width={60} /></li>;
              return (
                <li key={row.sessionId} data-vindex={index} className="history-import-row">
                  <span className="history-import-title">{row.title}</span>
                  <span className="hint">{row.vendor} · {previewPlace(row)} · {row.newTurns} new {row.newTurns === 1 ? 'turn' : 'turns'}{row.lastMs ? ` · ${new Date(row.lastMs).toLocaleDateString(UI_LOCALE)}` : ''}</span>
                </li>
              );
            })}
            <li className="vlist-spacer" role="presentation" style={{ height: win.after }} />
          </ul>
        )}
      <RangeError source={source} what="chats" />
    </ModalShell>
  );
}

/**
 * The chats every agent keeps on this machine (Claude Code, Codex, Cursor, Copilot, Gemini):
 * one card per agent with what is new, a preview of the chats, and the import with its progress.
 */
function AgentChats({ call, onImported }: { call: Call; onImported: () => Promise<void> }) {
  const [sources, setSources] = useState<SourcesReport | null>(null);
  const [problem, setProblem] = useState<string | null>(null);
  const [job, setJob] = useState<ImportJob | null>(null);
  const [dryRun, setDryRun] = useState(true);
  const [preview, setPreview] = useState<Preview | null>(null);
  const alive = useRef(true);
  useEffect(() => () => { alive.current = false; }, []);

  const loadSources = useCallback(async () => {
    try {
      const report = parseSources(await call({ action: 'sources', vendor: 'all' }));
      if (!report) throw new Error('The answer did not list the agents.');
      setSources(report);
    } catch (error) {
      setProblem(error instanceof Error ? error.message : String(error));
    }
  }, [call]);
  useEffect(() => { void loadSources(); }, [loadSources]);

  const running = job?.status === 'running';
  const start = async (dry: boolean) => {
    setProblem(null);
    setDryRun(dry);
    try {
      const first = parseJob(await call({ action: 'import', vendor: 'all', dryRun: dry }));
      if (!first) throw new Error('The answer was not an import job.');
      const last = await follow(call, first, (j) => { if (alive.current) setJob(j); }, () => alive.current);
      if (!alive.current) return;
      if (last.status === 'failed') throw new Error(last.error ?? 'The import failed.');
      if (dry) {
        const first = parsePreviewPage(await call({ action: 'import_status', jobId: last.jobId, offset: 0, limit: PREVIEW_PAGE }));
        if (alive.current) setPreview({ job: last, first });
      }
      else { setPreview(null); await loadSources(); await onImported(); }
    } catch (error) {
      if (alive.current) setProblem(error instanceof Error ? error.message : String(error));
    }
  };

  const fresh = sources?.vendors.reduce((n, v) => n + v.newTurns, 0) ?? 0;
  return (
    <section aria-label="Agent chats on this machine" className="history-import-agents" data-testid="history-import-agents">
      <h3>Agent chats on this machine</h3>
      <p className="hint">ax reads the requests and answers each agent keeps here, and adds what History does not have yet. Settings, sign-in files, skills, rules and plans are never read.</p>
      {!sources && !problem && <p className="hint">Looking for chats…</p>}
      {sources && (
        <ul className="history-import-cards">
          {/* fixed-list: one card per agent ax knows (seven at most) */}
          {sources.vendors.map((v) => (
            <li key={v.vendor} className={`history-import-card${v.detected ? '' : ' history-import-card--absent'}`} data-vendor={v.vendor}>
              <strong>{v.label}</strong>
              <span>{vendorHeadline(v)}</span>
              {v.detected && <span className="hint">{vendorDetail(v)}</span>}
              <span className="hint history-import-path" title={v.path}>{v.path}</span>
              {v.detected && <span className="hint">Last import: {v.lastImportMs ? ago(v.lastImportMs) : 'never'}</span>}
              {v.errors.length > 0 && <span className="form-error">{v.errors.length} {v.errors.length === 1 ? 'chat' : 'chats'} could not be read</span>}
            </li>
          ))}
        </ul>
      )}
      {job && (
        <div className="history-import-progress" role="status" aria-live="polite">
          <progress max={1} value={jobFraction(job)} aria-label={dryRun ? 'Preview progress' : 'Import progress'} />
          <span className="hint">{jobLine(job, dryRun)}</span>
        </div>
      )}
      {problem && <p className="form-error" role="alert">{problem}</p>}
      <div className="history-import-actions">
        <button type="button" className="btn btn-subtle btn-sm" disabled={running || !sources} onClick={() => void start(true)}>Preview</button>
        <button type="button" className="btn btn-sm" disabled={running || !sources || fresh === 0} onClick={() => void start(false)}>
          {running && !dryRun ? 'Importing…' : fresh > 0 ? `Import ${fresh} new ${fresh === 1 ? 'turn' : 'turns'}` : 'Nothing new to import'}
        </button>
      </div>
      <p className="hint">The same from a terminal:</p>
      <Code text={'ax history import --vendor all --dry-run\nax history import --vendor all'} language="shell" />
      {preview && <PreviewModal call={call} preview={preview} busy={running} onClose={() => setPreview(null)} onImport={() => void start(false)} />}
    </section>
  );
}

/** The file as base64, read by the browser (fast for large files). */
function readBase64(file: File): Promise<string> {
  return new Promise((resolve, reject) => {
    const reader = new FileReader();
    reader.onerror = () => reject(new Error('The file could not be read.'));
    reader.onload = () => {
      const url = String(reader.result ?? '');
      resolve(url.slice(url.indexOf(',') + 1));
    };
    reader.readAsDataURL(file);
  });
}

/**
 * Import chats into the history: the agents' chats on this machine, and a claude.ai data export
 * (Settings → Privacy → Export data). The claude.ai import (Settings → Privacy → Export data) into the
 * history: a preview per project first, then the import. Conversations about
 * ax that name no project wait under Unassigned until they are assigned.
 */
export function HistoryImportBlade({ onClose }: { onClose: () => void }) {
  const connection = useActiveConnection();
  const ids = { file: useId(), project: useId() };
  const [file, setFile] = useState<{ name: string; data: string } | null>(null);
  const [project, setProject] = useState('');
  const [preview, setPreview] = useState<ImportReport | null>(null);
  const [done, setDone] = useState<ImportReport | null>(null);
  const [problem, setProblem] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [unassigned, setUnassigned] = useState<Unassigned[]>([]);
  const grow = useVirtualItems(unassigned, 36);

  const call = useCallback(async (args: Record<string, unknown>) => {
    const result = await callTool(connection.id, 'ax_history', args);
    if (result.isError) throw new Error(result.text.split('\n')[0] || 'The environment refused the call.');
    return result.structuredContent;
  }, [connection.id]) satisfies Call;

  const loadUnassigned = useCallback(async () => {
    try { setUnassigned(parseUnassigned(await call({ action: 'unassigned' }))); } catch { setUnassigned([]); }
  }, [call]);
  useEffect(() => { void loadUnassigned(); }, [loadUnassigned]);

  const run = async (dryRun: boolean, data: string) => {
    setBusy(true);
    setProblem(null);
    try {
      const args: Record<string, unknown> = { action: 'import', dataBase64: data, dryRun };
      if (project.trim()) args.project = project.trim();
      const report = parseImportReport(await call(args));
      if (!report) throw new Error('The answer was not an import report.');
      if (dryRun) setPreview(report); else { setDone(report); setPreview(null); await loadUnassigned(); }
    } catch (error) {
      setProblem(error instanceof Error ? error.message : String(error));
    } finally {
      setBusy(false);
    }
  };

  const choose = async (event: ChangeEvent<HTMLInputElement>) => {
    const chosen = event.target.files?.[0];
    setFile(null); setPreview(null); setDone(null); setProblem(null);
    if (!chosen) return;
    const issue = exportProblem(chosen.name, chosen.size);
    if (issue) { setProblem(issue); return; }
    const data = await readBase64(chosen);
    setFile({ name: chosen.name, data });
    await run(true, data);
  };

  const assign = async (uuid: string, drop: boolean) => {
    setBusy(true);
    setProblem(null);
    try {
      await call({ action: drop ? 'drop' : 'assign', id: uuid, ...(!drop && project.trim() ? { project: project.trim() } : {}) });
      await loadUnassigned();
    } catch (error) {
      setProblem(error instanceof Error ? error.message : String(error));
    } finally {
      setBusy(false);
    }
  };

  const footer = (
    <>
      <button type="button" className="btn btn-subtle btn-sm" onClick={onClose}>Close</button>
      <button type="button" className="btn btn-sm" disabled={!file || !preview || busy} onClick={() => file && void run(false, file.data)}>
        {busy ? 'Working…' : 'Import export'}
      </button>
    </>
  );

  return (
    <Dialog title="Import chats" subtitle="From the agents on this machine, or a claude.ai data export" onClose={onClose} variant="drawer" footer={footer}>
      <div className="history-import" data-testid="history-import">
        <AgentChats call={call} onImported={loadUnassigned} />
        <h3>claude.ai export</h3>
        <p className="hint">From claude.ai: Settings → Privacy → Export data. Choose the export zip, or the conversations.json inside it. Each request and its answer becomes a turn in the project the conversation is about. Conversations about no project are left out. Importing again adds only what is new.</p>
        <label htmlFor={ids.file}>Export file</label>
        <input id={ids.file} type="file" accept=".zip,.json,application/zip,application/json" onChange={(e) => void choose(e)} disabled={busy} />
        <label htmlFor={ids.project}>Project (optional)</label>
        <input id={ids.project} placeholder="Put every conversation into this project path" value={project} onChange={(e) => setProject(e.target.value)} disabled={busy} />
        {problem && <p className="form-error" role="alert">{problem}</p>}
        {preview && (
          <section aria-label="Preview">
            <h3>Preview of {file?.name}</h3>
            {/* fixed-list: one summary line per project */}
            <ul>{/* fixed-list: a few report lines */}{reportLines(preview).map((line) => <li key={line}>{line}</li>)}</ul>
          </section>
        )}
        {done && (
          <section aria-label="Result" role="status">
            <h3>Imported</h3>
            {/* fixed-list: one summary line per project */}
            <ul>{/* fixed-list: a few report lines */}{reportLines(done).map((line) => <li key={line}>{line}</li>)}</ul>
          </section>
        )}
        <section aria-label="Unassigned conversations">
          <h3>Unassigned</h3>
          <p className="hint">Chats that name no ax project (from claude.ai or an agent) wait here until you assign them.</p>
          {unassigned.length === 0
            ? <p className="hint">No conversations wait for a project.</p>
            : (
              <ul className="history-import-unassigned" {...grow.box}>
                {grow.shown.map((c) => (
                  <li key={c.uuid}>
                    <span>{c.title} <span className="hint">({c.turns} {c.turns === 1 ? 'turn' : 'turns'})</span></span>
                    <button type="button" className="btn btn-sm" disabled={busy} onClick={() => void assign(c.uuid, false)}>{project.trim() ? 'Assign to that project' : 'Assign to this project'}</button>
                    <button type="button" className="btn btn-subtle btn-sm" disabled={busy} onClick={() => void assign(c.uuid, true)}>Remove</button>
                  </li>
                ))}
              </ul>
            )}
        </section>
      </div>
    </Dialog>
  );
}
