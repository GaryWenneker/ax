import { createContext, useContext, useMemo, type ReactNode } from 'react';
import { findRefs, refSegments, remoteToWeb, type RepoWeb } from './refLinks';
import { useQuery } from './store/hooks';

/** The project's repository on the web, from ax_status's git remote; null when unknown. */
export const ProjectRepoContext = createContext<RepoWeb | null>(null);

const NO_ARGS = {};

/** Reads the project's remote once (shared with the pages that ask ax_status) and offers it to text below. */
export function ProjectRepoProvider({ enabled, children }: { enabled: boolean; children: ReactNode }) {
  const status = useQuery('ax_status', enabled ? NO_ARGS : null, { maxAgeMs: 300_000 });
  const remote = (status.result?.structuredContent as { remote?: unknown } | undefined)?.remote;
  const repo = useMemo(() => remoteToWeb(typeof remote === 'string' ? remote : null), [remote]);
  return <ProjectRepoContext.Provider value={repo}>{children}</ProjectRepoContext.Provider>;
}

export const useProjectRepo = () => useContext(ProjectRepoContext);

const kindName = (kind: string) => (kind === 'pr' ? 'Pull request' : kind === 'workitem' ? 'Work item' : 'Issue');

/**
 * Prose with its pull requests and issues as links: "PR 564", "pull request 12",
 * "acme/app#7", "(#42)", "fixes #9" and forge URLs, to the project's forge. A bare
 * "#2" that the words do not mark as a reference stays text.
 */
export function ProseRefs({ text, repo }: { text: string; repo?: RepoWeb | null | undefined }) {
  const project = useProjectRepo();
  const using = repo ?? project;
  const parts = useMemo(() => refSegments(text, using, { prose: true }), [text, using]);
  if (parts.length === 1 && !parts[0]!.ref) return <>{text}</>;
  return (
    <>
      {parts.map((p, i) => (p.ref?.url
        ? <a key={i} className="md-link md-ref" data-testid="prose-ref" href={p.ref.url} target="_blank" rel="noopener noreferrer" title={`${kindName(p.ref.kind)} ${p.ref.number}: open on ${new URL(p.ref.url).host}`}>{p.text}</a>
        : <span key={i}>{p.text}</span>))}
    </>
  );
}

/** The pull requests and issues a text names, as a row of links; nothing when it names none. */
export function RefLinks({ text }: { text: string }) {
  const repo = useProjectRepo();
  const refs = useMemo(() => findRefs(text, repo, { prose: true }).filter((r) => r.url), [text, repo]);
  if (refs.length === 0) return null;
  return (
    <p className="ref-links" data-testid="ref-links">
      {/* fixed-list: the references of one text */}
      {refs.map((r) => <a key={`${r.kind}${r.number}${r.url}`} className="chip md-ref" href={r.url!} target="_blank" rel="noopener noreferrer" title={`${kindName(r.kind)} ${r.number}: open on ${new URL(r.url!).host}`}>{r.label}</a>)}
    </p>
  );
}
