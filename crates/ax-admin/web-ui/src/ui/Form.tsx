// The form system every editor shares: a section with a heading and a line of
// explanation, a two-column field grid, a field with its label above and its
// help below, switch and tick rows with a description, a tag input for lists,
// an input with its unit, and the footer with Cancel, Save and what is unsaved.
// Styles: src/styles/forms.css.
import { useId, useState, type InputHTMLAttributes, type ReactNode, type Ref } from 'react';
import Icon from './Icon';
import { Switch } from './Controls';

/** The ids a control names in `aria-describedby`: its help and, when there is one, its error. */
export function describedBy(id: string, parts: { help?: unknown; error?: unknown }): string | undefined {
  const ids = [parts.help ? `${id}-help` : '', parts.error ? `${id}-error` : ''].filter(Boolean);
  return ids.length > 0 ? ids.join(' ') : undefined;
}

/** A titled block of a form, with one line that says what it is for. */
export function FormSection({ title, description, actions, children }: { title: string; description?: ReactNode; actions?: ReactNode; children: ReactNode }) {
  return (
    <section className="form-section" aria-label={title}>
      <header className="form-section-head">
        <div>
          <h4 className="form-section-title">{title}</h4>
          {description && <p className="form-section-desc">{description}</p>}
        </div>
        {actions && <div className="form-section-actions">{actions}</div>}
      </header>
      {children}
    </section>
  );
}

/** The field grid: two columns, one on a narrow panel. `cols={3}` for short fields. */
export function FormGrid({ cols = 2, label, children }: { cols?: 1 | 2 | 3; label?: string; children: ReactNode }) {
  return <div className={`form-grid form-grid--${cols}`} role={label ? 'group' : undefined} aria-label={label}>{children}</div>;
}

export interface FormFieldProps {
  /** The id of the control inside; the label points at it. */
  id: string;
  label: ReactNode;
  /** Shown under the control, id `<id>-help`. */
  help?: ReactNode;
  /** Shown under the control in place of the help's colour, id `<id>-error`, announced. */
  error?: ReactNode;
  /** A short note beside the label, such as "optional". */
  note?: ReactNode;
  /** Takes the whole row of the grid. */
  wide?: boolean;
  /** A control that sizes itself (a short number, a select) keeps its own width. */
  fit?: boolean;
  children: ReactNode;
}

/** One field: label above, control, then help or the error under it. */
export function FormField({ id, label, help, error, note, wide = false, fit = false, children }: FormFieldProps) {
  return (
    <div className={`form-field${wide ? ' form-field--wide' : ''}${fit ? ' form-field--fit' : ''}${error ? ' form-field--invalid' : ''}`}>
      <div className="form-label-row">
        <label className="form-label" htmlFor={id}>{label}</label>
        {note && <span className="form-note">{note}</span>}
      </div>
      {children}
      {help && <p className="form-help" id={`${id}-help`}>{help}</p>}
      {error && <p className="form-error" id={`${id}-error`} role="alert"><Icon name="error" /> <span>{error}</span></p>}
    </div>
  );
}

/** A group of choices under one label (tick boxes, a segmented control): a fieldset. */
export function FormGroup({ label, help, wide = false, className = '', children }: { label: ReactNode; help?: ReactNode; wide?: boolean; className?: string; children: ReactNode }) {
  return (
    <fieldset className={`form-field form-group${wide ? ' form-field--wide' : ''}${className ? ` ${className}` : ''}`}>
      <legend className="form-label">{label}</legend>
      {children}
      {help && <p className="form-help">{help}</p>}
    </fieldset>
  );
}

/** A bordered list of switch and tick rows. */
export function OptionRows({ label, children }: { label?: string; children: ReactNode }) {
  return <div className="form-rows form-field--wide" role={label ? 'group' : undefined} aria-label={label}>{children}</div>;
}

