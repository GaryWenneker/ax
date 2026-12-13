import { StrictMode } from 'react';
import { createRoot } from 'react-dom/client';
import '@vscode/codicons/dist/codicon.css';
import './styles/design.css';
import './admin.css';
import './styles/data.css';
import './styles/shell.css';
import './styles/forms.css';
import './theme';
import './accent';
import App from './App';
import { installFocusKeeper } from './ui/focusKeeper';
import { installLiveChanges } from './ui/liveChanges';
import { paddingViolations } from './paddingGuard';

installFocusKeeper();
installLiveChanges();
// The padding guard of e2e/padding.spec.ts, for the browser console of a dev build.
if (import.meta.env.DEV) (window as unknown as { __axPaddingViolations: typeof paddingViolations }).__axPaddingViolations = paddingViolations;

const root = document.getElementById('root');
if (root) {
  createRoot(root).render(
    <StrictMode>
      <App />
    </StrictMode>,
  );
}
