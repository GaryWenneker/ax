import { useEffect, useRef, useState, type ReactNode } from 'react';
import { createPortal } from 'react-dom';
import Icon from './Icon';

const FOCUSABLE = 'a[href], button:not([disabled]), input:not([disabled]), select:not([disabled]), textarea:not([disabled]), [tabindex]:not([tabindex="-1"])';

export interface DialogProps {
  title: string;
  subtitle?: string;
  onClose: () => void;
  children: ReactNode;
  footer?: ReactNode;
  size?: 'md' | 'lg' | 'xl';
  /** `drawer`: a full-height panel that slides in from the right, for editors. */
  variant?: 'modal' | 'drawer';
}

/**
 * The open dialogs, the last opened last. Each listens on the document, so a
 * dialog opened over another one would see the same key (review 08-2): only
 * the topmost one takes Escape and Tab.
 */
const stack: { panel: HTMLElement | null }[] = [];

/**
 * Whether a dialog is open. The command palette does not open over one (review
 * 08-3): it is not on this stack, so Escape would go to the dialog under it, and
 * a page chosen in it would unmount an editor and lose its draft without asking.
 */
export function dialogOpen(): boolean {
  return stack.length > 0;
}

/**
 * Escape in a field marked `data-escape-clears` that holds text clears the text
 * (the field does that itself); it does not close the dialog. Other fields close it.
 */
function clearsField(target: EventTarget | null): boolean {
  return target instanceof HTMLInputElement && target.hasAttribute('data-escape-clears') && target.value !== '';
}

/**
 * Gives the focus back to `opener` once it can take it (it is enabled again), as long as the focus
 * is still where the dialog left it; a person who moved it meanwhile keeps it there. Tries for 10 s.
 */
function returnWhenEnabled(opener: HTMLElement, left: Element | null) {
  let tries = 0;
  const attempt = () => {
    const now = document.activeElement;
    if (!opener.isConnected || (now !== left && now !== document.body && now !== null)) return;
    opener.focus();
    if (document.activeElement === opener || ++tries >= 100) return;
    window.setTimeout(attempt, 100);
  };
  window.setTimeout(attempt, 0);
}

/**
 * A modal dialog: focus stays inside, Escape and the backdrop close it, and
 * the focus goes back to where it was when it closes. With dialogs over each
 * other, Escape closes the topmost one only.
 */
export default function Dialog({ title, subtitle, onClose, children, footer, size = 'md', variant = 'modal' }: DialogProps) {
  const panel = useRef<HTMLDivElement>(null);
  const close = useRef(onClose);
  useEffect(() => { close.current = onClose; }, [onClose]);
  // What opened it, read while it renders the first time: a field inside that takes the focus on
  // mount (autoFocus) does so before any effect runs, and would otherwise be taken for it (10-R20 A3).
  const [before] = useState(() => document.activeElement as HTMLElement | null);

  useEffect(() => {
    const el = panel.current;
    // A field inside may already have taken the focus on mount.
    if (el && !el.contains(document.activeElement)) {
      (el.querySelector<HTMLElement>('[autofocus]') ?? el.querySelector<HTMLElement>(FOCUSABLE) ?? el).focus();
    }
    const self = { panel: el };
    stack.push(self);
    const onKey = (event: KeyboardEvent) => {
      if (stack[stack.length - 1] !== self) return;
      if (event.key === 'Escape') {
        if (clearsField(event.target)) return;
        event.stopImmediatePropagation();
        close.current();
        return;
      }
      if (event.key !== 'Tab' || !el) return;
      const items = Array.from(el.querySelectorAll<HTMLElement>(FOCUSABLE)).filter((node) => node.offsetParent !== null);
      const first = items[0];
      const last = items[items.length - 1];
      if (!first || !last) return;
      // Focus that is outside the dialog (the control that had it went away, say) comes back in (review 08-5).
      if (!el.contains(document.activeElement)) { event.preventDefault(); (event.shiftKey ? last : first).focus(); }
      else if (event.shiftKey && document.activeElement === first) { event.preventDefault(); last.focus(); }
      else if (!event.shiftKey && document.activeElement === last) { event.preventDefault(); first.focus(); }
    };
    document.addEventListener('keydown', onKey, true);
    // A focused control that goes away leaves the focus on <body>, outside this modal dialog
    // (WCAG 2.4.3, review 08-5): the dialog itself takes it, so the next Tab starts inside.
    // A focused control that is disabled while its change is on its way loses the focus too: the
    // dialog holds it meanwhile, and gives it back to the control once it is enabled (10-R21 A1, A2).
    let last: HTMLElement | null = null;
    const onFocusIn = (event: FocusEvent) => { if (event.target instanceof HTMLElement) last = event.target; };
    el?.addEventListener('focusin', onFocusIn);
    const lost = new MutationObserver(() => {
      if (stack[stack.length - 1] !== self || !el) return;
      const active = document.activeElement;
      const gone = active === null || active === document.body;
      const disabled = active instanceof HTMLElement && el.contains(active) && active.matches(':disabled');
      if (!gone && !disabled) return;
      const back = last;
      el.focus();
      if (back && back !== el && back.isConnected && el.contains(back)) returnWhenEnabled(back, el);
    });
    if (el) lost.observe(el, { childList: true, subtree: true, attributes: true, attributeFilter: ['disabled'] });
    return () => {
      lost.disconnect();
      el?.removeEventListener('focusin', onFocusIn);
      document.removeEventListener('keydown', onKey, true);
      stack.splice(stack.indexOf(self), 1);
      if (before?.isConnected) {
        before.focus?.();
        if (document.activeElement === before) return;
      }
      // What opened it went away while it was open (the module went off, review 08-6), or cannot take the
      // focus now (disabled while the change it asked for is on its way, 10-R20 A2): the focus goes to the
      // topmost dialog still open, unless it already is in it, never to <body> under a modal dialog.
      const top = [...stack].reverse().find((entry) => entry.panel?.isConnected)?.panel;
      if (top && !top.contains(document.activeElement)) top.focus();
      if (before?.isConnected) returnWhenEnabled(before, document.activeElement);
    };
    // `before` is read once, on the first render.
  }, []);

  return createPortal(
    <div className={`dialog-overlay${variant === 'drawer' ? ' dialog-overlay--drawer' : ''}`} role="presentation" onMouseDown={(e) => { if (e.target === e.currentTarget) onClose(); }}>
      <div ref={panel} className={variant === 'drawer' ? 'dialog dialog--drawer' : `dialog dialog--${size}`} role="dialog" aria-modal="true" aria-label={title} tabIndex={-1}>
        <div className="dialog-head">
          <div>
            <h2 className="dialog-title">{title}</h2>
            {subtitle && <p className="dialog-sub">{subtitle}</p>}
          </div>
          <button type="button" className="icon-btn" onClick={onClose} aria-label="Close">
            <Icon name="close" />
          </button>
        </div>
        <div className="dialog-body">{children}</div>
        {footer && <div className="dialog-foot">{footer}</div>}
      </div>
    </div>,
    document.body,
  );
}
