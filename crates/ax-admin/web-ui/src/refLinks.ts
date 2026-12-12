// Pull requests, issues and work items named in commit messages, turn text and
// branch names, and the web pages they live on. GitHub and Azure DevOps (both
// dev.azure.com and the older visualstudio.com) are read. Pure, so it is tested
// with node.

export type Forge = 'github' | 'gitlab' | 'bitbucket' | 'bitbucket-server' | 'gitea' | 'azure' | 'generic';

/** A repository on the web, read from its git remote. */
export interface RepoWeb {
  forge: Forge;
  /** The repository page: https://github.com/acme/app or https://dev.azure.com/acme/Shop/_git/web. */
  url: string;
  /** Azure DevOps: the project page that work items live under. */
  projectUrl: string | null;
}

export type RefKind = 'pr' | 'issue' | 'workitem';

/** One reference found in text, with its page when it can be built. */
export interface Ref {
  kind: RefKind;
  number: number;
  /** How the text named it: "#42", "PR 564", "AB#1234". */
  label: string;
  url: string | null;
  forge: Forge | null;
}

const strip = (s: string) => s.replace(/\.git$/i, '').replace(/\/+$/, '');

/** Host, port and path of a remote in any form git takes: https, ssh://, git://, or scp-style user@host:path. */
function partsOf(remote: string): { scheme: string; host: string; port: string | null; path: string } | null {
  let m = /^([a-z+]+):\/\/(?:[^@/]+@)?([^/:]+)(?::(\d+))?\/(.+)$/i.exec(remote);
  if (m) return { scheme: m[1]!.toLowerCase(), host: m[2]!.toLowerCase(), port: m[3] ?? null, path: strip(m[4]!) };
  m = /^(?:[^@/]+@)?([^/:]+):(?!\/\/)(.+)$/.exec(remote);
  if (m) return { scheme: 'ssh', host: m[1]!.toLowerCase(), port: null, path: strip(m[2]!.replace(/^\/+/, '')) };
  return null;
}

/** The forge a host runs, from its name: github.com and GitHub Enterprise, gitlab, bitbucket, gitea, forgejo, codeberg. */
function forgeOfHost(host: string): Forge {
  if (host === 'github.com' || host === 'ssh.github.com' || /(^|[.-])github([.-]|$)/.test(host) || /^ghe\./.test(host)) return 'github';
  if (/(^|[.-])gitlab([.-]|$)/.test(host)) return 'gitlab';
  if (host === 'bitbucket.org') return 'bitbucket';
  if (/(^|[.-])bitbucket([.-]|$)/.test(host) || /(^|[.-])stash([.-]|$)/.test(host)) return 'bitbucket-server';
  if (/(^|[.-])(gitea|forgejo|codeberg)([.-]|$)/.test(host)) return 'gitea';
  return 'generic';
}

/**
 * The web page of a git remote, https or ssh: GitHub and GitHub Enterprise,
 * GitLab (also self-hosted, nested groups), Bitbucket Cloud and Server, Gitea
 * and Forgejo, Azure DevOps (dev.azure.com, *.visualstudio.com, the ssh v3
 * form), and any other https host as a plain repository page. A user name or
 * password in the URL is dropped. `null` when it is not a remote.
 */
