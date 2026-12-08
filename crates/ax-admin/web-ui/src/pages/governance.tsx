import type { Tool } from '../api';
import { PageEmpty, PageHero, PageShell } from '../ui/Layout';

// The Governance page (P13 decisions 6 and 9): the read-only governance state
// of a project that opted in, from `ax_admin` `governance`. Pink Gate is shown
// PAUSED, with no control. P13-R05 places it in the navigation; P13-R08 fills it in.

export function GovernancePage({ tools }: { tools: readonly Tool[] }) {
  return (
    <PageShell>
      <PageHero eyebrow="Spec-Driven Development" title="Governance" subtitle="Phases, owner decisions and the Pink Gate of this project, read only." />
      <section aria-label="Governance">
        <PageEmpty title="Nothing to show yet" />
      </section>
    </PageShell>
  );
}
