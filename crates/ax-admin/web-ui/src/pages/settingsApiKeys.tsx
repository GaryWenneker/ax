import { useCallback, useEffect, useState, type FormEvent } from 'react';
import {
  LEVELS, createdKey, grantsOf, keyIdProblem, levelLabel, levelOf, lockReason, mayChoose, mayRemove, parseApiKeys, sorted,
  type ApiKeyRow, type ApiKeysData, type CreatedKey, type Level,
} from '../apiKeysModel';
import Badge from '../components/Badge';
import ConfirmDialog from '../components/ConfirmDialog';
import { useToast } from '../store/hooks';
import Dialog from '../ui/Dialog';
import Icon from '../ui/Icon';
import { Head, Problem, SecretDialog, useAccess, type Ask } from './settingsAccess';

export const API_KEYS_SECTION = 'access-keys';

function LevelPicker({ legend, value, enabled, onChoose }: { legend: string; value: Level; enabled: (level: Level) => boolean; onChoose: (level: Level) => void }) {
  return (
    <div className="acc-levels" role="radiogroup" aria-label={legend}>
      {LEVELS.map((level) => {
        const on = value === level.id;
        const open = on || enabled(level.id);
        return (
          <button key={level.id} type="button" role="radio" aria-checked={on} disabled={!open} className={`acc-level${on ? ' acc-level--on' : ''}`} onClick={() => { if (!on) onChoose(level.id); }}>
            <span className="acc-level-name">{level.label}</span>
            <span className="acc-level-about">{level.about}</span>
          </button>
        );
      })}
    </div>
  );
}

