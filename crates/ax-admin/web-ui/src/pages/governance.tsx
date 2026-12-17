import type { Tool } from '../api';
import { ADMIN_TOOL } from '../adminLogModel';
import Badge from '../components/Badge';
import { ErrorState, QueryView } from '../components/QueryView';
import { GOVERNANCE_ARGS, PINK_GATE, governanceFrom, type GovernancePhase, type GovernanceView } from '../governanceModel';
import { useQuery } from '../store/hooks';
import { PageCard, PageCardBody, PageEmpty, PageHero, PageShell, PageStack } from '../ui/Layout';
import { VirtualItems } from '../ui/VirtualList';

// The Governance page (P13 decisions 6 and 9): the read-only governance state
// of a project that opted in, from `ax_admin` `governance`: phases, their
// steps and owner decisions. Pink Gate is shown PAUSED from code, whatever the
// answer or the file says, and has no control on this page; a file that says
// otherwise is a warning. A project without `governance.stateFile` is
// `disabled` and a setting or file that cannot be used is `invalid`, each with
// the server's reason.

/** Pink Gate: always PAUSED, read only. Shown before the answer arrives and whatever it says. */
function PinkGateCard() {
  return (
    <PageCard title="Pink Gate" description="ax reports Pink Gate from its own code. No file, setting or button here can start it.">
      <PageCardBody>
        <div className="orch-facts">
          <Badge icon="debug-pause" label={PINK_GATE.status} tone="warn" />
          <dl className="orch-facts" aria-label="Pink Gate facts">
            {PINK_GATE.facts.map(([label, value]) => (
              <div key={label}><dt>{label}</dt><dd>{value}</dd></div>
            ))}
          </dl>
        </div>
      </PageCardBody>
    </PageCard>
  );
}

function Chips({ label, items, empty }: { label: string; items: readonly string[]; empty: string }) {
  if (items.length === 0) return <span className="hint">{empty}</span>;
  return (
    <VirtualItems items={items} what="ids">{(shown, first) => (<ul className="orch-facts" aria-label={label}>
      {shown.map((item, i) => <li key={`${first + i}-${item}`}><span className="chip mono">{item}</span></li>)}
    </ul>)}</VirtualItems>
  );
}

function PhasesTable({ phases }: { phases: readonly GovernancePhase[] }) {
  return (
    <div className="orch-scroll">
      <VirtualItems items={phases} what="phases">{(shown, first) => (<table className="stg-table orch-table" aria-label="Phases">
        <thead>
          <tr>
            <th scope="col">Phase</th>
            <th scope="col">Title</th>
            <th scope="col">Status</th>
            <th scope="col">Steps</th>
            <th scope="col">Owner decisions</th>
          </tr>
        </thead>
        <tbody>
          {shown.map((phase, i) => (
            <tr key={`${first + i}-${phase.id}`}>
              <th scope="row" className="mono">{phase.id}</th>
              <td>{phase.title ?? '-'}</td>
              <td>{phase.status ? phase.status.replace(/_/g, ' ') : '-'}</td>
              <td><Chips label={`Steps of ${phase.id}`} items={phase.steps.map((step) => (step.status ? `${step.id}: ${step.status.replace(/_/g, ' ')}` : step.id))} empty="No steps" /></td>
              <td><Chips label={`Owner decisions of ${phase.id}`} items={phase.ownerDecisions} empty="None" /></td>
            </tr>
          ))}
        </tbody>
      </table>)}</VirtualItems>
    </div>
  );
}

function Governance({ view }: { view: GovernanceView }) {
  return (
    <>
      {view.warnings.length > 0 && (
        <div className="orch-degraded" role="alert">
          <strong>The governance file disagrees with ax</strong>
          <ul aria-label="Governance warnings">
            {/* fixed-list: what the server flags in the state file plus the Pink Gate checks, a bounded set of warnings */}
            {view.warnings.map((warning, i) => <li key={`${i}-${warning}`}>{warning}</li>)}
          </ul>
        </div>
      )}
      {view.state === 'disabled' && (
        <div className="orch-off" role="status">
          <strong>Governance is off for this project</strong>
          <p>{view.reason ?? 'The project has no governance state file.'}</p>
        </div>
      )}
      {view.state === 'invalid' && (
        <ErrorState title={`The governance state${view.stateFile ? ` in ${view.stateFile}` : ''} cannot be read`} message={view.reason} />
      )}
      {view.state === 'enabled' && (
        <>
          <PageCard title="Phases" description={view.stateFile ? `Read from ${view.stateFile}, read only.` : 'Read only.'}>
            {view.phases.length === 0 ? <PageEmpty title="The state file lists no phases." /> : <PhasesTable phases={view.phases} />}
          </PageCard>
          <PageCard title="Owner decisions" description="Every owner-decision id the state file names.">
            <PageCardBody>
              <Chips label="Owner decisions" items={view.ownerDecisions} empty="The state file names no owner decisions." />
            </PageCardBody>
          </PageCard>
        </>
      )}
    </>
  );
}

export function GovernancePage({ tools }: { tools: readonly Tool[] }) {
  const query = useQuery(ADMIN_TOOL, GOVERNANCE_ARGS, { maxAgeMs: 30_000 });
  return (
    <PageShell>
      <PageHero eyebrow="Spec-Driven Development" title="Governance" subtitle="Phases, owner decisions and the Pink Gate of this project, read only." />
      <PageStack>
        <PinkGateCard />
        <section aria-label="Governance">
          <QueryView query={query} what="the governance state" lines={6} empty="Nothing to show yet">
            {(data) => {
              const view = governanceFrom(data);
              return view ? <Governance view={view} /> : (
                <ErrorState title="The governance state could not be read" message="The environment answered, but not with a governance state." onRetry={query.refetch} />
              );
            }}
          </QueryView>
        </section>
      </PageStack>
    </PageShell>
  );
}
