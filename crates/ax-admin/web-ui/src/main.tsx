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

installFocusKeeper();
installLiveChanges();

const root = document.getElementById('root');
if (root) {
  createRoot(root).render(
    <StrictMode>
      <App />
    </StrictMode>,
  );
}
