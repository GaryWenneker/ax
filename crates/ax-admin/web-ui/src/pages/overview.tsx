import { useMemo, useState, type FormEvent, type ReactNode } from 'react';
import type { Tool } from '../api';
import { lastSeen, memoryPageFrom, sessionListFrom } from '../memoryModel';
import { countItems, rulesFrom, skillsFrom } from '../policyModel';
import { specState, specsFrom } from '../specModel';
import { SECTIONS, type PageId, type SectionId } from '../pages';
import { DAY_MS, linePath, pct, qualityTrendFrom, tone } from '../preflightQualityModel';
import '../styles/pages/preflightQuality.css';
import { useNavigation, useQuery } from '../store/hooks';
import CountUp from '../ui/CountUp';
import { UI_LOCALE } from '../locale';
import Icon from '../ui/Icon';
import { PageHero, PageShell } from '../ui/Layout';

type Fields = Record<string, unknown>;
const fields = (v: unknown): Fields => (v && typeof v === 'object' && !Array.isArray(v) ? (v as Fields) : {});
const num = (v: unknown): number | null => (typeof v === 'number' && Number.isFinite(v) ? v : null);

/** "3 minutes ago" for a time in ms; empty for none. */
export function ago(ms: number | null, now = Date.now()): string {
  if (!ms) return '';
  const s = Math.max(0, Math.round((now - ms) / 1000));
  if (s < 45) return 'just now';
  const m = Math.round(s / 60);
  if (m < 60) return `${m} minute${m === 1 ? '' : 's'} ago`;
  const h = Math.round(m / 60);
  if (h < 36) return `${h} hour${h === 1 ? '' : 's'} ago`;
  const d = Math.round(h / 24);
  return `${d} day${d === 1 ? '' : 's'} ago`;
}

const SPEC_LIST = { action: 'list' };
const EMPTY = {};
const LEARNED_STATUS = { action: 'status' };

/** What the Learned memory tile shows, from `ax_learned_memory` `status` (counts only). */
interface LearnedTile {
  enabled: boolean;
  records: number | null;
  eligible: number | null;
  conflicts: number | null;
  /** Why there is no store, when there is none. */
  note: string | null;
}

/** The tile of a `status` answer, or null when it is not one. Every state comes from the server. */
function learnedTileFrom(raw: unknown): LearnedTile | null {
  const report = fields(raw);
  const enabled = report.enabled;
  if (typeof enabled !== 'boolean') return null;
  const summary = report.summary === null || report.summary === undefined ? null : fields(report.summary);
  const byStatus = summary ? Object.values(fields(summary.records_by_status ?? summary.recordsByStatus)) : [];
  return {
    enabled,
    records: summary ? byStatus.reduce<number>((sum, n) => sum + (num(n) ?? 0), 0) : null,
    eligible: summary ? num(summary.training_eligible ?? summary.trainingEligible) : null,
    conflicts: summary ? num(summary.open_conflicts ?? summary.openConflicts) : null,
    note: typeof report.note === 'string' && report.note.trim() ? report.note : null,
  };
}

function PillarCard({ section, children, action, onAction, dim, index }: {
  section: SectionId;
  children: ReactNode;
  action?: string | undefined;
  onAction?: () => void;
  dim?: string;
  index: number;
}) {
  const def = SECTIONS.find((s) => s.id === section);
  if (!def) return null;
  return (
    <article className={`pillar${dim ? ' pillar--dim' : ''}`} style={{ animationDelay: `${index * 70}ms` }}>
      <h2 className="pillar-title"><Icon name={def.icon} /> {def.label}</h2>
      <p className="pillar-promise">{def.promise}</p>
      <div className="pillar-body">{children}</div>
      {dim ? <span className="pillar-soon mono">→ {dim}</span> : action && onAction && (
        <button type="button" className="pillar-action mono" onClick={onAction}>→ {action}</button>
      )}
    </article>
  );
}

function Figure({ value, label, tone }: { value: number | null; label: string; tone?: 'danger' | 'dim' }) {
  return (
    <span className={`figure${tone ? ` figure--${tone}` : ''}`}>
      <span className="figure-value num">{value === null ? '–' : <CountUp value={value} />}</span>
      <span className="figure-label">{label}</span>
    </span>
  );
}

