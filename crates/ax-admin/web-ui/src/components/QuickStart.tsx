import { useState } from 'react';
import { PageCard } from '../ui/Layout';
import { quickStart } from '../localSetup';
import CopyBlock from './CopyBlock';
import LocalSetupDialog from './LocalSetupDialog';

/** The commands to start Ax and ax-admin on this computer, on the connect screen. */
export default function QuickStart() {
  const [setupOpen, setSetupOpen] = useState(false);
  const commands = quickStart(Number(window.location.port));
  return (
    <PageCard title="Quick start" description="Commands for a terminal on this computer. Each one can be copied.">
      <div className="admin-setup" data-testid="quick-start">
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
      {setupOpen && <LocalSetupDialog onClose={() => setSetupOpen(false)} />}
    </PageCard>
  );
}
