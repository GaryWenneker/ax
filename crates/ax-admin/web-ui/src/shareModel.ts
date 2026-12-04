// What the Policy sharing section of Settings knows without React: how the
// answers of `ax_policy_share` read, what a save sends, and what is asked.

export type Provider = 'onedrive' | 'github';
export type ImportMode = 'review' | 'merge' | 'force';
export type Direction = 'pull' | 'push' | 'both';

export interface ShareForm {
  provider: Provider;
  rules: boolean;
  skills: boolean;
  memory: boolean;
  importMode: ImportMode;
  /** 0 switches automatic sync off. */
  autoSyncMinutes: number;
  shareUrl: string;
  repoUrl: string;
  branch: string;
  subpath: string;
  /** A new token as typed; empty keeps what the server has. */
  token: string;
  clearToken: boolean;
}

export interface TokenState {
  set: boolean;
  unreadable: boolean;
}

export interface Share {
  form: ShareForm;
  token: TokenState;
  microsoft: { signedIn: boolean; account: string; clientConfigured: boolean };
  lastSyncAt: number | null;
  lastError: string | null;
}

export interface Question {
  title: string;
  message: string;
  confirm: string;
}

const isRecord = (v: unknown): v is Record<string, unknown> => typeof v === 'object' && v !== null && !Array.isArray(v);
const text = (v: unknown): string => (typeof v === 'string' ? v : '');
const count = (v: unknown): number => (typeof v === 'number' && Number.isInteger(v) && v >= 0 ? v : 0);
const record = (v: unknown): Record<string, unknown> => (isRecord(v) ? v : {});

/** Reads a `status` answer. `null` when it is not one. */
export function parseShare(raw: unknown): Share | null {
  if (!isRecord(raw) || !isRecord(raw.config)) return null;
  const config = raw.config;
  const content = record(config.content);
  const github = record(config.github);
  const sync = record(raw.sync);
  const microsoft = record(raw.microsoft);
  return {
    form: {
      provider: config.provider === 'github' ? 'github' : 'onedrive',
      rules: content.rules !== false,
      skills: content.skills !== false,
      memory: content.memory === true,
      // Anything unknown is the careful mode: received items wait for review.
      importMode: config.importMode === 'merge' || config.importMode === 'force' ? config.importMode : 'review',
      autoSyncMinutes: typeof config.autoSyncMinutes === 'number' && Number.isInteger(config.autoSyncMinutes) && config.autoSyncMinutes >= 0 ? config.autoSyncMinutes : 15,
      shareUrl: text(record(config.onedrive).shareUrl),
      repoUrl: text(github.repoUrl),
      branch: text(github.branch),
      subpath: text(github.subpath),
      token: '',
      clearToken: false,
    },
    token: { set: github.tokenSet === true, unreadable: github.tokenUnreadable === true },
    microsoft: { signedIn: microsoft.signedIn === true, account: text(microsoft.account), clientConfigured: microsoft.clientConfigured === true },
    lastSyncAt: typeof sync.lastSyncAt === 'number' ? sync.lastSyncAt : null,
    lastError: text(sync.lastError) || null,
  };
}

/** The `config` of a save. A token is sent only when one was typed. */
export function configFor(form: ShareForm): Record<string, unknown> {
  const token = form.token.trim();
  return {
    provider: form.provider,
    content: { rules: form.rules, skills: form.skills, memory: form.memory },
    importMode: form.importMode,
    autoSyncMinutes: form.autoSyncMinutes,
    onedrive: { shareUrl: form.shareUrl.trim() },
    github: {
      repoUrl: form.repoUrl.trim(),
      branch: form.branch.trim(),
      subpath: form.subpath.trim(),
      ...(token ? { token } : form.clearToken ? { clearToken: true } : {}),
    },
  };
}

/** What is wrong with the form, or `null`. The server checks again. */
export function shareProblem(form: ShareForm): string | null {
  if (!form.rules && !form.skills && !form.memory) return 'Choose at least one thing to share.';
  if (!Number.isInteger(form.autoSyncMinutes) || form.autoSyncMinutes < 0) return 'Enter 0 or more minutes; 0 switches automatic sync off.';
  if (form.provider === 'github') {
    if (!form.repoUrl.trim()) return 'Enter the address of the git repository.';
    if (!form.branch.trim()) return 'Enter the branch to sync with.';
    return null;
  }
  if (!form.shareUrl.trim()) return 'Enter the OneDrive share link.';
  return /^https:\/\//i.test(form.shareUrl.trim()) ? null : 'The OneDrive share link starts with https://.';
}

export function tokenNote(token: TokenState): string {
  if (token.unreadable) return 'The credential store of the server could not be read, so whether a token is stored is unknown.';
  return token.set ? 'A token is stored on the server. Leave the field empty to keep it.' : 'No token is stored.';
}

export function syncAsk(environment: string, direction: Direction, mode: ImportMode): Question {
  const incoming = mode === 'force'
    ? 'Rules and skills from the shared location are brought in, and overwrite active items that differ, without review.'
    : 'Rules and skills from the shared location are brought in. What differs from active items waits for review.';
  const outgoing = 'Rules and skills of this project are written to the shared location, where other machines pick them up.';
  if (direction === 'push') return { title: `Send the policy of ${environment} to the share?`, message: outgoing, confirm: 'Send' };
  if (direction === 'pull') return { title: `Bring shared policy into ${environment}?`, message: incoming, confirm: 'Bring in' };
  return { title: `Sync the policy of ${environment} both ways?`, message: `${incoming} ${outgoing}`, confirm: 'Sync' };
}

/** One sentence for the result of a sync; `null` when it is not one. */
export function syncSummary(raw: unknown): string | null {
  if (!isRecord(raw)) return null;
  const added = count(raw.rulesAdded) + count(raw.skillsAdded);
  const pending = count(raw.rulesPending) + count(raw.skillsPending);
  const memories = count(raw.memoryInserted) + count(raw.memoryUpdated);
  const files = count(raw.remoteFiles);
  const parts = [
    added > 0 ? `${added} added` : '',
    pending > 0 ? `${pending} waiting for review` : '',
    memories > 0 ? `${memories} memories` : '',
    files > 0 ? `${files} files at the shared location` : '',
  ].filter(Boolean);
  return parts.length > 0 ? `${parts.join(', ')}.` : 'Nothing new.';
}

/** The code a person types at Microsoft, from an `ms_start` answer. */
export function parseDevice(raw: unknown): { userCode: string; url: string; minutes: number } | null {
  const device = isRecord(raw) ? record(raw.device) : {};
  const userCode = text(device.userCode);
  const url = text(device.verificationUri);
  if (!userCode || !/^https:\/\//i.test(url)) return null;
  return { userCode, url, minutes: Math.max(1, Math.round(count(device.expiresIn) / 60)) };
}
