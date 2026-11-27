import { MODES, type Mode } from '../pages';
import Dialog from '../ui/Dialog';
import Icon from '../ui/Icon';

/** How much of Ax to show. Only hides; what the environment allows is unchanged. */
export default function SettingsDialog({ mode, onMode, onClose }: { mode: Mode; onMode: (mode: Mode) => void; onClose: () => void }) {
  return (
    <Dialog title="How much Ax can you handle?" subtitle="Pick how much of the interface you see. You can switch any time; nothing on the server changes." size="lg" onClose={onClose}>
      <div className="mode-grid" role="radiogroup" aria-label="Experience mode">
        {MODES.map((def, index) => (
          <button
            key={def.id}
            type="button"
            role="radio"
            aria-checked={mode === def.id}
            className={`mode-card mode-card--${def.id}`}
            style={{ animationDelay: `${index * 60}ms` }}
            onClick={() => onMode(def.id)}
          >
            <span className="mode-icon"><Icon name={def.icon} /></span>
            <span className="mode-level mono">{'▮'.repeat(index + 1)}{'▯'.repeat(MODES.length - index - 1)}</span>
            <span className="mode-name">{def.label}</span>
            <span className="mode-tagline">{def.tagline}</span>
            <span className="mode-desc">{def.description}</span>
            {mode === def.id && <span className="mode-current mono"><Icon name="check" /> current</span>}
          </button>
        ))}
      </div>
      <p className="settings-foot">Tip: <kbd>⌘K</kbd> then type “mode” to switch without opening this.</p>
    </Dialog>
  );
}
