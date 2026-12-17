import { useEffect, useMemo, useRef, useState } from 'react';
import Badge from '../components/Badge';
import ConfirmDialog from '../components/ConfirmDialog';
import {
  draftChanges, enabledKeys, filterRows, groupCount, groupRows, hasChanges, originLabel, toggleGroup, parsePlan, parseStatus, planLines, profileKeys, requestFor,
  stateLabel, statusSummary, type ProfileId, type SeedingRow, type SeedingStatus,
  REPAIR_SCOPE, instructionsUnsupported, parseInstructions, repairHasWork, repairLines, repairPlan, repairResultLines, surfaceFate, surfaceLabel, transportLabel,
  type InstructionsAnswer,
} from '../seedingModel';
import { useToast } from '../store/hooks';
import { Head, Problem, useAccess } from './settingsAccess';

export const SEEDING_SECTION = 'seeding';

interface RepairAsk {
  lines: string[];
  /** True when the repair would write something; otherwise the dialog only tells what it leaves. */
  work: boolean;
}

/**
 * The agent instruction files of this project (P13 decision 2): their state
 * per surface and the state of the check per transport (`ax_seeding`
 * `instructions`), and a repair that never forces (`repair`). The repair is
 * planned from a fresh check and confirmed first; the confirmation names the
 * edited blocks it leaves as they are.
 */
function InstructionsPanel() {
  const { call, busy, error, environment } = useAccess('ax_seeding');
  const toast = useToast();
  const [answer, setAnswer] = useState<InstructionsAnswer | null>(null);
  const [ask, setAsk] = useState<RepairAsk | null>(null);

  const check = async (): Promise<InstructionsAnswer | null> => {
    const next = parseInstructions(await call({ action: 'instructions' }));
    if (next) setAnswer(next);
    return next;
  };
  useEffect(() => { void check(); }, [call]); // eslint-disable-line react-hooks/exhaustive-deps

  /** Check again, then show what a repair would do before it runs. */
  const plan = async () => {
    const fresh = await check();
    if (!fresh) return;
    const planned = repairPlan(fresh);
    if (!repairHasWork(planned) && planned.notForced.length === 0) {
      toast('ok', 'Every instruction file is current. Nothing to repair.');
      return;
    }
    setAsk({ lines: repairLines(planned), work: repairHasWork(planned) });
  };

  const repair = async () => {
    const done = parseInstructions(await call({ action: 'repair' }));
    if (!done) return;
    setAnswer(done);
    toast(done.ok ? 'ok' : 'warn', `Repair on ${environment}: ${repairResultLines(done).join(' ')}`);
  };

  // An older Ax has no such action: leave the part out instead of showing an error.
  if (instructionsUnsupported(error)) return null;

  return (
    <section aria-label="Agent instruction files" data-testid="seeding-instructions">
      <h3 className="stg-panel-title">Agent instruction files</h3>
      <p className="stg-panel-about">
        The files that tell each agent of this project to use Ax, as <code>ax policy sync</code> checks them. {REPAIR_SCOPE} An edited ax block or file is never replaced.
      </p>
      <Problem message={error} />
      {answer && (
        <>
          <p className="stg-panel-about" role="status">{answer.text}</p>
          <table className="stg-table" aria-label="Instruction files per surface">
            <thead><tr><th scope="col">Surface</th><th scope="col">File</th><th scope="col">State</th><th scope="col">Issues</th></tr></thead>
            <tbody>
              {/* fixed-list: the instruction files of the agents this project selected, from the fixed set of integrations ax ships */}
              {answer.surfaces.map((surface) => {
                const fate = surfaceFate(surface);
                return (
                  <tr key={surface.label}>
                    <th scope="row">{surface.label}{surface.optional && <span className="chip">optional</span>}</th>
                    <td>{surface.path ? <code>{surface.path}</code> : <span className="stg-cap-detail">outside the project</span>}</td>
                    <td><Badge icon={fate === 'current' ? 'check' : 'warning'} label={surfaceLabel(surface)} tone={fate === 'current' ? 'ok' : 'warn'} /></td>
                    <td>{surface.issues.length > 0 ? surface.issues.join('; ') : <span className="stg-cap-detail">none</span>}</td>
                  </tr>
                );
              })}
            </tbody>
          </table>
          <table className="stg-table" aria-label="Instruction check per transport">
            <thead><tr><th scope="col">Transport</th><th scope="col">State</th><th scope="col">Reached by</th></tr></thead>
            <tbody>
              {/* fixed-list: the three transports MCP, CLI and REST (TRANSPORTS in seedingModel) */}
              {answer.transports.map((transport) => (
                <tr key={transport.id}>
                  <th scope="row">{transport.label}</th>
                  <td><Badge icon={transport.state === 'available' ? 'check' : 'circle-slash'} label={transportLabel(transport)} tone={transport.state === 'available' ? 'ok' : 'warn'} /></td>
                  <td>{transport.via ? <code>{transport.via}</code> : <span className="stg-cap-detail">ax_seeding</span>}</td>
                </tr>
              ))}
            </tbody>
          </table>
        </>
      )}
      <div className="seed-actions">
        <button type="button" className="stg-btn" disabled={busy} onClick={() => void check()}>Check again</button>
        <button type="button" className="stg-btn stg-btn--primary" disabled={busy || !answer} onClick={() => void plan()}>Repair…</button>
      </div>
      {ask && (
        <ConfirmDialog
          title={ask.work ? `Repair the instruction files of ${environment}?` : 'Nothing to repair without forcing'}
          message={ask.lines.join(' ')}
          confirmLabel={ask.work ? 'Repair' : 'Close'}
          onCancel={() => setAsk(null)}
          onConfirm={() => { const a = ask; setAsk(null); if (a.work) void repair(); }}
        />
      )}
    </section>
  );
}

