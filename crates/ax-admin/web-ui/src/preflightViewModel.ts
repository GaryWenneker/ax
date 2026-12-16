// A preflight answer read as what it is: the ax context header, the policy
// (rules and skills, with the "unchanged since earlier" lists as chips), the
// audits of skills and rules, the chat line, and the other named sections.
// Unknown tags stay generic tag blocks. Pure, so the tests run in node.

import { parseTagged, type TagHead, type TaggedNode } from './taggedTextModel.ts';

export type Level = 'CRITICAL' | 'WARNING' | 'INFO' | '';

export interface PolicyChip {
  /** The rule id or skill name; '' when the server redacted it. */
  id: string;
  kind: 'rule' | 'skill';
  level: Level;
  redacted: boolean;
}

/** A line such as "_Unchanged since earlier in this session (bodies not resent): a (CRITICAL), b. If they are not …_". */
export interface PolicyNote {
  /** What the list is: "Unchanged since earlier in this session (bodies not resent)". */
  label: string;
  chips: PolicyChip[];
  /** What follows the list, as Markdown. */
  after: string;
}

/** A rule or skill whose text was sent: `### [CRITICAL] id` or `### skill: name`. */
export interface PolicyItem {
  kind: 'rule' | 'skill';
  id: string;
  level: Level;
  /** Only a summary was sent (`(summary)`). */
  summary: boolean;
  body: string;
}

export interface PolicySection {
  heading: string;
  items: PolicyItem[];
  notes: PolicyNote[];
  /** Any other text of the section, as Markdown. */
  text: string;
}

export interface AuditFinding {
  severity: 'error' | 'warn' | 'info' | string;
  check: string;
  text: string;
}

export interface Audit {
  kind: string;
  name: string;
  file: string;
  /** Lines that are not findings: "Edit this file. Leave it enabled." */
  message: string;
  findings: AuditFinding[];
}

export type PreflightPart =
  | { kind: 'header'; title: string; project: string | null; text: string }
  /** `tagged` is false for the policy newer ax sends without its `<ax_policy>` tag. */
  | { kind: 'policy'; note: string; intro: string; sections: PolicySection[]; tagged: boolean }
  | { kind: 'audits'; note: string; audits: Audit[] }
  | { kind: 'chat'; session: string | null; text: string }
  /** `<ax_section name=…>`, or a `## Heading` section of the Markdown (`heading` true). */
  | { kind: 'section'; name: string; nodes: TaggedNode[]; lines: number; heading?: boolean }
  | { kind: 'markdown'; text: string }
  | { kind: 'node'; node: TaggedNode };

const attr = (tag: TagHead, name: string): string => tag.attrs.find((a) => a.name === name)?.value ?? '';

const textOf = (nodes: readonly TaggedNode[]): string => nodes.map((n) => (n.kind === 'text' ? n.text : '')).join('\n');

function level(text: string): Level {
  const up = text.trim().toUpperCase();
  return up === 'CRITICAL' || up === 'WARNING' || up === 'INFO' ? up : '';
}

/** "slim-ax-only (CRITICAL)", "skill release", "[redacted] (CRITICAL)" as a chip. */
export function chipOf(item: string): PolicyChip | null {
  const text = item.trim().replace(/^`|`$/g, '');
  if (!text) return null;
  const m = /^(skill\s+)?(.+?)(?:\s+\((CRITICAL|WARNING|INFO)\))?$/i.exec(text);
  if (!m) return null;
  const id = m[2]!.trim();
  const redacted = /^\[?redacted\]?$/i.test(id);
  return { id: redacted ? '' : id, kind: m[1] ? 'skill' : 'rule', level: level(m[3] ?? ''), redacted };
}

// "_Label: a, b, c. Rest._" — the list runs to the first ". " or the end.
const NOTE = /^_([^:_]+):\s+(.+?)_\s*$/s;

