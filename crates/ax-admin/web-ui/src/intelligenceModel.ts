// What the Intelligence pages know without React: which `ax_intelligence`
// action each page reads, how its answer becomes facts and table rows, and
// which actions a row offers. Every page is one entry of `VIEWS`.

export type ViewId =
  | 'overview' | 'providers' | 'models' | 'credentials' | 'capabilities' | 'routing' | 'policies'
  | 'budgets' | 'usage' | 'cache' | 'jobs' | 'schedules' | 'evaluations' | 'learning' | 'proposals'
  | 'audit' | 'settings';

export type CellKind = 'text' | 'code' | 'bool' | 'money' | 'number' | 'percent' | 'time' | 'state' | 'list' | 'json';

export interface Column {
  label: string;
  /** Path into the row or the answer: "a.b". */
  key: string;
  kind?: CellKind;
}

export type Row = Record<string, unknown>;

export interface RowAction {
  label: string;
  icon: string;
  action: string;
  args: (row: Row) => Record<string, unknown>;
  /** Shown only for rows this accepts. */
  when?: (row: Row) => boolean;
  /** Asks before it runs. */
  confirm?: (row: Row) => string;
}

export interface FormField {
  name: string;
  label: string;
  kind: 'text' | 'number' | 'select' | 'checkbox';
  options?: readonly string[];
  placeholder?: string;
  required?: boolean;
}

export interface FormAction {
  label: string;
  icon: string;
  action: string;
  fields: readonly FormField[];
  /** Arguments that are always sent. */
  fixed?: Record<string, unknown>;
  confirm?: string;
}

export interface View {
  id: ViewId;
  label: string;
  icon: string;
  about: string;
  /** The read action. */
  action: string;
  args?: Record<string, unknown>;
  /** Key of the array in the answer that holds the rows. */
  list?: string;
  /** The field that identifies a row. */
  rowKey?: string;
  columns?: readonly Column[];
  /** Single values of the answer, shown above the table. */
  facts?: readonly Column[];
  rowActions?: readonly RowAction[];
  forms?: readonly FormAction[];
  empty: string;
  note?: string;
}

const isRecord = (v: unknown): v is Row => typeof v === 'object' && v !== null && !Array.isArray(v);

/** Reads "a.b.c" from a value; undefined when a step is missing. */
export function at(value: unknown, path: string): unknown {
  let current: unknown = value;
  for (const step of path.split('.')) {
    if (!isRecord(current)) return undefined;
    current = current[step];
  }
  return current;
}

const text = (row: Row, key: string): string => {
  const v = at(row, key);
  return typeof v === 'string' ? v : '';
};

export const PROVIDER_TYPES = ['openai', 'anthropic', 'gemini', 'azure-openai', 'openai-compatible', 'ollama'] as const;

