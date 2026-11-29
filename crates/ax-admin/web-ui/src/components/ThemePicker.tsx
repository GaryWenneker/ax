import { useTheme } from '../theme';
import { THEMES } from '../themeModel';
import Icon from '../ui/Icon';

/** The theme of this browser. Each choice previews its own ground and text, whatever is current. */
export default function ThemePicker() {
  const [theme, setTheme] = useTheme();
  return (
    <div className="theme-picker" role="radiogroup" aria-label="Theme">
      {THEMES.map((def) => (
        <button key={def.id} type="button" role="radio" aria-checked={theme === def.id} className="theme-choice" data-theme-id={def.id} onClick={() => setTheme(def.id)}>
          <span className="theme-choice-preview" style={{ background: def.surfaces['bg-panel'], color: def.text['text-hi'] }} aria-hidden="true">
            <Icon name={theme === def.id ? 'check' : def.icon} />
          </span>
          <span className="theme-choice-name">{def.label}</span>
          <span className="theme-choice-about">{def.about}</span>
        </button>
      ))}
    </div>
  );
}
