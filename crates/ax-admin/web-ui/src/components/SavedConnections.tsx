import { useEffect, useRef, useState } from 'react';
import Codicon from '../ui/Icon';
import { activateConnection, type Connection } from '../api';
import Badge from './Badge';
import OptionList from './OptionList';

interface Props {
  connections: Connection[];
  /** Called after connecting, so the application loads the environment. */
  onChanged: () => Promise<void>;
  /** The connection chosen in the list, as it changes (the first one at the start). */
  onSelected?: (connection: Connection | null) => void;
}

/**
 * The saved connections on the connect screen: choose one and connect.
 * Testing, editing and removing are in the Connections panel (top right).
 */
export default function SavedConnections({ connections, onChanged, onSelected }: Props) {
  const [selected, setSelected] = useState<string | null>(connections.find((c) => c.active)?.id ?? connections[0]?.id ?? null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const current = connections.find((c) => c.id === selected) ?? connections[0] ?? null;
  const told = useRef(onSelected);
  useEffect(() => { told.current = onSelected; }, [onSelected]);
  useEffect(() => { told.current?.(current); }, [current]);

  // The application leaves the connect screen once the connection is active.
  const connect = async (connection: Connection) => {
    if (busy) return;
    setBusy(true);
    setError(null);
    try {
      await activateConnection(connection.id);
      await onChanged();
    } catch (e) {
      setError(e instanceof Error ? e.message : 'Something went wrong');
    } finally {
      setBusy(false);
    }
  };

  return (
    <div className="admin-saved">
      {error && <div className="settings-toast settings-toast--err" role="alert">{error}</div>}
      <OptionList
        label="Saved connections"
        focusOnMount
        items={connections}
        keyOf={(connection) => connection.id}
        selected={current?.id ?? null}
        onSelect={(id) => { setSelected(id); setError(null); }}
        onActivate={(id) => {
          const connection = connections.find((c) => c.id === id);
          if (connection) void connect(connection);
        }}
      >
        {(connection) => (
          <>
            <Codicon name="server-environment" />
            <span className="admin-row-main">
              <span className="admin-row-title">{connection.name}</span>
              <span className="admin-row-sub">{connection.url}</span>
            </span>
            <span className="admin-row-badges">
              <Badge icon={connection.auth === 'oauth' ? 'person' : 'key'} label={connection.auth === 'oauth' ? 'sign-in' : 'API key'} />
            </span>
          </>
        )}
      </OptionList>
      {current && (
        <div className="admin-actions admin-saved-actions">
          <button type="button" className="btn" disabled={busy} onClick={() => void connect(current)}>
            {busy ? 'Connecting…' : `Connect to ${current.name}`}
          </button>
        </div>
      )}
    </div>
  );
}