export const VIEWS: readonly View[] = [
  {
    id: 'overview', label: 'Overview', icon: 'dashboard', action: 'status',
    about: 'Whether AX Intelligence is on, what it may do, and what it has reserved against each budget.',
    facts: [
      { label: 'Enabled', key: 'enabled', kind: 'bool' },
      { label: 'Level', key: 'level', kind: 'number' },
      { label: 'Offline', key: 'offline', kind: 'bool' },
      { label: 'External requests allowed', key: 'externalAllowed', kind: 'bool' },
      { label: 'Local models allowed', key: 'localModelsAllowed', kind: 'bool' },
      { label: 'Configuration problem', key: 'configError.message' },
      { label: 'Project schema', key: 'schema.project', kind: 'number' },
      { label: 'User schema', key: 'schema.user', kind: 'number' },
    ],
    list: 'budgets', rowKey: 'scope',
    columns: [
      { label: 'Budget', key: 'scope' }, { label: 'For', key: 'scopeId', kind: 'code' }, { label: 'Period', key: 'period' },
      { label: 'Limit', key: 'limit', kind: 'money' }, { label: 'Committed', key: 'committed', kind: 'money' }, { label: 'Remaining', key: 'remaining', kind: 'money' },
    ],
    empty: 'No budget is set.',
    note: 'Level 0 does nothing. Level 1 may use a model on this machine. From level 2 a request may go to an external provider, when external processing is on and a budget allows it.',
  },
  {
    id: 'providers', label: 'Providers', icon: 'plug', action: 'provider_list', list: 'providers', rowKey: 'name',
    about: 'Where a request may go. A provider is used only when it is enabled and one of its models is listed with a price.',
    columns: [
      { label: 'Name', key: 'name', kind: 'code' }, { label: 'Type', key: 'type' }, { label: 'Enabled', key: 'enabled', kind: 'bool' },
      { label: 'On this machine', key: 'local', kind: 'bool' }, { label: 'Endpoint', key: 'endpoint', kind: 'code' },
      { label: 'Credential', key: 'credential' }, { label: 'Credential found', key: 'credentialPresent', kind: 'bool' },
    ],
    rowActions: [
      { label: 'Enable', icon: 'play', action: 'provider_enable', args: (row) => ({ name: text(row, 'name') }), when: (row) => row.enabled !== true },
      { label: 'Disable', icon: 'debug-pause', action: 'provider_disable', args: (row) => ({ name: text(row, 'name') }), when: (row) => row.enabled === true },
      { label: 'Remove', icon: 'trash', action: 'provider_remove', args: (row) => ({ name: text(row, 'name') }), confirm: (row) => `Remove provider ${text(row, 'name')}? Its settings are deleted; a stored credential stays.` },
    ],
    forms: [{
      label: 'Add provider', icon: 'add', action: 'provider_add',
      fields: [
        { name: 'name', label: 'Name', kind: 'text', required: true, placeholder: 'primary' },
        { name: 'type', label: 'Type', kind: 'select', options: PROVIDER_TYPES, required: true },
        { name: 'endpoint', label: 'Endpoint', kind: 'text', placeholder: 'https://… (needed for azure-openai and openai-compatible)' },
        { name: 'credentialRef', label: 'Credential reference', kind: 'text', placeholder: 'keychain:NAME, env:NAME or file:/path' },
        { name: 'enabled', label: 'Enabled', kind: 'checkbox' },
      ],
    }],
    empty: 'No provider is configured.',
    note: 'A credential is given by reference. A key typed into this form is refused.',
  },
  {
    id: 'models', label: 'Models', icon: 'chip', action: 'status', list: 'models', rowKey: 'model',
    about: 'The models you listed in the configuration, with what you stated about each. Ax compiles in no model name and no price.',
    columns: [
      { label: 'Provider', key: 'provider', kind: 'code' }, { label: 'Model', key: 'model', kind: 'code' }, { label: 'Rank', key: 'qualityRank', kind: 'number' },
      { label: 'Input price', key: 'inputPrice', kind: 'money' }, { label: 'Output price', key: 'outputPrice', kind: 'money' }, { label: 'Currency', key: 'priceCurrency' },
      { label: 'Context window', key: 'contextWindow', kind: 'number' }, { label: 'JSON Schema', key: 'jsonSchema', kind: 'bool' }, { label: 'Reasoning', key: 'reasoning', kind: 'bool' },
    ],
    empty: 'No model is listed. Add models under "models" in the intelligence configuration.',
    note: 'Prices are per million tokens. A model without a price is not called. An empty cell means "not stated", which Ax treats as unknown.',
  },
  {
    id: 'credentials', label: 'Credentials', icon: 'key', action: 'credential_list', list: 'credentials', rowKey: 'provider',
    about: 'Whether each provider\'s credential reference points at a value right now. A value is never shown.',
    columns: [{ label: 'Provider', key: 'provider', kind: 'code' }, { label: 'Kept in', key: 'kind' }, { label: 'State', key: 'state', kind: 'state' }],
    empty: 'No provider names a credential.',
    note: 'A credential is set on the machine that stores it, never from here: ax intelligence credential set NAME',
  },
  {
    id: 'capabilities', label: 'Capabilities', icon: 'symbol-method', action: 'capability_list', list: 'capabilities', rowKey: 'name',
    about: 'Each capability is switched on by itself. All are off until you enable them.',
    columns: [
      { label: 'Capability', key: 'name', kind: 'code' }, { label: 'Enabled', key: 'enabled', kind: 'bool' }, { label: 'Profile', key: 'profile' },
      { label: 'Fallback', key: 'fallback' }, { label: 'Needs approval', key: 'requireApproval', kind: 'bool' }, { label: 'Timeout (ms)', key: 'timeoutMs', kind: 'number' },
    ],
    rowActions: [
      { label: 'Enable', icon: 'play', action: 'capability_enable', args: (row) => ({ name: text(row, 'name') }), when: (row) => row.enabled !== true },
      { label: 'Disable', icon: 'debug-pause', action: 'capability_disable', args: (row) => ({ name: text(row, 'name') }), when: (row) => row.enabled === true },
    ],
    empty: 'No capability is known to this server.',
  },
  {
    id: 'routing', label: 'Routing', icon: 'git-compare', action: 'capability_list', list: 'capabilities', rowKey: 'name',
    about: 'Which profile each capability uses to pick a model, and what answers when no model can be used.',
    columns: [{ label: 'Capability', key: 'name', kind: 'code' }, { label: 'Profile', key: 'profile' }, { label: 'Fallback', key: 'fallback' }, { label: 'Timeout (ms)', key: 'timeoutMs', kind: 'number' }],
    empty: 'No capability is known to this server.',
    note: 'fast: cheapest model first. balanced: best rank, then cheapest. reasoning: best rank among models with reasoning. longContext: largest context window. local: only models on this machine. deterministic: no model.',
  },
  {
    id: 'policies', label: 'Policies', icon: 'shield', action: 'status',
    about: 'What may leave this machine. A project may only tighten these.',
    facts: [
      { label: 'External processing', key: 'security.externalProcessing', kind: 'bool' },
      { label: 'Internal content may be sent', key: 'security.allowInternal', kind: 'bool' },
      { label: 'Confidential content allowed for', key: 'security.allowConfidential', kind: 'list' },
      { label: 'Models on this machine', key: 'security.allowLoopback', kind: 'bool' },
      { label: 'Secret detection', key: 'security.secretDetection', kind: 'bool' },
      { label: 'Personal data redaction', key: 'security.redaction', kind: 'bool' },
      { label: 'Audit', key: 'security.auditEnabled', kind: 'bool' },
      { label: 'Cross-project access', key: 'security.crossProjectAccess', kind: 'bool' },
      { label: 'Provider allowlist', key: 'security.providerAllowlist', kind: 'list' },
      { label: 'Model allowlist', key: 'security.modelAllowlist', kind: 'list' },
      { label: 'Never sent (paths)', key: 'security.exclude', kind: 'list' },
      { label: 'Largest request (bytes)', key: 'limits.maxRequestBytes', kind: 'number' },
      { label: 'Largest response (bytes)', key: 'limits.maxResponseBytes', kind: 'number' },
      { label: 'Requests at once', key: 'limits.maxConcurrency', kind: 'number' },
    ],
    empty: '',
    note: 'Restricted and secret content is never sent, whatever these say. An empty allowlist means every configured provider or model.',
  },
  {
    id: 'budgets', label: 'Budgets', icon: 'credit-card', action: 'budget_status', list: 'budgets', rowKey: 'scope',
    about: 'A request is paid for before it is sent: its estimate is reserved against every budget that applies, or it is not sent.',
    columns: [
      { label: 'Budget', key: 'scope' }, { label: 'For', key: 'scopeId', kind: 'code' }, { label: 'Period', key: 'period' },
      { label: 'Limit', key: 'limit', kind: 'money' }, { label: 'Committed', key: 'committed', kind: 'money' }, { label: 'Remaining', key: 'remaining', kind: 'money' },
      { label: 'Currency', key: 'currency' }, { label: 'Hard stop', key: 'hard', kind: 'bool' },
    ],
    rowActions: [{
      label: 'Remove', icon: 'trash', action: 'budget_remove',
      args: (row) => ({ scope: text(row, 'scope'), id: text(row, 'scopeId'), period: text(row, 'period') }),
      confirm: (row) => `Remove the ${text(row, 'period')} budget for ${text(row, 'scope')} ${text(row, 'scopeId')}?`,
    }],
    forms: [{
      label: 'Set budget', icon: 'add', action: 'budget_set',
      fields: [
        { name: 'scope', label: 'For', kind: 'select', options: ['user', 'project', 'provider', 'model', 'capability'], required: true },
        { name: 'id', label: 'Which one', kind: 'text', placeholder: 'not needed for "user"' },
        { name: 'period', label: 'Period', kind: 'select', options: ['month', 'day'], required: true },
        { name: 'limit', label: 'Limit', kind: 'number', required: true },
        { name: 'hard', label: 'Hard stop', kind: 'checkbox' },
      ],
    }],
    empty: 'No budget is set.',
    note: 'Costs are an estimate by Ax from token counts and the prices you configured. They are not your provider\'s invoice.',
  },
  {
    id: 'usage', label: 'Usage', icon: 'graph-line', action: 'usage', args: { limit: 1000 }, list: 'rows', rowKey: 'requestId',
    about: 'One row per request that reserved budget: what was estimated, and what the provider reported.',
    columns: [
      { label: 'Day', key: 'day' }, { label: 'Capability', key: 'capability' }, { label: 'Provider', key: 'provider', kind: 'code' }, { label: 'Model', key: 'model', kind: 'code' },
      { label: 'Input tokens', key: 'inputTokens', kind: 'number' }, { label: 'Output tokens', key: 'outputTokens', kind: 'number' },
      { label: 'Estimated', key: 'estimatedCost', kind: 'money' }, { label: 'Reported', key: 'actualCost', kind: 'money' }, { label: 'Currency', key: 'currency' }, { label: 'State', key: 'state', kind: 'state' },
    ],
    empty: 'Nothing was spent.',
    note: 'An empty "Reported" cell means the provider reported no usage; the estimate stands.',
  },
  {
    id: 'cache', label: 'Cache', icon: 'archive', action: 'cache_status',
    about: 'Validated answers are kept so that the same question is not paid for twice. A changed model, prompt, policy or source revision is a new question.',
    facts: [
      { label: 'Entries', key: 'entries', kind: 'number' }, { label: 'Of which remembered failures', key: 'negativeEntries', kind: 'number' }, { label: 'Size (bytes)', key: 'bytes', kind: 'number' },
      { label: 'Hits', key: 'hits', kind: 'number' }, { label: 'Misses', key: 'misses', kind: 'number' }, { label: 'Hit rate', key: 'hitRate', kind: 'percent' }, { label: 'Largest size (bytes)', key: 'maxBytes', kind: 'number' },
    ],
    forms: [{ label: 'Clear cache', icon: 'trash', action: 'cache_clear', fields: [], confirm: 'Remove every cached answer of this project? The next request of each kind is paid for again.' }],
    empty: '',
  },
  {
    id: 'jobs', label: 'Jobs', icon: 'run-all', action: 'job_list', args: { limit: 500 }, list: 'jobs', rowKey: 'id',
    about: 'Background work that was queued, by a schedule, an event or by hand.',
    columns: [{ label: 'Job', key: 'id', kind: 'code' }, { label: 'Capability', key: 'capability' }, { label: 'State', key: 'state', kind: 'state' }, { label: 'Attempt', key: 'attempt', kind: 'number' }, { label: 'Run by', key: 'owner', kind: 'code' }],
    rowActions: [{ label: 'Cancel', icon: 'circle-slash', action: 'job_cancel', args: (row) => ({ id: text(row, 'id') }), when: (row) => row.state === 'queued' || row.state === 'running', confirm: (row) => `Cancel job ${text(row, 'id')}?` }],
    empty: 'No job was queued.',
  },
  {
    id: 'schedules', label: 'Schedules', icon: 'calendar', action: 'schedule_list', list: 'schedules', rowKey: 'id',
    about: 'When a capability runs by itself.',
    columns: [
      { label: 'Schedule', key: 'id', kind: 'code' }, { label: 'Capability', key: 'capability' }, { label: 'Enabled', key: 'enabled', kind: 'bool' },
      { label: 'When', key: 'when', kind: 'json' }, { label: 'Missed runs', key: 'missed' }, { label: 'Next run', key: 'nextRunMs', kind: 'time' },
    ],
    rowActions: [{ label: 'Remove', icon: 'trash', action: 'schedule_remove', args: (row) => ({ id: text(row, 'id') }), confirm: (row) => `Remove schedule ${text(row, 'id')}?` }],
    forms: [{
      label: 'Add schedule', icon: 'add', action: 'schedule_add',
      fields: [
        { name: 'id', label: 'Name', kind: 'text', required: true },
        { name: 'capability', label: 'Capability', kind: 'text', required: true, placeholder: 'memory' },
        { name: 'cron', label: 'Cron (minute hour day month weekday)', kind: 'text', required: true, placeholder: '0 3 * * *' },
        { name: 'utcOffsetMinutes', label: 'UTC offset in minutes', kind: 'number' },
        { name: 'missed', label: 'Missed runs', kind: 'select', options: ['skip', 'runOnce', 'catchUp'] },
      ],
    }],
    empty: 'No schedule exists.',
    note: 'Times are UTC with a fixed offset per schedule; daylight saving changes are not followed.',
  },
  {
    id: 'evaluations', label: 'Evaluations', icon: 'beaker', action: 'evaluation_list', list: 'evaluations', rowKey: 'evaluationId',
    about: 'Stored measurements of a capability on the holdout part of a dataset.',
    columns: [
      { label: 'Evaluation', key: 'evaluationId', kind: 'code' }, { label: 'Capability', key: 'capability' }, { label: 'Part', key: 'split' }, { label: 'Strategy', key: 'strategyVersion', kind: 'code' },
      { label: 'Examples', key: 'sampleCount', kind: 'number' }, { label: 'MRR', key: 'metrics.mrr', kind: 'number' }, { label: 'False positives', key: 'metrics.false_positive_rate', kind: 'percent' }, { label: 'Measured', key: 'createdAtMs', kind: 'time' },
    ],
    empty: 'Nothing was measured yet.',
  },
  {
    id: 'learning', label: 'Learning', icon: 'mortar-board', action: 'signals', list: 'weakItems', rowKey: 'id',
    about: 'What agents did with delivered context. These are counts of recorded feedback.',
    facts: [{ label: 'Accepted', key: 'accepted', kind: 'number' }, { label: 'Rejected', key: 'rejected', kind: 'number' }, { label: 'Corrected', key: 'corrected', kind: 'number' }, { label: 'Outcomes', key: 'outcomes', kind: 'number' }],
    columns: [{ label: 'Context item', key: 'id', kind: 'code' }, { label: 'Rejected or corrected', key: 'count', kind: 'number' }],
    empty: 'No context item was rejected or corrected.',
    note: 'The counts show where delivered context was not used. They do not show why.',
  },
  {
    id: 'proposals', label: 'Proposals', icon: 'git-pull-request', action: 'proposal_list', list: 'proposals', rowKey: 'proposalId',
    about: 'Changes AX Intelligence suggests. Nothing is applied until a person decides.',
    columns: [
      { label: 'Proposal', key: 'proposalId', kind: 'code' }, { label: 'About', key: 'targetKind' }, { label: 'Target', key: 'targetId', kind: 'code' }, { label: 'State', key: 'status', kind: 'state' },
      { label: 'Suggested change', key: 'proposed' }, { label: 'Reason', key: 'reason' }, { label: 'Needs', key: 'requires', kind: 'code' }, { label: 'Undo', key: 'rollback' },
    ],
    rowActions: [
      { label: 'Approve', icon: 'check', action: 'proposal_approve', args: (row) => ({ id: text(row, 'proposalId') }), when: (row) => row.status === 'pending' || row.status === 'revision_requested', confirm: (row) => `Approve this change to ${text(row, 'targetKind')} ${text(row, 'targetId')}?` },
      { label: 'Reject', icon: 'close', action: 'proposal_reject', args: (row) => ({ id: text(row, 'proposalId') }), when: (row) => row.status === 'pending' || row.status === 'revision_requested' },
      { label: 'Ask for a revision', icon: 'comment', action: 'proposal_request_revision', args: (row) => ({ id: text(row, 'proposalId') }), when: (row) => row.status === 'pending' },
      { label: 'Roll back', icon: 'discard', action: 'proposal_rollback', args: (row) => ({ id: text(row, 'proposalId') }), when: (row) => row.status === 'approved', confirm: (row) => `Mark the approved change to ${text(row, 'targetId')} as rolled back?` },
    ],
    empty: 'Nothing is proposed.',
    note: 'Approving records the decision. The change itself is made with the target\'s own page or command, by the person who approved.',
  },
  {
    id: 'audit', label: 'Audit', icon: 'checklist', action: 'audit', args: { limit: 500 }, list: 'events', rowKey: 'requestId',
    about: 'One row per request: who, which task, where it ended and why. No prompt and no answer is kept.',
    columns: [
      { label: 'When', key: 'atMs', kind: 'time' }, { label: 'Task', key: 'task' }, { label: 'Outcome', key: 'outcome', kind: 'state' }, { label: 'Ended at', key: 'endedAtStep' },
      { label: 'Provider', key: 'provider', kind: 'code' }, { label: 'Model', key: 'model', kind: 'code' }, { label: 'From cache', key: 'cached', kind: 'bool' }, { label: 'By', key: 'principal' },
    ],
    empty: 'No request was made.',
  },
  {
    id: 'settings', label: 'Settings', icon: 'settings-gear', action: 'status',
    about: 'Switch AX Intelligence on or off for this machine, set its level, or keep every request on the machine.',
    facts: [{ label: 'Enabled', key: 'enabled', kind: 'bool' }, { label: 'Level', key: 'level', kind: 'number' }, { label: 'Offline', key: 'offline', kind: 'bool' }, { label: 'Configuration problem', key: 'configError.message' }],
    forms: [
      { label: 'Switch on', icon: 'play', action: 'enable', fields: [] },
      { label: 'Switch off', icon: 'debug-pause', action: 'disable', fields: [], confirm: 'Switch AX Intelligence off? No model is called until it is switched on again.' },
      { label: 'Set level', icon: 'arrow-up', action: 'set_level', fields: [{ name: 'level', label: 'Level (0 to 4)', kind: 'number', required: true }] },
      { label: 'Go offline', icon: 'debug-disconnect', action: 'set_offline', fields: [], fixed: { offline: true } },
      { label: 'Go online', icon: 'plug', action: 'set_offline', fields: [], fixed: { offline: false } },
    ],
    empty: '',
    note: 'These settings are written to the "intelligence" key of ~/.ax/config.json on the machine that runs Ax. A project\'s ax.json may only restrict them.',
  },
];

