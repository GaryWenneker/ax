import type { ReactNode } from 'react';
import Codicon from './Icon';

/** One page: hero on top, cards below. */
export function PageShell({ children, className }: { children: ReactNode; className?: string }) {
  return <div className={`page${className ? ` ${className}` : ''}`}>{children}</div>;
}

export function PageHero({ title, subtitle, eyebrow, actions }: { title: string; subtitle?: string; eyebrow?: string; actions?: ReactNode }) {
  return (
    <header className="page-hero">
      {eyebrow && <span className="eyebrow">{eyebrow}</span>}
      <h1 className="page-hero-title">{title}</h1>
      {subtitle && <p className="page-hero-sub">{subtitle}</p>}
      {actions && <div className="page-hero-actions">{actions}</div>}
    </header>
  );
}

export function PageStack({ children }: { children: ReactNode }) {
  return <div className="page-stack">{children}</div>;
}

export function PageCard({ title, description, actions, children, footer, className, body = false }: {
  title?: string;
  description?: string;
  actions?: ReactNode;
  children?: ReactNode;
  footer?: ReactNode;
  className?: string;
  /**
   * Pads what is inside to the card's edges, so text, lists and forms line up with the title. A
   * data table inside bleeds to the card's edges and pads its own first and last column instead.
   */
  body?: boolean;
}) {
  return (
    <section className={`card${className ? ` ${className}` : ''}`} aria-label={title}>
      {(title || actions) && (
        <div className="card-head">
          <div className="card-head-text">
            {title && <h2 className="card-title">{title}</h2>}
            {description && <p className="card-desc">{description}</p>}
          </div>
          {actions && <div className="card-actions">{actions}</div>}
        </div>
      )}
      {body ? <div className="card-content">{children}</div> : children}
      {footer && <div className="card-foot">{footer}</div>}
    </section>
  );
}

export function PageCardBody({ children }: { children: ReactNode }) {
  return <div className="card-body">{children}</div>;
}

export function FilterBar({ children }: { children: ReactNode }) {
  return <div className="filter-bar">{children}</div>;
}

export function Spinner() {
  return <span className="spinner" aria-hidden="true" />;
}

export function PageLoading({ label = 'Loading…' }: { label?: string }) {
  return (
    <div className="page-loading" role="status" aria-live="polite">
      <Spinner />
      <span>{label}</span>
    </div>
  );
}

export function PageEmpty({ title, children }: { title: string; children?: ReactNode }) {
  return (
    <div className="page-empty">
      <span className="page-empty-title">{title}</span>
      {children}
    </div>
  );
}

/** Placeholder lines while data loads for the first time. */
export function Skeleton({ lines = 3, width }: { lines?: number; width?: string }) {
  return (
    <div className="card-body" aria-hidden="true" style={{ display: 'flex', flexDirection: 'column', gap: 10 }}>
      {Array.from({ length: lines }, (_, i) => (
        <span key={i} className="skeleton" style={{ height: 12, width: width ?? `${90 - i * 14}%` }} />
      ))}
    </div>
  );
}

/**
 * An empty list, said properly: an icon, one line of what is (not) there, and the one action that
 * fills it. `nomatch` is the other case: there are items, but the search or a filter hides all of
 * them; its action clears them.
 */
export function EmptyState({ icon = 'inbox', title, children, action, variant = 'empty', compact = false }: {
  icon?: string;
  title: string;
  /** One line under the title. */
  children?: ReactNode;
  action?: ReactNode;
  variant?: 'empty' | 'nomatch';
  compact?: boolean;
}) {
  return (
    <div className={`empty-state empty-state--${variant}${compact ? ' empty-state--compact' : ''}`} data-empty={variant}>
      <span className="empty-state-icon" aria-hidden="true"><Codicon name={variant === 'nomatch' ? 'search' : icon} /></span>
      <span className="empty-state-title">{title}</span>
      {children && <span className="empty-state-text">{children}</span>}
      {action && <span className="empty-state-action">{action}</span>}
    </div>
  );
}

/** A row of summary tiles at the top of a page or card. */
export function StatTiles({ label, children }: { label: string; children: ReactNode }) {
  return <div className="stat-tiles" role="group" aria-label={label}>{children}</div>;
}

/**
 * One figure: a label, the value, a line under it and, with `meter`, a bar of how much of a limit is
 * used. `tone` colours the edge and the bar: ok, warn or danger.
 */
export function StatTile({ label, value, sub, tone, icon, meter, badge, field, title }: {
  label: string;
  value: ReactNode;
  sub?: ReactNode;
  tone?: 'ok' | 'warn' | 'danger' | 'info' | undefined;
  icon?: string;
  /** Used and limit; the bar is full at the limit. */
  meter?: { used: number; limit: number } | undefined;
  /** A chip beside the label: kind, period. */
  badge?: ReactNode;
  /** The server field the figure comes from, for tests and tooltips. */
  field?: string;
  title?: string;
}) {
  const share = meter && meter.limit > 0 ? Math.min(1, Math.max(0, meter.used / meter.limit)) : null;
  const meterTone = share === null ? undefined : share >= 1 ? 'danger' : share >= 0.8 ? 'warn' : 'ok';
  return (
    <div className={`stat-tile${tone ? ` stat-tile--${tone}` : ''}`} data-field={field} title={title}>
      <div className="stat-tile-head">
        {icon && <Codicon name={icon} className="stat-tile-icon" />}
        <span className="stat-tile-label">{label}</span>
        {badge && <span className="stat-tile-badge">{badge}</span>}
      </div>
      <div className="stat-tile-value">{value}</div>
      {share !== null && (
        <div className={`stat-meter stat-meter--${meterTone}`} role="meter" aria-label={`${label} used`}
          aria-valuemin={0} aria-valuemax={meter!.limit} aria-valuenow={Math.min(meter!.used, meter!.limit)}>
          <span style={{ width: `${Math.round(share * 100)}%` }} />
        </div>
      )}
      {sub && <div className="stat-tile-sub">{sub}</div>}
    </div>
  );
}

/** Help that most readers know already: folded, one click away. */
export function HelpNote({ summary, children }: { summary: string; children: ReactNode }) {
  return (
    <details className="help-note">
      <summary><Codicon name="info" /> {summary}</summary>
      <div className="help-note-body">{children}</div>
    </details>
  );
}

/** A value that is not known or not set: a dash, with why in the tooltip and for screen readers. */
export function Unknown({ why = 'Not known' }: { why?: string }) {
  return <span className="unknown" title={why}><span aria-hidden="true">—</span><span className="sr-only">{why}</span></span>;
}
