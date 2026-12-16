import { useCallback, useEffect, useId, useMemo, useRef, useState, type ReactNode } from 'react';
import { ApiError, callTool, type Tool } from '../api';
import { parseInfo, type AccessInfo } from '../accessModel';
import { useActiveConnection } from '../activeConnection';
import Badge from '../components/Badge';
import ConfirmDialog from '../components/ConfirmDialog';
import { setLeaveGuard } from '../leaveGuard';
import { MODES, modeAllows, type Mode } from '../pages';
import {
  changedKeys, errorDetail, errorKey, isVisible, matches, moduleOffAsk, parseSettings, payload, problems, renameAsk, sectionsOf, touchesModules, unsavedLabel,
  learnedBanner, readOnlyText, rowNotes,
  type LearnedMemoryFacts, type ModuleFacts, type SettingDef, type SettingValue, type SettingsData, type Values,
} from '../settingsModel';
import { announceModulesChanged, orchestrationNotBuiltIn } from '../modulesModel';
import AccentPicker from '../components/AccentPicker';
import ThemePicker from '../components/ThemePicker';
import { CLIENTS, entryFor, projectAddress, type ClientId } from '../connectModel';
import { useMode, useToast } from '../store/hooks';
import Icon from '../ui/Icon';
import { PageHero, PageShell } from '../ui/Layout';
import { AccessPanel, accessSections, type AccessSection } from './settingsAccess';
import { API_KEYS_SECTION, ApiKeysPanel } from './settingsApiKeys';
import { KNOWLEDGE_SECTION, KnowledgePanel } from './settingsKnowledge';
import { PLUGINS_SECTION, PluginsPanel } from './settingsPlugins';
import { SEEDING_SECTION, SeedingPanel } from './settingsSeeding';
import { SIGN_INS_SECTION, SignInsPanel } from './settingsSignIns';
import { VAULT_SECTION, VaultPanel } from './settingsVault';
import { REVIEW_SECTION, ReviewPanel } from './settingsReview';
import { GLOBAL_POLICY_SECTION, GlobalPolicyPanel } from './settingsGlobalPolicy';
import { PACK_SECTION, PackPanel } from './settingsPack';
import { SHARE_SECTION, SharePanel } from './settingsShare';
import { LOGIN_SECTION, LoginPanel } from './settingsLogin';
import { SEMANTIC_SECTION, SemanticPanel } from './settingsSemantic';
import { ANSWER_MODEL_SECTION, AnswerModelPanel } from './settingsAnswerModel';
import { CHAT_STYLE_SECTION, ChatStylePanel } from './settingsChatStyle';
import { parseNeural, type NeuralFacts } from '../neuralModel';
import { parseServer, stopAsk, stopped, type ServerFacts } from '../serverModel';
import '../styles/pages/settings.css';
import Code from '../components/Code';

const STATUS = 'status';
const BROWSER = 'browser';
const CONNECT = 'connect';
const PAGE = 'system-settings';
/** The lowest experience mode that shows this page (see PAGES). */
const PAGE_MODE: Mode = 'pro';

type Load =
  | { state: 'loading' }
  | { state: 'error'; message: string }
  | { state: 'ready'; data: SettingsData };

/** What is done on the machine itself, with the command line of Ax there. */
const LOCAL_ONLY: readonly { icon: string; label: string; why: string }[] = [
  { icon: 'device-desktop', label: 'IDE installers and the vault drive', why: 'They install or mount things on that machine.' },
  { icon: 'broadcast', label: 'Sharing the Command Center on the local network', why: 'It belongs to the Command Center process, which this server does not run.' },
  { icon: 'shield', label: 'Adding a passkey, and member passwords', why: 'A passkey is bound to the address of the Command Center; a password is set there.' },
  { icon: 'remote', label: 'Starting this server', why: 'A stopped server cannot receive a call.' },
];

function zones(): string[] {
  try {
    return (Intl as unknown as { supportedValuesOf?: (key: string) => string[] }).supportedValuesOf?.('timeZone') ?? [];
  } catch {
    return [];
  }
}

function Switch({ id, checked, onChange, describedBy, disabled }: { id: string; checked: boolean; onChange: (next: boolean) => void; describedBy: string; disabled?: boolean }) {
  return (
    <button id={id} type="button" role="switch" aria-checked={checked} aria-describedby={describedBy} className="stg-switch" disabled={disabled} onClick={() => onChange(!checked)}>
      <span className="stg-switch-track" aria-hidden="true"><span className="stg-switch-thumb" /></span>
      <span className="stg-switch-text">{checked ? 'On' : 'Off'}</span>
    </button>
  );
}