export function viewOf(id: string): View | undefined {
  return VIEWS.find((view) => view.id === id);
}

/** The rows of a view's table. An answer of another shape gives none. */
export function rowsOf(view: View, answer: unknown): Row[] {
  if (!view.list) return [];
  const list = at(answer, view.list);
  return Array.isArray(list) ? list.filter(isRecord) : [];
}

export interface Fact {
  label: string;
  value: string;
}

/** The single values of a view. A value the answer does not hold is left out. */
export function factsOf(view: View, answer: unknown): Fact[] {
  return (view.facts ?? [])
    .map((fact) => ({ label: fact.label, raw: at(answer, fact.key), kind: fact.kind }))
    .filter((fact) => fact.raw !== undefined && fact.raw !== null)
    .map((fact) => ({ label: fact.label, value: cell(fact.raw, fact.kind) }));
}

/** How a value reads in a cell. Unknown and empty read as an em dash. */
export function cell(value: unknown, kind: CellKind = 'text'): string {
  if (value === null || value === undefined || value === '') return '—';
  switch (kind) {
    case 'bool': return value === true ? 'yes' : value === false ? 'no' : '—';
    case 'money': return typeof value === 'number' && Number.isFinite(value) ? value.toFixed(value !== 0 && Math.abs(value) < 0.01 ? 4 : 2) : '—';
    case 'number': return typeof value === 'number' && Number.isFinite(value) ? (Number.isInteger(value) ? value.toLocaleString('en-US') : value.toFixed(3)) : '—';
    case 'percent': return typeof value === 'number' && Number.isFinite(value) ? `${(value * 100).toFixed(1)}%` : '—';
    case 'time': return typeof value === 'number' && value > 0 ? new Date(value).toISOString().replace('T', ' ').slice(0, 16) + ' UTC' : '—';
    case 'list': return Array.isArray(value) ? (value.length === 0 ? 'none' : value.join(', ')) : '—';
    case 'json': return typeof value === 'string' ? value : JSON.stringify(value);
    default: return typeof value === 'string' ? value : typeof value === 'number' || typeof value === 'boolean' ? String(value) : JSON.stringify(value);
  }
}

