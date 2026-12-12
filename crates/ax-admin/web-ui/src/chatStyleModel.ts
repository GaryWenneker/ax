// Settings › Chat style without React: the `chat.emoji` mode and the
// `chat.emojiMoments` map as `ax_settings` reports them, what a save sends,
// and a quick check of one emoji. The server checks again and is the authority.

export type EmojiMode = 'moments' | 'off' | 'free';
export type Moments = Record<string, string>;

export const MODE_KEY = 'chat.emoji';
export const MOMENTS_KEY = 'chat.emojiMoments';
/** Keys this section edits itself; the generic rows leave them out. */
export const CHAT_KEYS: readonly string[] = [MODE_KEY, MOMENTS_KEY];

const MODES: readonly EmojiMode[] = ['moments', 'off', 'free'];

/** One line per mode: what an agent is told. */
export const MODE_ABOUT: Readonly<Record<EmojiMode, string>> = {
  moments: 'At most one emoji per answer, at the start of one status line, only at the moments below.',
  off: 'No emoji in answers at all.',
  free: 'Ax adds no emoji rule; each agent follows its own style.',
};

const MODE_LABEL: Readonly<Record<EmojiMode, string>> = { moments: 'Moments', off: 'Off', free: 'Free' };

/** The defaults when an answer leaves them out. */
export const DEFAULT_MOMENTS: Readonly<Moments> = { done: '✅', passed: '🟢', failed: '🔴', warning: '⚠️', waiting: '✋', restart: '🔄' };
const DEFAULT_LABELS: Readonly<Record<string, string>> = {
  done: 'Task done',
  passed: 'Build or tests passed',
  failed: 'Build or tests failed',
  warning: 'Warning, risk or irreversible step',
  waiting: 'Waiting for your decision or password',
  restart: 'Restart or install',
};

export interface ChatStyle {
  mode: EmojiMode;
  moments: Moments;
  defaultMode: EmojiMode;
  defaults: Moments;
  /** The moments in display order, each with its label. */
  list: { key: string; label: string }[];
  modes: { value: EmojiMode; label: string; about: string }[];
  /** The server's description of each setting, empty when it sent none. */
  about: { mode: string; moments: string };
}

type Fields = Record<string, unknown>;
const isRecord = (v: unknown): v is Fields => typeof v === 'object' && v !== null && !Array.isArray(v);
const text = (v: unknown): string => (typeof v === 'string' ? v : '');
const isMode = (v: unknown): v is EmojiMode => typeof v === 'string' && (MODES as readonly string[]).includes(v);

/** The string values of a map; anything else is left out. */
function momentsOf(v: unknown): Moments {
  if (!isRecord(v)) return {};
  return Object.fromEntries(Object.entries(v).filter((e): e is [string, string] => typeof e[1] === 'string' && e[1] !== ''));
}

/**
 * The chat settings of an `ax_settings` answer, defaults filled in. `null`
 * when the server has no `chat.emoji` setting (an older Ax).
 */
export function parseChatStyle(raw: unknown): ChatStyle | null {
  if (!isRecord(raw) || !isRecord(raw.settings) || !Array.isArray(raw.schema)) return null;
  const schema = raw.schema.filter(isRecord);
  const modeDef = schema.find((d) => d.key === MODE_KEY);
  if (!modeDef) return null;
  const mapDef = schema.find((d) => d.key === MOMENTS_KEY);
  const defaultMode = isMode(modeDef.default) ? modeDef.default : 'moments';
  const defaults = { ...DEFAULT_MOMENTS, ...momentsOf(mapDef?.default) };
  const listed = Array.isArray(mapDef?.moments)
    ? mapDef.moments.filter(isRecord).map((m) => ({ key: text(m.key), label: text(m.label) || DEFAULT_LABELS[text(m.key)] || text(m.key) })).filter((m) => m.key)
    : [];
  const list = listed.length > 0 ? listed : Object.keys(defaults).map((key) => ({ key, label: DEFAULT_LABELS[key] ?? key }));
  const options = Array.isArray(modeDef.options) ? modeDef.options.filter(isRecord) : [];
  const value = raw.settings[MODE_KEY];
  return {
    mode: isMode(value) ? value : defaultMode,
    moments: { ...defaults, ...momentsOf(raw.settings[MOMENTS_KEY]) },
    defaultMode,
    defaults,
    list,
    modes: MODES.map((mode) => ({
      value: mode,
      label: text(options.find((o) => o.value === mode)?.label) || MODE_LABEL[mode],
      about: MODE_ABOUT[mode],
    })),
    about: { mode: text(modeDef.description), moments: text(mapDef?.description) },
  };
}

export interface ChatDraft { mode: EmojiMode; moments: Moments }

const sameMoments = (a: Moments, b: Moments, keys: readonly string[]) => keys.every((key) => (a[key] ?? '') === (b[key] ?? ''));
const keysOf = (style: ChatStyle) => style.list.map((m) => m.key);

/** True when the draft differs from what the server has. */
export function chatChanged(style: ChatStyle, draft: ChatDraft): boolean {
  return draft.mode !== style.mode || !sameMoments(style.moments, draft.moments, keysOf(style));
}

/** True when the draft is the defaults already. */
export function chatIsDefault(style: ChatStyle, draft: ChatDraft): boolean {
  return draft.mode === style.defaultMode && sameMoments(style.defaults, draft.moments, keysOf(style));
}

/**
 * The `values` of one `set`: only what changed. A map that equals the defaults
 * is sent as `null`, so the server resets it instead of storing a copy.
 */
export function chatPayload(style: ChatStyle, draft: ChatDraft): Record<string, unknown> {
  const values: Record<string, unknown> = {};
  if (draft.mode !== style.mode) values[MODE_KEY] = draft.mode;
  const keys = keysOf(style);
  if (!sameMoments(style.moments, draft.moments, keys)) {
    values[MOMENTS_KEY] = sameMoments(style.defaults, draft.moments, keys)
      ? null
      : Object.fromEntries(keys.map((key) => [key, (draft.moments[key] ?? '').trim()]));
  }
  return values;
}

const PICTOGRAPH = /\p{Extended_Pictographic}|\p{Regional_Indicator}/u;

/** Why `value` is not exactly one emoji, or `null` when it is. */
export function emojiProblem(value: string): string | null {
  const v = value.trim();
  if (!v) return 'Enter one emoji.';
  // Intl.Segmenter is newer than the TypeScript lib this app targets.
  const Segmenter = (Intl as unknown as { Segmenter?: new (locale: undefined, o: { granularity: 'grapheme' }) => { segment: (s: string) => Iterable<unknown> } }).Segmenter;
  const count = Segmenter ? [...new Segmenter(undefined, { granularity: 'grapheme' }).segment(v)].length : [...v].length;
  if (count !== 1 || !PICTOGRAPH.test(v)) return 'Enter exactly one emoji.';
  return null;
}

/** Problems of the moment inputs while the mode is Moments: moment key to message. */
export function chatProblems(style: ChatStyle, draft: ChatDraft): Record<string, string> {
  if (draft.mode !== 'moments') return {};
  const found: Record<string, string> = {};
  for (const { key } of style.list) {
    const problem = emojiProblem(draft.moments[key] ?? '');
    if (problem) found[key] = problem;
  }
  return found;
}
