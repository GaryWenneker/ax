import { useContext, useEffect, useRef, useState, type ReactNode } from 'react';
import { NavigationContext } from '../store/hooks';
import { createPortal } from 'react-dom';
import Icon from './Icon';
import { holderOf, returnWhenEnabled } from './focusKeeper';

const FOCUSABLE = 'a[href], button:not([disabled]), input:not([disabled]), select:not([disabled]), textarea:not([disabled]), [tabindex]:not([tabindex="-1"])';

export interface DialogProps {
  title: string;
  subtitle?: string | undefined;
  onClose: () => void;
  children: ReactNode;
  footer?: ReactNode | undefined;
  size?: 'md' | 'lg' | 'xl';
  /** `drawer`: a full-height panel that slides in from the right, for editors. */
  variant?: 'modal' | 'drawer';
  /** More class names on the panel, such as the width of a blade. */
  className?: string | undefined;
  /** Shown under the title and subtitle: chips that describe what is open. */
  meta?: ReactNode | undefined;
  testId?: string | undefined;
  /** True while the dialog may not close (a save on its way): its Close, Escape and the backdrop wait. */
  closeDisabled?: boolean | undefined;
}

/**
 * The open dialogs, the last opened last. Each listens on the document, so a
 * dialog opened over another one would see the same key (review 08-2): only
 * the topmost one takes Escape and Tab.
 */
const stack: { panel: HTMLElement | null; shown: () => boolean }[] = [];

/** The topmost dialog on screen: a dialog of a kept-alive page that is not shown does not count. */
const topShown = () => [...stack].reverse().find((entry) => entry.shown());

/**
 * Whether a dialog is open. The command palette does not open over one (review
 * 08-3): it is not on this stack, so Escape would go to the dialog under it, and
 * a page chosen in it would unmount an editor and lose its draft without asking.
 */
export function dialogOpen(): boolean {
  return stack.some((entry) => entry.shown());
}

/**
 * Escape in a field marked `data-escape-clears` that holds text clears the text
 * (the field does that itself); it does not close the dialog. Other fields close it.
 */
function clearsField(target: EventTarget | null): boolean {
  return target instanceof HTMLInputElement && target.hasAttribute('data-escape-clears') && target.value !== '';
}

/**
 * A modal dialog: focus stays inside, Escape and the backdrop close it, and
 * the focus goes back to where it was when it closes. With dialogs over each
 * other, Escape closes the topmost one only.
 */
export default function Dialog({ title, subtitle, onClose, children, footer, size = 'md', variant = 'modal', className, meta, testId, closeDisabled = false }: DialogProps) {
  const held = useRef(closeDisabled);
  held.current = closeDisabled;
  // A dialog opened by a page stays with that page: while another page shows it is hidden, keeping
  // its state (a draft in a blade), and it shows again with its page.
  const nav = useContext(NavigationContext);
  const shown = nav?.active ?? true;
  const shownRef = useRef(shown);
  shownRef.current = shown;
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
    const self = { panel: el, shown: () => shownRef.current };
    stack.push(self);
    const onKey = (event: KeyboardEvent) => {
      if (topShown() !== self) return;
      if (event.key === 'Escape') {
        if (clearsField(event.target)) return;
        // A part that uses Escape itself (the workflow canvas: it stops connecting, clears the selection).
        if (event.target instanceof Element && event.target.closest('[data-own-escape]')) return;
        if (held.current) { event.stopImmediatePropagation(); return; }
        event.stopImmediatePropagation();
        close.current();
        return;
      }
      if (event.key !== 'Tab' || !el) return;
      const items = Array.from(el.querySelectorAll<HTMLElement>(FOCUSABLE)).filter((node) => node.offsetParent !== null);
      const first = items[0];
      const last = items[items.length - 1];
      if (!first || !last) return;
      // Focus that is outside the dialog (the control that had it went away, say) comes back in (review 08-5);
      // from the dialog itself, which holds the focus while a control is busy, Tab goes on inside (10-R22 A1).
      if (!el.contains(document.activeElement) || document.activeElement === el) { event.preventDefault(); (event.shiftKey ? last : first).focus(); }
      else if (event.shiftKey && document.activeElement === first) { event.preventDefault(); last.focus(); }
      else if (!event.shiftKey && document.activeElement === last) { event.preventDefault(); first.focus(); }
    };
    document.addEventListener('keydown', onKey, true);
    // A focused control that goes away leaves the focus on <body>, outside this modal dialog
    // (WCAG 2.4.3, review 08-5): the dialog itself takes it, so the next Tab starts inside.
    // A focused control that is disabled while its change is on its way loses the focus too: the
    // dialog holds it meanwhile, and gives it back to the control once it is enabled (10-R21 A1, A2).
    let last: HTMLElement | null = null;
    // A part that puts the focus back itself after it redraws (the workflow designer, data-focus-hold):
    // a control of it that goes away leaves the focus on that part, not on the dialog, as on a page.
    let lastHold: HTMLElement | null = null;
    const onFocusIn = (event: FocusEvent) => {
      if (event.target instanceof HTMLElement) { last = event.target; lastHold = event.target.closest<HTMLElement>('[data-focus-hold]'); }
    };
    el?.addEventListener('focusin', onFocusIn);
    const lost = new MutationObserver(() => {
      if (topShown() !== self || !el) return;
      const active = document.activeElement;
      // Between a blur and the focus that follows it the focus is on <body> for a moment (a change applied
      // on blur runs then): only a control that went away has lost it, as ui/focusKeeper decides outside a dialog.
      const gone = (active === null || active === document.body) && (last === null || !last.isConnected);
      const disabled = active instanceof HTMLElement && el.contains(active) && active.matches(':disabled');
      if (!gone && !disabled) return;
      if (gone && lastHold?.isConnected && el.contains(lastHold)) {
        holderOf(lastHold)?.focus({ preventScroll: true });
        return;
      }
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
      const top = [...stack].reverse().find((entry) => entry.panel?.isConnected && entry.shown())?.panel;
      if (top && !top.contains(document.activeElement)) top.focus();
      if (before?.isConnected) {
        // No dialog left to hold it (a Save that "Save without them" started, 10-R23 A1): its card holds it.
        if (!top) holderOf(before)?.focus({ preventScroll: true });
        returnWhenEnabled(before, document.activeElement);
      }
    };
    // `before` is read once, on the first render.
  }, []);

  // Back on its page: the focus goes into it again.
  useEffect(() => {
    const el = panel.current;
    if (shown && el && topShown()?.panel === el && !el.contains(document.activeElement)) el.focus({ preventScroll: true });
  }, [shown]);

  return createPortal(
    <div hidden={!shown} className={`dialog-overlay${variant === 'drawer' ? ' dialog-overlay--drawer' : ''}`} role="presentation" onMouseDown={(e) => { if (e.target === e.currentTarget && !closeDisabled) onClose(); }}>
      <div ref={panel} className={`${variant === 'drawer' ? 'dialog dialog--drawer' : `dialog dialog--${size}`}${className ? ` ${className}` : ''}`} role="dialog" aria-modal="true" aria-label={title} tabIndex={-1} data-testid={testId}>
        <div className="dialog-head">
          <div className="dialog-head-text">
            <h2 className="dialog-title">{title}</h2>
            {subtitle && <p className="dialog-sub">{subtitle}</p>}
            {meta && <div className="dialog-meta">{meta}</div>}
          </div>
          <button type="button" className="icon-btn" onClick={onClose} aria-label="Close" disabled={closeDisabled}>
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
