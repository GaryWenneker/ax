import ModalShell from '../ui/Dialog';

interface Props {
  title: string;
  message: string;
  confirmLabel: string;
  /** The label of the button that backs out; Cancel unless the question needs another word. */
  cancelLabel?: string;
  onConfirm: () => void;
  onCancel: () => void;
  /** While the confirmed action runs: both buttons are disabled and the label says so. */
  busy?: boolean;
}

/** Asks before something that changes or removes data. Escape and Cancel back out. */
export default function ConfirmDialog({ title, message, confirmLabel, cancelLabel = 'Cancel', onConfirm, onCancel, busy = false }: Props) {
  return (
    <ModalShell
      title={title}
      onClose={busy ? () => {} : onCancel}
      footer={
        <div className="admin-actions admin-actions--end">
          <button type="button" className="btn btn-subtle" onClick={onCancel} disabled={busy}>{cancelLabel}</button>
          <button type="button" className="btn btn-danger-subtle" onClick={onConfirm} disabled={busy} aria-busy={busy}>
            {busy ? 'Working…' : confirmLabel}
          </button>
        </div>
      }
    >
      <p className="admin-confirm-text">{message}</p>
    </ModalShell>
  );
}
