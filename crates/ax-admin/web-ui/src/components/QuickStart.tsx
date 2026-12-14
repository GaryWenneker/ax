import { useEffect, useState } from 'react';
import { listEnvironments, type LocalEnvironment } from '../api';
import { shellName, shortPath } from '../commands';
import { PageCard } from '../ui/Layout';
import { quickStart, type SetupTarget } from '../localSetup';
import { useHost } from '../useHost';
import Badge from './Badge';
import CopyBlock from './CopyBlock';
import LocalSetupDialog from './LocalSetupDialog';

/** The environment the commands are for: a saved one that runs, else any saved one, else one that announces itself. */
export function pickTarget(environments: readonly LocalEnvironment[], found: readonly LocalEnvironment[]): LocalEnvironment | null {
  return environments.find((e) => e.status.state === 'running')
    ?? environments[0]
    ?? found.find((e) => e.folder !== null)
    ?? null;
}

export function targetOf(e: LocalEnvironment | null): SetupTarget | undefined {
  return e?.folder ? { folder: e.folder, port: e.port, config: e.config ?? undefined } : undefined;
}

/** The commands to start Ax and ax-admin on this computer, on the connect screen. */
export default function QuickStart() {
  const host = useHost();
  const [setupOpen, setSetupOpen] = useState(false);
  const [env, setEnv] = useState<LocalEnvironment | null>(null);
  useEffect(() => {
    let live = true;
    void listEnvironments().then((l) => { if (live) setEnv(pickTarget(l.environments, l.found)); }).catch(() => undefined);
    return () => { live = false; };
  }, []);
  const target = targetOf(env);
  const commands = quickStart(Number(window.location.port), host, target);
  return (
    <PageCard title="Quick start" description={`Commands for ${shellName(host)} on this computer. Each one can be copied.`}>
      <div className="admin-setup" data-testid="quick-start">
        <p className="admin-setup-where" data-testid="quick-start-where">
          {target
            ? <>Runs in <code>{shortPath(host, target.folder)}</code> on port {target.port}</>
            : <>Replace <code>{commands[0]?.value.split('\n')[0]?.replace(/^cd /, '')}</code> with your project folder</>}
          {' '}<Badge icon="device-desktop" label="On this computer" tone="info" />
        </p>
        {commands.map((command) => (
          <section key={command.label} className="admin-setup-step">
            <CopyBlock label={command.label} value={command.value} shell={command.shell} />
            <p className="admin-setup-text">{command.text}</p>
          </section>
        ))}
        <div className="admin-actions">
          <button type="button" className="btn btn-subtle" onClick={() => setSetupOpen(true)} aria-haspopup="dialog">
            <span className="codicon codicon-info" aria-hidden="true" />
            First time? All set-up steps
          </button>
        </div>
      </div>
      {setupOpen && <LocalSetupDialog onClose={() => setSetupOpen(false)} target={target} />}
    </PageCard>
  );
}
