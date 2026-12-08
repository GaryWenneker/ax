// Names for the Architecture map's communities. The index labels a Leiden
// community after one of its symbols ("push", "len", "err"), which says little
// about what the community is. Here a community is named after where its code
// lives ("ax-mcp / remote"), with its best-connected symbol as the hub.

export interface CommunityMember {
  community_id: number;
  community_label?: string | undefined;
  file_path: string;
  name: string;
  degree: number;
}

export interface CommunityName {
  id: number;
  /** "ax-mcp / remote", or the index label when no file says more. */
  name: string;
  /** The best-connected member, e.g. "push". */
  hub: string;
  /** Members in the loaded slice. */
  size: number;
  /** Share of members under `name`'s folder, 0..1 (1 for the index label). */
  share: number;
}

/** Folder names that say nothing about what the code is. */
const NOISE = new Set(['crates', 'packages', 'src', 'lib', 'app', 'apps', 'source', 'internal', 'pkg', 'web-ui', 'ui', '.', '']);

/** How much of a community must sit under one folder to be named after it. */
const MAJORITY = 0.6;
const MAX_DEPTH = 2;

/** The meaningful folders of a file path: "crates/ax-mcp/src/remote/server.rs" → ["ax-mcp", "remote"]. */
export function areaOf(filePath: string): string[] {
  const parts = filePath.replace(/\\/g, '/').split('/');
  parts.pop(); // the file itself
  return parts.filter((p) => !NOISE.has(p.toLowerCase()));
}

function topOf(counts: Map<string, number>): [string, number] | null {
  let best: [string, number] | null = null;
  for (const entry of counts) {
    if (!best || entry[1] > best[1] || (entry[1] === best[1] && entry[0] < best[0])) best = entry;
  }
  return best;
}

/** The deepest folder (up to two levels) that holds most of `areas`, and its share. */
function commonArea(areas: string[][]): { name: string; share: number } | null {
  if (areas.length === 0) return null;
  let chosen: { name: string; share: number } | null = null;
  for (let depth = 1; depth <= MAX_DEPTH; depth++) {
    const counts = new Map<string, number>();
    for (const a of areas) {
      if (a.length < depth) continue;
      const key = a.slice(0, depth).join(' / ');
      counts.set(key, (counts.get(key) ?? 0) + 1);
    }
    const top = topOf(counts);
    if (!top) break;
    const share = top[1] / areas.length;
    if (share < MAJORITY) break;
    chosen = { name: top[0], share };
  }
  return chosen;
}

/**
 * One name per community in `nodes`, largest first. Names that would repeat
 * get their hub added ("ax-web · push"), so every row reads differently.
 */
export function nameCommunities(nodes: readonly CommunityMember[]): CommunityName[] {
  const groups = new Map<number, CommunityMember[]>();
  for (const n of nodes) {
    if (n.community_id < 0) continue;
    const g = groups.get(n.community_id);
    if (g) g.push(n);
    else groups.set(n.community_id, [n]);
  }
  const named: CommunityName[] = [];
  for (const [id, members] of groups) {
    const hub = members.reduce((a, b) => (b.degree > a.degree ? b : a)).name;
    const areas = members.map((m) => areaOf(m.file_path)).filter((a) => a.length > 0);
    const area = commonArea(areas);
    const label = members.find((m) => m.community_label)?.community_label;
    // Below a majority, the two largest top-level folders say it best.
    let name = area?.name;
    let share = area?.share ?? 0;
    if (!name && areas.length > 0) {
      const counts = new Map<string, number>();
      for (const a of areas) counts.set(a[0]!, (counts.get(a[0]!) ?? 0) + 1);
      const ranked = [...counts].sort((x, y) => y[1] - x[1] || x[0].localeCompare(y[0]));
      name = ranked.slice(0, 2).map(([k]) => k).join(' + ');
      share = ranked.slice(0, 2).reduce((s, [, c]) => s + c, 0) / areas.length;
    }
    if (!name) {
      name = label || hub || `#${id}`;
      share = 1;
    }
    named.push({ id, name, hub, size: members.length, share });
  }
  named.sort((a, b) => b.size - a.size || a.name.localeCompare(b.name) || a.id - b.id);
  const seen = new Map<string, number>();
  for (const c of named) seen.set(c.name, (seen.get(c.name) ?? 0) + 1);
  const used = new Set<string>();
  for (const c of named) {
    if ((seen.get(c.name) ?? 0) > 1) {
      let next = `${c.name} · ${c.hub}`;
      if (used.has(next)) next = `${next} #${c.id}`;
      c.name = next;
    }
    used.add(c.name);
  }
  return named;
}