/** The API keys of the server for this project: `ax_api_keys`. */
export function ApiKeysPanel() {
  const { call, busy, error, setError, environment } = useAccess('ax_api_keys');
  const toast = useToast();
  const [data, setData] = useState<ApiKeysData | null>(null);
  const [drafts, setDrafts] = useState<Record<string, Level>>({});
  const [created, setCreated] = useState<CreatedKey | null>(null);
  const [adding, setAdding] = useState(false);
  const [ask, setAsk] = useState<Ask | null>(null);
  const [name, setName] = useState('');
  const [level, setLevel] = useState<Level>('read');
  const [formProblem, setFormProblem] = useState<string | null>(null);

  const apply = useCallback(async (args: Record<string, unknown>, done?: string) => {
    const answer = await call(args);
    if (answer === null) return null;
    const parsed = parseApiKeys(answer);
    if (parsed) setData(parsed);
    if (done) toast('ok', done);
    return answer;
  }, [call, toast]);
  useEffect(() => { void apply({}); }, [apply]);

  const forget = (id: string) => setDrafts(({ [id]: _gone, ...rest }) => rest);
  const submit = async (event: FormEvent) => {
    event.preventDefault();
    if (!data) return;
    const id = name.trim();
    const problem = keyIdProblem(id, data.keys);
    setFormProblem(problem);
    if (problem) return;
    const answer = await apply({ action: 'create', id, ...grantsOf(level) });
    const key = createdKey(answer);
    if (!key) return;
    setAdding(false);
    setName('');
    setLevel('read');
    setCreated(key);
  };
  const save = async (key: ApiKeyRow, to: Level) => {
    if (await apply({ action: 'set_grants', id: key.id, ...grantsOf(to) }, `${key.id} now has ${levelLabel(to)} access.`) !== null) forget(key.id);
  };

  return (
    <section aria-label="API keys">
      <Head icon="lock" title="API keys" about="Keys an IDE or a script connects with. The server keeps only a hash of each." action={<button type="button" className="stg-btn stg-btn--primary" disabled={!data?.writable} title={data && !data.writable ? 'This server was not started from a configuration file.' : undefined} onClick={() => { setError(null); setFormProblem(null); setAdding(true); }}><Icon name="add" /> New key</button>} />
      {data && (
        <div className={`stg-banner${data.writable ? '' : ' stg-banner--warn'} acc-wide`} role="note">
          <Icon name={data.writable ? 'info' : 'warning'} />
          <span>{data.writable
            ? <>A change is saved in the configuration file of the server behind <strong>{environment}</strong> and applies at once, without a restart. Only keys of the project <strong>{data.project}</strong> can be changed here.</>
            : <>The server behind <strong>{environment}</strong> was not started from a configuration file, so its keys can be read here but not changed.</>}</span>
        </div>
      )}
      <Problem message={adding ? null : error} />
      {data === null ? (error ? null : <div className="stg-loading" role="status"><span className="stg-spinner" aria-hidden="true" /> Loading keys…</div>) : (
        <ul className="acc-list" aria-label="Keys">
          {data.keys.length === 0 && <li className="acc-empty">No API key for this project.</li>}
          {sorted(data.keys).map((key) => {
            const saved = levelOf(key);
            const draft = drafts[key.id] ?? saved;
            const locked = lockReason(data, key);
            const others = key.projects.filter((p) => p !== data.project);
            return (
              <li key={key.id} className="acc-card" data-key={key.id}>
                <div className="acc-card-head">
                  <div className="acc-card-title">
                    <h3><code>{key.id}</code></h3>
                    <p>{key.current ? 'This connection' : 'API key'}{others.length > 0 ? ` · also opens ${others.join(', ')}` : ''}</p>
                  </div>
                  <Badge icon={saved === 'admin' ? 'verified' : saved === 'write' ? 'edit' : 'search'} label={levelLabel(saved)} tone={saved === 'admin' ? 'warn' : 'ok'} />
                </div>
                <LevelPicker legend={`Access of ${key.id}`} value={draft} enabled={(to) => !busy && mayChoose(data, to, key)} onChoose={(to) => setDrafts((all) => ({ ...all, [key.id]: to }))} />
                {locked && <p className="acc-meta">{locked}</p>}
                {!locked && key.current && <p className="acc-meta">You are connected with this key, so it keeps its admin access and cannot be removed from here.</p>}
                <div className="acc-actions">
                  {draft !== saved && (
                    <>
                      <button type="button" className="stg-btn stg-btn--primary" aria-disabled={busy} onClick={() => {
                        if (draft === 'admin') setAsk({ title: `Give ${key.id} admin access?`, message: `Whoever holds this key can then re-index, change settings and manage people and keys on ${environment}.`, label: 'Give admin access', run: () => save(key, draft) });
                        else void save(key, draft);
                      }}>Save access</button>
                      <button type="button" className="stg-btn" onClick={() => forget(key.id)}>Discard</button>
                    </>
                  )}
                  <span className="acc-spacer" />
                  <button type="button" className="stg-btn stg-btn--danger" disabled={busy || !mayRemove(data, key)} title={locked ?? (key.current ? 'This is the key you are connected with.' : undefined)} onClick={() => setAsk({ title: `Remove the key ${key.id}?`, message: `Everything that connects to ${environment} with this key is refused from its next request. This cannot be undone: a new key has a new value.`, label: 'Remove key', run: async () => { if (await apply({ action: 'remove', id: key.id }, `${key.id} is removed.`) !== null) forget(key.id); } })}>Remove</button>
                </div>
              </li>
            );
          })}
        </ul>
      )}
      {adding && data && (
        <Dialog title="New API key" subtitle={`For the project ${data.project} on ${environment}. The key itself is made by the server and shown once.`} onClose={() => setAdding(false)}>
          <form className="acc-form" onSubmit={(e) => void submit(e)}>
            <label>Name<input className="stg-input stg-input--mono" value={name} maxLength={64} autoFocus placeholder="ci-runner" spellCheck={false} autoComplete="off" onChange={(e) => setName(e.target.value)} /></label>
            <span className="acc-form-label">Access</span>
            <LevelPicker legend="Access" value={level} enabled={(to) => mayChoose(data, to)} onChoose={setLevel} />
            <Problem message={formProblem ?? error} />
            <div className="acc-actions acc-actions--end">
              <button type="button" className="stg-btn" onClick={() => setAdding(false)}>Cancel</button>
              <button type="submit" className="stg-btn stg-btn--primary" aria-disabled={busy}>Create key</button>
            </div>
          </form>
        </Dialog>
      )}
      {created && <SecretDialog title={`New key ${created.id}`} label="New API key" secret={created.key} about="Enter it as the API key of a connection, or send it as a Bearer token. Anyone who has it can use this project until the key is removed." onClose={() => setCreated(null)} />}
      {ask && <ConfirmDialog title={ask.title} message={ask.message} confirmLabel={ask.label} onCancel={() => setAsk(null)} onConfirm={() => { const run = ask.run; setAsk(null); void run(); }} />}
    </section>
  );
}
