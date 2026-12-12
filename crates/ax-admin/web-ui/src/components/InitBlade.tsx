import { useEffect, useId, useRef, useState } from 'react';
import { ApiError, connectInit, freePort, initJob, initOptions, startInit, type InitJob, type InitOptions } from '../api';
import { initCommands, type HostInfo } from '../commands';
import Badge from './Badge';
import Code from './Code';
import Blade from '../ui/Blade';
import Icon from '../ui/Icon';
import '../styles/pages/init.css';

/** Fired when an init connected AX Admin to the new project (same event the Environments page uses). */
const CONNECTIONS_CHANGED = 'ax-admin:connections-changed';
const RECENT_KEY = 'ax-admin:init-recent';
const POLL_MS = 400;

const describe = (e: unknown) => (e instanceof Error ? e.message : 'Something went wrong');

function recentFolders(): string[] {
  try {
    const raw = JSON.parse(window.localStorage.getItem(RECENT_KEY) ?? '[]') as unknown;
    return Array.isArray(raw) ? raw.filter((x): x is string => typeof x === 'string').slice(0, 10) : [];
  } catch {
    return [];
  }
}

function remember(folder: string) {
  try {
    window.localStorage.setItem(RECENT_KEY, JSON.stringify([folder, ...recentFolders().filter((f) => f !== folder)].slice(0, 10)));
  } catch {
    // Storage is unavailable: nothing to remember.
  }
}

const PROFILE_TEXT: Record<string, string> = {
  clean: 'No optional skills or rules (the default for a new project).',
  recommended: 'The skills and rules ax recommends for most projects.',
  full: 'Every bundled skill and rule.',
};

/**
 * Initialize a folder on this computer with `ax init`, from AX Admin: choose the folder and the
 * options, see the exact commands, follow the output, then start the project and connect to it.
 */