/** A switch with what it does: the name and a line of explanation left, the switch right. */
export function ToggleRow({ label, description, checked, disabled, onChange }: { label: string; description?: ReactNode; checked: boolean; disabled?: boolean | undefined; onChange: (value: boolean) => void }) {
  const id = useId();
  return (
    <div className="form-row">
      <div className="form-row-text">
        <span className="form-row-label" id={`${id}-label`}>{label}</span>
        {description && <span className="form-row-desc">{description}</span>}
      </div>
      <Switch checked={checked} label={label} disabled={disabled} onChange={onChange} />
    </div>
  );
}

/** A tick box with what it means; the whole row is the label. */
export function CheckRow({ label, description, checked, disabled, onChange }: { label: string; description?: ReactNode; checked: boolean; disabled?: boolean | undefined; onChange: (value: boolean) => void }) {
  return (
    <label className={`form-row form-row--check${disabled ? ' form-row--disabled' : ''}`}>
      <input type="checkbox" checked={checked} disabled={disabled} onChange={(e) => onChange(e.target.checked)} />
      <span className="form-row-text">
        <span className="form-row-label">{label}</span>
        {description && <span className="form-row-desc">{description}</span>}
      </span>
    </label>
  );
}

const SPLIT = /[,\n]/;
const clean = (items: readonly string[]): string[] => {
  const seen = new Set<string>();
  const out: string[] = [];
  for (const raw of items) {
    const item = raw.trim();
    if (item === '' || seen.has(item)) continue;
    seen.add(item);
    out.push(item);
  }
  return out;
};

export interface TagInputProps {
  id: string;
  /** The list as stored. */
  values: readonly string[];
  /** The list after each key: the tags, then the text being typed when it is not empty. */
  onChange: (values: string[]) => void;
  placeholder?: string | undefined;
  mono?: boolean | undefined;
  disabled?: boolean | undefined;
  invalid?: boolean | undefined;
  'aria-describedby'?: string | undefined;
  /** What one item is called in "Remove …", such as "tag" or "host". */
  itemName?: string | undefined;
}

/**
 * A list typed as tags. A comma, Enter or leaving the field ends a tag; Backspace
 * in an empty field takes the last one back; pasted text is split on commas and
 * lines. What is being typed counts already: `onChange` gets it as the last item,
 * so a Save right after typing stores it.
 */
export function TagInput({ id, values, onChange, placeholder, mono = false, disabled = false, invalid = false, itemName = 'item', ...rest }: TagInputProps) {
  const [pending, setPending] = useState('');
  const typed = pending.trim();
  // The text being typed is the last stored item until it becomes a tag.
  const tags = typed !== '' && values[values.length - 1] === typed ? values.slice(0, -1) : values;
  const emit = (nextTags: readonly string[], text: string) => {
    const done = clean(nextTags);
    const tail = text.trim();
    onChange(tail !== '' && !done.includes(tail) ? [...done, tail] : done);
  };
  const type = (text: string) => {
    if (!SPLIT.test(text)) { setPending(text); emit(tags, text); return; }
    const parts = text.split(SPLIT);
    const last = parts.pop() ?? '';
    setPending(last.replace(/^\s+/, ''));
    emit([...tags, ...parts], last);
  };
  const commit = () => {
    if (typed === '') { if (pending !== '') setPending(''); return; }
    setPending('');
    emit([...tags, typed], '');
  };
  const remove = (index: number) => emit(tags.filter((_, i) => i !== index), pending);
  const shown = clean(typed === '' ? tags : [...tags, typed]);
  return (
    <div className={`tag-input${mono ? ' tag-input--mono' : ''}${disabled ? ' tag-input--disabled' : ''}`} data-tag-input data-tags={shown.join(', ')} aria-invalid={invalid || undefined}
      onMouseDown={(e) => { if (e.target === e.currentTarget) { e.preventDefault(); document.getElementById(id)?.focus(); } }}>
      {tags.map((tag, index) => (
        <span key={tag} className="tag-chip">
          <span className="tag-chip-text">{tag}</span>
          {!disabled && (
            <button type="button" className="tag-chip-remove" aria-label={`Remove ${itemName} ${tag}`} onClick={() => remove(index)}>
              <Icon name="close" />
            </button>
          )}
        </span>
      ))}
      <input
        id={id}
        className="tag-input-field"
        value={pending}
        disabled={disabled}
        placeholder={tags.length === 0 ? placeholder : undefined}
        aria-invalid={invalid || undefined}
        aria-describedby={rest['aria-describedby']}
        autoComplete="off"
        spellCheck={false}
        onChange={(e) => type(e.target.value)}
        onBlur={commit}
        onKeyDown={(e) => {
          if (e.key === 'Enter' && typed !== '') { e.preventDefault(); commit(); }
          else if (e.key === 'Backspace' && pending === '' && tags.length > 0) { e.preventDefault(); remove(tags.length - 1); }
        }}
      />
    </div>
  );
}