/** The badge tone of a state word. */
export function stateTone(state: unknown): 'ok' | 'warn' | 'danger' | 'info' {
  switch (state) {
    case 'present': case 'succeeded': case 'settled': case 'approved': case 'completed': return 'ok';
    case 'missing': case 'queued': case 'running': case 'reserved': case 'pending': case 'estimated': case 'degraded': case 'revision_requested': case 'deterministic': return 'info';
    case 'unsafe': case 'store_unavailable': case 'failed': case 'rejected': case 'unreconciled': return 'danger';
    default: return 'warn';
  }
}

/** Rows whose shown text contains every word of the query. */
export function filterRows(rows: readonly Row[], columns: readonly Column[], query: string): Row[] {
  const words = query.toLowerCase().split(/\s+/).filter(Boolean);
  if (words.length === 0) return [...rows];
  return rows.filter((row) => {
    const shown = columns.map((column) => cell(at(row, column.key), column.kind)).join(' ').toLowerCase();
    return words.every((word) => shown.includes(word));
  });
}

export interface Sort {
  key: string;
  descending: boolean;
}

/** Sorted copy: numbers by value, everything else as text. Missing values last. */
export function sortRows(rows: readonly Row[], sort: Sort | null): Row[] {
  if (!sort) return [...rows];
  const sign = sort.descending ? -1 : 1;
  return [...rows].sort((a, b) => {
    const [x, y] = [at(a, sort.key), at(b, sort.key)];
    const [missingX, missingY] = [x === null || x === undefined, y === null || y === undefined];
    if (missingX || missingY) return missingX === missingY ? 0 : missingX ? 1 : -1;
    if (typeof x === 'number' && typeof y === 'number') return (x - y) * sign;
    return String(typeof x === 'object' ? JSON.stringify(x) : x).localeCompare(String(typeof y === 'object' ? JSON.stringify(y) : y)) * sign;
  });
}

