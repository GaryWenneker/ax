import { useCallback, useEffect, useState } from 'react';
import { listEnvironments, type EnvironmentList } from '../api';
import { shortPath } from '../commands';
import { dueProjects, dueText } from '../environmentsModel';
import { INIT_DUE_CHANGED, runDueInit } from '../initDue';
import Icon from '../ui/Icon';

/**
 * After a new ax is installed: the projects `ax init` was not run in with that version yet, with a
 * button per project and one for all. Nothing runs by itself, and each project keeps its choices.
 */
export default function InitDueBanner() {
  const [data, setData] = useState<EnvironmentList | null>(null);
  const [busy, setBusy] = useState<string | null>(null);
  const [failed, setFailed] = useState<Record<string, string>>({});
  const [hidden, setHidden] = useState(false);

  // No list (AX Admin not reachable, no local ax): nothing to say here.
  const load = useCallback(async () => {
    try { setData(await listEnvironments()); } catch { setData(null); }
  }, []);
  useEffect(() => {
    void load();
    const again = () => void load();
    window.addEventListener(INIT_DUE_CHANGED, again);
    window.addEventListener('focus', again);
    return () => { window.removeEventListener(INIT_DUE_CHANGED, again); window.removeEventListener('focus', again); };
  }, [load]);

  const due = dueProjects(data);
  const version = due[0]?.initDue.version;
  if (!data || !version || hidden) return null;

  // One at a time: each run indexes its project.
  const run = async (folders: string[]) => {
    setFailed({});
    for (const folder of folders) {
      setBusy(folder);
      try {
        await runDueInit(folder);
      } catch (e) {
        setFailed((old) => ({ ...old, [folder]: e instanceof Error ? e.message : String(e) }));
      }
    }
    setBusy(null);
    await load();
  };

  return (
    <div className="update-bar init-due" role="region" aria-label="ax init needed" data-testid="init-due">
      <Icon name="rocket" />
      <div className="update-body">
        <strong className="update-headline">Run ax init for {version}</strong>
        <span className="update-detail">ax {version} is installed, but ax init did not run with it in {due.length === 1 ? 'this project' : `these ${due.length} projects`} yet. It updates the rules, skills and agent files ax wrote; your own edits and choices stay.</span>
        <ul className="init-due-list">
          {/* fixed-list: the few ax projects of this computer */}
          {due.map((e) => (
            <li key={e.folder}>
              <span className="init-due-name"><strong>{e.name}</strong> <code title={e.folder}>{shortPath(data.host, e.folder)}</code> <span className="hint">{dueText(e.initDue)}</span></span>
              <button type="button" className="btn btn-sm btn-secondary" disabled={busy !== null} onClick={() => void run([e.folder])} aria-label={`Run ax init in ${e.name}`}>{busy === e.folder ? 'Running…' : 'Run ax init'}</button>
              {failed[e.folder] && <p className="update-message update-message--failed" role="alert">{failed[e.folder]}</p>}
            </li>
          ))}
        </ul>
      </div>
      <div className="update-actions">
        {due.length > 1 && <button type="button" className="btn btn-sm" disabled={busy !== null} onClick={() => void run(due.map((e) => e.folder))} data-testid="init-due-all">Run for all {due.length}</button>}
        {busy === null && <button type="button" className="btn btn-sm btn-subtle" onClick={() => setHidden(true)} aria-label="Hide until the next page load">Later</button>}
      </div>
    </div>
  );
}