const PROFILES: readonly { id: ProfileId; label: string; about: string }[] = [
  { id: 'clean', label: 'Clean', about: 'No optional skills or rules' },
  { id: 'recommended', label: 'Recommended', about: 'A small maintained selection' },
  { id: 'full', label: 'Full', about: 'Every bundled skill and rule' },
];

interface Pending {
  lines: string[];
  args: Record<string, unknown>;
  blocked: boolean;
}

/**
 * The optional bundled skills and rules of this project: `ax_seeding`, the
 * same service as `ax configure`. Ax works without any of them.
 */
export function SeedingPanel() {
  const { call, busy, error, setError, environment } = useAccess('ax_seeding');
  const toast = useToast();
  const [status, setStatus] = useState<SeedingStatus | null>(null);
  const [draft, setDraft] = useState<Set<string>>(new Set());
  const [query, setQuery] = useState('');
  const [pending, setPending] = useState<Pending | null>(null);
  const fileInput = useRef<HTMLInputElement>(null);

  const load = async () => {
    const next = parseStatus(await call({ action: 'list' }));
    if (!next) return;
    setStatus(next);
    setDraft(enabledKeys(next.rows));
  };
  useEffect(() => { void load(); }, [call]); // eslint-disable-line react-hooks/exhaustive-deps

  const rows = status?.rows ?? [];
  const changes = useMemo(() => draftChanges(rows, draft), [rows, draft]);
  const dirty = changes.on.length + changes.off.length > 0;
  const shown = filterRows(rows, query);

  const toggle = (row: SeedingRow) => {
    const next = new Set(draft);
    if (next.has(row.key)) next.delete(row.key); else next.add(row.key);
    setDraft(next);
  };

  /** Ask the server what the arguments would change, then show it for confirmation. */
  const review = async (args: Record<string, unknown>, action: 'plan' | 'import' = 'plan') => {
    const answer = parsePlan(await call({ ...args, action, ...(action === 'import' ? { dryRun: true } : {}) }));
    if (!answer) return;
    const lines = planLines(answer.plan, rows);
    if (answer.unknown.length > 0) lines.push(`Skipped, not bundled with this Ax: ${answer.unknown.join(', ')}.`);
    if (!hasChanges(answer.plan) && answer.plan.blocked.length === 0) {
      toast('ok', 'Nothing to change.');
      return;
    }
    setPending({ lines, args: { ...args, action: action === 'import' ? 'import' : 'apply' }, blocked: answer.plan.blocked.length > 0 });
  };

  const apply = async (args: Record<string, unknown>) => {
    const answer = parsePlan(await call(args));
    if (!answer?.applied) return;
    toast('ok', `Skills and rules updated on ${environment}.`);
    await load();
  };

  const exportSelection = async () => {
    const answer = await call({ action: 'export' });
    if (!answer) return;
    const blob = new Blob([JSON.stringify(answer, null, 2) + '\n'], { type: 'application/json' });
    const link = document.createElement('a');
    link.href = URL.createObjectURL(blob);
    link.download = 'ax-skills-and-rules.json';
    link.click();
    URL.revokeObjectURL(link.href);
  };

  const importSelection = async (file: File) => {
    try {
      const selection: unknown = JSON.parse(await file.text());
      await review({ selection }, 'import');
    } catch {
      setError(`${file.name} is not a selection exported by Ax.`);
    }
  };

  return (
    <section aria-label="Skills and rules">
      <Head
        icon="checklist"
        title="Skills & rules"
        about={`Optional skills and rules bundled with Ax, for ${environment}. Ax works without any of them. Switching one off removes the file Ax wrote; a file you changed is kept in .ax/policy-inactive/ and comes back when you switch it on.`}
        action={(
          <div className="seed-actions">
            <button type="button" className="stg-btn" disabled={busy || !status} onClick={() => void exportSelection()}>Export</button>
            <button type="button" className="stg-btn" disabled={busy} onClick={() => fileInput.current?.click()}>Import</button>
            <input ref={fileInput} type="file" accept="application/json,.json" hidden onChange={(e) => { const f = e.target.files?.[0]; e.target.value = ''; if (f) void importSelection(f); }} />
          </div>
        )}
      />
      <Problem message={error} />
      {status && (
        <>
          <p className="stg-panel-about" data-testid="seeding-summary">{statusSummary(status)}</p>
          <div className="seed-profiles" role="group" aria-label="Profiles">
            {PROFILES.map((p) => (
              <button key={p.id} type="button" className="stg-btn" title={p.about} disabled={busy}
                onClick={() => setDraft(profileKeys(rows, p.id))}>
                {p.label} <span className="stg-cap-detail">({profileKeys(rows, p.id).size})</span>
              </button>
            ))}
            <input type="search" className="seed-filter" placeholder="Filter" aria-label="Filter skills and rules" value={query} onChange={(e) => setQuery(e.target.value)} />
          </div>
          <table className="stg-table" data-testid="seeding">
            <thead><tr><th scope="col"><span className="sr-only">On</span></th><th scope="col">Item</th><th scope="col">What it does</th><th scope="col">State</th></tr></thead>
            {groupRows(shown).map((group) => (
              <tbody key={group.label}>
                <tr>
                  <th colSpan={3} scope="colgroup" className="seed-group">{group.label} <span className="stg-cap-detail">{groupCount(group.rows, draft)}</span></th>
                  <td className="seed-group"><button type="button" className="stg-btn" disabled={busy} aria-label={`Toggle every item in ${group.label}`} onClick={() => setDraft(toggleGroup(group.rows, draft))}>Toggle group</button></td>
                </tr>
                {/* fixed-list: the seed items of one group, a fixed set that ships with ax */}
                {group.rows.map((row) => (
                  <tr key={row.key}>
                    <td><input type="checkbox" aria-label={`Use ${row.id}`} checked={draft.has(row.key)} disabled={busy} onChange={() => toggle(row)} /></td>
                    <th scope="row">
                      <code>{row.id}</code>
                      {row.recommended && <span className="chip">recommended</span>}
                      {row.isNew && <span className="chip">new</span>}
                    </th>
                    <td>
                      {row.description}
                      <div className="stg-cap-detail">{originLabel(row)}</div>
                      {row.requires.length > 0 && <div className="stg-cap-detail">Needs {row.requires.join(', ')}</div>}
                      {row.requiredBy.length > 0 && <div className="stg-cap-detail">Needed by {row.requiredBy.join(', ')}</div>}
                    </td>
                    <td><Badge icon={row.state === 'enabled' && !row.missing ? 'check' : row.missing || row.conflict ? 'warning' : 'circle-slash'} label={stateLabel(row)} tone={row.state === 'enabled' && !row.missing ? 'ok' : 'warn'} /></td>
                  </tr>
                ))}
              </tbody>
            ))}
          </table>
          <div className="seed-actions">
            <button type="button" className="stg-btn stg-btn--primary" disabled={busy || !dirty} onClick={() => void review(requestFor(rows, draft))}>
              Review {dirty ? `${changes.on.length} on, ${changes.off.length} off` : 'changes'}
            </button>
            <button type="button" className="stg-btn" disabled={busy || !dirty} onClick={() => setDraft(enabledKeys(rows))}>Undo</button>
          </div>
          <p className="stg-panel-about">On the machine itself: <code>ax configure</code>, <code>ax skills list</code>, <code>ax rules disable &lt;id&gt;</code>.</p>
        </>
      )}
      <InstructionsPanel />
      {pending && (
        <ConfirmDialog
          title={pending.blocked ? 'This selection cannot be applied' : 'Apply this selection?'}
          message={pending.lines.join(' ')}
          confirmLabel={pending.blocked ? 'Close' : 'Apply'}
          onCancel={() => setPending(null)}
          onConfirm={() => { const p = pending; setPending(null); if (!p.blocked) void apply(p.args); }}
        />
      )}
    </section>
  );
}
