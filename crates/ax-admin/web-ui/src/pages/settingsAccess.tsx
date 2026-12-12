import { useCallback, useEffect, useMemo, useRef, useState, type FormEvent, type ReactNode } from 'react';
import { ApiError, callTool } from '../api';
import { useActiveConnection } from '../activeConnection';
import {
  ago, allowedScopes, isLastOwner, isOwnClient, isSelf, issuedToken, mayToggleRole, mayTouch, memberProblem,
  parseClients, parseMembers, parseNodes, sameSet, toggleRole,
  type AccessInfo, type Client, type IssuedToken, type Member, type Node, type Token,
} from '../accessModel';
import Badge from '../components/Badge';
import ConfirmDialog from '../components/ConfirmDialog';
import { useToast } from '../store/hooks';
import Dialog from '../ui/Dialog';
import Icon from '../ui/Icon';
import { ThisNodeCard } from './settingsReplication';
import { VirtualItems } from '../ui/VirtualList';

export type AccessSection = 'access-team' | 'access-clients' | 'access-nodes';

/** The Access sections a caller may open, in display order. */
export function accessSections(info: AccessInfo | null): { id: AccessSection; label: string; icon: string }[] {
  if (!info) return [];
  return [
    ...(info.can.team ? [{ id: 'access-team' as const, label: 'Users & roles', icon: 'organization' }] : []),
    ...(info.can.clients ? [{ id: 'access-clients' as const, label: 'Clients & tokens', icon: 'key' }] : []),
    ...(info.can.nodes ? [{ id: 'access-nodes' as const, label: 'Replication', icon: 'server' }] : []),
  ];
}

const DEFAULT_SCOPES = ['memory:read', 'memory:write', 'preflight:read', 'context:read'];

export interface Ask {
  title: string;
  message: string;
  label: string;
  run: () => Promise<void>;
}

/**
 * Calls an access tool (`ax_access` unless named) for the environment the page
 * shows. The answer never goes through the shared answer cache: a new token or
 * key must not reach browser storage.
 */
export function useAccess(tool = 'ax_access') {
  const { id, name, changed } = useActiveConnection();
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const call = useCallback(async (args: Record<string, unknown>): Promise<unknown | null> => {
    setBusy(true);
    setError(null);
    try {
      const result = await callTool(id, tool, args);
      if (result.isError) {
        setError(result.text || 'The environment refused this.');
        return null;
      }
      return result.structuredContent;
    } catch (e) {
      if (e instanceof ApiError && e.code === 'connection_changed') {
        changed('Another window switched ax-admin to a different environment, so this page now shows that one. Nothing was changed.');
        return null;
      }
      setError(e instanceof Error ? e.message : 'The call failed.');
      return null;
    } finally {
      setBusy(false);
    }
  }, [id, changed, tool]);
  return { call, busy, error, setError, environment: name };
}

export function Problem({ message }: { message: string | null }) {
  return message ? <div className="stg-banner stg-banner--error" role="alert"><Icon name="error" /><span>{message}</span></div> : null;
}

function MachineWide({ environment }: { environment: string }) {
  return (
    <div className="stg-banner stg-banner--warn acc-wide" role="note">
      <Icon name="globe" />
      <span>This applies to the whole machine behind <strong>{environment}</strong>, not only to this project.</span>
    </div>
  );
}

export function Head({ icon, title, about, action }: { icon: string; title: string; about: string; action?: ReactNode }) {
  return (
    <div className="acc-head">
      <div>
        <h2 className="stg-panel-title"><Icon name={icon} /> {title}</h2>
        <p className="stg-panel-about">{about}</p>
      </div>
      {action}
    </div>
  );
}

