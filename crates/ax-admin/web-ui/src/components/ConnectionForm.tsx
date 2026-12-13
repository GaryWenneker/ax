import { useEffect, useId, useRef, useState, type FormEvent } from 'react';
import { parseConnectionDetails } from '../connectionTransfer';
import { connectLocal, createConnection, discoverLocal, startLocal, startLogin, testConnection, updateConnection, type Connection, type LocalServer, type StartedSignIn } from '../api';
import { useHost } from '../useHost';
import LocalSetupDialog from './LocalSetupDialog';
import { EMPTY_INPUT, inputProblem, suggestedName, type ConnectionInput, type InputField } from '../connectionInput';
import CredentialFields from './CredentialFields';
import SignInWait from './SignInWait';
import { VirtualItems } from '../ui/VirtualList';

interface Props {
  /** A saved connection to edit; absent for a new one. */
  editing?: Connection;
  submitLabel: string;
  onSaved: (connection: Connection) => void;
  /** Saved connections may have changed in a way `onSaved` did not report. */
  onChanged: () => void;
  onCancel?: () => void;
  /** An address to start a new connection with (from the Environments page). */
  initialUrl?: string;
  /** A name to start a new connection with. */
  initialName?: string;
}

type Note = { kind: 'ok'; text: string } | { kind: 'err'; text: string; field: InputField | null };

const describe = (e: unknown): string => (e instanceof Error ? e.message : 'Something went wrong');

/** Opens the sign-in page. A browser may refuse a tab that is not opened by the click itself. */
function openTab(): Window | null {
  return window.open('about:blank', '_blank');
}