export const PAGE_SIZE = 50;

export function pageCount(total: number, size = PAGE_SIZE): number {
  return Math.max(1, Math.ceil(total / size));
}

/** One page of rows; a page past the end gives the last one. */
export function pageOf<T>(rows: readonly T[], page: number, size = PAGE_SIZE): T[] {
  const last = pageCount(rows.length, size) - 1;
  const index = Math.min(Math.max(0, page), last);
  return rows.slice(index * size, index * size + size);
}

/** Arguments of a form: empty fields are left out, numbers are numbers. */
export function formArgs(form: FormAction, values: Readonly<Record<string, string | boolean>>): { args: Record<string, unknown> } | { missing: string } {
  const args: Record<string, unknown> = { ...(form.fixed ?? {}) };
  for (const field of form.fields) {
    const value = values[field.name];
    if (field.kind === 'checkbox') {
      args[field.name] = value === true;
      continue;
    }
    const textValue = typeof value === 'string' ? value.trim() : '';
    if (textValue === '') {
      if (field.required) return { missing: field.label };
      continue;
    }
    if (field.kind === 'number') {
      const number = Number(textValue);
      if (!Number.isFinite(number)) return { missing: field.label };
      args[field.name] = number;
    } else {
      args[field.name] = textValue;
    }
  }
  return { args };
}

/** The message of an `ax_intelligence` error body, or the text as it is. */
export function problemOf(text: string): string {
  try {
    const body: unknown = JSON.parse(text);
    const message = at(body, 'error.message');
    const code = at(body, 'error.code');
    if (typeof message === 'string') return typeof code === 'string' ? `${message} (${code})` : message;
  } catch {
    // Not JSON: show what came back.
  }
  return text;
}