function Checks({ legend, options, selected, enabled, onToggle }: {
  legend: string;
  options: readonly { id: string; label: string; hint?: string }[];
  selected: readonly string[];
  enabled: (id: string) => boolean;
  onToggle: (id: string) => void;
}) {
  return (
    <fieldset className="acc-checks" aria-label={legend}>
      {options.map((option) => (
        <label key={option.id} className={`acc-check${selected.includes(option.id) ? ' acc-check--on' : ''}`} title={option.hint}>
          <input type="checkbox" checked={selected.includes(option.id)} disabled={!enabled(option.id)} onChange={() => onToggle(option.id)} />
          <span>{option.label}</span>
        </label>
      ))}
    </fieldset>
  );
}

// ---------- Users & roles ----------

function TeamPanel({ info }: { info: AccessInfo }) {
  const { call, busy, error, setError, environment } = useAccess();
  const toast = useToast();
  const [members, setMembers] = useState<Member[] | null>(null);
  const [drafts, setDrafts] = useState<Record<string, string[]>>({});
  const [adding, setAdding] = useState(false);
  const [ask, setAsk] = useState<Ask | null>(null);
  const [name, setName] = useState('');
  const [email, setEmail] = useState('');
  const [roles, setRoles] = useState<string[]>(['member']);
  const [formProblem, setFormProblem] = useState<string | null>(null);

  const apply = useCallback(async (args: Record<string, unknown>, done?: string) => {
    const answer = await call(args);
    if (answer === null) return false;
    setMembers(parseMembers(answer));
    if (done) toast('ok', done);
    return true;
  }, [call, toast]);
  useEffect(() => { void apply({ action: 'members.list' }); }, [apply]);

  const submit = async (event: FormEvent) => {
    event.preventDefault();
    const problem = memberProblem(name, email, roles);
    setFormProblem(problem);
    if (problem) return;
    if (await apply({ action: 'members.add', display_name: name.trim(), ...(email.trim() ? { email: email.trim() } : {}), roles }, `Added ${name.trim()}.`)) {
      setAdding(false);
      setName('');
      setEmail('');
      setRoles(['member']);
    }
  };

  const roleOptions = info.roles.map((r) => ({ id: r.id, label: r.label, hint: r.description }));
  return (
    <section aria-label="Users & roles">
      <Head icon="organization" title="Users & roles" about="The people who may use this Ax, and what their role allows." action={<button type="button" className="stg-btn stg-btn--primary" onClick={() => { setError(null); setFormProblem(null); setAdding(true); }}><Icon name="add" /> Add member</button>} />
      <MachineWide environment={environment} />
      <Problem message={error} />
      {members === null ? <div className="stg-loading" role="status"><span className="stg-spinner" aria-hidden="true" /> Loading members…</div> : (
        <ul className="acc-list" aria-label="Members">
          {members.length === 0 && <li className="acc-empty">No members yet.</li>}
          {members.map((member) => {
            const draft = drafts[member.id] ?? member.roles;
            const locked = !mayTouch(info, member);
            const self = isSelf(info, member);
            const last = isLastOwner(members, member);
            const stuck = locked || self || last;
            const why = locked ? 'Only an owner can change an owner.' : self ? 'This is you.' : last ? 'The last active owner stays.' : undefined;
            return (
              <li key={member.id} className="acc-card" data-member={member.name}>
                <div className="acc-card-head">
                  <div className="acc-card-title">
                    <h3>{member.name}</h3>
                    <p>{member.email ?? 'No email'}{self ? ' · you' : ''}</p>
                  </div>
                  <Badge icon={member.active ? 'pass' : 'circle-slash'} label={member.active ? 'active' : 'disabled'} tone={member.active ? 'ok' : 'warn'} />
                </div>
                <Checks legend={`Roles of ${member.name}`} options={roleOptions} selected={draft} enabled={(role) => !busy && mayToggleRole(info, member, role)} onToggle={(role) => setDrafts((all) => ({ ...all, [member.id]: toggleRole(info, draft, role) }))} />
                <div className="acc-actions">
                  {!sameSet(draft, member.roles) && (
                    <>
                      <button type="button" className="stg-btn stg-btn--primary" aria-disabled={busy} onClick={() => void apply({ action: 'members.set_roles', id: member.id, roles: draft }, `Roles of ${member.name} saved.`).then((ok) => { if (ok) setDrafts(({ [member.id]: _done, ...rest }) => rest); })}>Save roles</button>
                      <button type="button" className="stg-btn" onClick={() => setDrafts(({ [member.id]: _dropped, ...rest }) => rest)}>Discard</button>
                    </>
                  )}
                  <span className="acc-spacer" />
                  {member.active
                    ? <button type="button" className="stg-btn" disabled={busy || stuck} title={why} onClick={() => setAsk({ title: `Disable ${member.name}?`, message: `Their clients lose access to ${environment} until this member is enabled again.`, label: 'Disable member', run: async () => { await apply({ action: 'members.set_status', id: member.id, status: 'disabled' }, `${member.name} is disabled.`); } })}>Disable</button>
                    : <button type="button" className="stg-btn" disabled={busy || locked} title={why} onClick={() => void apply({ action: 'members.set_status', id: member.id, status: 'active' }, `${member.name} is active again.`)}>Enable</button>}
                  <button type="button" className="stg-btn stg-btn--danger" disabled={busy || stuck} title={why} onClick={() => setAsk({ title: `Remove ${member.name}?`, message: `This deletes the person and every role on ${environment}. Their clients, tokens, sessions, password and passkeys are removed. This cannot be undone.`, label: 'Remove member', run: async () => { await apply({ action: 'members.remove', id: member.id }, `${member.name} is removed.`); } })}>Remove</button>
                </div>
              </li>
            );
          })}
        </ul>
      )}
      {adding && (
        <Dialog title="Add member" subtitle={`On ${environment}. A member needs a client and a token before an application can connect.`} onClose={() => setAdding(false)}>
          <form className="acc-form" onSubmit={(e) => void submit(e)}>
            <label>Name<input className="stg-input" value={name} maxLength={100} autoFocus onChange={(e) => setName(e.target.value)} /></label>
            <label>Email (optional)<input className="stg-input" type="email" value={email} onChange={(e) => setEmail(e.target.value)} /></label>
            <span className="acc-form-label">Roles</span>
            <Checks legend="Roles" options={roleOptions} selected={roles} enabled={(role) => mayToggleRole(info, undefined, role)} onToggle={(role) => setRoles((current) => toggleRole(info, current, role))} />
            <Problem message={formProblem ?? error} />
            <div className="acc-actions acc-actions--end">
              <button type="button" className="stg-btn" onClick={() => setAdding(false)}>Cancel</button>
              <button type="submit" className="stg-btn stg-btn--primary" aria-disabled={busy}>Add member</button>
            </div>
          </form>
        </Dialog>
      )}
      {ask && <ConfirmDialog title={ask.title} message={ask.message} confirmLabel={ask.label} onCancel={() => setAsk(null)} onConfirm={() => { const run = ask.run; setAsk(null); void run(); }} />}
    </section>
  );
}

