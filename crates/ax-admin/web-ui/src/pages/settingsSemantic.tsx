import { useCallback, useEffect, useRef, useState } from 'react';
import { callTool } from '../api';
import { useActiveConnection } from '../activeConnection';
import { hashFor } from '../pages';
import Code from '../components/Code';
import ConfirmDialog from '../components/ConfirmDialog';
import {
  megabytes, parseCheck, parseModels, parseProgress, parseStatus, percent, reachabilityLines, recommendedOf, running, stateLine,
  type Download, type Reachability, type SemanticModel, type SemanticStatus,
} from '../semanticModel';
import { useToast } from '../store/hooks';
import Icon from '../ui/Icon';
import { Head, Problem, useAccess } from './settingsAccess';
import '../styles/pages/semantic.css';

export const SEMANTIC_SECTION = 'semantic-search';
const TOOL = 'ax_neural_model';
const POLL_MS = 1000;

/** Semantic search: download a small local embedding model and turn it on (`ax_neural_model`). */
export function SemanticPanel() {
  const { call, busy, error, environment } = useAccess(TOOL);
  const { id: connectionId } = useActiveConnection();
  const toast = useToast();
  const [models, setModels] = useState<SemanticModel[] | null>(null);
  const [status, setStatus] = useState<SemanticStatus | null>(null);
  const [check, setCheck] = useState<Reachability | null>(null);
  const [checking, setChecking] = useState(false);
  const [download, setDownload] = useState<Download | null>(null);
  const [choice, setChoice] = useState<string>('');
  const [folder, setFolder] = useState('');
  const [removing, setRemoving] = useState<SemanticModel | null>(null);
  const timer = useRef<number | null>(null);

  const refresh = useCallback(async () => {
    const [list, state] = await Promise.all([call({ action: 'list' }), call({ action: 'status' })]);
    const parsed = parseModels(list);
    if (parsed) {
      setModels(parsed);
      setChoice((current) => current || recommendedOf(parsed)?.id || '');
    }
    const s = parseStatus(state);
    if (s) {
      setStatus(s);
      const live = s.downloads.find((d) => running(d));
      if (live) setDownload(live);
    }
  }, [call]);

  const runCheck = useCallback(async (id: string) => {
    setChecking(true);
    try {
      const result = await callTool(connectionId, TOOL, { action: 'check', id });
      setCheck(result.isError ? null : parseCheck(result.structuredContent));
    } catch {
      setCheck(null);
    } finally {
      setChecking(false);
    }
  }, [connectionId]);

  useEffect(() => { void refresh(); }, [refresh]);
  useEffect(() => { if (choice) void runCheck(choice); }, [choice, runCheck]);

  // While a download runs, its progress is read once a second.
  useEffect(() => {
    if (!running(download)) return undefined;
    const model = download?.model;
    timer.current = window.setTimeout(async () => {
      try {
        const result = await callTool(connectionId, TOOL, { action: 'progress', id: model });
        const next = result.isError ? null : parseProgress(result.structuredContent);
        setDownload(next);
        if (next && !running(next)) {
          if (next.phase === 'done') toast('ok', `Downloaded ${next.model}.`);
          void refresh();
        }
      } catch {
        // The next render tries again.
        setDownload((d) => (d ? { ...d } : d));
      }
    }, POLL_MS);
    return () => { if (timer.current !== null) window.clearTimeout(timer.current); };
  }, [download, connectionId, refresh, toast]);

  const pull = async (id: string) => {
    const result = await call({ action: 'pull', id, use: true });
    const started = parseProgress(result);
    if (started) setDownload(started);
  };
  const fromFolder = async (id: string) => {
    if (!folder.trim()) return;
    const result = await call({ action: 'from_folder', id, path: folder.trim(), use: true });
    if (result) {
      toast('ok', `Loaded ${id} from the folder; semantic search is on.`);
      void refresh();
    }
  };
  const use = async (id: string) => {
    if (await call({ action: 'use', id })) {
      toast('ok', 'Semantic search is on.');
      void refresh();
    }
  };
  const off = async () => {
    if (await call({ action: 'off' })) {
      toast('ok', 'Semantic search is off.');
      void refresh();
    }
  };
  const remove = async (model: SemanticModel) => {
    if (await call({ action: 'remove', id: model.id })) {
      toast('ok', `Removed ${model.name}.`);
      void refresh();
    }
  };

  const recommended = models ? recommendedOf(models) : null;
  const chosen = models?.find((m) => m.id === choice) ?? recommended;
  const downloading = running(download);
  const on = status?.state === 'on';

  return (
    <section aria-label="Semantic search">
      <Head
        icon="search-fuzzy"
        title="Semantic search"
        about={`Find memories by meaning, also across languages (a Dutch question finds an English memory). A small model runs inside ax on the machine of ${environment}; nothing leaves it. The model comes from the ax GitHub release and its SHA-256 is checked.`}
      />
      <Problem message={error} />
      {status && (
        <div className={`sem-state${on ? ' sem-state--on' : ''}`} data-testid="semantic-state">
          <Icon name={on ? 'pass-filled' : downloading ? 'sync' : 'circle-large-outline'} />
          <span>{stateLine(status, download)}</span>
          {on && <button type="button" className="stg-btn" disabled={busy} onClick={() => void off()}>Turn off</button>}
        </div>
      )}
      {status && !status.embedderBuilt && (
        <div className="stg-banner stg-banner--warn" role="note"><Icon name="warning" /><span>{status.note ?? 'This ax is built without semantic search.'}</span></div>
      )}
      {downloading && download && (
        <div className="sem-progress" data-testid="semantic-progress">
          <progress max={100} value={percent(download)} aria-label={`Download of ${download.model}`} />
          <span>{download.phase === 'verifying' ? 'Checking the SHA-256…' : `${megabytes(download.bytes)} of ${megabytes(download.total)}`}</span>
        </div>
      )}
      {download?.phase === 'failed' && (
        <div className="stg-banner stg-banner--error" role="alert"><Icon name="error" /><span>The download failed: {download.error ?? 'no reason given'}. Load the files from a folder below instead.</span></div>
      )}

      {models && (
        <>
          <h3 className="stg-sub">Models</h3>
          <ul className="sem-models" data-testid="semantic-models">
            {/* fixed-list: the two models of the catalogue */}
            {models.map((m) => (
              <li key={m.id} className={`sem-model${m.id === chosen?.id ? ' sem-model--chosen' : ''}`}>
                <label>
                  <input type="radio" name="semantic-model" value={m.id} checked={m.id === chosen?.id} onChange={() => setChoice(m.id)} disabled={downloading} />
                  <span className="sem-model-name">{m.name}</span>
                  {m.recommended && <span className="sem-tag">Recommended</span>}
                  {m.active ? <span className="sem-tag sem-tag--on">On</span> : m.installed ? <span className="sem-tag">Installed</span> : null}
                </label>
                <div className="sem-model-facts">{megabytes(m.sizeBytes)} · {m.languages} · {m.license}</div>
                {m.installed && (
                  <div className="sem-model-actions">
                    {!m.active && <button type="button" className="stg-btn" disabled={busy} onClick={() => void use(m.id)}>Use this model</button>}
                    <button type="button" className="stg-btn stg-btn--danger" disabled={busy || downloading} onClick={() => setRemoving(m)}><Icon name="trash" /> Remove</button>
                  </div>
                )}
              </li>
            ))}
          </ul>

          {chosen && !chosen.installed && (
            <>
              <p className="sem-reach" data-testid="semantic-reach">
                {checking ? 'Checking whether GitHub can be reached…' : check ? reachabilityLines(check).join(' · ') : 'Reachability unknown.'}
              </p>
              <button type="button" className="stg-btn stg-btn--primary sem-go" disabled={busy || downloading} onClick={() => void pull(chosen.id)}>
                <Icon name="cloud-download" /> Download and turn on{chosen.recommended ? '' : ` (${chosen.name})`} · {megabytes(chosen.sizeBytes)}
              </button>
            </>
          )}

          <h3 className="stg-sub">Load from a folder</h3>
          <p className="stg-panel-about">When downloads are blocked: copy the model files to that machine (from the GitHub release or Hugging Face), then give the folder. ax checks the same SHA-256.</p>
          <div className="sem-folder">
            <input type="text" className="stg-input" placeholder="C:\Users\me\Downloads\ax-models" aria-label="Folder with the model files" value={folder} onChange={(e) => setFolder(e.target.value)} />
            <button type="button" className="stg-btn" disabled={busy || downloading || !folder.trim() || !chosen} onClick={() => chosen && void fromFolder(chosen.id)}><Icon name="folder-opened" /> Load and turn on</button>
          </div>
          {chosen && (
            <div className="sem-cli">
              <p className="stg-panel-about">Or in a terminal on that machine:</p>
              <Code text={`ax model check ${chosen.id}\nax model pull ${chosen.id} --from <folder> --use`} language="bash" />
            </div>
          )}
        </>
      )}
      {removing && (
        <ConfirmDialog
          title={`Remove ${removing.name}?`}
          message={removing.active ? 'Semantic search turns off and recall goes back to words only. You can download the model again later.' : 'The model files are deleted. You can download them again later.'}
          confirmLabel="Remove"
          onConfirm={() => { const m = removing; setRemoving(null); void remove(m); }}
          onCancel={() => setRemoving(null)}
        />
      )}
    </section>
  );
}

/** A small link on recall surfaces while semantic search is off. Nothing when it is on or unknown. */
export function SemanticHint({ tools }: { tools: readonly { name: string }[] }) {
  const { id: connectionId } = useActiveConnection();
  const [off, setOff] = useState(false);
  const has = tools.some((t) => t.name === TOOL);
  useEffect(() => {
    if (!has) return undefined;
    let current = true;
    callTool(connectionId, TOOL, { action: 'status' })
      .then((result) => { if (current) setOff(!result.isError && parseStatus(result.structuredContent)?.state === 'off'); })
      .catch(() => { if (current) setOff(false); });
    return () => { current = false; };
  }, [has, connectionId]);
  if (!off) return null;
  return (
    <p className="sem-hint" data-testid="semantic-hint">
      <Icon name="search-fuzzy" /> Recall matches words only. <a href={hashFor('system-settings', SEMANTIC_SECTION)}>Turn on semantic search in Settings</a> to find memories by meaning, in any language.
    </p>
  );
}