export function OverviewPage({ tools, pages }: { tools: readonly Tool[]; pages: readonly PageId[] }) {
  const nav = useNavigation();
  const has = (name: string) => tools.some((t) => t.name === name);
  const shows = (page: PageId) => pages.includes(page);

  const status = useQuery('ax_status', EMPTY, { refreshMs: 30_000 });
  const rules = useQuery('ax_rules', has('ax_rules') ? EMPTY : null);
  const skills = useQuery('ax_skill', has('ax_skill') ? EMPTY : null);
  const logs = useQuery('ax_logs', has('ax_logs') ? { limit: 100 } : null, { refreshMs: 30_000 });
  const memories = useQuery('ax_memory_manage', has('ax_memory_manage') ? { action: 'list', limit: 3, offset: 0 } : null, { refreshMs: 60_000 });
  // Same arguments as the Specs page, so both share one cached answer.
  const specList = useQuery('ax_specs', has('ax_specs') ? SPEC_LIST : null, { refreshMs: 60_000 });
  const specs = useMemo(() => specsFrom(specList.result?.structuredContent) ?? null, [specList.result]);
  // The Learned memory tile (P13): `status` answers while learned memory is off too.
  const learned = useQuery('ax_learned_memory', has('ax_learned_memory') ? LEARNED_STATUS : null, { refreshMs: 60_000 });
  const learnedTile = useMemo(() => (learned.result && !learned.result.isError ? learnedTileFrom(learned.result.structuredContent) : null), [learned.result]);
  const sessions = useQuery('ax_sessions', has('ax_sessions') ? { action: 'list', limit: 50, offset: 0 } : null, { refreshMs: 60_000 });
  const memoryPage = useMemo(() => memoryPageFrom(memories.result?.structuredContent), [memories.result]);
  const sessionList = useMemo(() => sessionListFrom(sessions.result?.structuredContent), [sessions.result]);
  const activeToday = sessionList.activeToday ?? sessionList.sessions.filter((s) => (lastSeen(s) ?? 0) > Date.now() - 86_400_000).length;

  const stats = fields(fields(status.result?.structuredContent).stats);
  const policy = fields(fields(status.result?.structuredContent).policy);
  const lastIndexed = num(fields(status.result?.structuredContent).lastIndexedAt);
  const pending = fields(status.result?.structuredContent).pendingFiles;
  const ruleCounts = useMemo(() => countItems(rulesFrom(rules.result?.structuredContent)), [rules.result]);
  const skillItems = useMemo(() => skillsFrom(skills.result?.structuredContent), [skills.result]);
  const skillCount = skillItems.length > 0 ? skillItems.length : num(policy.skills);
  const calls = Array.isArray(fields(logs.result?.structuredContent).entries) ? (fields(logs.result?.structuredContent).entries as unknown[]) : [];
  const failed = calls.filter((c) => fields(c).ok === false).length;

  // Preflight quality: the last 14 days, one point per day, as a small trend tile.
  const qualitySince = Math.floor(Date.now() / DAY_MS) * DAY_MS - 13 * DAY_MS;
  const quality = useQuery('ax_logs', has('ax_logs') && shows('activity-preflight') ? { quality: { since: qualitySince, trend: 'day', byAgent: false } } : null, { refreshMs: 120_000 });
  const qualityTrend = useMemo(() => qualityTrendFrom(quality.result?.structuredContent), [quality.result]);

  const [question, setQuestion] = useState('');
  const ask = (event: FormEvent) => {
    event.preventDefault();
    if (!question.trim()) return;
    try {
      window.sessionStorage.setItem('ax-admin:recall-query', question.trim());
    } catch {
      // The vault opens without the question then.
    }
    nav.go('memory-vault');
  };

  let index = 0;
  return (
    <PageShell className="page--wide">
      <PageHero
        eyebrow="The context layer for AI agents"
        title="Between the agent, the codebase and the organisation."
        subtitle={`Everything this environment gives every agent, in every session.${lastIndexed ? ` Index updated ${ago(lastIndexed)}.` : ''}`}
      />
      <div className="pillars">
        <PillarCard section="memory" index={index++} action={shows('memory-vault') ? 'Open the vault' : undefined} onAction={() => nav.go('memory-vault')}>
          {(memories.result || sessions.result) && (
            <div className="figures">
              {memories.result && <Figure value={memoryPage.total} label="memories" />}
              {sessions.result && <Figure value={activeToday} label="sessions today" />}
            </div>
          )}
          {memoryPage.memories.length > 0 && (
            <ul className="pillar-recent">
              {/* fixed-list: the latest few memories; the Memory page lists them all */}
              {memoryPage.memories.map((m) => (
                <li key={m.id}><button type="button" onClick={() => nav.go('memory-vault', m.id)}>{m.title}</button></li>
              ))}
            </ul>
          )}
          <form className="pillar-ask" onSubmit={ask}>
            <Icon name="search" />
            <input value={question} onChange={(e) => setQuestion(e.target.value)} placeholder="What did we decide about…" aria-label="Ask the memory" />
          </form>
        </PillarCard>

        <PillarCard section="code" index={index++} action={shows('code-search') ? 'Search the code' : undefined} onAction={() => nav.go('code-search')}>
          <div className="figures">
            <Figure value={num(stats.nodeCount)} label="symbols" />
            <Figure value={num(stats.fileCount)} label="files" />
            <Figure value={num(stats.edgeCount)} label="relations" />
          </div>
          {Array.isArray(pending) && pending.length > 0 && <p className="pillar-note">{pending.length} files waiting to be indexed</p>}
        </PillarCard>

        <PillarCard section="specs" index={index++} action={shows('policy-specs') ? 'Review specs and plans' : undefined} onAction={() => nav.go('policy-specs')} {...(has('ax_specs') ? {} : { dim: 'specs need an admin key on an Ax with ax_specs' })}>
          {specs ? (
            <>
              <div className="figures">
                <Figure value={specs.length} label="specs" />
                <Figure value={specs.filter((s) => specState(s) === 'approved').length} label="approved" />
                <Figure value={specs.reduce((n, s) => n + s.plans.length, 0)} label="plans" />
              </div>
              {specs.some((s) => specState(s) === 'changed') && <p className="pillar-note">{specs.filter((s) => specState(s) === 'changed').length} waiting for approval</p>}
            </>
          ) : (
            <p className="pillar-note">Agreements and their history, connected to the code that implements them.</p>
          )}
        </PillarCard>

        <PillarCard section="shared" index={index++} action={shows('shared-rules') ? 'Manage rules and skills' : undefined} onAction={() => nav.go('shared-rules')}>
          <div className="figures">
            <Figure value={rules.result ? ruleCounts.enabled : num(policy.rules)} label="rules on" />
            <Figure value={rules.result ? ruleCounts.critical : null} label="critical" tone="danger" />
            <Figure value={skillCount} label="skills" />
          </div>
          {rules.result && ruleCounts.disabled > 0 && <p className="pillar-note">{ruleCounts.disabled} rules switched off</p>}
        </PillarCard>

        <PillarCard section="independence" index={index++} dim="connect any agent and export your knowledge in a later phase">
          <div className="figures">
            <Figure value={tools.length} label="tools offered" />
            {has('ax_logs') && <Figure value={calls.length} label="recent calls" />}
            {has('ax_logs') && failed > 0 && <Figure value={failed} label="failed" tone="danger" />}
          </div>
        </PillarCard>

        {has('ax_learned_memory') && (
          <article className={`pillar${learnedTile?.enabled ? '' : ' pillar--dim'}`} style={{ animationDelay: `${index++ * 70}ms` }} aria-label="Learned memory">
            <h2 className="pillar-title"><Icon name="mortar-board" /> Learned memory</h2>
            <p className="pillar-promise">Knowledge derived from your memories, advisory only, with its lineage.</p>
            <div className="pillar-body">
              {learnedTile === null ? (
                <p className="pillar-note">{learned.result?.isError || learned.error ? 'The state of learned memory could not be read.' : 'Reading the state of learned memory…'}</p>
              ) : (
                <>
                  <p className="pillar-note" role="status">{learnedTile.enabled ? 'On for this project.' : 'Off for this project.'}</p>
                  {learnedTile.records !== null ? (
                    <div className="figures">
                      <Figure value={learnedTile.records} label="derived records" />
                      <Figure value={learnedTile.eligible} label="training-eligible" />
                      <Figure value={learnedTile.conflicts} label="open conflicts" {...(learnedTile.conflicts ? { tone: 'danger' as const } : {})} />
                    </div>
                  ) : learnedTile.note && <p className="pillar-note">{learnedTile.note}</p>}
                </>
              )}
            </div>
            {shows('learned-overview') && (
              <button type="button" className="pillar-action mono" onClick={() => nav.go('learned-overview')}>→ Open learned memory</button>
            )}
          </article>
        )}

        {qualityTrend && qualityTrend.overall.calls > 0 && (
          <PillarCard section="environment" index={index++} action="Preflight quality" onAction={() => nav.go('activity-preflight')}>
            <QualityTile trend={qualityTrend} />
          </PillarCard>
        )}
      </div>
    </PageShell>
  );
}

