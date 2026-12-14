import { useCallback, useEffect, useState } from 'react';
import Badge from '../components/Badge';
import ConfirmDialog from '../components/ConfirmDialog';
import { parsePlugins, pluginsSummary, trustAsk, untrustAsk, type PluginRow } from '../pluginsModel';
import { useToast } from '../store/hooks';
import Icon from '../ui/Icon';
import { Head, Problem, useAccess, type Ask } from './settingsAccess';
import { VirtualItems } from '../ui/VirtualList';

export const PLUGINS_SECTION = 'plugins';

/** The extractor plugins of this project, and whether each may run: `ax_plugins`. */
export function PluginsPanel() {
  const { call, busy, error, environment } = useAccess('ax_plugins');
  const toast = useToast();
  const [rows, setRows] = useState<PluginRow[] | null>(null);
  const [ask, setAsk] = useState<Ask | null>(null);

  const apply = useCallback(async (args: Record<string, unknown>, done?: string) => {
    const answer = await call(args);
    if (answer === null) return;
    const parsed = parsePlugins(answer);
    if (parsed) setRows(parsed);
    if (done) toast('ok', done);
  }, [call, toast]);
  useEffect(() => { void apply({}); }, [apply]);

  const change = (row: PluginRow) => {
    const question = row.trusted ? untrustAsk(environment, row) : trustAsk(environment, row);
    setAsk({
      title: question.title,
      message: question.message,
      label: question.confirm,
      run: () => apply({ action: row.trusted ? 'untrust' : 'trust', name: row.name }, row.trusted ? `${row.name} is no longer trusted on ${environment}.` : `${row.name} may run on ${environment}.`),
    });
  };

  return (
    <section aria-label="Plugins">
      <Head icon="extensions" title="Plugins" about={`Programs that teach Ax to read more file types in ${environment}. A plugin runs on the server machine, and only after it was trusted.`} />
      <Problem message={error} />
      {rows && (
        <>
          <p className="stg-panel-about" data-testid="plugins-summary">{pluginsSummary(rows)}</p>
          {rows.length > 0 && (
            <VirtualItems items={rows} what="plugins">{(shown) => (<table className="stg-table" data-testid="plugins">
              <thead><tr><th scope="col">Plugin</th><th scope="col">File types</th><th scope="col">Runs</th><th scope="col">May run</th><th scope="col"><span className="sr-only">Actions</span></th></tr></thead>
              <tbody>
                {shown.map((row) => (
                  <tr key={row.name}>
                    <th scope="row"><code>{row.name}</code></th>
                    <td>{row.extensions.length > 0 ? row.extensions.map((ext) => <span key={ext} className="chip mono">{ext}</span>) : <span className="stg-cap-detail">none listed</span>}</td>
                    <td><span className="stg-cap-detail">{row.kind}</span><br /><code className="stg-path">{row.runs || 'nothing named'}</code></td>
                    <td><Badge icon={row.trusted ? 'check' : 'circle-slash'} label={row.trusted ? 'trusted' : 'not trusted'} tone={row.trusted ? 'ok' : 'warn'} /></td>
                    <td className="stg-row-actions">
                      <button type="button" className="stg-btn" disabled={busy} onClick={() => change(row)} aria-label={row.trusted ? `Stop trusting ${row.name}` : `Trust ${row.name}`}>
                        <Icon name={row.trusted ? 'circle-slash' : 'verified'} /> {row.trusted ? 'Stop trusting' : 'Trust'}
                      </button>
                    </td>
                  </tr>
                ))}
              </tbody>
            </table>)}</VirtualItems>
          )}
          <p className="stg-panel-about">Trust is bound to the plugin's files: when one of them changes, the plugin stops running until it is trusted again.</p>
        </>
      )}
      {ask && <ConfirmDialog title={ask.title} message={ask.message} confirmLabel={ask.label} onCancel={() => setAsk(null)} onConfirm={() => { const run = ask.run; setAsk(null); void run(); }} />}
    </section>
  );
}