function Control({ def, value, onChange, id, describedBy, invalid }: {
  def: SettingDef;
  value: SettingValue;
  onChange: (next: SettingValue) => void;
  id: string;
  describedBy: string;
  invalid: boolean;
}) {
  const listId = useId();
  const timeZones = useMemo(() => (def.type === 'timezone' ? zones() : []), [def.type]);
  const common = { id, 'aria-describedby': describedBy, 'aria-invalid': invalid || undefined };
  if (def.readOnly) {
    // Shown, never changed: a switch is disabled, any other value read-only text.
    if (def.type === 'boolean') return <Switch id={id} checked={value === true} onChange={() => undefined} describedBy={describedBy} disabled />;
    const shown = readOnlyText(def, value);
    return <textarea id={id} aria-describedby={describedBy} className="stg-input stg-input--mono stg-readonly" readOnly rows={Math.min(8, Math.max(2, shown.split('\n').length))} value={shown} placeholder="None found yet" />;
  }
  switch (def.type) {
    case 'boolean':
      return <Switch id={id} checked={value === true} onChange={onChange} describedBy={describedBy} />;
    case 'enum':
      return (
        <select {...common} className="stg-input stg-select" value={typeof value === 'string' ? value : ''} onChange={(e) => onChange(e.target.value)}>
          {def.options?.map((option) => <option key={option.value} value={option.value}>{option.label}</option>)}
        </select>
      );
    case 'integer':
    case 'number': {
      const limited = value !== null;
      const start = def.min ?? 0;
      // A switched-off number starts at the server's suggestion; an older server sends none.
      const initial = def.initial ?? (typeof def.default === 'number' ? def.default : Math.max(start, 8000));
      const unit = def.unit ?? (def.key === 'context.budgetTokens' ? 'tokens' : undefined);
      const step = def.type === 'number' ? 0.01 : def.min && def.min >= 1000 ? 1000 : 1;
      return (
        <div className="stg-number">
          {def.nullable && (
            <Switch id={`${id}-on`} checked={limited} onChange={(on) => onChange(on ? initial : null)} describedBy={describedBy} />
          )}
          {limited && (
            <input
              {...common}
              className="stg-input stg-input--num"
              type="number"
              inputMode={def.type === 'number' ? 'decimal' : 'numeric'}
              min={def.min}
              max={def.max}
              step={step}
              value={typeof value === 'number' && Number.isFinite(value) ? value : ''}
              onChange={(e) => onChange(e.target.value === '' ? Number.NaN : Number(e.target.value))}
            />
          )}
          {limited && unit && <span className="stg-unit">{unit}</span>}
        </div>
      );
    }
    case 'timezone':
      return (
        <>
          <input {...common} className="stg-input" type="text" list={listId} placeholder="Local time of each viewer" spellCheck={false} autoComplete="off" value={typeof value === 'string' ? value : ''} onChange={(e) => onChange(e.target.value)} />
          <datalist id={listId}>{timeZones.map((zone) => <option key={zone} value={zone} />)}</datalist>
        </>
      );
    default:
      return <input {...common} className={`stg-input${def.type === 'envName' ? ' stg-input--mono' : ''}`} type="text" spellCheck={false} autoComplete="off" value={typeof value === 'string' ? value : ''} onChange={(e) => onChange(e.target.value)} />;
  }
}

function Row({ def, value, saved, problem, source, onChange }: {
  def: SettingDef;
  value: SettingValue;
  saved: SettingValue;
  problem: string | undefined;
  /** Where the saved value comes from, for a personal setting. */
  source?: string | undefined;
  onChange: (next: SettingValue) => void;
}) {
  const id = useId();
  const changed = value !== saved;
  const isDefault = value === def.default;
  const notes = rowNotes(def);
  const describedBy = `${id}-about${notes.length > 0 ? ` ${id}-notes` : ''}${problem ? ` ${id}-problem` : ''}`;
  return (
    <div className={`stg-row${changed ? ' stg-row--changed' : ''}${problem ? ' stg-row--error' : ''}`} data-setting={def.key}>
      <div className="stg-row-text">
        <label className="stg-row-label" htmlFor={id}>{def.label}</label>
        <p className="stg-row-about" id={`${id}-about`}>{def.description}</p>
        {notes.length > 0 && (
          <p className="stg-row-about" id={`${id}-notes`} data-testid="setting-notes">
            {notes.map((note) => <span key={note} className="stg-banner-note">{note}</span>)}
          </p>
        )}
        <div className="stg-row-meta">
          <code className="stg-key">{def.key}</code>
          {def.scope === 'machine' && <Badge icon="server" label="whole machine" tone="info" />}
          {def.readOnly && <Badge icon="lock" label="read-only" />}
          {source && source !== 'default' && <Badge icon="file" label={`from ${source}`} tone="info" />}
          {!def.readOnly && changed && <Badge icon="edit" label="modified" tone="warn" />}
          {!def.readOnly && !changed && isDefault && <Badge icon="circle-outline" label="default" />}
        </div>
      </div>
      <div className="stg-row-control">
        <Control def={def} value={value} onChange={onChange} id={id} describedBy={describedBy} invalid={Boolean(problem)} />
        {!isDefault && !def.readOnly && (
          <button type="button" className="stg-reset" onClick={() => onChange(def.default)} title="Back to the default" aria-label={`Set ${def.label} back to the default`}>
            <Icon name="discard" />
          </button>
        )}
      </div>
      {problem && <p className="stg-row-problem" id={`${id}-problem`} role="alert"><Icon name="error" /> {problem}</p>}
    </div>
  );
}

