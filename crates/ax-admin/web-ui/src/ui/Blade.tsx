import { useState, type ReactNode } from 'react';
import ConfirmDialog from '../components/ConfirmDialog';
import { closeStep, discardQuestion } from '../bladeModel';
import Dialog from './Dialog';
import '../styles/blade.css';

export interface BladeProps {
  title: string;
  subtitle?: string;
  /** Chips under the title that describe what is open: kind, level, version, state. */
  meta?: ReactNode;
  /** True while the form holds changes that are not saved: closing asks first. */
  dirty?: boolean;
  /** True while a save is on its way: closing waits. */
  busy?: boolean;
  /** What the unsaved changes belong to, for the question: "the global rule no-secrets". */
  what?: string;
  /** Called once the blade may close: nothing unsaved, or the user chose to discard it. */
  onClose: () => void;
  /** The footer; as a function it gets the guarded close, for its Cancel button. */
  footer?: ReactNode | ((close: () => void) => ReactNode);
  /** `md` for a form beside its preview (920 px), `lg` for the full editor width (1080 px), `xl` for a side-by-side diff (most of the screen). */
  width?: 'md' | 'lg' | 'xl';
  testId?: string;
  children: ReactNode;
}

/**
 * A blade: a panel that slides in from the right over the page, for viewing,
 * creating and editing one item without leaving the list. It is a modal
 * dialog (focus stays inside, Escape and the backdrop close it, the focus goes
 * back to what opened it), and closing with unsaved changes asks first. The
 * slide is short and switches off with prefers-reduced-motion.
 *
 * Every way out goes through the same guard: Escape, the backdrop, the close
 * button, and a Cancel in the footer that calls the `close` a footer function gets.
 */
export default function Blade({ title, subtitle, meta, dirty = false, busy = false, what = 'this item', onClose, footer, width = 'md', testId, children }: BladeProps) {
  const [asking, setAsking] = useState(false);
  const request = () => {
    const step = closeStep(dirty, busy);
    if (step === 'close') onClose();
    else if (step === 'ask') setAsking(true);
  };
  const question = discardQuestion(what);
  return (
    <Dialog variant="drawer" className={`blade blade--${width}`} title={title} subtitle={subtitle} meta={meta} onClose={request} footer={typeof footer === 'function' ? footer(request) : footer} testId={testId} closeDisabled={busy}>
      {children}
      {asking && (
        <ConfirmDialog
          title={question.title}
          message={question.message}
          confirmLabel={question.confirm}
          cancelLabel={question.cancel}
          onCancel={() => setAsking(false)}
          onConfirm={() => { setAsking(false); onClose(); }}
        />
      )}
    </Dialog>
  );
}