export default function InitBlade({ host, folder: initialFolder = '', port: initialPort = null, known = [], initialized = false, onClose, onDone }: {
  host: HostInfo;
  folder?: string;
  port?: number | null;
  /** Folders AX Admin knows (environments, announced servers): offered with the recent ones. */
  known?: readonly string[];
  /** The folder already has `.ax`: re-running must be ticked. */
  initialized?: boolean;
  onClose: () => void;
  /** After a run: a short message for the page. */
  onDone?: (message: string) => void;
}) {
  const ids = useId();
  const [options, setOptions] = useState<InitOptions | null>(null);
  const [folder, setFolder] = useState(initialFolder);
  const [profile, setProfile] = useState('clean');
  const [workspace, setWorkspace] = useState(false);
  const [hooks, setHooks] = useState(true);
  const [autoIdes, setAutoIdes] = useState(true);
  const [ides, setIdes] = useState<string[]>([]);
  const [serve, setServe] = useState(true);
  const [port, setPort] = useState(initialPort ? String(initialPort) : '');
  const [rerun, setRerun] = useState(false);
  const [statusline, setStatusline] = useState(true);
  const [needsRerun, setNeedsRerun] = useState(initialized);
  const [problem, setProblem] = useState<string | null>(null);
  const [job, setJob] = useState<InitJob | null>(null);
  const [lines, setLines] = useState<string[]>([]);
  const [connecting, setConnecting] = useState(false);
  const folderRef = useRef<HTMLInputElement>(null);
  const outRef = useRef<HTMLDivElement>(null);

  useEffect(() => { folderRef.current?.focus(); }, []);
  useEffect(() => {
    let live = true;
    void initOptions().then((o) => { if (live) setOptions(o); }).catch((e) => { if (live) setProblem(describe(e)); });
    if (!initialPort) void freePort().then((p) => { if (live && p) setPort((old) => old || String(p)); }).catch(() => undefined);
    return () => { live = false; };
  }, [initialPort]);

  // Follow a running job: new lines only.
  useEffect(() => {
    if (!job || job.state !== 'running') return;
    let live = true;
    let next = job.next;
    const tick = async () => {
      try {
        const j = await initJob(job.id, next);
        if (!live) return;
        next = j.next;
        if (j.lines.length > 0) setLines((old) => [...old, ...j.lines]);
        if (j.state !== 'running') { setJob(j); return; }
      } catch (e) {
        if (live) setProblem(describe(e));
        return;
      }
      if (live) timer = window.setTimeout(() => void tick(), POLL_MS);
    };
    let timer = window.setTimeout(() => void tick(), POLL_MS);
    return () => { live = false; window.clearTimeout(timer); };
  }, [job]);
  useEffect(() => { outRef.current?.scrollTo({ top: outRef.current.scrollHeight }); }, [lines]);

  const servePort = serve ? Number(port) : null;
  const trimmed = folder.trim();
  const preview = trimmed ? initCommands(host, trimmed, { profile, workspace, hooks, ides: autoIdes ? null : ides, servePort: servePort && Number.isInteger(servePort) ? servePort : null, statusline }) : null;
  const running = job?.state === 'running';
  const dirty = !job && (folder !== initialFolder || profile !== 'clean' || workspace || !hooks || !autoIdes || !statusline);

  const run = async () => {
    if (!trimmed) { setProblem('Choose the folder to initialize'); folderRef.current?.focus(); return; }
    if (serve && (!Number.isInteger(servePort) || (servePort ?? 0) < 1024 || (servePort ?? 0) > 65535)) { setProblem('Choose a port from 1024 to 65535'); return; }
    setProblem(null);
    setLines([]);
    try {
      const j = await startInit({ folder: trimmed, profile, workspace, hooks, ides: autoIdes ? null : ides, rerun, servePort: serve ? servePort : null, statusline });
      remember(trimmed);
      setLines(j.lines);
      setJob(j);
    } catch (e) {
      if (e instanceof ApiError && e.code === 'already_initialized') setNeedsRerun(true);
      setProblem(describe(e));
    }
  };

  const connect = async () => {
    if (!job) return;
    setConnecting(true);
    setProblem(null);
    try {
      await connectInit(job.id);
      window.dispatchEvent(new Event(CONNECTIONS_CHANGED));
      onDone?.(`${trimmed} is initialized, started and in use.`);
      onClose();
    } catch (e) {
      setProblem(describe(e));
    } finally {
      setConnecting(false);
    }
  };

  const suggestions = [...new Set([...recentFolders(), ...known])];
  const toggleIde = (id: string, on: boolean) => setIdes((old) => (on ? [...old, id] : old.filter((x) => x !== id)));

  return (
    <Blade
      title="Initialize a project"
      subtitle="Run ax init in a folder on this computer, then start it and connect."
      dirty={dirty}
      busy={running || connecting}
      what="this initialization"
      width="lg"
      onClose={onClose}
      testId="init-blade"
      meta={job ? <Badge icon={job.state === 'done' ? 'check' : job.state === 'failed' ? 'error' : 'sync'} label={job.state === 'done' ? 'Done' : job.state === 'failed' ? 'Failed' : 'Running'} tone={job.state === 'done' ? 'ok' : job.state === 'failed' ? 'danger' : 'info'} /> : undefined}
      footer={(close) => (
        <div className="blade-foot">
          {problem && <span className="settings-toast settings-toast--err" role="alert">{problem}</span>}
          <span className="pm-spacer" />
          <button type="button" className="btn btn-subtle btn-sm" onClick={close} disabled={running}>{job && job.state !== 'running' ? 'Close' : 'Cancel'}</button>
          {job?.state === 'done' && job.canConnect && (
            <button type="button" className="btn btn-sm" disabled={connecting} onClick={() => void connect()} data-testid="init-connect"><Icon name="play" /> {connecting ? 'Starting…' : 'Start and connect'}</button>
          )}
          {(!job || job.state === 'failed') && (
            <button type="button" className="btn btn-sm" disabled={!options} onClick={() => void run()} data-testid="init-run"><Icon name="rocket" /> {job ? 'Run again' : 'Initialize'}</button>
          )}
        </div>
      )}
    >
      <div className="init-body">
        {options && !options.axFound && <p className="settings-toast settings-toast--err" role="alert">ax was not found beside AX Admin or on the PATH. Install ax first.</p>}
        <form className="env-form" onSubmit={(e) => { e.preventDefault(); void run(); }}>
          <fieldset disabled={!!job && job.state !== 'failed'} className="init-fields">
            <div className="admin-field">
              <label className="admin-field-label" htmlFor={`${ids}-folder`}>Folder</label>
              <input ref={folderRef} id={`${ids}-folder`} className="settings-input settings-input--mono" list={`${ids}-folders`} value={folder} placeholder={host.shell === 'powershell' ? 'C:\\Users\\me\\project' : '/Users/me/project'} onChange={(e) => { setFolder(e.target.value); setNeedsRerun(false); setRerun(false); }} spellCheck={false} autoComplete="off" aria-describedby={`${ids}-folder-hint`} />
              <datalist id={`${ids}-folders`}>{suggestions.map((f) => <option key={f} value={f} />)}</datalist>
              <span className="admin-field-hint" id={`${ids}-folder-hint`}>The full path of the project folder on this computer. Recent and known folders are offered as you type.</span>
            </div>

            <div className="admin-field" role="radiogroup" aria-label="Skills and rules">
              <span className="admin-field-label">Skills and rules</span>
              {(options?.profiles ?? ['clean', 'recommended', 'full']).map((p) => (
                <label key={p} className="init-check">
                  <input type="radio" name={`${ids}-profile`} value={p} checked={profile === p} onChange={() => setProfile(p)} />
                  <span><strong>{p[0]?.toUpperCase()}{p.slice(1)}</strong> <span className="hint">{PROFILE_TEXT[p] ?? ''}</span></span>
                </label>
              ))}
            </div>

            <div className="admin-field">
              <span className="admin-field-label">IDEs and agents to connect</span>
              <label className="init-check">
                <input type="checkbox" checked={autoIdes} onChange={(e) => setAutoIdes(e.target.checked)} />
                <span>Let ax choose <span className="hint">(the default: the IDEs saved for this project, else the ones it finds on this computer)</span></span>
              </label>
              {!autoIdes && (
                <div className="init-ides" role="group" aria-label="IDEs and agents">
                  {(options?.ides ?? []).map((ide) => (
                    <label key={ide.id} className="init-check">
                      <input type="checkbox" checked={ides.includes(ide.id)} onChange={(e) => toggleIde(ide.id, e.target.checked)} />
                      <span>{ide.label}</span>
                    </label>
                  ))}
                  {ides.length === 0 && <span className="hint">None ticked: ax connects no IDE.</span>}
                </div>
              )}
            </div>

            <div className="admin-field">
              <span className="admin-field-label">More</span>
              <label className="init-check">
                <input type="checkbox" checked={workspace} onChange={(e) => setWorkspace(e.target.checked)} />
                <span>Monorepo <span className="hint">(find the members and write them to ax.json)</span></span>
              </label>
              <label className="init-check">
                <input type="checkbox" checked={serve} onChange={(e) => setServe(e.target.checked)} />
                <span>Serve it for AX Admin on port</span>
                <input aria-label="Port" className="settings-input settings-input--mono init-port" inputMode="numeric" value={port} disabled={!serve} onChange={(e) => setPort(e.target.value.replace(/[^0-9]/g, ''))} />
              </label>
              <span className="admin-field-hint">Writes .ax/remote-mcp.json with an admin key that AX Admin keeps; an existing file is left as it is.</span>
              <label className="init-check">
                <input type="checkbox" checked={hooks} onChange={(e) => setHooks(e.target.checked)} />
                <span>Git hooks <span className="hint">(ax sync after commit, merge and checkout; off passes --no-hooks, then keep the index fresh with ax sync)</span></span>
              </label>
              <label className="init-check">
                <input type="checkbox" checked={statusline} onChange={(e) => setStatusline(e.target.checked)} />
                <span>Claude Code status line <span className="hint">(when Claude Code is connected, ax statusline records Claude's plan limits for the Usage page; a status line you have keeps running first)</span></span>
              </label>
              <p className="admin-field-hint init-global" data-testid="init-global-note">
                Outside this folder, ax init also installs the Cursor savings hook for your user account ({host.shell === 'powershell' ? '%USERPROFILE%\\.cursor\\hooks.json' : '~/.cursor/hooks.json'}, with ax-session-model.sh beside it) and imports the Claude and Cursor savings logs. It is shared by every project and stays when this project is removed.
              </p>
            </div>

            {needsRerun && (
              <div className="admin-field">
                <label className="init-check init-rerun">
                  <input type="checkbox" checked={rerun} onChange={(e) => { setRerun(e.target.checked); setProblem(null); }} />
                  <span><strong>Re-run on an existing project</strong> <span className="hint">This folder is already an ax project. ax init then only syncs: .ax and its database stay as they are.</span></span>
                </label>
              </div>
            )}
            <button type="submit" hidden />
          </fieldset>
        </form>

        <section aria-label="Commands" className="init-commands">
          <h4 className="env-subtitle">What runs</h4>
          {preview ? <Code text={preview} language="shell" /> : <p className="hint">Choose a folder to see the commands.</p>}
          {preview && serve && <p className="hint">ax mcp remote init only runs when the folder has no .ax/remote-mcp.json yet; an existing one is kept.</p>}
        </section>

        {(job || lines.length > 0) && (
          <section aria-label="Output" className="init-output">
            <h4 className="env-subtitle">Output</h4>
            <div ref={outRef} className="init-log" data-testid="init-output" role="log" aria-live="polite">
              <Code text={lines.join('\n') || 'Starting…'} language="plaintext" copy={lines.length > 0} />
            </div>
            {job?.state === 'done' && (
              <p className="settings-toast settings-toast--ok" role="status">
                {job.canConnect
                  ? 'The project is initialized. Start it and connect AX Admin to it.'
                  : job.configExists
                    ? 'The project is initialized. Its serving configuration was already there: start it from Environments and connect with its key.'
                    : 'The project is initialized.'}
              </p>
            )}
          </section>
        )}
      </div>
    </Blade>
  );
}