function StatusPanel({ data, connection, neural, server, onStop, notBuiltIn }: { data: SettingsData; connection: string; neural: NeuralFacts | null; server: ServerFacts | null; onStop: () => void; notBuiltIn: boolean }) {
  return (
    <>
      <div className="stg-facts">
        <div className="stg-fact">
          <span className="stg-fact-label">Environment</span>
          <span className="stg-fact-value">{connection}</span>
          <Badge icon="play" label="connected" tone="ok" />
        </div>
        <div className="stg-fact">
          <span className="stg-fact-label">Embeddings</span>
          <span className="stg-fact-value">{data.embeddings?.model || 'unknown'}</span>
          {data.embeddings && <Badge icon="symbol-misc" label={`${data.embeddings.backend} backend`} />}
        </div>
        <div className="stg-fact">
          <span className="stg-fact-label">Settings here</span>
          <span className="stg-fact-value">{data.schema.length}</span>
          <Badge icon="repo" label="project" />
        </div>
        {notBuiltIn && (
          <div className="stg-fact" data-testid="module-orchestration-not-built-in">
            <span className="stg-fact-label">Agent orchestration</span>
            <span className="stg-fact-value">Not built in</span>
            <Badge icon="circle-slash" label="this ax binary" />
          </div>
        )}
      </div>
      {data.remote && (
        <>
          <h3 className="stg-sub">This server</h3>
          <p className="stg-panel-about">What the remote MCP server reports about itself.</p>
          <dl className="stg-server" data-testid="server-facts">
            <div><dt>Public address</dt><dd><code>{data.remote.publicUrl}</code></dd></div>
            <div><dt>Project</dt><dd><code>{data.remote.project}</code></dd></div>
            <div><dt>Project address</dt><dd><code>{data.remote.projectUrl}</code></dd></div>
            <div><dt>Sign-in</dt><dd>{data.remote.signIn}</dd></div>
            <div><dt>Replication</dt><dd>{data.remote.replication ? 'Can run on this server' : 'Not available on this server'}</dd></div>
          </dl>
          {server?.canStop && (
            <div className="stg-danger-zone" data-testid="stop-server">
              <div>
                <strong>Stop this server</strong>
                <p className="stg-panel-about">Ends the server for every project and agent. It cannot be started again from ax-admin.</p>
              </div>
              <button type="button" className="stg-btn stg-btn--danger" onClick={onStop}><Icon name="debug-stop" /> Stop the server…</button>
            </div>
          )}
        </>
      )}
      {neural && (
        <>
          <h3 className="stg-sub">Neural Intelligence</h3>
          <p className="stg-panel-about">What the environment reports about ranking and prediction. Read-only.</p>
          <dl className="stg-server" data-testid="neural-facts">
            <div><dt>State</dt><dd>{neural.enabled ? `On, ${neural.mode} mode` : 'Off'}</dd></div>
            <div><dt>Model</dt><dd><code>{neural.model}</code></dd></div>
            <div><dt>Ranking</dt><dd>{neural.ranking ? 'Active' : 'Not active'}</dd></div>
            <div><dt>Prediction</dt><dd>{neural.prediction ? 'Active' : 'Not active'}</dd></div>
            <div><dt>Learning</dt><dd>{neural.learning ? 'On' : 'Off'}</dd></div>
            {neural.capabilities.map((capability) => (
              <div key={capability.name}><dt>{capability.name}</dt><dd><Badge icon={capability.active ? 'check' : 'circle-outline'} label={capability.status} tone={capability.active ? 'ok' : undefined} /> <span className="stg-cap-detail">{capability.detail}</span></dd></div>
            ))}
          </dl>
          {neural.problem && <div className="stg-banner stg-banner--warn" role="alert"><Icon name="warning" /><span>{neural.problem}</span></div>}
        </>
      )}
      <h3 className="stg-sub">Managed on the machine itself</h3>
      <p className="stg-panel-about">These are done with the <code>ax</code> command on the machine that runs Ax.</p>
      <ul className="stg-local">
        {/* fixed-list: the commands that only run on the machine itself */}
        {LOCAL_ONLY.map((item) => (
          <li key={item.label}>
            <Icon name={item.icon} className="stg-local-icon" />
            <span><strong>{item.label}</strong><span className="stg-local-why">{item.why}</span></span>
          </li>
        ))}
      </ul>
    </>
  );
}

function BrowserPanel({ locked }: { locked: boolean }) {
  const { mode, setMode } = useMode();
  return (
    <>
      <h3 className="stg-subtitle">Theme</h3>
      <ThemePicker />
      <h3 className="stg-subtitle">Accent color</h3>
      <AccentPicker />
      <p className="stg-panel-about">The theme and the accent color are remembered in this browser only.</p>
      <h3 className="stg-subtitle">Experience mode</h3>
      <div className="stg-modes" role="radiogroup" aria-label="Experience mode">
        {MODES.map((def, index) => {
          const hidesPage = !modeAllows(def.id, PAGE_MODE);
          const blocked = locked && hidesPage;
          return (
            <button key={def.id} type="button" role="radio" aria-checked={mode === def.id} aria-disabled={blocked || undefined} className={`stg-mode stg-mode--${def.id}`} onClick={() => { if (!blocked && mode !== def.id) setMode(def.id); }}>
              <span className="stg-mode-top">
                <Icon name={def.icon} className="stg-mode-icon" />
                <span className="stg-mode-level" aria-hidden="true">{'▮'.repeat(index + 1)}{'▯'.repeat(MODES.length - index - 1)}</span>
              </span>
              <span className="stg-mode-name">{def.label}</span>
              <span className="stg-mode-tagline">{def.tagline}</span>
              <span className="stg-mode-about">{def.description}</span>
              {hidesPage && <span className="stg-mode-note">{blocked ? 'Save or discard your changes first: this mode hides Settings.' : 'Hides this Settings page. The mode button in the sidebar brings it back.'}</span>}
            </button>
          );
        })}
      </div>
      <p className="stg-panel-about">The mode is remembered in this browser only. Nothing on the server changes.</p>
    </>
  );
}

