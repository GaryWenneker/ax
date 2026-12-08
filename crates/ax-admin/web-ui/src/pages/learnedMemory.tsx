import type { Tool } from '../api';
import type { PageId } from '../pages';
import { learnedViewOf, type LearnedViewId } from '../learnedMemoryModel';
import { PageEmpty, PageHero, PageShell } from '../ui/Layout';

// The Learned memory pages (P13 decision 8). P13-R05 places them in the
// navigation; P13-R06 fills in each view from `ax_learned_memory`.

export function LearnedMemoryPage({ view, tools, pages }: { view: LearnedViewId; tools: readonly Tool[]; pages: readonly PageId[] }) {
  const def = learnedViewOf(view);
  const title = def?.label ?? 'Learned memory';
  return (
    <PageShell>
      <PageHero eyebrow="Persistent Memory" title={title} {...(def ? { subtitle: def.about } : {})} />
      <section aria-label={title}>
        <PageEmpty title="Nothing to show yet" />
      </section>
    </PageShell>
  );
}
