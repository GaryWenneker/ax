import { useAccent } from '../accent';
import { ACCENTS } from '../accentModel';
import Icon from '../ui/Icon';

/** The accent color of this browser. Each swatch shows its own color, whatever is current. */
export default function AccentPicker() {
  const [accent, setAccent] = useAccent();
  return (
    <div className="accent-picker" role="radiogroup" aria-label="Accent color">
      {ACCENTS.map((def) => (
        <button key={def.id} type="button" role="radio" aria-checked={accent === def.id} className="accent-swatch" data-accent-id={def.id} onClick={() => setAccent(def.id)}>
          <span className="accent-swatch-dot" style={{ background: def.accent, color: def.ink }} aria-hidden="true">
            {accent === def.id && <Icon name="check" />}
          </span>
          <span className="accent-swatch-name">{def.label}</span>
        </button>
      ))}
    </div>
  );
}
