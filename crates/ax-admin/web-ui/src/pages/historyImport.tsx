import { useCallback, useEffect, useId, useState, type ChangeEvent } from 'react';
import { useActiveConnection } from '../activeConnection';
import { callTool } from '../api';
import { exportProblem, parseImportReport, parseUnassigned, reportLines, type ImportReport, type Unassigned } from '../historyImportModel';
import Dialog from '../ui/Dialog';
import { useVirtualItems } from '../ui/VirtualList';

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
 * Import a claude.ai data export (Settings → Privacy → Export data) into the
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
  }, [connection.id]);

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
        {busy ? 'Working…' : 'Import'}
      </button>
    </>
  );

  return (
    <Dialog title="Import claude.ai chats" subtitle="From the claude.ai data export: Settings → Privacy → Export data" onClose={onClose} variant="drawer" footer={footer}>
      <div className="history-import" data-testid="history-import">
        <p className="hint">Choose the export zip, or the conversations.json inside it. Each request and its answer becomes a turn in the project the conversation is about. Conversations about no project are left out. Importing again adds only what is new.</p>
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