/** A policy note line with its list as chips, or null when the line is no such note. */
export function noteOf(line: string): PolicyNote | null {
  const m = NOTE.exec(line.trim());
  if (!m) return null;
  const label = m[1]!.trim();
  const rest = m[2]!;
  const stop = rest.search(/\.(\s|$)/);
  const list = stop < 0 ? rest : rest.slice(0, stop);
  const after = stop < 0 ? '' : rest.slice(stop + 1).trim();
  const chips = list.split(/,\s*/).map(chipOf).filter((c): c is PolicyChip => c !== null);
  if (chips.length === 0) return null;
  return { label, chips, after };
}

/** The Markdown inside `<ax_policy>`, as sections of rules, skills and notes. */
export function policySections(markdown: string): { intro: string; sections: PolicySection[] } {
  const sections: PolicySection[] = [];
  const intro: string[] = [];
  let section: PolicySection | null = null;
  let item: PolicyItem | null = null;
  let text: string[] = [];
  const closeItem = () => {
    if (item) { item.body = item.body.trim(); section?.items.push(item); }
    item = null;
  };
  const closeText = () => {
    if (section) section.text = [section.text, text.join('\n').trim()].filter(Boolean).join('\n\n');
    text = [];
  };
  let fence = false;
  for (const line of markdown.split('\n')) {
    if (/^\s*(```|~~~)/.test(line)) fence = !fence;
    const h2 = fence ? null : /^##\s+(.+)$/.exec(line);
    if (h2) {
      closeItem(); closeText();
      section = { heading: h2[1]!.trim(), items: [], notes: [], text: '' };
      sections.push(section);
      continue;
    }
    const h3 = fence ? null : /^###\s+(.+)$/.exec(line);
    if (h3 && section) {
      closeItem(); closeText();
      const head = h3[1]!.trim();
      const rule = /^\[(\w+)\]\s+(.+)$/.exec(head);
      const skill = /^skill:\s+(.+?)(\s+\(summary\))?$/.exec(head);
      item = rule
        ? { kind: 'rule', id: rule[2]!.trim(), level: level(rule[1]!), summary: false, body: '' }
        : skill ? { kind: 'skill', id: skill[1]!.trim(), level: '', summary: Boolean(skill[2]), body: '' }
          : { kind: 'rule', id: head, level: '', summary: false, body: '' };
      continue;
    }
    const note = fence ? null : noteOf(line);
    if (note) {
      closeItem();
      if (section) section.notes.push(note);
      else {
        // A note before the first heading belongs to its own unnamed section.
        section = { heading: '', items: [], notes: [note], text: '' };
        sections.push(section);
      }
      continue;
    }
    if (item) (item as PolicyItem).body += `${line}\n`;
    else if (section) text.push(line);
    else intro.push(line);
  }
  closeItem(); closeText();
  return { intro: intro.join('\n').trim(), sections };
}

/** One `<ax_audit kind name file>` block. */
export function auditOf(node: Extract<TaggedNode, { kind: 'block' }>): Audit {
  const findings: AuditFinding[] = [];
  const message: string[] = [];
  for (const line of textOf(node.children).split('\n')) {
    const f = /^\s*[-*]\s+(error|warn|warning|info)\s+([\w.-]+):\s*(.*)$/i.exec(line);
    if (f) findings.push({ severity: f[1]!.toLowerCase() === 'warning' ? 'warn' : f[1]!.toLowerCase(), check: f[2]!, text: f[3]!.trim() });
    else if (line.trim()) message.push(line.trim());
  }
  return { kind: attr(node.tag, 'kind') || 'skill', name: attr(node.tag, 'name'), file: attr(node.tag, 'file'), message: message.join(' '), findings };
}

/** True when a text is a preflight answer: it opens with the ax context heading or holds ax's own tags. */
export function isPreflightText(text: string): boolean {
  if (/^\s*#\s+Ax context\b/i.test(text)) return true;
  return /^<(ax_policy|ax_audits|ax_section|ax_chat)\b/m.test(text);
}

const POLICY_LEAD = 'Apply matched rules and skills before editing.';
const POLICY_HEADING = /^(Rules|Skills) \(|^Suggested skills\b/;

/**
 * Markdown of a preflight answer cut at its `## ` headings. Newer ax sends the policy
 * without its tag, led by "Apply matched rules and skills before editing." and its
 * "## Rules (…)" / "## Skills (…)" / "## Suggested skills" sections: those become one
 * policy part. Every other `## ` section becomes a labelled section.
 */
export function markdownParts(text: string): PreflightPart[] {
  const chunks: { heading: string | null; lines: string[] }[] = [{ heading: null, lines: [] }];
  let fence = false;
  for (const line of text.split('\n')) {
    if (/^\s*(```|~~~)/.test(line)) fence = !fence;
    const h2 = fence ? null : /^##\s+(.+)$/.exec(line);
    if (h2) chunks.push({ heading: h2[1]!.trim(), lines: [] });
    else chunks[chunks.length - 1]!.lines.push(line);
  }
  const parts: PreflightPart[] = [];
  let policy: string[] | null = null;
  let policyNote = '';
  const flushPolicy = () => {
    if (policy) {
      const { intro, sections } = policySections(policy.join('\n'));
      parts.push({ kind: 'policy', note: policyNote, intro, sections, tagged: false });
    }
    policy = null;
  };
  for (const chunk of chunks) {
    if (chunk.heading === null) {
      const lead = chunk.lines.findIndex((l) => l.trim() === POLICY_LEAD);
      const lines = lead < 0 ? chunk.lines : chunk.lines.filter((_, i) => i !== lead);
      const body = lines.join('\n').trim();
      if (body) parts.push({ kind: 'markdown', text: body });
      if (lead >= 0) { policy = []; policyNote = POLICY_LEAD; }
      continue;
    }
    if (POLICY_HEADING.test(chunk.heading)) {
      if (!policy) { policy = []; policyNote = ''; }
      policy.push(`## ${chunk.heading}`, ...chunk.lines);
      continue;
    }
    flushPolicy();
    const body = chunk.lines.join('\n').trim();
    parts.push({ kind: 'section', name: chunk.heading, nodes: body ? [{ kind: 'text', text: body }] : [], lines: body ? body.split('\n').length : 0, heading: true });
  }
  flushPolicy();
  return parts;
}

/** The parts of a preflight answer, in order. */
export function preflightParts(text: string): PreflightPart[] {
  const parts: PreflightPart[] = [];
  const nodes = parseTagged(text);
  nodes.forEach((node, i) => {
    if (node.kind === 'text') {
      const heading = i === 0 ? /^\s*#\s+(.+)\n?/.exec(node.text) : null;
      let rest = node.text;
      if (heading) {
        rest = node.text.slice(heading[0].length);
        const project = /^\s*Project:\s*`([^`]+)`\s*$/m.exec(rest);
        if (project) rest = rest.replace(project[0], '');
        parts.push({ kind: 'header', title: heading[1]!.trim(), project: project?.[1] ?? null, text: '' });
      }
      parts.push(...markdownParts(rest));
      return;
    }
    if (node.kind !== 'block') { parts.push({ kind: 'node', node }); return; }
    const name = node.tag.name;
    if (name === 'ax_policy') {
      const { intro, sections } = policySections(textOf(node.children));
      parts.push({ kind: 'policy', note: attr(node.tag, 'note'), intro, sections, tagged: true });
    } else if (name === 'ax_audits' || name === 'ax_audit') {
      const blocks = name === 'ax_audit' ? [node] : node.children.filter((c): c is Extract<TaggedNode, { kind: 'block' }> => c.kind === 'block' && c.tag.name === 'ax_audit');
      parts.push({ kind: 'audits', note: name === 'ax_audits' ? attr(node.tag, 'note') : '', audits: blocks.map(auditOf) });
    } else if (name === 'ax_chat') {
      parts.push({ kind: 'chat', session: attr(node.tag, 'session') || null, text: textOf(node.children).trim() });
    } else if (name === 'ax_section') {
      parts.push({ kind: 'section', name: attr(node.tag, 'name') || 'section', nodes: node.children, lines: node.lines });
    } else parts.push({ kind: 'node', node });
  });
  return parts;
}

/** "project_memory" → "Project memory". */
export function sectionLabel(name: string): string {
  if (/\s/.test(name.trim())) return name.trim();
  const words = name.replace(/[_-]+/g, ' ').trim();
  return words ? `${words[0]!.toUpperCase()}${words.slice(1)}` : 'Section';
}
