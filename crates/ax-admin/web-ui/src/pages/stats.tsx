import { useEffect, useMemo, useState } from 'react';
import { callTool, type Tool } from '../api';
import { useActiveConnection } from '../activeConnection';
import Badge from '../components/Badge';
import { compact } from '../logModel';
import { ago } from '../memoryModel';
import { bytes, cacheStatusFrom, freshness, indexStatsFrom, lastKnownCurrent, outcomeLine, percent, runOutcomeFrom, topRows, type Freshness, type IndexStats, type Row } from '../statsModel';
import { languageSlot } from '../filesModel';
import { useNavigation, useQuery, useToast } from '../store/hooks';
import CountUp from '../ui/CountUp';
import Icon from '../ui/Icon';
import { PageCard, PageEmpty, PageHero, PageShell, Skeleton } from '../ui/Layout';
import '../styles/pages/environment.css';
import { Growing, useGrowing } from '../ui/InfiniteScroll';
import { UI_LOCALE } from '../locale.ts';

const NO_ARGS = {};

/** The current time, moved on every `everyMs` so "3 min ago" stays true. */
export function useNow(everyMs = 30_000): number {
  const [now, setNow] = useState(() => Date.now());
  useEffect(() => {
    const timer = window.setInterval(() => setNow(Date.now()), everyMs);
    return () => window.clearInterval(timer);
  }, [everyMs]);
  return now;
}

const FRESH_LABEL: Readonly<Record<Freshness, string>> = { fresh: 'up to date', recent: 'today', stale: 'stale', unknown: 'never indexed' };

/**
 * A pulsing dot and "checked 3 min ago". Freshness goes by when a sync last
 * confirmed the index, not by the last change: an index of files nobody edited
 * is current, however old its newest write.
 */
export function FreshnessPill({ stats, now }: { stats: Pick<IndexStats, 'lastUpdated' | 'lastChecked'>; now: number }) {
  const at = lastKnownCurrent(stats);
  const state = freshness(at, now);
  const checked = stats.lastChecked !== null && stats.lastChecked > 0 && stats.lastChecked >= (stats.lastUpdated ?? 0);
  const title = [
    stats.lastChecked ? `Last checked against the files: ${new Date(stats.lastChecked).toLocaleString(UI_LOCALE)}` : null,
    stats.lastUpdated ? `Last change in the index: ${new Date(stats.lastUpdated).toLocaleString(UI_LOCALE)}` : null,
  ].filter(Boolean).join('\n');
  return (
    <span className={`env-fresh env-fresh--${state}`} title={title || undefined}>
      <span className="env-fresh-dot" aria-hidden="true" />
      <span>{at ? `${checked ? 'Checked' : 'Updated'} ${ago(at, now)}` : 'Not indexed yet'}</span>
      <span className="env-fresh-state">{FRESH_LABEL[state]}</span>
    </span>
  );
}

/** Colour class for a category: languages keep their own colour, other rows go by position. */
const slotClass = (slot: number) => (slot < 0 ? 'env-c-none' : `env-c${slot % 10}`);

/** A donut of shares, drawn in SVG; each arc grows in. */
export function Donut({ rows, total, label, slotOf }: { rows: readonly Row[]; total: number; label: string; slotOf: (row: Row, index: number) => number }) {
  const r = 52;
  const c = 2 * Math.PI * r;
  let start = 0;
  return (
    <svg className="env-donut" viewBox="0 0 140 140" role="img" aria-label={`${label}: ${rows.map((row) => `${row.label} ${row.value}`).join(', ')}`}>
      <circle className="env-donut-track" cx="70" cy="70" r={r} />
      {rows.map((row, index) => {
        const len = total > 0 ? (row.value / total) * c : 0;
        const gap = rows.length > 1 ? Math.min(2, len / 3) : 0;
        const arc = (
          <circle
            key={row.label}
            className={`env-donut-arc ${slotClass(slotOf(row, index))}`}
            cx="70" cy="70" r={r}
            strokeDasharray={`${Math.max(0, len - gap)} ${c}`}
            strokeDashoffset={-start}
            transform="rotate(-90 70 70)"
            style={{ animationDelay: `${index * 60}ms` }}
          />
        );
        start += len;
        return arc;
      })}
      <text x="70" y="68" textAnchor="middle" className="env-donut-number">{compact(total)}</text>
      <text x="70" y="86" textAnchor="middle" className="env-donut-label">{label}</text>
    </svg>
  );
}