// ---------- Clients & tokens ----------

/** A secret shown once, with Copy. `label` names the field for assistive technology. */
export function SecretDialog({ title, label, secret, about, onClose }: { title: string; label: string; secret: string; about: string; onClose: () => void }) {
  const [copied, setCopied] = useState(false);
  const field = useRef<HTMLInputElement>(null);
  const copy = async () => {
    try {
      await navigator.clipboard.writeText(secret);
      setCopied(true);
    } catch {
      field.current?.select();
    }
  };
  return (
    <Dialog title={title} subtitle="Copy it now. It is shown once: Ax keeps only a hash and cannot show it again." onClose={onClose} footer={<div className="acc-actions acc-actions--end"><button type="button" className="stg-btn stg-btn--primary" onClick={onClose}>I have stored it</button></div>}>
      <div className="acc-token" data-testid="issued-token">
        <input ref={field} className="stg-input stg-input--mono" readOnly aria-label={label} value={secret} onFocus={(e) => e.target.select()} />
        <button type="button" className="stg-btn" onClick={() => void copy()}><Icon name={copied ? 'check' : 'copy'} /> {copied ? 'Copied' : 'Copy'}</button>
      </div>
      <p className="stg-panel-about">{about}</p>
    </Dialog>
  );
}

function TokenDialog({ token, client, onClose }: { token: IssuedToken; client: string; onClose: () => void }) {
  return <SecretDialog title={`New token for ${client}`} label="New token" secret={token.token} about="Give it to the application as its Bearer token. Anyone who has it can act as this client until it is revoked." onClose={onClose} />;
}

