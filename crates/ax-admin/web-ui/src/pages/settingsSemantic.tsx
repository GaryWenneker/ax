import { useCallback, useEffect, useId, useRef, useState } from 'react';
import { callTool } from '../api';
import { useActiveConnection } from '../activeConnection';
import { hashFor } from '../pages';
import Code from '../components/Code';
import ConfirmDialog from '../components/ConfirmDialog';
import {
  activated, answerLine, CAPABILITY_LABEL, modelState, clampBudget, parsePreflight, PREFLIGHT_DEFAULT, PREFLIGHT_MAX_MS, PREFLIGHT_MODES, DEFAULT_AGENT_NOTE, factsLine, megabytes, ofKind, parseCatalog, parseCheck, parseProgress, parseStatus, percent,
  reachabilityParts, recommendedOf, running, stateLine,
  type Catalog, type Download, type ModelKind, type PreflightMode, type PreflightSetting, type Reachability, type SemanticModel, type SemanticStatus,
} from '../semanticModel';
import { useToast } from '../store/hooks';
import Icon from '../ui/Icon';
import { Head, Problem, useAccess } from './settingsAccess';
import '../styles/pages/semantic.css';

export const SEMANTIC_SECTION = 'semantic-search';
const TOOL = 'ax_neural_model';
const POLL_MS = 1000;

/** One model of the catalogue: what it can do, its facts, and its buttons. */
function ModelRow({ m, chosen, group, disabled, busy, activating, onChoose, onUse, onRemove }: {
  m: SemanticModel; chosen: boolean; group: string; disabled: boolean; busy: boolean; activating: boolean;
  onChoose: () => void; onUse: () => void; onRemove: () => void;
}) {
  const state = modelState(m);
  return (
    <li className={`sem-model sem-model--${state}${chosen && state !== 'active' ? ' sem-model--chosen' : ''}`} data-kind={m.kind} data-state={state} data-testid={`model-${m.id}`}>
      <label>
        {state === 'active'
          ? <Icon name="pass-filled" className="sem-model-check" />
          : <input type="radio" name={group} value={m.id} checked={chosen} onChange={onChoose} disabled={disabled} />}
        <span className="sem-model-name">{m.name}</span>
        {/* fixed-list: the one or two things a model can do */}
        {m.capabilities.map((c) => <span key={c} className={`sem-cap sem-cap--${c}`}><Icon name={c === 'answers' ? 'comment-discussion' : 'search-fuzzy'} /> {CAPABILITY_LABEL[c]}</span>)}
        {m.recommended && <span className="sem-tag">Recommended</span>}
        {state === 'active' && <span className="sem-tag sem-tag--active" data-testid="model-active"><Icon name="check" /> Active</span>}
        {state === 'installed' && <span className="sem-tag">Installed</span>}
      </label>
      <div className="sem-model-facts">{factsLine(m)}</div>
      {m.installed && (
        <div className="sem-model-actions">
          {state === 'installed' && (
            <button type="button" className="stg-btn stg-btn--primary" disabled={busy || activating} onClick={onUse} data-testid="model-activate">
              {activating ? <><Icon name="loading" className="sem-spin" /> Activating…</> : <><Icon name="play" /> Activate</>}
            </button>
          )}
          <button type="button" className="stg-btn stg-btn--danger" disabled={busy || disabled} onClick={onRemove}><Icon name="trash" /> Remove</button>
        </div>
      )}
    </li>
  );
}

