import type { ReactNode } from 'react';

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

export function PageCard({ title, description, actions, children, footer, className }: {
  title?: string;
  description?: string;
  actions?: ReactNode;
  children?: ReactNode;
  footer?: ReactNode;
  className?: string;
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
      {children}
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
