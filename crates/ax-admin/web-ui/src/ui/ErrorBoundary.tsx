import { Component, type ErrorInfo, type ReactNode } from 'react';

interface Props {
  fallbackTitle: string;
  children: ReactNode;
}

/** Keeps one broken view from taking the whole application down. */
export class ErrorBoundary extends Component<Props, { error: Error | null }> {
  override state: { error: Error | null } = { error: null };

  static getDerivedStateFromError(error: Error) {
    return { error };
  }

  override componentDidCatch(error: Error, info: ErrorInfo) {
    console.error(this.props.fallbackTitle, error, info.componentStack);
  }

  override render() {
    if (!this.state.error) return this.props.children;
    return (
      <div className="settings-toast settings-toast--err" role="alert" style={{ flexDirection: 'column', margin: 16 }}>
        <strong>{this.props.fallbackTitle}</strong>
        <span>{this.state.error.message}</span>
        <button type="button" className="btn btn-secondary btn-sm" onClick={() => this.setState({ error: null })}>Try again</button>
      </div>
    );
  }
}