/** Horizontal bars that grow in, one per row. */
export function KindBars({ rows, unit, limit = 12 }: { rows: readonly Row[]; unit: string; limit?: number }) {
  const grow = useGrowing(rows, 'kinds', limit);
  const max = Math.max(1, ...grow.grown.map((row) => row.value));
  const total = rows.reduce((sum, row) => sum + row.value, 0);
  return (
    <>
      <ul className="env-bars">
        {grow.grown.map((row, index) => (
          <li key={row.label} className="env-bar-row" style={{ animationDelay: `${(index % limit) * 35}ms` }}>
            <span className="env-bar-label mono">{row.label}</span>
            <span className="env-bar-track" aria-hidden="true">
              <span className="env-bar-fill" style={{ width: `${Math.max(1.5, (row.value / max) * 100)}%`, animationDelay: `${120 + (index % limit) * 35}ms` }} />
            </span>
            <span className="env-bar-value num" title={`${row.value.toLocaleString(UI_LOCALE)} ${unit}`}>{compact(row.value)}</span>
            <span className="env-bar-share num">{Math.round(percent(row.value, total))}%</span>
          </li>
        ))}
      </ul>
      {grow.end}
    </>
  );
}

/** A ring for one share, 0–100. */
export function Ring({ value, label, tone = 'ok' }: { value: number; label: string; tone?: 'ok' | 'warn' | 'danger' | 'info' }) {
  const r = 30;
  const c = 2 * Math.PI * r;
  const shown = Math.min(100, Math.max(0, value));
  return (
    <svg className={`env-ring env-ring--${tone}`} viewBox="0 0 76 76" role="img" aria-label={`${label}: ${Math.round(value)} percent`}>
      <circle className="env-ring-track" cx="38" cy="38" r={r} />
      <circle className="env-ring-value" cx="38" cy="38" r={r} strokeDasharray={`${(shown / 100) * c} ${c}`} transform="rotate(-90 38 38)" />
      <text x="38" y="43" textAnchor="middle" className="env-ring-number">{Math.round(value)}%</text>
    </svg>
  );
}

function HeroTile({ icon, value, label, hint, tone, index, text }: { icon: string; value: number; label: string; hint?: string | undefined; tone?: 'danger' | 'warn' | undefined; index: number; text?: string | undefined }) {
  return (
    <div className={`env-tile${tone ? ` env-tile--${tone}` : ''}`} style={{ animationDelay: `${index * 70}ms` }}>
      <span className="env-tile-icon" aria-hidden="true"><Icon name={icon} /></span>
      <span className="env-tile-value num">{text ?? <CountUp value={value} />}</span>
      <span className="env-tile-label">{label}</span>
      {hint && <span className="env-tile-hint">{hint}</span>}
    </div>
  );
}

