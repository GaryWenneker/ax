import { useEffect, useRef } from 'react';
// Small form controls shared by the pages.

export function Switch({ checked, label, disabled, onChange }: { checked: boolean; label: string; disabled?: boolean | undefined; onChange: (value: boolean) => void }) {
  return (
    <label className="switch" title={label} onClick={(e) => e.stopPropagation()}>
      <input type="checkbox" role="switch" aria-label={label} checked={checked} disabled={disabled} onChange={(e) => onChange(e.target.checked)} />
      <span className="switch-track" />
    </label>
  );
}

export function Segmented<T extends string>({ label, value, options, onChange, render, disabled = false }: { label: string; value: T; options: readonly T[]; onChange: (v: T) => void; render?: (v: T) => string; disabled?: boolean }) {
  return (
    <div className="segmented" role="radiogroup" aria-label={label}>
      {options.map((option) => (
        <button key={option} type="button" role="radio" aria-checked={value === option} className="segmented-item" disabled={disabled} onClick={() => onChange(option)}>
          {render ? render(option) : option}
        </button>
      ))}
    </div>
  );
}

/**
 * A tick box for picking rows. `mixed` is the state of a "select all" box when
 * only some rows are ticked. `onChange` gets whether Shift was held, for ranges.
 * Clicks stay inside the box, so a row around it does not open.
 */
export function Checkbox({ state, label, disabled, title, onChange }: { state: boolean | 'mixed'; label: string; disabled?: boolean | undefined; title?: string | undefined; onChange: (shift: boolean) => void }) {
  const ref = useRef<HTMLInputElement>(null);
  useEffect(() => { if (ref.current) ref.current.indeterminate = state === 'mixed'; }, [state]);
  return (
    <label className={`check${disabled ? ' check--disabled' : ''}`} title={title ?? label} onClick={(e) => e.stopPropagation()}>
      <input
        ref={ref}
        type="checkbox"
        aria-label={label}
        checked={state === true}
        disabled={disabled}
        // React reports a checkbox change from the click, so Shift is on the event.
        onChange={(e) => onChange((e.nativeEvent as MouseEvent).shiftKey === true)}
      />
    </label>
  );
}