function CopyEntry({ client, url }: { client: ClientId; url: string }) {
  const def = CLIENTS.find((c) => c.id === client) ?? CLIENTS[0];
  const [copied, setCopied] = useState(false);
  const field = useRef<HTMLPreElement>(null);
  const entry = entryFor(client, url);
  const copy = async () => {
    try {
      await navigator.clipboard.writeText(entry);
      setCopied(true);
    } catch {
      // No clipboard permission: select the text so it can be copied by hand.
      const range = document.createRange();
      if (field.current) range.selectNodeContents(field.current);
      const selection = window.getSelection();
      selection?.removeAllRanges();
      selection?.addRange(range);
    }
  };
  return (
    <div className="stg-entry" data-client={client}>
      <div className="stg-entry-head">
        <span><strong>{def?.label}</strong><span className="stg-entry-file"> in <code>{def?.file}</code></span></span>
        <button type="button" className="stg-btn" onClick={() => void copy()} aria-label={`Copy the entry for ${def?.label}`}><Icon name={copied ? 'check' : 'copy'} /> {copied ? 'Copied' : 'Copy'}</button>
      </div>
      <p className="stg-panel-about">{def?.about}</p>
      <Code ref={field} className="stg-entry-code" tabIndex={0} text={entry} language="json" aria-label={`Entry for ${def?.label}`} />
    </div>
  );
}

function ConnectPanel({ url }: { url: string }) {
  return (
    <>
      <div className="stg-fact stg-fact--wide" data-testid="project-address">
        <span className="stg-fact-label">MCP address of this project</span>
        <code className="stg-fact-code">{url}</code>
      </div>
      <p className="stg-panel-about">Merge the entry into the file of the client. It names the address only: the client signs in itself, and nothing is installed on the server.</p>
      {CLIENTS.map((client) => <CopyEntry key={client.id} client={client.id} url={url} />)}
    </>
  );
}

const NO_SETTINGS: SettingsData = { settings: {}, schema: [], embeddings: null, remote: null, warnings: [], modules: { orchestration: null, learnedMemory: null }, sources: {}, chat: null };

/** The state the server enforces for Agent orchestration, above its rows. */
function ModuleState({ facts }: { facts: ModuleFacts | null }) {
  if (!facts) return null;
  return (
    <div className={`stg-banner ${facts.enabled ? 'stg-banner--ok' : 'stg-banner--info'}`} role="status" data-testid="module-orchestration">
      <Icon name={facts.enabled ? 'pass' : 'circle-slash'} />
      {facts.builtIn === false ? <span><strong>Agent orchestration is not built in</strong> to this ax binary. It has no settings or pages here.</span> : <span>
        <strong>Agent orchestration is {facts.enabled ? 'on' : 'off'}</strong>
        {facts.enabled
          ? ` for this project: its pages are in the navigation, at most ${facts.maxConcurrency} run${facts.maxConcurrency === 1 ? '' : 's'} at once.`
          : `: ${facts.reason || 'it is switched off'}. Its pages are hidden and nothing starts. Stored data is kept.`}
        {facts.notes.map((note) => <span key={note} className="stg-banner-note">Ignored: {note}</span>)}
      </span>}
    </div>
  );
}

/** The state the server enforces for Learned memory and training, above their rows (P13 decision 1). */
function LearnedState({ facts }: { facts: LearnedMemoryFacts | null }) {
  const banner = learnedBanner(facts);
  if (!banner) return null;
  return (
    <div className={`stg-banner stg-banner--${banner.tone}`} role="status" aria-label="Learned memory state" data-testid="module-learned-memory">
      <Icon name={banner.tone === 'ok' ? 'pass' : 'circle-slash'} />
      <span>
        <strong>{banner.title}</strong>
        {banner.lines.map((line) => <span key={line} className="stg-banner-note">{line}</span>)}
      </span>
    </div>
  );
}