/** Index size, languages, kinds, freshness and caches, refreshed while the page is open. */
export function StatsPage({ tools }: { tools: readonly Tool[] }) {
  const nav = useNavigation();
  const has = (name: string) => tools.some((t) => t.name === name);
  const statusQ = useQuery('ax_status', has('ax_status') ? NO_ARGS : null, { maxAgeMs: 10_000, refreshMs: 30_000 });
  const cacheQ = useQuery('ax_cache_status', has('ax_cache_status') ? NO_ARGS : null, { maxAgeMs: 10_000, refreshMs: 30_000 });
  const now = useNow(15_000);

  const stats = useMemo(() => (statusQ.result ? indexStatsFrom(statusQ.result.structuredContent, statusQ.result.text) : null), [statusQ.result]);
  const cache = useMemo(() => (cacheQ.result ? cacheStatusFrom(cacheQ.result.structuredContent) : null), [cacheQ.result]);
  const languages = useMemo(() => topRows(stats?.languages ?? [], 9), [stats]);
  const languageTotal = languages.reduce((sum, row) => sum + row.value, 0);
  const edgeTotal = (stats?.edgeKinds ?? []).reduce((sum, row) => sum + row.value, 0);
  const connection = useActiveConnection();
  const toast = useToast();
  const canSync = has('ax_sync');
  const [syncing, setSyncing] = useState(false);
  const refreshing = syncing || statusQ.refreshing || cacheQ.refreshing;

  // With `ax_sync` allowed, "Refresh now" first checks the index against the
  // files (a sync only re-reads what changed), then reloads the numbers.
  // Reloading alone showed the same numbers and looked like it did nothing.
  const refresh = async () => {
    if (syncing) return;
    if (canSync) {
      setSyncing(true);
      try {
        const result = await callTool(connection.id, 'ax_sync', {});
        const outcome = runOutcomeFrom(result.structuredContent, result.text);
        if (result.isError) toast('err', `Sync failed: ${result.text.slice(0, 200)}`);
        else toast('ok', outcome.filesIndexed === 0 ? 'Index checked: no files changed.' : `Index synced: ${outcomeLine(outcome)}.`);
      } catch (e) {
        toast('err', e instanceof Error ? `Sync failed: ${e.message}` : 'Sync failed');
      } finally {
        setSyncing(false);
      }
    }
    void statusQ.refetch();
    void cacheQ.refetch();
  };

  return (
    <PageShell className="page--wide page--fill env-page env-stats">
      <PageHero
        eyebrow="Activity"
        title="Index stats"
        subtitle="Files, symbols and links in the index, their languages, freshness and caches. Refreshes every 30 seconds."
        actions={
          <>
            {stats && <FreshnessPill stats={stats} now={now} />}
            <button type="button" className="btn btn-secondary btn-sm" onClick={() => void refresh()} aria-busy={refreshing}
              title={canSync ? 'Sync the files that changed, then reload these numbers' : 'Reload these numbers'}>
              <Icon name="refresh" className={refreshing ? 'env-spin' : ''} /> {syncing ? 'Syncing…' : 'Refresh now'}
            </button>
          </>
        }
      />

      {statusQ.loading ? (
        <div className="env-hero" aria-hidden="true">{Array.from({ length: 5 }, (_, i) => <div key={i} className="env-tile env-tile--ghost"><span className="skeleton" style={{ height: 28, width: '60%' }} /><span className="skeleton" style={{ height: 10, width: '40%' }} /></div>)}</div>
      ) : !has('ax_status') ? (
        <PageCard><PageEmpty title="This connection cannot read the index status" /></PageCard>
      ) : !stats ? (
        <PageCard title="Index status">
          <PageEmpty title="The index status could not be read"><span className="hint">{statusQ.result?.text || statusQ.error}</span></PageEmpty>
        </PageCard>
      ) : (
        <>
          <div className="env-hero" aria-label="The index in numbers" role="group">
            <HeroTile index={0} icon="files" value={stats.files} label="files" hint={stats.source ? `${stats.source.stored.toLocaleString(UI_LOCALE)} with stored source` : undefined} />
            <HeroTile index={1} icon="symbol-class" value={stats.nodes} label="symbols" hint={`${stats.nodeKinds.length} kinds`} />
            <HeroTile index={2} icon="git-merge" value={stats.edges} label="links" hint={`${stats.edgeKinds.length} kinds`} />
            <HeroTile index={3} icon="database" value={stats.dbSizeBytes ?? 0} text={bytes(stats.dbSizeBytes)} label="database" hint={stats.policy ? `${stats.policy.rules} rules · ${stats.policy.skills} skills` : undefined} />
            <HeroTile index={4} icon="question" value={stats.unresolved ?? 0} text={stats.unresolved === null ? '–' : undefined} label="unresolved references" hint="calls the graph could not tie to a symbol" />
          </div>

          {(stats.integrity?.ok === false || stats.pending.length > 0 || stats.version) && (
            <div className="env-notes">
              {stats.integrity?.ok === false && (
                <span className="env-note env-note--danger"><Icon name="error" /> A database incident is recorded{stats.integrity.message ? `: ${stats.integrity.message}` : ''}. Writes are blocked until it is repaired.</span>
              )}
              {stats.pending.length > 0 && (
                <span className="env-note"><Icon name="sync" /> {stats.pending.length} {stats.pending.length === 1 ? 'file waits' : 'files wait'} to be indexed{stats.pending.some((p) => p.indexing) ? ', indexing now' : ''}.</span>
              )}
              {stats.version && <span className="env-note"><Icon name="versions" /> ax {stats.version}</span>}
            </div>
          )}

          <div className="env-grid">
            <PageCard
              className="env-span-2 env-a-lang"
              title="Languages"
              description="Indexed files per language."
              actions={<button type="button" className="btn btn-subtle btn-sm" onClick={() => nav.go('code-files')}>Browse files <Icon name="arrow-right" /></button>}
            >
              {languages.length === 0 ? <PageEmpty title="No languages indexed yet" /> : (
                <div className="card-body env-donut-body">
                  <Donut rows={languages} total={languageTotal} label="files" slotOf={(row) => (row.label === 'other' ? -1 : languageSlot(row.label))} />
                  <ul className="env-legend">
                    {/* fixed-list: the legend of the chart beside it */}
                    {languages.map((row, index) => (
                      <li key={row.label} style={{ animationDelay: `${index * 40}ms` }}>
                        <span className={`env-swatch ${slotClass(row.label === 'other' ? -1 : languageSlot(row.label))}`} aria-hidden="true" />
                        <span className="env-legend-name">{row.label}</span>
                        <span className="env-legend-value num">{row.value.toLocaleString(UI_LOCALE)}</span>
                        <span className="env-legend-share num">{percent(row.value, languageTotal).toFixed(1)}%</span>
                      </li>
                    ))}
                  </ul>
                </div>
              )}
            </PageCard>

            <PageCard className="env-a-cover" title="Coverage" description="How much of the index is complete.">
              <div className="card-body env-rings">
                {stats.resolution ? (
                  <div className="env-ring-item">
                    <Ring value={percent(stats.resolution.resolved, stats.resolution.total)} label="References resolved" tone={percent(stats.resolution.resolved, stats.resolution.total) >= 80 ? 'ok' : 'warn'} />
                    <span className="env-ring-text"><strong>References resolved</strong><span className="hint">{stats.resolution.resolved.toLocaleString(UI_LOCALE)} of {stats.resolution.total.toLocaleString(UI_LOCALE)}</span></span>
                  </div>
                ) : null}
                {stats.source ? (
                  <div className="env-ring-item">
                    <Ring value={percent(stats.source.stored, stats.source.expected)} label="Source stored" tone={stats.source.stored >= stats.source.expected ? 'ok' : 'info'} />
                    <span className="env-ring-text"><strong>Source stored</strong><span className="hint">{stats.source.stored.toLocaleString(UI_LOCALE)} of {stats.source.expected.toLocaleString(UI_LOCALE)} files; snippets need it</span></span>
                  </div>
                ) : null}
                {!stats.resolution && !stats.source && <PageEmpty title="No coverage figures from this server" />}
                {stats.docs.length > 0 && (
                  <div className="env-docs">
                    <span className="env-subtitle">Documents by type</span>
                    <Growing items={stats.docs} what="types" step={12}>{(grown) => (<ul className="chip-list">
                      {grown.map((row) => <li key={row.label}><span className="chip mono">.{row.label} <span className="num env-chip-count">{row.value}</span></span></li>)}
                    </ul>)}</Growing>
                  </div>
                )}
              </div>
            </PageCard>

            <PageCard className="env-a-kinds" title="Symbols by kind" description={`${stats.nodes.toLocaleString(UI_LOCALE)} symbols in ${stats.nodeKinds.length} kinds.`}>
              {stats.nodeKinds.length === 0 ? <PageEmpty title="No symbols yet" /> : <div className="card-body"><KindBars rows={stats.nodeKinds} unit="symbols" /></div>}
            </PageCard>

            <PageCard className="env-a-links" title="Links by kind" description={`${stats.edges.toLocaleString(UI_LOCALE)} links between symbols, files and documents.`}>
              {stats.edgeKinds.length === 0 ? <PageEmpty title="No links yet" /> : (
                <div className="card-body">
                  <div className="env-stack" aria-hidden="true">
                    {stats.edgeKinds.map((row, index) => (
                      <span key={row.label} className={`env-stack-seg ${slotClass(index)}`} style={{ flexGrow: row.value, animationDelay: `${index * 60}ms` }} title={`${row.label}: ${row.value.toLocaleString(UI_LOCALE)}`} />
                    ))}
                  </div>
                  <ul className="env-legend env-legend--compact">
                    {/* fixed-list: the legend of the chart beside it */}
                    {stats.edgeKinds.map((row, index) => (
                      <li key={row.label}>
                        <span className={`env-swatch ${slotClass(index)}`} aria-hidden="true" />
                        <span className="env-legend-name mono">{row.label}</span>
                        <span className="env-legend-value num">{row.value.toLocaleString(UI_LOCALE)}</span>
                        <span className="env-legend-share num">{percent(row.value, edgeTotal).toFixed(1)}%</span>
                      </li>
                    ))}
                  </ul>
                </div>
              )}
            </PageCard>

            {has('ax_cache_status') && (
              <PageCard className="env-span-2 env-a-cache" title="Caches" description={cache?.group ? `Context cache and token cache, group ${cache.group}.` : 'Context cache and token cache.'}>
                {cacheQ.loading ? <Skeleton lines={4} /> : !cache ? (
                  <PageEmpty title="The cache counts could not be read"><span className="hint">{cacheQ.result?.text || cacheQ.error}</span></PageEmpty>
                ) : (
                  <div className="card-body env-cache">
                    <div className="env-cache-block">
                      <div className="env-cache-head">
                        <span className="env-subtitle">Context cache</span>
                        {cache.context.enabled === null ? null : <Badge icon={cache.context.enabled ? 'pass' : 'circle-slash'} label={cache.context.enabled ? 'on' : 'off'} tone={cache.context.enabled ? 'ok' : undefined} />}
                      </div>
                      <div className="figures">
                        <span className="figure"><span className="figure-value num"><CountUp value={cache.context.rows} /></span><span className="figure-label">entries</span></span>
                        <span className="figure"><span className="figure-value num">{compact(cache.context.storedTokens)}</span><span className="figure-label">tokens stored</span></span>
                        <span className="figure"><span className="figure-value num">{cache.context.expired}</span><span className="figure-label">expired</span></span>
                        <span className="figure"><span className="figure-value num">{cache.context.sessionRows}</span><span className="figure-label">this session</span></span>
                      </div>
                      <p className="hint">
                        {cache.context.threshold !== null ? `Answers over ${compact(cache.context.threshold)} tokens are kept aside. ` : ''}
                        This session keeps {compact(cache.context.sessionStoredTokens)} tokens aside and sent {compact(cache.context.sessionInlineTokens)} inline.
                      </p>
                      {cache.context.error && <p className="danger-text">{cache.context.error}</p>}
                    </div>
                    <div className="env-cache-block">
                      <div className="env-cache-head">
                        <span className="env-subtitle">Token cache</span>
                        {cache.tokens.tokenizer && <Badge icon="symbol-number" label={cache.tokens.tokenizer} />}
                        {cache.tokens.lockOk === false && <Badge icon="warning" label="lock busy" tone="warn" />}
                      </div>
                      <div className="env-cache-ring">
                        <Ring value={cache.tokens.hitRate ?? 0} label="Token cache hit rate" tone={(cache.tokens.hitRate ?? 0) >= 50 ? 'ok' : 'info'} />
                        <div className="figures">
                          <span className="figure"><span className="figure-value num"><CountUp value={cache.tokens.entries} /></span><span className="figure-label">{cache.tokens.capacity ? `of ${compact(cache.tokens.capacity)} entries` : 'entries'}</span></span>
                          <span className="figure"><span className="figure-value num">{compact(cache.tokens.hits)}</span><span className="figure-label">hits</span></span>
                          <span className="figure"><span className="figure-value num">{compact(cache.tokens.misses)}</span><span className="figure-label">misses</span></span>
                          <span className="figure"><span className="figure-value num">{compact(cache.tokens.evictions)}</span><span className="figure-label">evicted</span></span>
                        </div>
                      </div>
                      {cache.tokens.capacity ? (
                        <span className="env-meter" aria-label={`${Math.round(percent(cache.tokens.entries, cache.tokens.capacity))} percent full`} role="img">
                          <span style={{ width: `${Math.min(100, percent(cache.tokens.entries, cache.tokens.capacity))}%` }} />
                        </span>
                      ) : null}
                    </div>
                  </div>
                )}
              </PageCard>
            )}

            {stats.pending.length > 0 && (
              <PageCard className="env-span-2" title="Waiting to be indexed" description="Files the watcher saw change and has not indexed yet.">
                <Growing items={stats.pending} what="files">{(grown) => (<ul className="env-pending">
                  {grown.map((p) => (
                    <li key={p.path}>
                      <span className={`env-pending-dot${p.indexing ? ' env-pending-dot--on' : ''}`} aria-hidden="true" />
                      <span className="mono env-pending-path">{p.path}</span>
                      <span className="hint">{p.indexing ? 'indexing' : p.lastSeenMs ? `changed ${ago(p.lastSeenMs, now)}` : 'waiting'}</span>
                    </li>
                  ))}
                </ul>)}</Growing>
              </PageCard>
            )}
          </div>
        </>
      )}
    </PageShell>
  );
}
