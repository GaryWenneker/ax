import { useEffect, useState } from 'react';
import Badge from '../components/Badge';
import { parsePlugins, pluginsSummary, type PluginRow } from '../pluginsModel';
import { Head, Problem, useAccess } from './settingsAccess';

export const PLUGINS_SECTION = 'plugins';

/** The extractor plugins of this project, read-only: `ax_plugins`. */
export function PluginsPanel() {
  const { call, error, environment } = useAccess('ax_plugins');
  const [rows, setRows] = useState<PluginRow[] | null>(null);
  useEffect(() => {
    let current = true;
    void call({}).then((answer) => { if (current) setRows(parsePlugins(answer)); });
    return () => { current = false; };
  }, [call]);

  return (
    <section aria-label="Plugins">
      <Head icon="extensions" title="Plugins" about={`Programs that teach Ax to read more file types in ${environment}. A plugin runs only after it was trusted on the machine itself.`} />
      <Problem message={error} />
      {rows && (
        <>
          <p className="stg-panel-about" data-testid="plugins-summary">{pluginsSummary(rows)}</p>
          {rows.length > 0 && (
            <table className="stg-table" data-testid="plugins">
              <thead><tr><th scope="col">Plugin</th><th scope="col">File types</th><th scope="col">Kind</th><th scope="col">May run</th></tr></thead>
              <tbody>
                {rows.map((row) => (
                  <tr key={row.name}>
                    <th scope="row"><code>{row.name}</code></th>
                    <td>{row.extensions.length > 0 ? row.extensions.map((ext) => <span key={ext} className="chip mono">{ext}</span>) : <span className="stg-cap-detail">none listed</span>}</td>
                    <td>{row.kind}</td>
                    <td><Badge icon={row.trusted ? 'check' : 'circle-slash'} label={row.trusted ? 'trusted' : 'not trusted'} tone={row.trusted ? 'ok' : 'warn'} /></td>
                  </tr>
                ))}
              </tbody>
            </table>
          )}
          <p className="stg-panel-about">This list cannot be changed here. To let a plugin run, trust it on the machine that runs Ax: <code>ax plugins trust &lt;name&gt;</code>.</p>
        </>
      )}
    </section>
  );
}