function ClientsPanel({ info }: { info: AccessInfo }) {
  const { call, busy, error, setError, environment } = useAccess();
  const toast = useToast();
  const [clients, setClients] = useState<Client[] | null>(null);
  const [tokens, setTokens] = useState<Token[]>([]);
  const [members, setMembers] = useState<Member[]>([]);
  const [drafts, setDrafts] = useState<Record<string, string[]>>({});
  const [issued, setIssued] = useState<{ token: IssuedToken; client: string } | null>(null);
  const [adding, setAdding] = useState(false);
  const [ask, setAsk] = useState<Ask | null>(null);
  const [name, setName] = useState('');
  const [kind, setKind] = useState('custom');
  const [owner, setOwner] = useState('');
  const [formProblem, setFormProblem] = useState<string | null>(null);
  const now = useMemo(() => Date.now(), [clients, tokens]); // eslint-disable-line react-hooks/exhaustive-deps

  const apply = useCallback(async (args: Record<string, unknown>, done?: string) => {
    const answer = await call(args);
    if (answer === null) return null;
    const parsed = parseClients(answer);
    setClients(parsed.clients);
    setTokens(parsed.tokens);
    if (done) toast('ok', done);
    return answer;
  }, [call, toast]);
  useEffect(() => {
    void apply({ action: 'clients.list' });
    // Member names and roles; without admin:team the cards show ids and every scope.
    if (info.can.team) void call({ action: 'members.list' }).then((answer) => { if (answer !== null) setMembers(parseMembers(answer)); });
  }, [apply, call, info.can.team]);

  const issue = async (client: Client, rotate: boolean) => {
    const answer = await apply({ action: rotate ? 'tokens.rotate' : 'tokens.issue', client_id: client.id });
    const token = issuedToken(answer);
    if (token) setIssued({ token, client: client.name });
  };

  const active = members.filter((m) => m.active && mayTouch(info, m));
  const submit = async (event: FormEvent) => {
    event.preventDefault();
    const member = active.find((m) => m.id === owner) ?? active[0];
    const problem = !name.trim() ? 'Enter a name.' : !member ? 'Choose a member.' : null;
    setFormProblem(problem);
    if (problem || !member) return;
    const scopes = DEFAULT_SCOPES.filter((scope) => allowedScopes(info, member).includes(scope));
    if (await apply({ action: 'clients.add', member_id: member.id, display_name: name.trim(), client_type: kind, scopes }, `Added ${name.trim()}.`)) {
      setAdding(false);
      setName('');
    }
  };

  return (
    <section aria-label="Clients & tokens">
      <Head icon="key" title="Clients & tokens" about="The applications that connect for a member, what each may do, and their tokens." action={<button type="button" className="stg-btn stg-btn--primary" disabled={info.can.team && active.length === 0} onClick={() => { setError(null); setFormProblem(null); setAdding(true); }}><Icon name="add" /> Add client</button>} />
      <MachineWide environment={environment} />
      <Problem message={error} />
      {clients === null ? <div className="stg-loading" role="status"><span className="stg-spinner" aria-hidden="true" /> Loading clients…</div> : (
        <ul className="acc-list" aria-label="Clients">
          {clients.length === 0 && <li className="acc-empty">No clients yet. Add one, then issue a token for it.</li>}
          {clients.map((client) => {
            const member = members.find((m) => m.id === client.memberId);
            const usable = !client.revoked && member?.active !== false;
            const locked = !mayTouch(info, member);
            const own = isOwnClient(info, client.id);
            const allowed = member ? allowedScopes(info, member) : info.scopes;
            const draft = drafts[client.id] ?? client.scopes;
            const mine = tokens.filter((t) => t.clientId === client.id);
            const why = locked ? 'Only an owner or a connection with the admin grant can change an owner\'s client.' : own ? 'This is the client you are connected with.' : undefined;
            return (
              <li key={client.id} className="acc-card" data-client={client.name}>
                <div className="acc-card-head">
                  <div className="acc-card-title">
                    <h3>{client.name}</h3>
                    <p>{info.clientTypes.find((t) => t.id === client.type)?.label ?? client.type} · {member?.name ?? client.memberId}{own ? ' · this connection' : ''}</p>
                  </div>
                  <Badge icon={client.revoked ? 'circle-slash' : usable ? 'pass' : 'warning'} label={client.revoked ? 'revoked' : usable ? 'active' : 'member disabled'} tone={client.revoked ? 'danger' : usable ? 'ok' : 'warn'} />
                </div>
                {!client.revoked && (
                  <>
                    <h4 className="acc-sub">Permissions <span>{allowed.length} allowed by the member's role</span></h4>
                    <Checks legend={`Permissions of ${client.name}`} options={info.scopes.map((scope) => ({ id: scope, label: scope }))} selected={draft} enabled={(scope) => !busy && usable && !locked && allowed.includes(scope)} onToggle={(scope) => setDrafts((all) => ({ ...all, [client.id]: draft.includes(scope) ? draft.filter((s) => s !== scope) : [...draft, scope] }))} />
                    {!sameSet(draft, client.scopes) && (
                      <div className="acc-actions">
                        <button type="button" className="stg-btn stg-btn--primary" aria-disabled={busy} onClick={() => void apply({ action: 'clients.set_scopes', id: client.id, scopes: draft }, `Permissions of ${client.name} saved.`).then((ok) => { if (ok !== null) setDrafts(({ [client.id]: _done, ...rest }) => rest); })}>Save permissions</button>
                        <button type="button" className="stg-btn" onClick={() => setDrafts(({ [client.id]: _dropped, ...rest }) => rest)}>Discard</button>
                      </div>
                    )}
                  </>
                )}
                <h4 className="acc-sub">Tokens <span>only the first characters are kept</span></h4>
                {mine.length === 0 ? <p className="acc-empty">No token issued.</p> : (
                  <VirtualItems items={mine} what="tokens">{(shown) => (<ul className="acc-tokens" aria-label={`Tokens of ${client.name}`}>
                    {shown.map((token) => (
                      <li key={token.id}>
                        <code>{token.prefix}…</code>
                        <Badge icon={token.revoked ? 'circle-slash' : 'key'} label={token.revoked ? 'revoked' : 'active'} tone={token.revoked ? 'danger' : 'ok'} />
                        <span className="acc-meta">created {ago(token.createdAt, now, 'unknown')} · used {ago(token.lastUsedAt, now)}</span>
                        {!token.revoked && <button type="button" className="stg-btn" disabled={busy || locked || own} title={why} onClick={() => setAsk({ title: 'Revoke this token?', message: `Applications that use ${token.prefix}… lose access to ${environment} at once. Other tokens of ${client.name} keep working.`, label: 'Revoke token', run: async () => { await apply({ action: 'tokens.revoke', id: token.id }, 'Token revoked.'); } })}>Revoke</button>}
                        {token.revoked && <button type="button" className="stg-btn stg-btn--danger" disabled={busy || locked} title={locked ? why : undefined} aria-label={`Remove the revoked token ${token.prefix}`} onClick={() => setAsk({ title: 'Remove this revoked token?', message: `${token.prefix}… of ${client.name} is deleted from the list on ${environment}. It was revoked already, so nothing loses access. The audit log keeps the record.`, label: 'Remove token', run: async () => { await apply({ action: 'tokens.remove', id: token.id }, 'Revoked token removed.'); } })}><Icon name="trash" /> Remove</button>}
                      </li>
                    ))}
                  </ul>)}</VirtualItems>
                )}
                {!client.revoked && (
                  <div className="acc-actions">
                    <button type="button" className="stg-btn" disabled={busy || !usable || locked} title={locked ? why : undefined} onClick={() => void issue(client, false)}><Icon name="key" /> Issue token</button>
                    <button type="button" className="stg-btn" disabled={busy || !usable || locked || own || !mine.some((t) => !t.revoked)} title={why} onClick={() => setAsk({ title: `Rotate the tokens of ${client.name}?`, message: `Every existing token of this client stops working on ${environment} at once and one new token is issued.`, label: 'Rotate tokens', run: () => issue(client, true) })}>Rotate</button>
                    <span className="acc-spacer" />
                    <button type="button" className="stg-btn stg-btn--danger" disabled={busy || locked || own} title={why} onClick={() => setAsk({ title: `Revoke ${client.name}?`, message: `This client and all its tokens lose access to ${environment}. The member's other clients keep working.`, label: 'Revoke client', run: async () => { await apply({ action: 'clients.revoke', id: client.id }, `${client.name} is revoked.`); } })}>Revoke client</button>
                  </div>
                )}
              </li>
            );
          })}
        </ul>
      )}
      {adding && (
        <Dialog title="Add client" subtitle={`An application that connects to ${environment} for one member. It starts with the usual read and write permissions its member's role allows.`} onClose={() => setAdding(false)}>
          <form className="acc-form" onSubmit={(e) => void submit(e)}>
            <label>Name<input className="stg-input" value={name} maxLength={100} autoFocus placeholder="Ada's laptop" onChange={(e) => setName(e.target.value)} /></label>
            <label>Application<select className="stg-input stg-select" value={kind} onChange={(e) => setKind(e.target.value)}>{info.clientTypes.map((t) => <option key={t.id} value={t.id}>{t.label}</option>)}</select></label>
            <label>Member<select className="stg-input stg-select" value={active.some((m) => m.id === owner) ? owner : active[0]?.id ?? ''} onChange={(e) => setOwner(e.target.value)}>{active.map((m) => <option key={m.id} value={m.id}>{m.name}</option>)}</select></label>
            <Problem message={formProblem ?? error} />
            <div className="acc-actions acc-actions--end">
              <button type="button" className="stg-btn" onClick={() => setAdding(false)}>Cancel</button>
              <button type="submit" className="stg-btn stg-btn--primary" aria-disabled={busy}>Add client</button>
            </div>
          </form>
        </Dialog>
      )}
      {issued && <TokenDialog token={issued.token} client={issued.client} onClose={() => setIssued(null)} />}
      {ask && <ConfirmDialog title={ask.title} message={ask.message} confirmLabel={ask.label} onCancel={() => setAsk(null)} onConfirm={() => { const run = ask.run; setAsk(null); void run(); }} />}
    </section>
  );
}

