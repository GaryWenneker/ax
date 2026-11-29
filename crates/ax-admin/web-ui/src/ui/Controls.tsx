// Small form controls shared by the pages.

export function Switch({ checked, label, disabled, onChange }: { checked: boolean; label: string; disabled?: boolean | undefined; onChange: (value: boolean) => void }) {
  return (
    <label className="switch" title={label} onClick={(e) => e.stopPropagation()}>
      <input type="checkbox" role="switch" aria-label={label} checked={checked} disabled={disabled} onChange={(e) => onChange(e.target.checked)} />
      <span className="switch-track" />
    </label>
  );
}

export function Segmented<T extends string>({ label, value, options, onChange, render }: { label: string; value: T; options: readonly T[]; onChange: (v: T) => void; render?: (v: T) => string }) {
  return (
    <div className="segmented" role="radiogroup" aria-label={label}>
      {options.map((option) => (
        <button key={option} type="button" role="radio" aria-checked={value === option} className="segmented-item" onClick={() => onChange(option)}>
          {render ? render(option) : option}
        </button>
      ))}
    </div>
  );
}