export function remoteToWeb(remote: string | null | undefined): RepoWeb | null {
  const r = (remote ?? '').trim();
  if (!r || /^(file:|\/|\.)/i.test(r)) return null;
  let m = /^https?:\/\/(?:[^@/]+@)?dev\.azure\.com\/([^/]+)\/([^/]+)\/_git\/([^/?#\s]+)/i.exec(r);
  if (m) return azure(`https://dev.azure.com/${m[1]}/${m[2]}`, strip(m[3]!));
  m = /^(?:ssh:\/\/)?(?:[^@/]+@)?ssh\.dev\.azure\.com[:/](?:v3\/)?([^/]+)\/([^/]+)\/([^/\s]+)$/i.exec(r);
  if (m) return azure(`https://dev.azure.com/${m[1]}/${m[2]}`, strip(m[3]!));
  m = /^https?:\/\/(?:[^@/]+@)?([^./]+)\.visualstudio\.com\/(?:DefaultCollection\/)?([^/]+)\/_git\/([^/?#\s]+)/i.exec(r);
  if (m) return azure(`https://${m[1]}.visualstudio.com/${m[2]}`, strip(m[3]!));
  m = /^(?:ssh:\/\/)?(?:[^@/]+@)?vs-ssh\.visualstudio\.com[:/](?:v3\/)?([^/]+)\/([^/]+)\/([^/\s]+)$/i.exec(r);
  if (m) return azure(`https://${m[1]}.visualstudio.com/${m[2]}`, strip(m[3]!));
  const p = partsOf(r);
  if (!p || !p.path.includes('/')) return null;
  const host = p.host === 'ssh.github.com' ? 'github.com' : p.host.replace(/^ssh\./, '');
  let forge = forgeOfHost(host);
  let path = p.path;
  // Bitbucket Server: https://host/scm/PROJ/repo.git, ssh://git@host:7999/proj/repo.git.
  if (/^scm\//i.test(path) || (p.scheme === 'ssh' && p.port === '7999')) {
    forge = 'bitbucket-server';
    const [proj, repo] = path.replace(/^scm\//i, '').split('/');
    if (!proj || !repo) return null;
    return { forge, url: `https://${host}/projects/${proj.toUpperCase()}/repos/${repo}`, projectUrl: null };
  }
  path = path.replace(/^\d+\//, '');
  // An https remote keeps its port; an ssh port is not the web port.
  const port = p.scheme.startsWith('http') && p.port ? `:${p.port}` : '';
  const scheme = p.scheme === 'http' ? 'http' : 'https';
  return { forge, url: `${scheme}://${host}${port}/${path}`, projectUrl: null };
}

function azure(project: string, repo: string): RepoWeb {
  return { forge: 'azure', url: `${project}/_git/${repo}`, projectUrl: project };
}

/** The page of a commit on its forge. */
export function commitUrl(repo: RepoWeb | null, hash: string): string | null {
  if (!repo || !/^[0-9a-f]{4,64}$/i.test(hash)) return null;
  switch (repo.forge) {
    case 'gitlab': return `${repo.url}/-/commit/${hash}`;
    case 'bitbucket': case 'bitbucket-server': return `${repo.url}/commits/${hash}`;
    default: return `${repo.url}/commit/${hash}`;
  }
}

/** The page of one file as it was at a commit. */
export function fileAtCommitUrl(repo: RepoWeb | null, hash: string, path: string): string | null {
  if (!repo || !/^[0-9a-f]{4,64}$/i.test(hash) || !path) return null;
  const file = path.split('/').map(encodeURIComponent).join('/');
  switch (repo.forge) {
    case 'github': case 'generic': return `${repo.url}/blob/${hash}/${file}`;
    case 'gitlab': return `${repo.url}/-/blob/${hash}/${file}`;
    case 'bitbucket': return `${repo.url}/src/${hash}/${file}`;
    case 'bitbucket-server': return `${repo.url}/browse/${file}?at=${hash}`;
    case 'gitea': return `${repo.url}/src/commit/${hash}/${file}`;
    case 'azure': return `${repo.url}?path=/${file}&version=GC${hash}`;
  }
}

/** The page of a pull request, an issue or a work item; `null` where the forge has none or it is not known. */
export function refUrl(repo: RepoWeb | null, kind: RefKind, n: number): string | null {
  if (!repo) return null;
  switch (repo.forge) {
    case 'github': return kind === 'pr' ? `${repo.url}/pull/${n}` : `${repo.url}/issues/${n}`;
    case 'gitlab': return kind === 'pr' ? `${repo.url}/-/merge_requests/${n}` : `${repo.url}/-/issues/${n}`;
    case 'bitbucket': return kind === 'pr' ? `${repo.url}/pull-requests/${n}` : `${repo.url}/issues/${n}`;
    case 'bitbucket-server': return kind === 'pr' ? `${repo.url}/pull-requests/${n}/overview` : null;
    case 'gitea': return kind === 'pr' ? `${repo.url}/pulls/${n}` : `${repo.url}/issues/${n}`;
    case 'azure': return kind === 'pr' ? `${repo.url}/pullrequest/${n}` : `${repo.projectUrl}/_workitems/edit/${n}`;
    case 'generic': return null;
  }
}

const GH_URL = /https?:\/\/github\.com\/([\w.-]+)\/([\w.-]+)\/(pull|issues)\/(\d+)/gi;
const ADO_PR_URL = /https?:\/\/(?:dev\.azure\.com\/[\w.-]+|[\w-]+\.visualstudio\.com)(?:\/DefaultCollection)?\/[^/\s]+\/_git\/[^/\s]+\/pullrequest\/(\d+)/gi;
// GitLab merge requests, Bitbucket and Gitea pull requests, on any host.
const OTHER_PR_URL = /https?:\/\/[^\s/]+\/[^\s]+?\/(?:-\/merge_requests|pull-requests|pulls)\/(\d+)/gi;
const ADO_WI_URL = /https?:\/\/(?:dev\.azure\.com\/[\w.-]+|[\w-]+\.visualstudio\.com)(?:\/DefaultCollection)?\/[^/\s]+\/_workitems\/edit\/(\d+)/gi;
// "PR 564", "PR #564", "pull request 12", "Merge pull request #12", "Merged PR 1234:", "pr-564" in a branch.
const PR_WORDS = /\b(?:merged\s+)?(?:pull\s+request|PR)[\s#:-]*#?(\d{1,7})\b/gi;
// GitLab: "!12", "MR 12", "merge request 12".
const MR_WORDS = /(?:\b(?:merge\s+request|MR)[\s#:!-]*|(?<=^|[\s(])!)(\d{1,7})\b/gi;
const AB_REF = /\bAB#(\d{1,7})\b/g;
// "work item 1234", "werkitem 1234".
const WI_WORDS = /\b(?:work\s*item|werk\s*item)\s*#?(\d{1,7})\b/gi;
// "(#42)" or "#42" alone: a GitHub pull request or issue; on Azure DevOps a work item.
const HASH_REF = /(^|[\s(,[])#(\d{1,7})\b/g;
// "acme/app#564": a pull request or issue of a named GitHub repository.
const REPO_REF = /(?<![\w./-])([A-Za-z0-9][\w.-]*)\/([\w.-]+)#(\d{1,7})\b/g;
// In prose a bare "#12" is a reference only when the words around it say so:
// "(#12)", "fixes #12", "issue #12", "see #12". "step #2" and "## Heading" are not.
const PROSE_HASH_LEAD = /\b(?:fix(?:es|ed)?|close[sd]?|resolve[sd]?|see|issue|issues|ticket|bug|refs?|merged|via)\s*$/i;

/** How `locateRefs` reads text: a commit subject or branch, or free prose (Markdown, notes). */
export interface RefOptions {
  /** Free text: a bare `#12` links only in "(#12)" or after words such as "fixes", "issue", "see". */
  prose?: boolean;
}

/** Where each reference sits in `text`, in order, overlapping ones left out. */
function locateRefs(text: string, repo: RepoWeb | null, opts: RefOptions = {}): { at: number; end: number; ref: Ref }[] {
  const found: { at: number; end: number; ref: Ref }[] = [];
  const taken: [number, number][] = [];
  const free = (at: number, end: number) => !taken.some(([a, b]) => at < b && end > a);
  const add = (at: number, end: number, ref: Ref) => {
    if (!free(at, end)) return;
    taken.push([at, end]);
    found.push({ at, end, ref });
  };
  for (const m of text.matchAll(GH_URL)) {
    const kind: RefKind = m[3]!.toLowerCase() === 'pull' ? 'pr' : 'issue';
    add(m.index!, m.index! + m[0].length, { kind, number: Number(m[4]), label: `${kind === 'pr' ? 'PR' : 'Issue'} #${m[4]}`, url: m[0], forge: 'github' });
  }
  for (const m of text.matchAll(ADO_PR_URL)) add(m.index!, m.index! + m[0].length, { kind: 'pr', number: Number(m[1]), label: `PR ${m[1]}`, url: m[0], forge: 'azure' });
  for (const m of text.matchAll(OTHER_PR_URL)) add(m.index!, m.index! + m[0].length, { kind: 'pr', number: Number(m[1]), label: `PR ${m[1]}`, url: m[0], forge: /merge_requests/.test(m[0]) ? 'gitlab' : null });
  for (const m of text.matchAll(ADO_WI_URL)) add(m.index!, m.index! + m[0].length, { kind: 'workitem', number: Number(m[1]), label: `#${m[1]}`, url: m[0], forge: 'azure' });
  for (const m of text.matchAll(AB_REF)) {
    const n = Number(m[1]);
    add(m.index!, m.index! + m[0].length, { kind: 'workitem', number: n, label: `AB#${n}`, url: repo?.forge === 'azure' ? refUrl(repo, 'workitem', n) : null, forge: 'azure' });
  }
  for (const m of text.matchAll(PR_WORDS)) {
    const n = Number(m[1]);
    add(m.index!, m.index! + m[0].length, { kind: 'pr', number: n, label: `PR ${repo?.forge === 'azure' ? '' : '#'}${n}`, url: refUrl(repo, 'pr', n), forge: repo?.forge ?? null });
  }
  for (const m of text.matchAll(MR_WORDS)) {
    const n = Number(m[1]);
    add(m.index!, m.index! + m[0].length, { kind: 'pr', number: n, label: `!${n}`, url: refUrl(repo, 'pr', n), forge: repo?.forge ?? null });
  }
  for (const m of text.matchAll(WI_WORDS)) {
    const n = Number(m[1]);
    add(m.index!, m.index! + m[0].length, { kind: 'workitem', number: n, label: `#${n}`, url: repo?.forge === 'azure' ? refUrl(repo, 'workitem', n) : null, forge: 'azure' });
  }
  for (const m of text.matchAll(REPO_REF)) {
    const n = Number(m[3]);
    const same = repo?.forge === 'github' && repo.url.toLowerCase().endsWith(`/${m[1]}/${m[2]}`.toLowerCase());
    const host = same ? repo!.url : `https://github.com/${m[1]}/${m[2]}`;
    // GitHub sends /issues/N on to the pull request when N is one.
    add(m.index!, m.index! + m[0].length, { kind: 'issue', number: n, label: m[0], url: `${host}/issues/${n}`, forge: 'github' });
  }
  for (const m of text.matchAll(HASH_REF)) {
    const at = m.index! + m[1]!.length;
    const n = Number(m[2]);
    if (opts.prose) {
      const inParens = m[1] === '(' && text[m.index! + m[0].length] === ')';
      if (!inParens && !PROSE_HASH_LEAD.test(text.slice(0, at))) continue;
    }
    // "(#564)" closing a GitHub commit subject is the pull request it was merged by.
    const merged = repo?.forge === 'github' && m[1] === '(' && text[m.index! + m[0].length] === ')';
    const kind: RefKind = repo?.forge === 'azure' ? 'workitem' : merged ? 'pr' : 'issue';
    // GitHub sends /issues/N on to the pull request when N is one.
    add(at, at + m[0].length - m[1]!.length, { kind, number: n, label: `#${n}`, url: refUrl(repo, kind, n), forge: repo?.forge ?? null });
  }
  return found.sort((a, b) => a.at - b.at);
}

/**
 * Every pull request, issue and work item named in `text`, each once, in the
 * order they appear. Full URLs are kept as they are; numbers get the page of
 * `repo` when it is known.
 */
export function findRefs(text: string, repo: RepoWeb | null = null, opts: RefOptions = {}): Ref[] {
  const seen = new Set<string>();
  return locateRefs(text, repo, opts).map((f) => f.ref).filter((r) => {
    const key = `${r.kind === 'issue' ? 'pr' : r.kind}|${r.number}`;
    if (seen.has(key)) return false;
    seen.add(key);
    return true;
  });
}

/** A piece of text: plain, or a reference with the words that named it. */
export type RefSegment = { text: string; ref: null } | { text: string; ref: Ref };

/**
 * `text` cut into plain pieces and references, so a commit subject such as
 * "Ledger in cents (#42)" or "Merge pull request #12 from acme/x" can show its
 * references as links where they stand.
 */
export function refSegments(text: string, repo: RepoWeb | null = null, opts: RefOptions = {}): RefSegment[] {
  const out: RefSegment[] = [];
  let from = 0;
  for (const { at, end, ref } of locateRefs(text, repo, opts)) {
    if (at > from) out.push({ text: text.slice(from, at), ref: null });
    out.push({ text: text.slice(at, end), ref });
    from = end;
  }
  if (from < text.length) out.push({ text: text.slice(from), ref: null });
  return out;
}

/** The short form of a commit hash, as git shows it. */
export const shortSha = (hash: string) => hash.slice(0, 7);
