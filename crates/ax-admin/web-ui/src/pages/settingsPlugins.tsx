import { useEffect, useState } from 'react';
import Badge from '../components/Badge';
import ConfirmDialog from '../components/ConfirmDialog';
import { parsePlugins, pluginsSummary, trustAsk, type PluginRow } from '../pluginsModel';
import { useToast } from '../store/hooks';
import { Head, Problem, useAccess, type Ask } from './settingsAccess';

export const PLUGINS_SECTION = 'plugins';

/** The extractor plugins of this project, and whether each may run: `ax_plugins`. */
export function PluginsPanel() {
  const { call, busy, error, environment } = useAccess('ax_plugins');
  const toast = useToast();
  const [rows, setRows] = useState<PluginRow[] | null>(null);
  const [ask, setAsk] = useState<Ask | null>(null);
  useEffect(() => {
    let current = true;
    void call({}).then((answer) => { if (current) setRows(parsePlugins(answer)); });
    return () => { current = false; };
  }, [call]);

  const change = async (row: PluginRow) => {
    const next = parsePlugins(await call({ action: row.trusted ? 'untrust' : 'trust', name: row.name }));
    if (!next) return;
    setRows(next);
    toast('ok', row.trusted ? `${row.name} is no longer trusted on ${environment}.` : `${row.name} is trusted to run on ${environment}. Rebuild the index to use it.`);
  };

  return (
    <section aria-label="Plugins">
      <Head icon="extensions" title="Plugins" about={`Programs that teach Ax to read more file types in ${environment}. A plugin runs on that machine only after it was trusted.`} />
      <Problem message={error} />
      {rows && (
        <>
          <p className="stg-panel-about" data-testid="plugins-summary">{pluginsSummary(rows)}</p>
          {rows.length > 0 && (
            <table className="stg-table" data-testid="plugins">
              <thead><tr><th scope="col">Plugin</th><th scope="col">File types</th><th scope="col">Kind</th><th scope="col">May run</th><th scope="col"><span className="sr-only">Change</span></th></tr></thead>
              <tbody>
                {rows.map((row) => (
                  <tr key={row.name}>
                    <th scope="row"><code>{row.name}</code></th>
                    <td>{row.extensions.length > 0 ? row.extensions.map((ext) => <span key={ext} className="chip mono">{ext}</span>) : <span className="stg-cap-detail">none listed</span>}</td>
                    <td>{row.kind}</td>
                    <td><Badge icon={row.trusted ? 'check' : 'circle-slash'} label={row.trusted ? 'trusted' : 'not trusted'} tone={row.trusted ? 'ok' : 'warn'} /></td>
                    <td>
                      <button type="button" className={`stg-btn${row.trusted ? ' stg-btn--danger' : ''}`} disabled={busy} aria-label={row.trusted ? `Stop trusting ${row.name}` : `Trust ${row.name}`} onClick={() => setAsk({ ...trustAsk(row, environment), run: () => change(row) })}>{row.trusted ? 'Stop trusting' : 'Trust'}</button>
                    </td>
                  </tr>
                ))}
              </tbody>
            </table>
          )}
          <p className="stg-panel-about">Trust holds for the files a plugin has at that moment. A plugin whose files change is not trusted until somebody trusts it again. On the machine itself the same is done with <code>ax plugins trust &lt;name&gt;</code>.</p>
        </>
      )}
      {ask && <ConfirmDialog title={ask.title} message={ask.message} confirmLabel={ask.label} onCancel={() => setAsk(null)} onConfirm={() => { const run = ask.run; setAsk(null); void run(); }} />}
    </section>
  );
}