/** Whether preflight asks the answer model for search terms, and how long it waits before asking. */
function PreflightSettingRow({ call, busy }: { call: (args: Record<string, unknown>) => Promise<unknown | null>; busy: boolean }) {
  const ids = { mode: useId(), budget: useId(), help: useId() };
  const toast = useToast();
  const { id: connectionId } = useActiveConnection();
  const [setting, setSetting] = useState<PreflightSetting | null>(null);
  const [budget, setBudget] = useState('');
  // Read quietly: an older server without this setting shows nothing.
  useEffect(() => {
    let live = true;
    callTool(connectionId, TOOL, { action: 'preflight' })
      .then((result) => {
        const read = result.isError ? null : parsePreflight(result.structuredContent);
        if (live && read) { setSetting(read); setBudget(String(read.budgetMs)); }
      })
      .catch(() => {});
    return () => { live = false; };
  }, [connectionId]);
  if (!setting) return null;
  const save = async (next: Partial<PreflightSetting>) => {
    const saved = parsePreflight(await call({ action: 'preflight', ...next }));
    if (saved) {
      setSetting(saved);
      setBudget(String(saved.budgetMs));
      toast('ok', 'Saved the preflight setting.');
    } else {
      setBudget(String(setting.budgetMs));
    }
  };
  const commitBudget = () => {
    const value = clampBudget(budget);
    if (value === setting.budgetMs) { setBudget(String(value)); return; }
    void save({ budgetMs: value });
  };
  return (
    <div className="sem-preflight" data-testid="preflight-setting">
      <h4 className="sem-preflight-title">Preflight</h4>
      <p className="stg-panel-about" id={ids.help}>With an answer model on, preflight asks it for search terms in Dutch and English. When it needs longer, the agent asks you to wait or go on without it.</p>
      <div className="sem-preflight-fields">
        <label htmlFor={ids.mode}>Use the model in preflight</label>
        <select id={ids.mode} className="stg-input stg-select" disabled={busy} value={setting.mode} aria-describedby={ids.help}
          onChange={(e) => void save({ mode: e.target.value as PreflightMode })}>
          {/* fixed-list: the three modes */}
          {PREFLIGHT_MODES.map((m) => <option key={m.value} value={m.value}>{m.label}{m.value === PREFLIGHT_DEFAULT.mode ? ' (default)' : ''}</option>)}
        </select>
        <label htmlFor={ids.budget}>Wait before asking (ms)</label>
        <input id={ids.budget} type="number" className="stg-input" min={0} max={PREFLIGHT_MAX_MS} step={50} inputMode="numeric"
          disabled={busy || setting.mode === 'off'} value={budget} aria-describedby={ids.help}
          onChange={(e) => setBudget(e.target.value)} onBlur={commitBudget}
          onKeyDown={(e) => { if (e.key === 'Enter') { e.preventDefault(); commitBudget(); } }} />
      </div>
    </div>
  );
}

/**
 * Local models: small models that run inside ax (`ax_neural_model`). Embedding models
 * find memories by meaning; answer models write the answers on the History page.
 */
