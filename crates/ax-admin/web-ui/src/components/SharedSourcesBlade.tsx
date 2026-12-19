import { useCallback, useEffect, useId, useRef, useState } from 'react';
import {
  addSharedSource, listSharedServers, listSharedSources, removeSharedSource, setSharedServer, sharedSourceSuggestions, syncSharedServer, syncSharedSource,
  type SharedServer, type SharedSource,
} from '../api';
import { contentsText, isGitAddress, notRegistered, type SourceSuggestions } from '../sharedSourceSuggestModel';
import FolderPicker from './FolderPicker';
import { itemsText, syncedText, type CatalogSource } from '../sharedPolicyModel';
import Badge from './Badge';
import Code from './Code';
import ConfirmDialog from './ConfirmDialog';
import Blade from '../ui/Blade';
import Icon from '../ui/Icon';
import { VirtualItems } from '../ui/VirtualList';

const describe = (e: unknown) => (e instanceof Error ? e.message : 'Something went wrong');

/**
 * Where shared agents, skills and rules come from besides the repository:
 * shared global locations of this computer (a synced folder, or a team policy
 * git repo cloned under ~/.ax/shared) and saved ax servers AX Admin pulls from.
 */
export default function SharedSourcesBlade({ catalogSources, onChanged, onClose }: {
  catalogSources: readonly CatalogSource[];
  onChanged: () => void;
  onClose: () => void;
}) {
  const ids = useId();
  const [sources, setSources] = useState<SharedSource[] | null>(null);
  const [servers, setServers] = useState<SharedServer[] | null>(null);
  const [busy, setBusy] = useState<string | null>(null);
  const [problem, setProblem] = useState<string | null>(null);
  const [location, setLocation] = useState('');
  const [name, setName] = useState('');
  const [removing, setRemoving] = useState<SharedSource | null>(null);
  const [found, setFound] = useState<SourceSuggestions | null>(null);
  const [picking, setPicking] = useState<{ start: string | null } | null>(null);
  const locationRef = useRef<HTMLInputElement>(null);
  const now = Date.now();

  const load = useCallback(async () => {
    try {
      const [a, b] = await Promise.all([listSharedSources(), listSharedServers()]);
      setSources(a);
      setServers(b);
    } catch (e) {
      setProblem(describe(e));
      setSources((old) => old ?? []);
      setServers((old) => old ?? []);
    }
  }, []);
  useEffect(() => { void load(); }, [load]);
  // Synced drives and folders that look like a shared location, so nobody has to type a path.
  useEffect(() => {
    let live = true;
    sharedSourceSuggestions()
      .then((s) => { if (live) setFound(s); })
      .catch(() => { if (live) setFound({ drives: [], folders: [], partial: false, scanned: false }); });
    return () => { live = false; };
  }, []);

  const act = async (key: string, work: () => Promise<unknown>) => {
    setBusy(key);
    setProblem(null);
    try {
      await work();
      await load();
      onChanged();
    } catch (e) {
      setProblem(describe(e));
    } finally {
      setBusy(null);
    }
  };

  const add = () => {
    if (!location.trim()) { setProblem('Give a folder or a git address'); locationRef.current?.focus(); return; }
    void act('add', async () => {
      await addSharedSource(location.trim(), name.trim() || undefined);
      setLocation('');
      setName('');
    });
  };

  const items = (id: string) => catalogSources.find((s) => s.id === id)?.items ?? null;
  const offered = found && sources ? notRegistered(found.folders, sources) : [];
  const driveName = (path: string) => found?.drives.find((d) => d.path === path)?.name ?? null;
  const [scanning, setScanning] = useState(false);
  // Reading inside the drives is the user's step: macOS may ask once whether AX Admin may.
  const scan = () => {
    setScanning(true);
    setProblem(null);
    sharedSourceSuggestions(true)
      .then(setFound)
      .catch((e) => setProblem(describe(e)))
      .finally(() => setScanning(false));
  };
  const scanButton = (
    <button type="button" className="btn btn-secondary btn-sm" disabled={scanning} onClick={scan} data-testid="shared-source-scan">
      <Icon name={scanning ? 'loading' : 'search'} className={scanning ? 'codicon-modifier-spin' : ''} /> {scanning ? 'Looking…' : found?.scanned ? 'Look again' : 'Look for shared folders'}
    </button>
  );
  const addFound = (path: string, label: string) => void act(`found:${path}`, () => addSharedSource(path, label));
  const lastSlash = (p: string) => p.replace(/[\\/]+$/, '').split(/[\\/]/).pop() ?? '';

  return (
    <Blade title="Shared sources" subtitle="Where shared agents, skills and rules come from, besides the repository." width="lg" onClose={onClose} testId="shared-sources-blade"
      footer={(close) => (
        <>
          {problem && <span className="settings-toast settings-toast--err" role="alert">{problem}</span>}
          <button type="button" className="btn" onClick={close}>Close</button>
        </>
      )}
    >
      <div className="shared-sources">
        <section aria-label="Shared global locations">
          <h3 className="shared-blade-head">Shared global locations</h3>
          <p className="hint">A folder colleagues fill (a synced drive) or a team policy git repository, read by every project on this computer. A repository is cloned under ~/.ax/shared and pulled every 15 minutes; no password or token is stored. Agents, skills and rules go in rules/, skills/ and agents/, or in the clients' own folders.</p>
          {sources === null ? <p className="hint">Reading…</p> : sources.length === 0 ? <p className="hint">None yet.</p> : (
            <VirtualItems items={sources} what="locations" estimate={64}>{(shown) => (
              <ul className="shared-source-list" aria-label="Locations">
                {shown.map((s) => (
                  <li key={s.id} className="shared-source">
                    <span className="shared-row-main">
                      <span className="shared-row-title"><strong>{s.name}</strong><Badge icon={s.kind === 'git' ? 'repo' : 'folder'} label={s.kind === 'git' ? 'Git repository' : 'Folder'} />{items(s.id) !== null && <Badge icon="files" label={itemsText(items(s.id) ?? 0)} />}</span>
                      <span className="shared-row-path">{s.remote ?? s.path}</span>
                      <span className="hint">Synced {syncedText(s.lastSynced, now)}{s.lastError ? ` — ${s.lastError}; the last copy is still used` : ''}</span>
                    </span>
                    <span className="shared-row-chips">
                      <button type="button" className="btn btn-secondary btn-sm" disabled={busy !== null} onClick={() => void act(`sync:${s.id}`, () => syncSharedSource(s.id))} aria-label={`Sync ${s.name}`}><Icon name="sync" /> {busy === `sync:${s.id}` ? 'Syncing…' : 'Sync'}</button>
                      <button type="button" className="btn btn-subtle btn-sm" disabled={busy !== null} onClick={() => setRemoving(s)} aria-label={`Remove ${s.name}`}><Icon name="trash" /></button>
                    </span>
                  </li>
                ))}
              </ul>
            )}</VirtualItems>
          )}
          <h4 className="shared-blade-head">Add a location</h4>
          {found === null ? <p className="hint">Reading the synced drives of this computer…</p> : !found.scanned ? (
            <p className="hint shared-scan-row">
              <span>{found.drives.length > 0
                ? `AX Admin can look on ${found.drives.map((d) => d.name).join(', ')} and in your home folder for folders with rules, skills or agents. macOS may ask once whether it may read them.`
                : 'AX Admin can look in your home folder for folders with rules, skills or agents. No synced drive (Google Drive, OneDrive, Dropbox, iCloud Drive) was found.'}</span>
              {scanButton}
            </p>
          ) : offered.length > 0 ? (
            <>
              <p className="hint shared-scan-row"><span>Found on this computer: folders with rules, skills or agents. One click adds one.{found.partial ? ' Not every folder was looked at.' : ''}</span>{scanButton}</p>
              <ul className="shared-source-found" aria-label="Found on this computer" data-testid="shared-source-found">
                {/* fixed-list: at most 25 found folders */}
                {offered.map((f) => (
                  <li key={f.path}>
                    <span className="shared-row-main">
                      <span className="shared-row-title">
                        <strong>{f.name}</strong>
                        {f.drive ? <Badge icon="cloud" label={f.drive} tone="info" /> : <Badge icon="home" label="Home folder" />}
                        <Badge icon="files" label={contentsText(f)} />
                        {f.git && <Badge icon="git-branch" label="git" />}
                      </span>
                      <span className="shared-row-path">{f.path}</span>
                    </span>
                    <button type="button" className="btn btn-secondary btn-sm" disabled={busy !== null} onClick={() => addFound(f.path, f.name)} aria-label={`Add ${f.name}`}><Icon name="add" /> {busy === `found:${f.path}` ? 'Adding…' : 'Add'}</button>
                  </li>
                ))}
              </ul>
            </>
          ) : (
            <p className="hint shared-scan-row"><span>No new folder with rules, skills or agents found{found.drives.length > 0 ? ` on ${found.drives.map((d) => d.name).join(', ')} or` : ''} in your home folder{found.partial ? ' (not every folder was looked at in time)' : ''}. Choose one below.</span>{scanButton}</p>
          )}
          {found && found.drives.length > 0 && (
            <div className="shared-drives" aria-label="Synced drives">
              <span className="hint">Browse a synced drive:</span>
              {/* fixed-list: the synced drives of this computer */}
              {found.drives.map((d) => (
                <button key={d.path} type="button" className="chip fp-shortcut" title={d.path} onClick={() => setPicking({ start: d.path })}><Icon name="cloud" /> {d.name}</button>
              ))}
            </div>
          )}
          <form className="shared-source-add" onSubmit={(e) => { e.preventDefault(); add(); }}>
            <label className="admin-field-label" htmlFor={`${ids}-loc`}>Folder or git address</label>
            <span className="shared-source-pick">
              <input ref={locationRef} id={`${ids}-loc`} className="settings-input settings-input--mono" value={location} onChange={(e) => setLocation(e.target.value)} placeholder="Choose a folder, or paste a git address" spellCheck={false} autoComplete="off" />
              <button type="button" className="btn btn-secondary btn-sm" onClick={() => setPicking({ start: location.trim() && !isGitAddress(location) ? location.trim() : found?.drives[0]?.path ?? null })} data-testid="shared-source-browse"><Icon name="folder-opened" /> Choose a folder…</button>
            </span>
            <label className="admin-field-label" htmlFor={`${ids}-name`}>Name <span className="hint">(optional)</span></label>
            <input id={`${ids}-name`} className="settings-input" value={name} onChange={(e) => setName(e.target.value)} placeholder="Team policy" />
            <button type="submit" className="btn btn-sm" disabled={busy !== null} data-testid="shared-source-add"><Icon name="add" /> {busy === 'add' ? 'Adding…' : isGitAddress(location) ? 'Add repository' : 'Add location'}</button>
          </form>
          <p className="hint">The same from a terminal, or while installing:</p>
          <Code text={'ax policy shared add <folder or git address>\nax init --shared-policy <folder or git address>\nax install --shared-policy <folder or git address>'} language="shell" />
        </section>

        <section aria-label="Shared ax servers">
          <h3 className="shared-blade-head">Shared ax servers</h3>
          <p className="hint">A saved connection to a colleague's or the team's ax. AX Admin pulls its project's agents, skills and rules every 15 minutes with that connection's key (it needs admin there) and keeps a copy, so they stay visible offline.</p>
          {servers === null ? <p className="hint">Reading…</p> : servers.length === 0 ? <p className="hint">No saved connections.</p> : (
            <VirtualItems items={servers} what="servers" estimate={64}>{(shown) => (
              <ul className="shared-source-list" aria-label="Servers">
                {shown.map((s) => (
                  <li key={s.id} className="shared-source">
                    <span className="shared-row-main">
                      <span className="shared-row-title">
                        <label className="shared-server-toggle">
                          <input type="checkbox" checked={s.enabled} disabled={busy !== null || s.active} onChange={(e) => void act(`toggle:${s.id}`, () => setSharedServer(s.id, e.target.checked))} />
                          <strong>{s.name}</strong>
                        </label>
                        {s.active && <Badge icon="plug" label="In use by AX Admin" tone="muted" />}
                        {s.enabled && <Badge icon="server" label={itemsText(s.items)} tone="info" />}
                      </span>
                      <span className="shared-row-path">{s.url}</span>
                      {s.active
                        ? <span className="hint">This is the ax AX Admin looks at now; its policy is not "shared by a server".</span>
                        : s.enabled && <span className="hint">Synced {syncedText(s.syncedAt, now)}{s.error ? ` — ${s.error}; the last copy is still used` : ''}</span>}
                    </span>
                    {s.enabled && !s.active && (
                      <span className="shared-row-chips">
                        <button type="button" className="btn btn-secondary btn-sm" disabled={busy !== null} onClick={() => void act(`pull:${s.id}`, () => syncSharedServer(s.id))} aria-label={`Sync ${s.name}`}><Icon name="sync" /> {busy === `pull:${s.id}` ? 'Syncing…' : 'Sync'}</button>
                      </span>
                    )}
                  </li>
                ))}
              </ul>
            )}</VirtualItems>
          )}
        </section>
      </div>
      {picking && (
        <FolderPicker
          start={picking.start}
          shortcuts={[...(found?.drives.map((d) => d.path) ?? []), ...offered.map((f) => f.path)]}
          shortcutLabel={driveName}
          title="Choose the shared folder"
          subtitle="Click through the folders of this computer, a synced drive for instance, then choose the folder with the team's rules, skills or agents."
          onClose={() => setPicking(null)}
          onPick={({ path }) => {
            setPicking(null);
            setLocation(path);
            if (!name.trim()) setName(lastSlash(path));
            setProblem(null);
          }}
        />
      )}
      {removing && (
        <ConfirmDialog
          title={`Forget “${removing.name}”?`}
          message="Its agents, skills and rules no longer show here. Nothing is deleted: the folder or clone stays on disk, and what you adopted stays in your projects."
          confirmLabel="Forget it"
          onConfirm={() => { const s = removing; setRemoving(null); void act(`remove:${s.id}`, () => removeSharedSource(s.id)); }}
          onCancel={() => setRemoving(null)}
        />
      )}
    </Blade>
  );
}
