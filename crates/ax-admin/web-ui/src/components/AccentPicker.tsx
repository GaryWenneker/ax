import { useAccent } from '../accent';
import { ACCENTS } from '../accentModel';
import { useTheme } from '../theme';
import { THEMES } from '../themeModel';
import Icon from '../ui/Icon';

/** The accent color of this browser. Each swatch shows its own color, whatever is current. */
export default function AccentPicker() {
  const [accent, setAccent] = useAccent();
  const [theme] = useTheme();
  // The swatch shows the accent as it looks in the current theme.
  const colors = (THEMES.find((def) => def.id === theme) ?? THEMES[0]).accents;
  return (
    <div className="accent-picker" role="radiogroup" aria-label="Accent color">
      {ACCENTS.map((def) => (
        <button key={def.id} type="button" role="radio" aria-checked={accent === def.id} className="accent-swatch" data-accent-id={def.id} onClick={() => setAccent(def.id)}>
          <span className={`accent-swatch-dot${def.id === 'multi' ? ' accent-swatch-dot--multi' : ''}`} style={def.id === 'multi' ? undefined : { background: colors[def.id].accent, color: colors[def.id].ink }} aria-hidden="true">
            {accent === def.id && <Icon name="check" />}
          </span>
          <span className="accent-swatch-name">{def.label}</span>
        </button>
      ))}
    </div>
  );
}