export function SemanticPanel() {
  const { call, busy, error, environment } = useAccess(TOOL);
  const { id: connectionId } = useActiveConnection();
  const toast = useToast();
  const [catalog, setCatalog] = useState<Catalog | null>(null);
  const [status, setStatus] = useState<SemanticStatus | null>(null);
  const [check, setCheck] = useState<Reachability | null>(null);
  const [checking, setChecking] = useState(false);
  const [download, setDownload] = useState<Download | null>(null);
  const [embedChoice, setEmbedChoice] = useState<string>('');
  const [answerChoice, setAnswerChoice] = useState<string>('');
  const [focus, setFocus] = useState<ModelKind>('embedding');
  const [folder, setFolder] = useState('');
  const [removing, setRemoving] = useState<SemanticModel | null>(null);
  const [activating, setActivating] = useState<string | null>(null);
  const timer = useRef<number | null>(null);
  const models = catalog?.models ?? null;

  const refresh = useCallback(async () => {
    const [list, state] = await Promise.all([call({ action: 'list' }), call({ action: 'status' })]);
    const parsed = parseCatalog(list);
    if (parsed) {
      setCatalog(parsed);
      setEmbedChoice((current) => current || recommendedOf(parsed.models, 'embedding')?.id || '');
      setAnswerChoice((current) => current || recommendedOf(parsed.models, 'generative')?.id || '');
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

  const focusChoice = focus === 'generative' ? answerChoice : embedChoice;
  useEffect(() => { void refresh(); }, [refresh]);
  useEffect(() => { if (focusChoice) void runCheck(focusChoice); }, [focusChoice, runCheck]);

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

  const kindOf = (id: string): ModelKind => models?.find((m) => m.id === id)?.kind ?? 'embedding';
  const turnedOn = (id: string) => (kindOf(id) === 'generative' ? 'answers are on' : 'semantic search is on');
  const pull = async (id: string) => {
    const result = await call({ action: 'pull', id, use: true });
    const started = parseProgress(result);
    if (started) setDownload(started);
  };
  const fromFolder = async (id: string) => {
    if (!folder.trim()) return;
    const result = await call({ action: 'from_folder', id, path: folder.trim(), use: true });
    if (result) {
      toast('ok', `Loaded ${id} from the folder; ${turnedOn(id)}.`);
      void refresh();
    }
  };
  // Activating switches at once: the row turns active before the server answers, and
  // back if it refuses. The server loads the model in the background.
  const use = async (id: string) => {
    const before = catalog;
    setActivating(id);
    if (catalog) setCatalog({ ...catalog, models: activated(catalog.models, id) });
    try {
      if (await call({ action: 'use', id })) {
        toast('ok', kindOf(id) === 'generative' ? 'ax now writes answers with this model.' : 'Semantic search now uses this model.');
      } else if (before) {
        setCatalog(before);
      }
    } finally {
      setActivating(null);
      void refresh();
    }
  };
  const off = async (kind: ModelKind) => {
    if (await call(kind === 'generative' ? { action: 'off', kind: 'generative' } : { action: 'off' })) {
      toast('ok', kind === 'generative' ? 'Answers are off.' : 'Semantic search is off.');
      void refresh();
    }
  };
  const remove = async (model: SemanticModel) => {
    if (await call({ action: 'remove', id: model.id })) {
      toast('ok', `Removed ${model.name}.`);
      void refresh();
    }
  };

  const embedding = models ? ofKind(models, 'embedding') : [];
  const answers = models ? ofKind(models, 'generative') : [];
  const embedChosen = embedding.find((m) => m.id === embedChoice) ?? recommendedOf(embedding);
  const answerChosen = answers.find((m) => m.id === answerChoice) ?? recommendedOf(answers);
  const chosen = focus === 'generative' ? answerChosen ?? embedChosen : embedChosen ?? answerChosen;
  const downloading = running(download);
  const on = status?.state === 'on';
  const answersOn = status?.answer?.state === 'on';
  const answersBuilt = (catalog?.answerBuilt ?? false) || (status?.answer?.built ?? false);

  const getButton = (m: SemanticModel | null) => m && !m.installed && (
    <>
      <p className="sem-reach" data-testid="semantic-reach">
        {checking ? 'Checking whether GitHub can be reached…' : check ? reachabilityParts(check).map((l, i) => (
          <span key={l.text} className={`sem-reach-part sem-reach-part--${l.tone}`} data-tone={l.tone}>{i > 0 && <span className="sem-reach-sep" aria-hidden="true"> · </span>}{l.text}</span>
        )) : 'Reachability unknown.'}
      </p>
      <button type="button" className="stg-btn stg-btn--primary sem-go" disabled={busy || downloading} onClick={() => void pull(m.id)}>
        <Icon name="cloud-download" /> Download and turn on{m.recommended ? '' : ` (${m.name})`} · {megabytes(m.sizeBytes)}
      </button>
    </>
  );

  return (
    <section aria-label="Local models">
      <Head
        icon="chip"
        title="Local models"
        about={`Small models that run inside ax on the machine of ${environment}; nothing leaves it. They come from the ax GitHub release and their SHA-256 is checked.`}
      />
      <div className="stg-banner stg-banner--info sem-agent-note" role="note" data-testid="model-agent-note">
        <Icon name="info" /><span><strong>Not a replacement for your agent.</strong> {catalog?.agentNote ?? DEFAULT_AGENT_NOTE}</span>
      </div>
      <Problem message={error} />
      {downloading && download && (
        <div className="sem-progress" data-testid="semantic-progress">
          <progress max={100} value={percent(download)} aria-label={`Download of ${download.model}`} />
          <span>{download.phase === 'verifying' ? 'Checking the SHA-256…' : `${download.model}: ${megabytes(download.bytes)} of ${megabytes(download.total)}`}</span>
        </div>
      )}
      {download?.phase === 'failed' && (
        <div className="stg-banner stg-banner--error" role="alert"><Icon name="error" /><span>The download failed: {download.error ?? 'no reason given'}. Load the files from a folder below instead.</span></div>
      )}

      <h3 className="stg-sub"><Icon name="search-fuzzy" /> Search by meaning</h3>
      <p className="stg-panel-about">Find memories by meaning, also across languages (a Dutch question finds an English memory). These models cannot write text.</p>
      {status && (
        <div className={`sem-state${on ? ' sem-state--on' : ''}`} data-testid="semantic-state">
          <Icon name={on ? 'pass-filled' : 'circle-large-outline'} />
          <span>{stateLine(status, download && kindOf(download.model) === 'embedding' ? download : null)}</span>
          {on && <button type="button" className="stg-btn" disabled={busy} onClick={() => void off('embedding')}>Turn off</button>}
        </div>
      )}
      {status && !status.embedderBuilt && (
        <div className="stg-banner stg-banner--warn" role="note"><Icon name="warning" /><span>{status.note ?? 'This ax is built without semantic search.'}</span></div>
      )}
      {models && (
        <ul className="sem-models" data-testid="semantic-models">
          {/* fixed-list: the few embedding models of the catalogue */}
          {embedding.map((m) => (
            <ModelRow key={m.id} m={m} group="semantic-model" chosen={m.id === embedChosen?.id} disabled={downloading} busy={busy} activating={activating === m.id}
              onChoose={() => { setEmbedChoice(m.id); setFocus('embedding'); }} onUse={() => void use(m.id)} onRemove={() => setRemoving(m)} />
          ))}
        </ul>
      )}
      {focus === 'embedding' && getButton(embedChosen)}

      {answers.length > 0 && (
        <>
          <h3 className="stg-sub"><Icon name="comment-discussion" /> Writes answers</h3>
          <p className="stg-panel-about">Writes a short answer from what ax found, in the language of the question. Used on the History page and by <code>ax answer</code>.</p>
          <div className={`sem-state${answersOn ? ' sem-state--on' : ''}`} data-testid="answer-state">
            <Icon name={answersOn ? 'pass-filled' : 'circle-large-outline'} />
            <span>{answerLine(status?.answer ?? null, catalog)}</span>
            {answersOn && <button type="button" className="stg-btn" disabled={busy} onClick={() => void off('generative')}>Turn off</button>}
          </div>
          {!answersBuilt && (
            <div className="stg-banner stg-banner--warn" role="note"><Icon name="warning" /><span>This ax is built without answer models. You can still download one; it is used by an ax that has them.</span></div>
          )}
          <ul className="sem-models" data-testid="answer-models">
            {/* fixed-list: the few answer models of the catalogue */}
            {answers.map((m) => (
              <ModelRow key={m.id} m={m} group="answer-model" chosen={m.id === answerChosen?.id} disabled={downloading} busy={busy} activating={activating === m.id}
                onChoose={() => { setAnswerChoice(m.id); setFocus('generative'); }} onUse={() => void use(m.id)} onRemove={() => setRemoving(m)} />
            ))}
          </ul>
          {focus === 'generative' && getButton(answerChosen)}
          <PreflightSettingRow call={call} busy={busy} />
        </>
      )}

      {models && (
        <>
          <h3 className="stg-sub">Load from a folder</h3>
          <p className="stg-panel-about">When downloads are blocked: copy the model files to that machine (from the GitHub release or Hugging Face), then give the folder. ax checks the same SHA-256. This loads the model chosen above{chosen ? `: ${chosen.name}` : ''}.</p>
          <div className="sem-folder">
            <input type="text" className="stg-input" placeholder="C:\Users\me\Downloads\ax-models" aria-label="Folder with the model files" value={folder} onChange={(e) => setFolder(e.target.value)} />
            <button type="button" className="stg-btn" disabled={busy || downloading || !folder.trim() || !chosen} onClick={() => chosen && void fromFolder(chosen.id)}><Icon name="folder-opened" /> Load and turn on</button>
          </div>
          {chosen && (
            <div className="sem-cli">
              <p className="stg-panel-about">Or in a terminal on that machine:</p>
              <Code text={`ax model check ${chosen.id}\nax model pull ${chosen.id} --from <folder> --use${chosen.kind === 'generative' ? '\nax answer "what did I do yesterday?"' : ''}`} language="bash" />
            </div>
          )}
        </>
      )}
      {removing && (
        <ConfirmDialog
          title={`Remove ${removing.name}?`}
          message={removing.active
            ? (removing.kind === 'generative' ? 'Answers turn off and History goes back to answers put together from what was found. You can download the model again later.' : 'Semantic search turns off and recall goes back to words only. You can download the model again later.')
            : 'The model files are deleted. You can download them again later.'}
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
