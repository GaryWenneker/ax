import { useEffect, useId, useRef, useState } from 'react';
import { ApiError, connectInit, freePort, initJob, initOptions, startInit, type InitJob, type InitOptions } from '../api';
import { initCommands, type HostInfo } from '../commands';
import Badge from './Badge';
import Code from './Code';
import FolderPicker from './FolderPicker';
import TerminalOutput from './TerminalOutput';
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

/** The ways ax init can treat the project's skills, rules and policy, in the order offered. */
const PROFILE_LABEL: Record<string, string> = {
  existing: 'Keep what is there',
  clean: 'Clean',
  recommended: 'Recommended',
  full: 'Full',
  custom: 'Only these',
  import: 'Import a saved selection',
};
const PROFILE_TEXT: Record<string, string> = {
  existing: 'Keeps the selection and every rule, skill and policy file the project has now; nothing is switched on or off (the default for a project that has .ax).',
  clean: 'No optional skills or rules (the default for a new project).',
  recommended: 'The skills and rules ax recommends for most projects.',
  full: 'Every bundled skill and rule.',
  custom: 'Exactly the skills and rules you name by id; everything else bundled is off.',
  import: 'The selection saved with ax configure --export, from a file.',
};
/** The extras beside what MCP or CLI needs, in the order offered. All off unless chosen. */
const EXTRA_LABEL: Record<'stacks' | 'savings' | 'statusline', [string, string]> = {
  stacks: ['Stack rules and skills', 'for the languages and frameworks ax finds in the folder'],
  savings: ['Savings hook', 'the Cursor savings hook and the import of the Claude and Cursor savings logs, for your user account outside this folder'],
  statusline: ['Claude Code status line', 'ax statusline records Claude\'s plan limits for the Usage page; a status line you have keeps running first'],
};
/** Profiles that replace the current selection on a project that already has one. */
const REPLACES = new Set(['clean', 'recommended', 'full', 'custom', 'import']);
const idsOf = (raw: string) => raw.split(/[\s,]+/).map((x) => x.trim()).filter(Boolean);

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
  const [mode, setMode] = useState<'keep' | 'mcp' | 'cli'>(initialized ? 'keep' : 'mcp');
  const [modeTouched, setModeTouched] = useState(false);
  const chooseMode = (next: 'keep' | 'mcp' | 'cli') => { setMode(next); setModeTouched(true); };
  const [withPolicy, setWithPolicy] = useState(false);
  const [extraOn, setExtraOn] = useState<Record<'stacks' | 'savings' | 'statusline', boolean>>({ stacks: false, savings: false, statusline: false });
  const [profile, setProfile] = useState(initialized ? 'existing' : 'clean');
  const [profileTouched, setProfileTouched] = useState(false);
  const [extraIds, setExtraIds] = useState('');
  const [importFile, setImportFile] = useState('');
  const [sharedPolicy, setSharedPolicy] = useState('');
  const [workspace, setWorkspace] = useState(false);
  const [hooks, setHooks] = useState(true);
  const [autoIdes, setAutoIdes] = useState(true);
  const [ides, setIdes] = useState<string[]>([]);
  const [serve, setServe] = useState(true);
  const [port, setPort] = useState(initialPort ? String(initialPort) : '');
  const [rerun, setRerun] = useState(false);
  const [needsRerun, setNeedsRerun] = useState(initialized);
  const [problem, setProblem] = useState<string | null>(null);
  const [job, setJob] = useState<InitJob | null>(null);
  const [lines, setLines] = useState<string[]>([]);
  const [connecting, setConnecting] = useState(false);
  const folderRef = useRef<HTMLButtonElement>(null);
  const [picking, setPicking] = useState(false);
  const rerunRef = useRef<HTMLInputElement>(null);
  const outRef = useRef<HTMLDivElement>(null);

  useEffect(() => { folderRef.current?.focus(); }, []);
  const [folderIsAx, setFolderIsAx] = useState(initialized);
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
  // Without the rules-and-skills extra, a new project starts clean and an existing one keeps what it has.
  const effectiveProfile = withPolicy ? profile : (folderIsAx || needsRerun ? 'existing' : 'clean');
  const select = !withPolicy || profile === 'import' ? [] : idsOf(extraIds);
  const team = withPolicy ? sharedPolicy.trim() : '';
  const extras = [...(withPolicy ? ['policy'] : []), ...(['stacks', 'savings', 'statusline'] as const).filter((e) => extraOn[e])];
  const preview = trimmed ? initCommands(host, trimmed, { mode: mode === 'keep' ? null : mode, extras, profile: effectiveProfile, workspace, hooks, ides: autoIdes ? null : ides, servePort: servePort && Number.isInteger(servePort) ? servePort : null, select, importFile: importFile.trim(), sharedPolicy: team }) : null;
  const running = job?.state === 'running';
  const dirty = !job && (folder !== initialFolder || modeTouched || extras.length > 0 || profileTouched || extraIds.trim() !== '' || importFile.trim() !== '' || sharedPolicy.trim() !== '' || workspace || !hooks || !autoIdes);

  const run = async (again = rerun) => {
    if (!trimmed) { setProblem('Choose the folder to initialize'); folderRef.current?.focus(); return; }
    if (withPolicy && profile === 'custom' && select.length === 0) { setProblem('Name the skills and rules to enable, by id'); return; }
    if (withPolicy && profile === 'import' && !importFile.trim()) { setProblem('Give the selection file to import'); return; }
    if (serve && (!Number.isInteger(servePort) || (servePort ?? 0) < 1024 || (servePort ?? 0) > 65535)) { setProblem('Choose a port from 1024 to 65535'); return; }
    setProblem(null);
    setLines([]);
    try {
      const j = await startInit({ folder: trimmed, ...(mode === 'keep' ? {} : { mode }), extras, profile: effectiveProfile, workspace, hooks, ides: autoIdes ? null : ides, rerun: again, servePort: serve ? servePort : null, statusline: extraOn.statusline, select, import: withPolicy && profile === 'import' ? importFile.trim() : null, sharedPolicy: team || null });
      remember(trimmed);
      setLines(j.lines);
      setJob(j);
    } catch (e) {
      if (e instanceof ApiError && e.code === 'already_initialized') {
        setNeedsRerun(true);
        // An existing project keeps its skills, rules and policy unless the user chose otherwise.
        if (!profileTouched) setProfile('existing');
        if (!modeTouched) setMode('keep');
        setFolderIsAx(true);
        // The option sits under the folder: bring it into view, so the message points at something you can see.
        window.setTimeout(() => { rerunRef.current?.scrollIntoView({ block: 'center', behavior: 'smooth' }); rerunRef.current?.focus({ preventScroll: true }); }, 0);
        setProblem('This folder is already an ax project. Tick Re-run on an existing project under the folder, or press Re-run: ax init then only syncs and leaves .ax as it is.');
        return;
      }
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
          {needsRerun && !rerun && (!job || job.state === 'failed') && (
            <button type="button" className="btn btn-sm btn-subtle" disabled={!options} onClick={() => { setRerun(true); void run(true); }} data-testid="init-rerun-run"><Icon name="sync" /> Re-run</button>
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
              <button ref={folderRef} type="button" id={`${ids}-folder`} className={`fp-field${trimmed ? '' : ' fp-field--empty'}`} onClick={() => setPicking(true)} aria-describedby={`${ids}-folder-hint`} data-testid="init-folder" data-folder={trimmed}>
                <Icon name={folderIsAx ? 'folder-active' : 'folder'} className="fp-icon" />
                <span className="fp-field-path mono">{trimmed || 'Choose a folder…'}</span>
                {trimmed && folderIsAx && <span className="chip fp-chip--ax">ax project</span>}
                <span className="fp-field-action">{trimmed ? 'Change' : 'Browse'}</span>
              </button>
              <span className="admin-field-hint" id={`${ids}-folder-hint`}>The project folder on this computer. Click to browse; recent and known folders are one click away.</span>
              {needsRerun && (
                <label className="init-check init-rerun" data-testid="init-rerun">
                  <input ref={rerunRef} type="checkbox" checked={rerun} onChange={(e) => { setRerun(e.target.checked); setProblem(null); }} />
                  <span><strong>Re-run on an existing project</strong> <span className="hint">This folder is already an ax project. ax init then only syncs: .ax and its database stay as they are.</span></span>
                </label>
              )}
            </div>

            <div className="admin-field" role="radiogroup" aria-label="How agents use ax">
              <span className="admin-field-label">How agents use ax</span>
              {(folderIsAx || needsRerun) && (
                <label className="init-check">
                  <input type="radio" name={`${ids}-mode`} value="keep" checked={mode === 'keep'} onChange={() => chooseMode('keep')} data-testid="init-mode-keep" />
                  <span><strong>Keep what the project uses</strong> <span className="hint">MCP or CLI only, as it was initialized.</span></span>
                </label>
              )}
              <label className="init-check">
                <input type="radio" name={`${ids}-mode`} value="mcp" checked={mode === 'mcp'} onChange={() => chooseMode('mcp')} data-testid="init-mode-mcp" />
                <span><strong>MCP</strong> <span className="hint">The ax MCP server, connected to the IDEs below (recommended).</span></span>
              </label>
              <label className="init-check">
                <input type="radio" name={`${ids}-mode`} value="cli" checked={mode === 'cli'} onChange={() => chooseMode('cli')} data-testid="init-mode-cli" />
                <span><strong>CLI only</strong> <span className="hint">The ax command, with the instruction files and hooks the agents need; no MCP server.</span></span>
              </label>
              <span className="admin-field-hint">ax init installs only what this needs. Everything else is an extra below and is off unless you tick it.</span>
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

            <div className="admin-field" data-testid="init-extras">
              <span className="admin-field-label">Extras (optional)</span>
              <span className="admin-field-hint">None is needed to run ax. Nothing here is installed unless you tick it.</span>
              <label className="init-check">
                <input type="checkbox" checked={withPolicy} onChange={(e) => { setWithPolicy(e.target.checked); if (e.target.checked && !profileTouched && !(folderIsAx || needsRerun)) setProfile('recommended'); }} data-testid="init-extra-policy" />
                <span><strong>Rules and skills</strong> <span className="hint">bundled rules and skills, and a team policy</span></span>
              </label>
              {withPolicy && (
              <div className="init-sub" role="radiogroup" aria-label="Skills, rules and policy">
              {(options?.profiles ?? ['existing', 'clean', 'recommended', 'full', 'custom', 'import']).filter((p) => p !== 'clean').map((p) => (
                <label key={p} className="init-check">
                  <input type="radio" name={`${ids}-profile`} value={p} checked={profile === p} onChange={() => { setProfile(p); setProfileTouched(true); }} data-testid={`init-profile-${p}`} />
                  <span><strong>{PROFILE_LABEL[p] ?? `${p[0]?.toUpperCase()}${p.slice(1)}`}</strong> <span className="hint">{PROFILE_TEXT[p] ?? ''}</span></span>
                </label>
              ))}
              {profile === 'import' ? (
                <div className="init-sub">
                  <label className="admin-field-label" htmlFor={`${ids}-import`}>Selection file</label>
                  <input id={`${ids}-import`} className="settings-input settings-input--mono" value={importFile} onChange={(e) => setImportFile(e.target.value)} placeholder={host.shell === 'powershell' ? 'C:\\Users\\me\\selection.json' : '/Users/me/selection.json'} spellCheck={false} autoComplete="off" data-testid="init-import" />
                </div>
              ) : (
                <div className="init-sub">
                  <label className="admin-field-label" htmlFor={`${ids}-select`}>{profile === 'custom' ? 'Skill and rule ids' : 'Also enable (optional)'}</label>
                  <input id={`${ids}-select`} className="settings-input settings-input--mono" value={extraIds} onChange={(e) => setExtraIds(e.target.value)} placeholder="capture, old-coder" spellCheck={false} autoComplete="off" data-testid="init-select" />
                  <span className="admin-field-hint">Ids as ax configure lists them, separated by commas. What they need is enabled with them.</span>
                </div>
              )}
              {(needsRerun || initialized) && REPLACES.has(profile) && (
                <span className="admin-field-hint init-warn" data-testid="init-replaces">This replaces the project's selection of bundled skills and rules. Rules and skills you wrote yourself stay as they are; choose Keep what is there to change nothing.</span>
              )}
                <div className="init-sub">
                  <label className="admin-field-label" htmlFor={`${ids}-shared`}>Team policy (optional)</label>
                  <input id={`${ids}-shared`} className="settings-input settings-input--mono" value={sharedPolicy} onChange={(e) => setSharedPolicy(e.target.value)} placeholder="/shared/policy or git@host:team/policy.git" spellCheck={false} autoComplete="off" data-testid="init-shared-policy" />
                  <span className="admin-field-hint">A shared policy folder or git repository whose rules and skills this project also uses (ax policy shared add).</span>
                </div>
              </div>
              )}
              {(['stacks', 'savings', 'statusline'] as const).map((e) => (
                <label key={e} className="init-check">
                  <input type="checkbox" checked={extraOn[e]} onChange={(ev) => setExtraOn((old) => ({ ...old, [e]: ev.target.checked }))} data-testid={`init-extra-${e}`} />
                  <span><strong>{EXTRA_LABEL[e][0]}</strong> <span className="hint">{EXTRA_LABEL[e][1]}</span></span>
                </label>
              ))}
              {extraOn.savings && (
                <p className="admin-field-hint init-global" data-testid="init-global-note">
                  The savings hook is written for your user account ({host.shell === 'powershell' ? '%USERPROFILE%\\.cursor\\hooks.json' : '~/.cursor/hooks.json'}, with ax-session-model.sh beside it). It is shared by every project and stays when this project is removed.
                </p>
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
            </div>

            <button type="submit" hidden />
          </fieldset>
        </form>

        {picking && (
          <FolderPicker start={trimmed || null} shortcuts={suggestions}
            onClose={() => setPicking(false)}
            onPick={({ path, ax }) => {
              setPicking(false);
              setFolder(path);
              setFolderIsAx(ax);
              setNeedsRerun(ax);
              setRerun(false);
              if (!profileTouched) setProfile(ax ? 'existing' : 'clean');
              if (!modeTouched || (mode === 'keep' && !ax)) setMode(ax ? 'keep' : 'mcp');
              setProblem(null);
            }} />
        )}
        <section aria-label="Commands" className="init-commands">
          <h4 className="env-subtitle">What runs</h4>
          {preview ? <Code text={preview} language="shell" /> : <p className="hint">Choose a folder to see the commands.</p>}
          {preview && serve && <p className="hint">ax mcp remote init only runs when the folder has no .ax/remote-mcp.json yet; an existing one is kept.</p>}
        </section>

        {(job || lines.length > 0) && (
          <section aria-label="Output" className="init-output">
            <h4 className="env-subtitle">Output</h4>
            <div ref={outRef} className="init-log" data-testid="init-output" role="log" aria-live="polite">
              <TerminalOutput lines={lines} running={running} title="ax init" />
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