/** Average relevance, noise and missing of the last 14 days, with relevance per day as a sparkline. */
function QualityTile({ trend }: { trend: NonNullable<ReturnType<typeof qualityTrendFrom>> }) {
  const points = trend.trend.map((b) => b.relevance);
  const W = 200;
  const H = 36;
  const step = W / Math.max(1, points.length - 1);
  const path = linePath(points, (i) => (points.length === 1 ? W / 2 : i * step), (v) => H - 2 - v * (H - 4));
  const o = trend.overall;
  return (
    <div className="pq-tile" data-testid="overview-preflight-quality">
      <div className="figures">
        <span className={`figure${tone('relevance', o.relevance) === 'danger' ? ' figure--danger' : ''}`}><span className="figure-value num">{pct(o.relevance)}</span><span className="figure-label">relevance</span></span>
        <span className="figure"><span className="figure-value num">{pct(o.noise)}</span><span className="figure-label">noise</span></span>
        <span className="figure"><span className="figure-value num">{pct(o.missing)}</span><span className="figure-label">missing</span></span>
      </div>
      <svg className="pq-spark" viewBox={`0 0 ${W} ${H}`} preserveAspectRatio="none" role="img" aria-label={`Preflight relevance per day over ${o.calls} calls`}><path d={path} /></svg>
      <p className="pillar-note">{o.calls.toLocaleString(UI_LOCALE)} preflight calls in 14 days</p>
    </div>
  );
}