// ---------- Replication nodes ----------

function NodesPanel({ local }: { local: boolean }) {
  const { call, busy, error, environment } = useAccess();
  const toast = useToast();
  const [nodes, setNodes] = useState<Node[] | null>(null);
  const [ask, setAsk] = useState<Ask | null>(null);
  const now = useMemo(() => Date.now(), [nodes]); // eslint-disable-line react-hooks/exhaustive-deps
  const apply = useCallback(async (args: Record<string, unknown>, done?: string) => {
    const answer = await call(args);
    if (answer === null) return;
    setNodes(parseNodes(answer));
    if (done) toast('ok', done);
  }, [call, toast]);
  useEffect(() => { void apply({ action: 'nodes.list' }); }, [apply]);

  return (
    <section aria-label="Replication">
      <Head icon="server" title="Replication" about="The Ax nodes that replicate with this one, and whether each is trusted." action={<button type="button" className="stg-btn" disabled={busy} onClick={() => void apply({ action: 'nodes.list' })}><Icon name="refresh" /> Refresh</button>} />
      {local && <ThisNodeCard />}
      {local && <h3 className="acc-sub acc-sub--list">Trusted nodes <span>the Ax machines that replicate with this one</span></h3>}
      <MachineWide environment={environment} />
      <Problem message={error} />
      {nodes === null ? <div className="stg-loading" role="status"><span className="stg-spinner" aria-hidden="true" /> Loading nodes…</div> : (
        <VirtualItems items={nodes} what="nodes">{(shown) => (<ul className="acc-list" aria-label="Nodes">
          {nodes.length === 0 && <li className="acc-empty">No node has registered.</li>}
          {shown.map((node) => {
            const blocked = node.trust === 'revoked';
            return (
              <li key={node.id} className="acc-card" data-node={node.name}>
                <div className="acc-card-head">
                  <div className="acc-card-title">
                    <h3>{node.name}</h3>
                    <p>{node.role === 'primary' ? 'Primary' : 'Replica'}{node.endpoint ? ` · ${node.endpoint}` : ''}</p>
                  </div>
                  <Badge icon={blocked ? 'circle-slash' : node.trust === 'trusted' ? 'pass' : 'watch'} label={blocked ? 'blocked' : node.trust} tone={blocked ? 'danger' : node.trust === 'trusted' ? 'ok' : 'warn'} />
                </div>
                <p className="acc-meta">seen {ago(node.lastSeenAt, now)} · synced {ago(node.lastSyncAt, now)}</p>
                <div className="acc-actions">
                  {blocked && <button type="button" className="stg-btn" disabled={busy} onClick={() => void apply({ action: 'nodes.allow_reenrollment', id: node.id }, `${node.name} may enroll again. It must authenticate again.`)}>Allow re-enrollment</button>}
                  <span className="acc-spacer" />
                  {blocked
                    ? <button type="button" className="stg-btn stg-btn--danger" disabled={busy} onClick={() => setAsk({ title: `Remove ${node.name}?`, message: `Removes this blocked node from the list of ${environment}. It stays blocked.`, label: 'Remove node', run: () => apply({ action: 'nodes.remove', id: node.id }, `${node.name} is removed.`) })}>Remove</button>
                    : <button type="button" className="stg-btn stg-btn--danger" disabled={busy} onClick={() => setAsk({ title: `Block ${node.name}?`, message: `This node loses replication access to ${environment} at once and cannot register again by itself.`, label: 'Block node', run: () => apply({ action: 'nodes.block', id: node.id }, `${node.name} is blocked.`) })}>Block</button>}
                </div>
              </li>
            );
          })}
        </ul>)}</VirtualItems>
      )}
      {ask && <ConfirmDialog title={ask.title} message={ask.message} confirmLabel={ask.label} onCancel={() => setAsk(null)} onConfirm={() => { const run = ask.run; setAsk(null); void run(); }} />}
    </section>
  );
}

export function AccessPanel({ section, info, localNode = false }: { section: AccessSection; info: AccessInfo; localNode?: boolean }) {
  switch (section) {
    case 'access-team': return <TeamPanel info={info} />;
    case 'access-clients': return <ClientsPanel info={info} />;
    case 'access-nodes': return <NodesPanel local={localNode} />;
  }
}
