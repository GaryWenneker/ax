import { useRef, useState } from 'react';
import ModalShell from '../ui/Dialog';
import { setupSteps } from '../localSetup';

function CopyBlock({ label, value }: { label: string; value: string }) {
  const [state, setState] = useState<'idle' | 'copied' | 'select'>('idle');
  const pre = useRef<HTMLPreElement>(null);
  const copy = async () => {
    try {
      await navigator.clipboard.writeText(value);
      setState('copied');
    } catch {
      // No clipboard permission: select the text so it can be copied by hand.
      const range = document.createRange();
      if (pre.current) range.selectNodeContents(pre.current);
      const selection = window.getSelection();
      selection?.removeAllRanges();
      selection?.addRange(range);
      setState('select');
    }
  };
  return (
    <div className="admin-copy">
      <div className="admin-copy-head">
        <span className="admin-field-hint">{label}</span>
        <button type="button" className="btn btn-subtle admin-copy-button" onClick={() => void copy()} aria-label={`Copy ${label}`}>
          <span className={`codicon codicon-${state === 'copied' ? 'check' : 'copy'}`} aria-hidden="true" />
          {state === 'copied' ? 'Copied' : 'Copy'}
        </button>
      </div>
      <pre ref={pre} className="admin-copy-code" tabIndex={0}>{value}</pre>
      {state === 'select' && <span className="admin-field-hint" role="status">Copying is not allowed here; the text is selected, press Ctrl+C or ⌘C.</span>}
    </div>
  );
}

/** How to set up, configure and start an Ax remote MCP server on this computer. */
export default function LocalSetupDialog({ onClose }: { onClose: () => void }) {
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
        {setupSteps().map((step) => (
          <section key={step.title} className="admin-setup-step">
            <h3 className="admin-setup-title">{step.title}</h3>
            <p className="admin-setup-text">{step.text}</p>
            {step.code.map((code) => <CopyBlock key={code.label} label={code.label} value={code.value} />)}
          </section>
        ))}
      </div>
    </ModalShell>
  );
}
