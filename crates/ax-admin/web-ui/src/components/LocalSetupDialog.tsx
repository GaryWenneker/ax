import ModalShell from '../ui/Dialog';
import { setupSteps, type SetupTarget } from '../localSetup';
import { useHost } from '../useHost';
import CopyBlock from './CopyBlock';

/** How to set up, configure and start an Ax remote MCP server on this computer. */
export default function LocalSetupDialog({ onClose, target }: { onClose: () => void; target?: SetupTarget | undefined }) {
  const host = useHost();
  return (
    <ModalShell
      title="Run Ax on this computer"
      subtitle="Set up, configure and start a remote MCP server that ax-admin can connect to."
      size="lg"
      onClose={onClose}
      footer={
        <div className="admin-actions admin-actions--end">
          <button type="button" className="btn" onClick={onClose}>Close</button>
        </div>
      }
    >
      <div className="admin-setup">
        {setupSteps(host, target).map((step) => (
          <section key={step.title} className="admin-setup-step">
            <h3 className="admin-setup-title">{step.title}</h3>
            <p className="admin-setup-text">{step.text}</p>
            {step.code.map((code) => <CopyBlock key={code.label} label={code.label} value={code.value} shell={code.shell} />)}
          </section>
        ))}
      </div>
    </ModalShell>
  );
}
