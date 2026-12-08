import type { Tool } from '../api';
import type { PageId } from '../pages';
import { PageEmpty, PageHero, PageShell } from '../ui/Layout';

// The Admin log page (P13 decision 9): AX administrative actions of this
// project from `ax_admin` `log`, beside the operational Call log. P13-R05
// places it in the navigation; P13-R08 fills it in.

export function AdminLogPage({ tools, pages }: { tools: readonly Tool[]; pages: readonly PageId[] }) {
  return (
    <PageShell>
      <PageHero eyebrow="Environment" title="Admin log" subtitle="Administrative actions in this project: settings, seeding and learned memory. Calls of agents are in the Call log." />
      <section aria-label="Admin log">
        <PageEmpty title="Nothing to show yet" />
      </section>
    </PageShell>
  );
}