export function SettingsPage({ tools }: { tools: readonly Tool[] }) {
  // A credential may have the project settings, the access tools, or both.
  const hasSettings = tools.some((tool) => tool.name === 'ax_settings');
  const hasAccess = tools.some((tool) => tool.name === 'ax_access');
  const hasKeys = tools.some((tool) => tool.name === 'ax_api_keys');
  const hasReplication = tools.some((tool) => tool.name === 'ax_replication');
  const hasKnowledge = tools.some((tool) => tool.name === 'ax_knowledge_export');
  const hasPlugins = tools.some((tool) => tool.name === 'ax_plugins');
  const hasSeeding = tools.some((tool) => tool.name === 'ax_seeding');
  const hasSignIns = tools.some((tool) => tool.name === 'ax_sign_ins');
  const hasVault = tools.some((tool) => tool.name === 'ax_vault_folders');
  const hasSemantic = tools.some((tool) => tool.name === 'ax_neural_model');
  const hasAnswer = tools.some((tool) => tool.name === 'ax_answer');
  const hasReview = tools.some((tool) => tool.name === 'ax_policy_review');
  const hasGlobalPolicy = tools.some((tool) => tool.name === 'ax_global_policy');
  const hasPack = tools.some((tool) => tool.name === 'ax_policy_pack');
  const hasShare = tools.some((tool) => tool.name === 'ax_policy_share');
  const hasLogin = tools.some((tool) => tool.name === 'ax_login');
  const hasNeural = tools.some((tool) => tool.name === 'ax_neural_status');
  const [neural, setNeural] = useState<NeuralFacts | null>(null);
  const hasServer = tools.some((tool) => tool.name === 'ax_server');
  const [serverFacts, setServerFacts] = useState<ServerFacts | null>(null);
  const [stopping, setStopping] = useState<'ask' | 'busy' | 'done' | null>(null);
  const [stopProblem, setStopProblem] = useState<string | null>(null);
  const [renaming, setRenaming] = useState(false);
  const [switchingOff, setSwitchingOff] = useState(false);
  const connection = useActiveConnection();
  const { id: connectionId, changed: connectionChanged } = connection;
  const [load, setLoad] = useState<Load>({ state: 'loading' });
  const [draft, setDraft] = useState<Record<string, SettingValue>>({});
  // `#/system/settings/semantic-search` (the hint on recall surfaces) opens that section.
  const [section, setSection] = useState(() => (window.location.hash.endsWith(`/${SEMANTIC_SECTION}`) ? SEMANTIC_SECTION : window.location.hash.endsWith(`/${ANSWER_MODEL_SECTION}`) ? ANSWER_MODEL_SECTION : hasSettings ? 'agent' : ''));
  const [access, setAccess] = useState<AccessInfo | null>(null);
  const [filter, setFilter] = useState('');
  const [saving, setSaving] = useState(false);
  const [serverProblems, setServerProblems] = useState<Record<string, string>>({});
  const [failure, setFailure] = useState<string | null>(null);
  const toast = useToast();
  const [leaving, setLeaving] = useState<string | null>(null);
  const [showProblems, setShowProblems] = useState(false);
  const ticket = useRef(0);
  const panel = useRef<HTMLDivElement>(null);

  const run = useCallback(async (args: Record<string, unknown>) => {
    try {
      return await callTool(connectionId, 'ax_settings', args);
    } catch (e) {
      if (e instanceof ApiError && e.code === 'connection_changed') {
        connectionChanged('Another window switched ax-admin to a different environment, so this page now shows that one. Nothing was saved.');
        return null;
      }
      throw e;
    }
  }, [connectionId, connectionChanged]);

  const fetchSettings = useCallback(async () => {
    const mine = ++ticket.current;
    if (!hasSettings) {
      setLoad({ state: 'ready', data: NO_SETTINGS });
      return;
    }
    setLoad({ state: 'loading' });
    try {
      const result = await run({});
      if (mine !== ticket.current || !result) return;
      const data = result.isError ? null : parseSettings(result.structuredContent);
      if (!data) {
        setLoad({ state: 'error', message: result.text || 'The environment did not answer with its settings.' });
        return;
      }
      setLoad({ state: 'ready', data });
      setDraft(data.settings);
      setServerProblems({});
      setFailure(null);
      setShowProblems(false);
    } catch (e) {
      if (mine === ticket.current) setLoad({ state: 'error', message: e instanceof Error ? e.message : 'The settings could not be loaded.' });
    }
  }, [run, hasSettings]);

  // What this credential may manage under Access; the sections follow from it.
  useEffect(() => {
    if (!hasAccess) {
      setAccess(null);
      return undefined;
    }
    let current = true;
    callTool(connectionId, 'ax_access', {})
      .then((result) => { if (current && !result.isError) setAccess(parseInfo(result.structuredContent)); })
      .catch(() => { if (current) setAccess(null); });
    return () => { current = false; };
  }, [hasAccess, connectionId]);

  // Read-only facts for the Status section; a failure simply shows none.
  useEffect(() => {
    if (!hasNeural) {
      setNeural(null);
      return undefined;
    }
    let current = true;
    callTool(connectionId, 'ax_neural_status', {})
      .then((result) => { if (current) setNeural(result.isError ? null : parseNeural(result.structuredContent)); })
      .catch(() => { if (current) setNeural(null); });
    return () => { current = false; };
  }, [hasNeural, connectionId]);

  // Whether this server can be stopped from here; a failure simply offers no button.
  useEffect(() => {
    if (!hasServer) {
      setServerFacts(null);
      return undefined;
    }
    let current = true;
    callTool(connectionId, 'ax_server', {})
      .then((result) => { if (current) setServerFacts(result.isError ? null : parseServer(result.structuredContent)); })
      .catch(() => { if (current) setServerFacts(null); });
    return () => { current = false; };
  }, [hasServer, connectionId]);

  const stopServer = useCallback(async () => {
    setStopping('busy');
    setStopProblem(null);
    try {
      const result = await callTool(connectionId, 'ax_server', { action: 'stop', confirm: true });
      if (!result.isError && stopped(result.structuredContent)) {
        setStopping('done');
        return;
      }
      setStopProblem(result.text || 'The server did not stop.');
    } catch (e) {
      setStopProblem(e instanceof Error ? e.message : 'The call failed.');
    }
    setStopping(null);
  }, [connectionId]);

  useEffect(() => {
    void fetchSettings();
    return () => { ticket.current += 1; };
  }, [fetchSettings]);

  const data = load.state === 'ready' ? load.data : null;
  const server: Values = data?.settings ?? {};
  const schema = data?.schema ?? [];
  const changed = useMemo(() => changedKeys(schema, server, draft), [schema, server, draft]);
  const localProblems = useMemo(() => problems(schema, server, draft), [schema, server, draft]);
  const dirty = changed.length > 0;

  // Leaving with unsaved changes asks first: in-app navigation and closing the tab.
  const dirtyRef = useRef(dirty);
  dirtyRef.current = dirty;
  useEffect(() => {
    setLeaveGuard({ page: PAGE, dirty: () => dirtyRef.current, ask: setLeaving });
    const warn = (e: BeforeUnloadEvent) => { if (dirtyRef.current) e.preventDefault(); };
    window.addEventListener('beforeunload', warn);
    return () => {
      setLeaveGuard(null);
      window.removeEventListener('beforeunload', warn);
    };
  }, []);

  const sections = useMemo(() => sectionsOf(schema), [schema]);
  const change = useCallback((key: string, value: SettingValue) => {
    setDraft((current) => ({ ...current, [key]: value }));
    setServerProblems((current) => {
      if (!(key in current)) return current;
      const { [key]: _gone, ...rest } = current;
      return rest;
    });
    setFailure(null);
  }, []);

  const reveal = useCallback((key: string) => {
    const def = schema.find((d) => d.key === key);
    if (!def) return;
    setFilter('');
    setSection(sections.find((s) => s.defs.includes(def))?.section.id ?? def.group);
    window.requestAnimationFrame(() => {
      const row = panel.current?.querySelector<HTMLElement>(`[data-setting="${CSS.escape(key)}"]`);
      row?.querySelector<HTMLElement>('input, select, button')?.focus();
    });
  }, [schema, sections]);

  const save = useCallback(async (moveConfirmed = false, offConfirmed = false) => {
    if (!data || saving || !dirty) return;
    setShowProblems(true);
    const first = Object.keys(localProblems)[0];
    if (first) {
      reveal(first);
      return;
    }
    // Renaming the rules folder moves it on the server: ask first.
    if (!moveConfirmed && renameAsk(connection.name, server, draft)) {
      setRenaming(true);
      return;
    }
    // Switching the module off stops running agents: ask first.
    if (!offConfirmed && moduleOffAsk(connection.name, server, draft)) {
      setSwitchingOff(true);
      return;
    }
    setSaving(true);
    setFailure(null);
    try {
      const result = await run({ action: 'set', values: payload(schema, server, draft) });
      if (!result) return;
      if (result.isError) {
        const key = errorKey(result.text, schema);
        if (key) {
          setServerProblems({ [key]: errorDetail(result.text, key) });
          reveal(key);
        }
        setFailure(key ? 'Nothing was saved. One value was not accepted.' : `Nothing was saved. ${result.text}`);
        return;
      }
      const next = parseSettings(result.structuredContent);
      if (!next) {
        setFailure('The environment saved the change but its answer could not be read. Reload to see the current values.');
        return;
      }
      setLoad({ state: 'ready', data: next });
      setDraft(next.settings);
      setServerProblems({});
      setShowProblems(false);
      toast('ok', `Saved ${changed.length} setting${changed.length === 1 ? '' : 's'} on ${connection.name}.`);
      // The navigation shows a module's pages only while it is on: let it look again.
      if (touchesModules(changed)) announceModulesChanged();
    } catch (e) {
      setFailure(`Nothing was saved. ${e instanceof Error ? e.message : 'The call failed.'}`);
    } finally {
      setSaving(false);
    }
  }, [data, saving, dirty, localProblems, reveal, run, schema, server, draft, changed.length, connection.name, toast]);

  const discard = useCallback(() => {
    setDraft({ ...server });
    setServerProblems({});
    setFailure(null);
    setShowProblems(false);
  }, [server]);

  if (load.state === 'loading') {
    return <PageShell className="stg"><div className="stg-loading" role="status"><span className="stg-spinner" aria-hidden="true" /> Loading settings…</div></PageShell>;
  }
  if (load.state === 'error' || !data) {
    return (
      <PageShell className="stg">
        <div className="stg-banner stg-banner--error" role="alert">
          <Icon name="error" />
          <span>{load.state === 'error' ? load.message : 'The settings could not be loaded.'}</span>
          <button type="button" className="stg-btn" onClick={() => void fetchSettings()}>Try again</button>
        </div>
      </PageShell>
    );
  }

  const problemOf = (key: string) => serverProblems[key] ?? (showProblems ? localProblems[key] : undefined);
  const query = filter.trim();
  const rows = (defs: readonly SettingDef[]): ReactNode => defs
    .filter((def) => isVisible(def, draft))
    .map((def) => (
      <Row key={def.key} def={def} value={draft[def.key] ?? null} saved={server[def.key] ?? null} problem={problemOf(def.key)} source={data?.sources[def.key]} onChange={(value) => change(def.key, value)} />
    ));
  const found = query ? sections.map((s) => ({ ...s, defs: s.defs.filter((def) => matches(def, query) && isVisible(def, draft)) })).filter((s) => s.defs.length > 0) : [];
  const countIn = (defs: readonly SettingDef[]) => defs.filter((def) => changed.includes(def.key)).length;
  const accessItems: { id: string; label: string; icon: string }[] = [
    ...accessSections(access),
    ...(hasKeys ? [{ id: API_KEYS_SECTION, label: 'API keys', icon: 'lock' }] : []),
    ...(hasSignIns ? [{ id: SIGN_INS_SECTION, label: 'Sign-ins', icon: 'sign-in' }] : []),
    ...(hasLogin ? [{ id: LOGIN_SECTION, label: 'Command Center sign-ins', icon: 'account' }] : []),
  ];
  const navItems: { id: string; label: string; icon: string; count: number; group?: string }[] = [
    ...sections.map((s) => ({ id: s.section.id, label: s.section.label, icon: s.section.icon, count: countIn(s.defs) })),
    ...(data.chat ? [{ id: CHAT_STYLE_SECTION, label: 'Chat style', icon: 'smiley', count: 0 }] : []),
    ...(hasSemantic ? [{ id: SEMANTIC_SECTION, label: 'Local models', icon: 'chip', count: 0 }] : []),
    ...(hasAnswer ? [{ id: ANSWER_MODEL_SECTION, label: 'Answer model', icon: 'comment-discussion', count: 0 }] : []),
    ...(hasReview ? [{ id: REVIEW_SECTION, label: 'Review', icon: 'checklist', count: 0 }] : []),
    ...(hasGlobalPolicy ? [{ id: GLOBAL_POLICY_SECTION, label: 'Global policy', icon: 'globe', count: 0 }] : []),
    ...(hasPack ? [{ id: PACK_SECTION, label: 'Policy pack', icon: 'package', count: 0 }] : []),
    ...(hasShare ? [{ id: SHARE_SECTION, label: 'Policy sharing', icon: 'organization', count: 0 }] : []),
    ...(hasKnowledge ? [{ id: KNOWLEDGE_SECTION, label: 'Knowledge export', icon: 'export', count: 0 }] : []),
    ...(hasSeeding ? [{ id: SEEDING_SECTION, label: 'Skills & rules', icon: 'checklist', count: 0 }] : []),
    ...(hasPlugins ? [{ id: PLUGINS_SECTION, label: 'Plugins', icon: 'extensions', count: 0 }] : []),
    ...(hasVault ? [{ id: VAULT_SECTION, label: 'Vault folders', icon: 'folder-library', count: 0 }] : []),
    ...(hasSettings ? [{ id: STATUS, label: 'Status', icon: 'pulse', count: 0 }] : []),
    ...accessItems.map((item, index) => ({ ...item, count: 0, ...(index === 0 ? { group: 'Access' } : {}) })),
    { id: CONNECT, label: 'Connect an IDE', icon: 'plug', count: 0, group: 'Interface' },
    { id: BROWSER, label: 'This browser', icon: 'browser', count: 0 },
  ];
  // Without project settings the page opens on the first section there is.
  const shownSection = navItems.some((item) => item.id === section) ? section : navItems[0]?.id ?? BROWSER;
  const accessSection = accessItems.find((item) => item.id === shownSection)?.id as AccessSection | undefined;
  const current = sections.find((entry) => entry.section.id === shownSection);

  return (
    <PageShell className={`stg${dirty ? ' stg--dirty' : ''}`}>
      <PageHero
        eyebrow="Environment"
        title="Settings"
        subtitle={hasSettings ? `Project settings of ${connection.name}. A change applies on the server, for every agent that connects to it.` : `Who may use ${connection.name}, and how this interface looks.`}
        actions={hasSettings && (
          <dl className="stg-tally" aria-label="Summary">
            <div><dt>Settings</dt><dd>{schema.length}</dd></div>
            <div><dt>Customised</dt><dd>{schema.filter((def) => server[def.key] !== def.default).length}</dd></div>
            <div className={dirty ? 'stg-tally--hot' : undefined}><dt>Unsaved</dt><dd>{changed.length}</dd></div>
          </dl>
        )}
      />

      {data.warnings.map((warning) => (
        <div key={warning} className="stg-banner stg-banner--warn" role="alert"><Icon name="warning" /><span>{warning}</span></div>
      ))}

      <div className="stg-body">
        <nav className="stg-nav" aria-label="Settings sections">
          {hasSettings && <label className="stg-filter">
            <Icon name="search" />
            <input type="search" placeholder="Filter settings" aria-label="Filter settings" value={filter} onChange={(e) => setFilter(e.target.value)} />
          </label>}
          <ul className="stg-nav-list">
            {/* fixed-list: the sections of Settings */}
            {navItems.map((item) => {
              const selected = !query && item.id === shownSection;
              return (
                <li key={item.id}>
                  {item.group && <span className="stg-nav-group">{item.group}</span>}
                  <button type="button" className={`stg-nav-item${selected ? ' stg-nav-item--selected' : ''}`} aria-current={selected ? 'true' : undefined} onClick={() => { setFilter(''); setSection(item.id); }}>
                    <Icon name={item.icon} className="stg-nav-icon" />
                    <span className="stg-nav-label">{item.label}</span>
                    {item.count > 0 && <span className="stg-nav-count" aria-label={unsavedLabel(item.count)}><Icon name="edit" className="stg-nav-count-icon" />{item.count}</span>}
                  </button>
                </li>
              );
            })}
          </ul>
        </nav>

        <div className="stg-panel" ref={panel}>
          {query ? (
            found.length === 0 ? (
              <div className="stg-empty"><Icon name="search" /><p>No setting matches “{query}”.</p><button type="button" className="stg-btn" onClick={() => setFilter('')}>Clear filter</button></div>
            ) : found.map((s) => (
              <section key={s.section.id} aria-label={s.section.label}>
                <h2 className="stg-panel-title"><Icon name={s.section.icon} /> {s.section.label}</h2>
                <div className="stg-rows">{rows(s.defs)}</div>
              </section>
            ))
          ) : shownSection === CHAT_STYLE_SECTION && data.chat ? (
            <ChatStylePanel style={data.chat} onSaved={(chat) => setLoad({ state: 'ready', data: { ...data, chat } })} />
          ) : shownSection === REVIEW_SECTION ? (
            <ReviewPanel />
          ) : shownSection === GLOBAL_POLICY_SECTION ? (
            <GlobalPolicyPanel />
          ) : shownSection === PACK_SECTION ? (
            <PackPanel />
          ) : shownSection === SHARE_SECTION ? (
            <SharePanel />
          ) : shownSection === KNOWLEDGE_SECTION ? (
            <KnowledgePanel />
          ) : shownSection === SEEDING_SECTION ? (
            <SeedingPanel />
          ) : shownSection === PLUGINS_SECTION ? (
            <PluginsPanel />
          ) : shownSection === SEMANTIC_SECTION ? (
            <SemanticPanel />
          ) : shownSection === ANSWER_MODEL_SECTION ? (
            <AnswerModelPanel />
          ) : shownSection === VAULT_SECTION ? (
            <VaultPanel />
          ) : shownSection === LOGIN_SECTION ? (
            <LoginPanel />
          ) : shownSection === API_KEYS_SECTION ? (
            <ApiKeysPanel />
          ) : shownSection === SIGN_INS_SECTION ? (
            <SignInsPanel />
          ) : accessSection && access ? (
            <AccessPanel key={accessSection} section={accessSection} info={access} localNode={hasReplication} />
          ) : shownSection === CONNECT ? (
            <section aria-label="Connect an IDE">
              <h2 className="stg-panel-title"><Icon name="plug" /> Connect an IDE</h2>
              <p className="stg-panel-about">What an MCP client on another computer needs to use this project.</p>
              <ConnectPanel url={projectAddress(data.remote ? { project_url: data.remote.projectUrl } : null, connection.url)} />
            </section>
          ) : shownSection === BROWSER ? (
            <section aria-label="This browser">
              <h2 className="stg-panel-title"><Icon name="browser" /> This browser</h2>
              <p className="stg-panel-about">How this interface looks and how much of Ax it shows you.</p>
              <BrowserPanel locked={dirty} />
            </section>
          ) : shownSection === STATUS || !current ? (
            <section aria-label="Status">
              <h2 className="stg-panel-title"><Icon name="pulse" /> Status</h2>
              <p className="stg-panel-about">What this environment reports. Nothing here can be changed.</p>
              <StatusPanel data={data} connection={connection.name} neural={neural} server={stopping === 'done' ? null : serverFacts} onStop={() => setStopping('ask')} notBuiltIn={orchestrationNotBuiltIn(tools.map((tool) => tool.name), data.modules.orchestration)} />
              {stopProblem && <div className="stg-banner stg-banner--error" role="alert"><Icon name="error" /><span>{stopProblem}</span></div>}
              {stopping === 'done' && <div className="stg-banner stg-banner--warn" role="status" data-testid="server-stopped"><Icon name="debug-stop" /><span>The server of {connection.name} is stopping. Start it again on the machine itself, then reload this page.</span></div>}
            </section>
          ) : (
            <section aria-label={current.section.label}>
              <h2 className="stg-panel-title"><Icon name={current.section.icon} /> {current.section.label}</h2>
              <p className="stg-panel-about">{current.section.about}</p>
              {current.section.id === 'modules' && <ModuleState facts={data.modules.orchestration} />}
              {current.section.id === 'learned' && <LearnedState facts={data.modules.learnedMemory} />}
              <div className="stg-rows">{rows(current.defs)}</div>
            </section>
          )}
        </div>
      </div>

      {dirty && (
        <div className="stg-savebar" role="region" aria-label="Unsaved changes">
          <span className="stg-savebar-dot" aria-hidden="true" />
          <span className="stg-savebar-text">
            <strong>{unsavedLabel(changed.length)}</strong>
            {failure && <span className="stg-savebar-failure" role="alert">{failure}</span>}
          </span>
          <button type="button" className="stg-btn" onClick={discard} disabled={saving}>Discard</button>
          <button type="button" className="stg-btn stg-btn--primary" onClick={() => void save()} aria-disabled={saving}>
            {saving ? <><span className="stg-spinner" aria-hidden="true" /> Saving…</> : 'Save changes'}
          </button>
        </div>
      )}

      {renaming && (() => {
        const question = renameAsk(connection.name, server, draft);
        return question && (
          <ConfirmDialog
            title={question.title}
            message={question.message}
            confirmLabel={question.confirm}
            onCancel={() => setRenaming(false)}
            onConfirm={() => { setRenaming(false); void save(true); }}
          />
        );
      })()}
      {switchingOff && (() => {
        const question = moduleOffAsk(connection.name, server, draft);
        return question && (
          <ConfirmDialog
            title={question.title}
            message={question.message}
            confirmLabel={question.confirm}
            onCancel={() => setSwitchingOff(false)}
            onConfirm={() => { setSwitchingOff(false); void save(true, true); }}
          />
        );
      })()}
      {stopping === 'ask' && (() => {
        const question = stopAsk(connection.name, serverFacts?.projects ?? 0);
        return (
          <ConfirmDialog
            title={question.title}
            message={question.message}
            confirmLabel={question.confirm}
            onCancel={() => setStopping(null)}
            onConfirm={() => void stopServer()}
          />
        );
      })()}
      {leaving !== null && (
        <ConfirmDialog
          title="Leave without saving?"
          message={`${unsavedLabel(changed.length)} on ${connection.name} will be lost.`}
          confirmLabel="Leave"
          onCancel={() => setLeaving(null)}
          onConfirm={() => {
            const target = leaving;
            setLeaving(null);
            // The page stays mounted in the background: leaving drops the edits.
            discard();
            dirtyRef.current = false;
            window.location.hash = target;
          }}
        />
      )}
    </PageShell>
  );
}