/** A comma-separated text as a list, and back: for drafts that keep a list as one string. */
export const tagsFromText = (text: string): string[] => clean(text.split(SPLIT));
export const tagsToText = (values: readonly string[]): string => values.join(', ');

/** An input with its unit after it ("seconds", "USD", "tokens"). */
export function UnitInput({ unit, inputRef, className = '', ...input }: InputHTMLAttributes<HTMLInputElement> & { unit?: string | undefined; inputRef?: Ref<HTMLInputElement> }) {
  return (
    <div className={`unit-input${input.disabled ? ' unit-input--disabled' : ''}`} aria-invalid={input['aria-invalid'] || undefined}>
      <input ref={inputRef} {...input} className={`unit-input-field ${className}`.trim()} />
      {unit && <span className="unit-input-unit" aria-hidden="true">{unit}</span>}
    </div>
  );
}

export interface FormFooterProps {
  /** The form holds changes that are not saved. Leave out where the form does not know. */
  changed?: boolean | undefined;
  /** Why Save is held, or what went wrong; shown left of the buttons. */
  problem?: ReactNode;
  /** `alert` for a refusal that just arrived, `status` for a standing reason. */
  problemRole?: 'alert' | 'status';
  busy?: boolean;
  /** Save is held without a reason to show. */
  disabled?: boolean;
  onCancel: () => void;
  cancelLabel?: string;
  /** Save as a click. Leave out with `form`: the button then submits that form. */
  onSave?: () => void;
  /** The id of the form the Save button submits. */
  form?: string;
  saveLabel?: string;
  busyLabel?: string;
  saveRef?: Ref<HTMLButtonElement>;
  /** More buttons, before Cancel. */
  extra?: ReactNode;
}

/** The foot of an editor: what is unsaved and what holds Save on the left, Cancel and Save on the right. */
export function FormFooter({ changed, problem, problemRole = 'status', busy = false, disabled = false, onCancel, cancelLabel = 'Cancel', onSave, form, saveLabel = 'Save', busyLabel = 'Saving…', saveRef, extra }: FormFooterProps) {
  return (
    <div className="form-footer">
      <div className="form-footer-state">
        {problem
          ? <span className="form-footer-problem drawer-error" role={problemRole}><Icon name="warning" /> <span>{problem}</span></span>
          : changed !== undefined && (
            <span className={`form-footer-changed${changed ? ' is-changed' : ''}`} data-testid="form-state">
              <span className="form-footer-dot" aria-hidden="true" />
              {changed ? 'Unsaved changes' : 'No changes'}
            </span>
          )}
      </div>
      <div className="form-footer-actions">
        {extra}
        <button type="button" className="btn btn-secondary" onClick={onCancel} disabled={busy}>{cancelLabel}</button>
        <button ref={saveRef} type={form ? 'submit' : 'button'} form={form} className="btn" disabled={disabled || busy} aria-busy={busy} onClick={onSave}>{busy ? busyLabel : saveLabel}</button>
      </div>
    </div>
  );
}