/** Address and credentials for one Ax environment. Nothing is saved until the server accepts them. */
export default function ConnectionForm({ editing, submitLabel, onSaved, onChanged, onCancel, initialUrl, initialName }: Props) {
  const host = useHost();
  const ids = useId();
  const [input, setInput] = useState<ConnectionInput>(() =>
    editing
      ? { ...EMPTY_INPUT, name: editing.name, url: editing.url, mode: editing.auth, clientId: editing.clientId ?? '', write: editing.write }
      : { ...EMPTY_INPUT, url: initialUrl ?? EMPTY_INPUT.url, name: initialName ?? EMPTY_INPUT.name },
  );
  const [busy, setBusy] = useState<'test' | 'save' | null>(null);
  const [note, setNote] = useState<Note | null>(null);
  const [pasted, setPasted] = useState<string | null>(null);
  const [signIn, setSignIn] = useState<{ started: StartedSignIn; blocked: boolean } | null>(null);
  // The form takes the focus when it appears: on first start, when the panel
  // switches to it, and when it comes back after a sign-in that did not finish.
  const first = useRef<HTMLInputElement>(null);
  // Discovery may answer while someone types; it never overwrites their input.
  const typedAddress = useRef(initialUrl !== undefined);
  const showing = signIn === null;
  useEffect(() => {
    if (showing) first.current?.focus();
  }, [showing]);

  // Ax servers running on this computer. With exactly one that is not saved
  // yet, its address is filled in while the field is still empty.
  const [local, setLocal] = useState<LocalServer[]>([]);
  const [starting, setStarting] = useState<string | null>(null);
  const [keying, setKeying] = useState<string | null>(null);
  const [setupOpen, setSetupOpen] = useState(false);
  useEffect(() => {
    if (editing) return undefined;
    let live = true;
    void discoverLocal().then((found) => {
      if (!live) return;
      setLocal(found);
      const fresh = found.filter((server) => !server.saved);
      const only = fresh.length === 1 ? fresh[0] : undefined;
      if (only) {
        setInput((current) => (typedAddress.current || current.url.trim() ? current : { ...current, url: only.url, mode: 'api_key' }));
      }
    });
    return () => { live = false; };
  }, [editing]);

  const startServer = async (server: LocalServer) => {
    setStarting(server.serverId);
    setNote(null);
    try {
      setLocal(await startLocal(server.serverId));
      setInput((current) => ({ ...current, url: server.url, mode: 'api_key', clientId: '' }));
      setNote({ kind: 'ok', text: `Started ${server.name}.` });
    } catch (e) {
      fail(e);
    } finally {
      setStarting(null);
    }
  };

  /** Connect without a pasted key: AX Admin makes one in the server's configuration and restarts it. */
  const connectWithNewKey = async (server: LocalServer) => {
    setKeying(server.url);
    setNote({ kind: 'ok', text: `Making an API key for ${server.name} and restarting it to load the key…` });
    try {
      onSaved(await connectLocal(server.serverId, server.url, input.name.trim() || undefined));
    } catch (e) {
      fail(e);
    } finally {
      setKeying(null);
    }
  };
  /** The local server for the address in the field, when AX Admin can make its key. */
  const keyable = (url: string) => local.find((server) => server.url === url.trim() && server.canMakeKey && !server.saved);

  const set = (patch: Partial<ConnectionInput>) => {
    setInput((current) => ({ ...current, ...patch }));
    setNote(null);
  };
  const fail = (e: unknown) => setNote({ kind: 'err', text: describe(e), field: null });

  const oauthEdit = editing?.auth === 'oauth';
  const key = input.key.trim();
  const addressChanged = editing !== undefined && input.url.trim() !== editing.url;

  const check = (): boolean => {
    let problem = oauthEdit ? null : inputProblem(input, Boolean(editing));
    // A saved key belongs to its address; another address needs its own key.
    if (!problem && addressChanged && !key) problem = { field: 'key', message: 'Enter the key again to use another address.' };
    setNote(problem ? { kind: 'err', text: problem.message, field: problem.field } : null);
    return problem === null;
  };

  const test = async () => {
    if (!check()) return;
    if (input.mode === 'oauth') {
      setNote({ kind: 'ok', text: 'The address looks right. Access is checked when you sign in.' });
      return;
    }
    setBusy('test');
    try {
      const info = editing && !key
        ? await testConnection({ id: editing.id })
        : await testConnection({ name: input.name, url: input.url.trim(), auth: { type: 'api_key', key } });
      setNote({ kind: 'ok', text: `Connected to ${info.serverName || 'Ax'} ${info.serverVersion} with ${info.tools.length} tools.` });
    } catch (e) {
      fail(e);
    } finally {
      setBusy(null);
    }
  };

  const submit = async (event: FormEvent) => {
    event.preventDefault();
    // A local address without a key: AX Admin makes the key itself.
    const own = !editing && input.mode === 'api_key' && !key ? keyable(input.url) : undefined;
    if (own) { await connectWithNewKey(own); return; }
    if (!check()) return;
    // Opened in the click itself; pointed at the sign-in page once it is known.
    const tab = !editing && input.mode === 'oauth' ? openTab() : null;
    setBusy('save');
    try {
      if (editing) {
        const patch = oauthEdit
          ? { name: input.name }
          : { name: input.name, ...(addressChanged ? { url: input.url.trim() } : {}), ...(key ? { auth: { type: 'api_key' as const, key } } : {}) };
        onSaved(await updateConnection(editing.id, patch));
      } else if (input.mode === 'api_key') {
        onSaved(await createConnection({ name: input.name, url: input.url.trim(), auth: { type: 'api_key', key } }));
      } else {
        const started = await startLogin({
          name: input.name,
          url: input.url.trim(),
          clientId: input.clientId.trim(),
          write: input.write,
          admin: input.admin,
        });
        if (tab) {
          tab.opener = null;
          tab.location.replace(started.authorizationUrl);
        }
        setSignIn({ started, blocked: tab === null });
      }
    } catch (e) {
      tab?.close();
      fail(e);
    } finally {
      setBusy(null);
    }
  };

  const usePasted = () => {
    try {
      const details = parseConnectionDetails((pasted ?? '').trim());
      set({
        url: details.projectMcpUrl,
        clientId: details.nativeClientId ?? '',
        ...(details.nativeClientId ? { mode: 'oauth' as const, key: '' } : {}),
      });
      setPasted(null);
    } catch (e) {
      fail(e);
    }
  };

  if (signIn) {
    return (
      <SignInWait
        signIn={signIn.started}
        blocked={signIn.blocked}
        onConnected={onSaved}
        onFailed={(message) => { setSignIn(null); setNote({ kind: 'err', text: message, field: null }); }}
        onCancelled={() => setSignIn(null)}
        onChanged={onChanged}
      />
    );
  }

  const noteId = `${ids}-note`;
  const invalid = (field: InputField) =>
    note?.kind === 'err' && note.field === field ? { 'aria-invalid': true, 'aria-describedby': noteId } : {};
  const placeholderName = suggestedName(input.url) || 'Production';

  return (
    <form className="admin-form" onSubmit={(e) => void submit(e)} noValidate aria-label={editing ? 'Edit connection' : 'New connection'}>
      {note?.kind === 'err' && <div id={noteId} className="settings-toast settings-toast--err" role="alert">{note.text}</div>}
      {note?.kind === 'ok' && <div className="settings-toast settings-toast--ok" role="status">{note.text}</div>}

      {!editing && (
        <div className="admin-field" role="group" aria-labelledby={`${ids}-local`}>
          <div className="admin-local-head">
            <span id={`${ids}-local`} className="admin-field-label">
              {local.length > 0 ? 'On this computer' : 'No Ax server found on this computer'}
            </span>
            <button
              type="button"
              className="btn btn-subtle admin-icon-button"
              onClick={() => setSetupOpen(true)}
              aria-label="How to set up and start an Ax server on this computer"
              title="How to set up and start an Ax server on this computer"
            >
              <span className="codicon codicon-info" aria-hidden="true" />
            </button>
          </div>
          {local.length > 0 && (
            <VirtualItems items={local} what="servers">{(shown) => (<ul className="admin-local-servers">
              {shown.map((server) => (
                <li key={server.url}>
                  {server.canMakeKey && !server.saved ? (
                    <button
                      type="button"
                      className="btn"
                      disabled={keying !== null || starting !== null}
                      onClick={() => void connectWithNewKey(server)}
                      title="AX Admin adds an API key to this server's configuration, restarts it and connects"
                      aria-label={`Connect to ${server.name} with a new API key`}
                      data-testid="local-connect"
                    >
                      {keying === server.url ? 'Connecting…' : 'Connect'}
                    </button>
                  ) : server.running ? (
                    <button
                      type="button"
                      className="btn btn-subtle"
                      aria-pressed={input.url.trim() === server.url}
                      onClick={() => set({ url: server.url, mode: 'api_key', clientId: '' })}
                    >
                      Use
                    </button>
                  ) : (
                    <button
                      type="button"
                      className="btn btn-secondary"
                      disabled={starting !== null}
                      onClick={() => void startServer(server)}
                    >
                      {starting === server.serverId ? 'Starting…' : 'Start'}
                    </button>
                  )}
                  <span className="admin-local-server">
                    <span>
                      {server.name}
                      {server.running ? '' : ' · stopped'}
                      {server.saved ? ' · already saved' : ''}
                    </span>
                    <span className="admin-field-hint settings-input--mono">{server.url}</span>
                    {server.folder && <span className="admin-field-hint settings-input--mono" title="Project folder">{server.folder}</span>}
                  </span>
                </li>
              ))}
            </ul>)}</VirtualItems>
          )}
          <span className="admin-field-hint">
            {local.length > 0
              ? (local.some((server) => server.canMakeKey && !server.saved)
                ? 'Found automatically. Connect makes an API key for you (the server restarts once to load it); or paste a key below.'
                : 'Found automatically. Enter the server\'s API key below to connect.')
              : `Start one with ${host.axProgram} mcp remote serve in its project folder (Environments can start it), or use the information button for the steps.`}
          </span>
        </div>
      )}
      {setupOpen && <LocalSetupDialog onClose={() => setSetupOpen(false)} />}

      <div className="admin-field">
        <label htmlFor={`${ids}-url`}>Address</label>
        <input
          id={`${ids}-url`}
          className="settings-input settings-input--mono"
          type="url"
          inputMode="url"
          autoComplete="off"
          spellCheck={false}
          placeholder="https://ax.example.com/projects/my-project/mcp"
          value={input.url}
          disabled={oauthEdit}
          ref={oauthEdit ? undefined : first}
          onChange={(e) => { typedAddress.current = true; set({ url: e.target.value }); }}
          required
          {...invalid('url')}
        />
        <span className="admin-field-hint">The project MCP address of the environment. It is the only way this application talks to it.</span>
      </div>

      {!editing && (
        <fieldset className="admin-field admin-fieldset">
          <legend className="admin-field-label">Credentials</legend>
          <div className="admin-choice">
            <label>
              <input type="radio" name={`${ids}-mode`} checked={input.mode === 'api_key'} onChange={() => set({ mode: 'api_key' })} />
              API key
            </label>
            <label>
              {/* The key is dropped when it is no longer the chosen credential. */}
              <input type="radio" name={`${ids}-mode`} checked={input.mode === 'oauth'} onChange={() => set({ mode: 'oauth', key: '' })} />
              Browser sign-in
            </label>
          </div>
        </fieldset>
      )}

      <CredentialFields ids={ids} input={input} set={set} editing={editing !== undefined} locked={oauthEdit} invalid={invalid} />

      <div className="admin-field">
        <label htmlFor={`${ids}-name`}>Name <span className="admin-field-hint">(optional)</span></label>
        <input
          id={`${ids}-name`}
          className="settings-input"
          type="text"
          maxLength={80}
          placeholder={placeholderName}
          ref={oauthEdit ? first : undefined}
          value={input.name}
          onChange={(e) => set({ name: e.target.value })}
          {...invalid('name')}
        />
      </div>

      {!editing && (pasted !== null ? (
        <div className="admin-field">
          <label htmlFor={`${ids}-paste`}>Connection details copied from Ax</label>
          <textarea id={`${ids}-paste`} className="settings-input" value={pasted} onChange={(e) => setPasted(e.target.value)} spellCheck={false} autoFocus />
          <div className="admin-actions">
            <button type="button" className="btn btn-secondary" onClick={usePasted} disabled={!pasted.trim()}>Use these details</button>
            <button type="button" className="btn btn-subtle" onClick={() => setPasted(null)}>Cancel</button>
          </div>
        </div>
      ) : (
        <div className="admin-actions">
          <button type="button" className="btn btn-subtle" onClick={() => setPasted('')}>Paste connection details</button>
        </div>
      ))}

      <div className="admin-actions admin-actions--end">
        {onCancel && <button type="button" className="btn btn-subtle" onClick={onCancel}>Cancel</button>}
        {!oauthEdit && (
          <button type="button" className="btn btn-secondary" onClick={() => void test()} disabled={busy !== null}>
            {busy === 'test' ? 'Testing…' : 'Test'}
          </button>
        )}
        <button type="submit" className="btn" disabled={busy !== null}>
          {busy === 'save' ? 'Connecting…' : input.mode === 'oauth' && !editing ? 'Sign in with browser' : submitLabel}
        </button>
      </div>
    </form>
  );
}
