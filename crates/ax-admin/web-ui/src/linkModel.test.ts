import assert from 'node:assert/strict';
import { test } from 'node:test';
import { addRelated, inTurn, linkLabel, linkTargetFor, linksIn, linksTo, loadSource, relateItems, resolveLink, splitWikiLinks, type LinkTarget, type Manage } from './linkModel.ts';

const rule = (id: string, scope = 'project'): LinkTarget => ({ kind: 'rule', id, scope });
const skill = (id: string, scope = 'project'): LinkTarget => ({ kind: 'skill', id, scope });
const ITEMS: LinkTarget[] = [rule('astro-content'), rule('x'), skill('x'), skill('startup'), skill('pr', 'company'), rule('shared', 'company'), skill('shared')];

test('parses_plain_label_heading', () => {
  assert.deepEqual(splitWikiLinks('See [[pr]] and [[rules/x|the rule]], then [[pr#Steps]].'), [
    { kind: 'text', text: 'See ' },
    { kind: 'link', link: { text: '[[pr]]', target: 'pr', heading: null, label: null } },
    { kind: 'text', text: ' and ' },
    { kind: 'link', link: { text: '[[rules/x|the rule]]', target: 'rules/x', heading: null, label: 'the rule' } },
    { kind: 'text', text: ', then ' },
    { kind: 'link', link: { text: '[[pr#Steps]]', target: 'pr', heading: 'Steps', label: null } },
    { kind: 'text', text: '.' },
  ]);
  assert.deepEqual(splitWikiLinks('plain'), [{ kind: 'text', text: 'plain' }]);
  assert.deepEqual(splitWikiLinks(''), []);
  assert.equal(linkLabel({ text: '', target: 'pr', heading: null, label: 'the PR skill' }), 'the PR skill');
  assert.equal(linkLabel({ text: '', target: 'pr', heading: 'Steps', label: null }), 'pr › Steps');
  assert.equal(linkLabel({ text: '', target: 'global/skills/pr.md', heading: null, label: null }), 'pr');
  assert.equal(linkLabel({ text: '', target: 'rules/x', heading: null, label: null }), 'x');
});

test('skips_code_and_malformed', () => {
  for (const odd of ['[[]]', '[[ ]]', '[[a[[b]]', '[[unclosed', '[[#h]]']) {
    assert.deepEqual(splitWikiLinks(odd), [{ kind: 'text', text: odd }], odd);
    assert.deepEqual(linksIn(odd), [], odd);
  }
  const body = 'a `[[x]]` b ``[[y]]`` c\n```\n[[z]]\n```\n~~~~\n[[w]]\n~~~\n[[w2]]\n~~~~\n[[ok]] and [[two|2]]';
  assert.deepEqual(linksIn(body).map((l) => l.text), ['[[ok]]', '[[two|2]]']);
  // An unclosed backtick does not hide the rest of the line.
  assert.deepEqual(linksIn('x `[[a]]').map((l) => l.target), ['a']);
});

test('resolves_rule_before_skill', () => {
  assert.deepEqual(resolveLink('x', ITEMS), rule('x'));
  assert.deepEqual(resolveLink('startup', ITEMS), skill('startup'));
  assert.deepEqual(resolveLink('  Astro-Content ', ITEMS), rule('astro-content'));
  // As on the server: a project skill comes before a rule from another scope.
  assert.deepEqual(resolveLink('shared', ITEMS), skill('shared'));
});

test('resolves_folder_prefixes_and_md', () => {
  assert.deepEqual(resolveLink('skills/x', ITEMS), skill('x'));
  assert.deepEqual(resolveLink('rules/x', ITEMS), rule('x'));
  assert.deepEqual(resolveLink('global/skills/pr', ITEMS), skill('pr', 'company'));
  assert.deepEqual(resolveLink('global/rules/shared', ITEMS), rule('shared', 'company'));
  assert.deepEqual(resolveLink('astro-content.md', ITEMS), rule('astro-content'));
  // As on the server: a project folder does not reach an item of another scope.
  assert.equal(resolveLink('rules/shared', ITEMS), null);
  assert.equal(resolveLink('global/rules/x', ITEMS), null);
  assert.equal(resolveLink('rules/startup', ITEMS), null);
});

test('unresolved_and_memory_targets', () => {
  assert.equal(resolveLink('nope', ITEMS), null);
  assert.equal(resolveLink('memories/Use SQLite', ITEMS), null);
  assert.equal(resolveLink('other/x', ITEMS), null);
  assert.equal(resolveLink('', ITEMS), null);
  assert.equal(resolveLink('.md', ITEMS), null);
});

test('link_target_uses_folder_when_ambiguous', () => {
  assert.equal(linkTargetFor(rule('x'), ITEMS), 'x');
  assert.equal(linkTargetFor(skill('x'), ITEMS), 'skills/x');
  assert.equal(linkTargetFor(skill('startup'), ITEMS), 'startup');
  assert.equal(linkTargetFor(rule('shared', 'company'), ITEMS), 'global/rules/shared');
  for (const item of ITEMS) assert.deepEqual(resolveLink(linkTargetFor(item, ITEMS), ITEMS), item);
});

test('adds_bullet_under_existing_related', () => {
  const body = '# Rule\n\nText.\n\n## Related\n\n- [[a]] — why\n\n## After\n\nMore.\n';
  assert.equal(addRelated(body, 'b'), '# Rule\n\nText.\n\n## Related\n\n- [[a]] — why\n- [[b]]\n\n## After\n\nMore.\n');
  assert.equal(addRelated('# R\n\n## Related\n- [[a]]', 'b'), '# R\n\n## Related\n- [[a]]\n- [[b]]');
  assert.equal(addRelated('# R\n\n## related\n\n## Next\n', 'b'), '# R\n\n## related\n\n- [[b]]\n\n## Next\n');
  // A heading inside a code block is not the section.
  assert.equal(addRelated('```\n## Related\n```\n', 'b'), '```\n## Related\n```\n\n## Related\n\n- [[b]]\n');
});

test('creates_related_section', () => {
  assert.equal(addRelated('# Rule\n\nText.\n', 'skills/x'), '# Rule\n\nText.\n\n## Related\n\n- [[skills/x]]\n');
  assert.equal(addRelated('# Rule\n\nText.', 'b'), '# Rule\n\nText.\n\n## Related\n\n- [[b]]\n');
  assert.equal(addRelated('', 'b'), '## Related\n\n- [[b]]\n');
});

test('already_linked_is_detected', () => {
  assert.equal(linksTo('See [[x]].', rule('x'), ITEMS), true);
  assert.equal(linksTo('See [[x]].', skill('x'), ITEMS), false);
  assert.equal(linksTo('See [[skills/x|it]].', skill('x'), ITEMS), true);
  assert.equal(linksTo('See `[[x]]`.', rule('x'), ITEMS), false);
  assert.equal(linksTo('Nothing.', rule('x'), ITEMS), false);
});

/** A stand-in for the server: documents by "kind/id", every call recorded. */
function fakeServer(docs: Record<string, { frontmatter: Record<string, unknown>; body: string }>, failSave: string[] = []) {
  const calls: Record<string, unknown>[] = [];
  const manage: Manage = async (args) => {
    calls.push(args);
    if (args.action === 'get') {
      const doc = docs[`${String(args.kind)}/${String(args.id)}`];
      if (!doc) throw new Error(`${String(args.kind)} not found: ${String(args.id)}`);
      return { structuredContent: { ok: true, item: { ...doc, raw: 'raw' } } };
    }
    const item = args.item as { frontmatter: Record<string, unknown>; body: string };
    const key = `${String(args.kind)}/${String(item.frontmatter.id ?? item.frontmatter.name)}`;
    if (failSave.includes(key)) throw new Error('disk full');
    docs[key] = item;
    return { structuredContent: { ok: true } };
  };
  const saves = () => calls.filter((c) => c.action === 'save');
  return { manage, docs, saves };
}

const A_FM = { id: 'a', level: 'CRITICAL', priority: 92, globs: ['**/*.astro'], properties: { seedVersion: 3 }, scope: 'project', rootId: null };
const PAIR: LinkTarget[] = [rule('a'), skill('b'), rule('locked', 'company')];

test('relate_links_both_ways', async () => {
  const server = fakeServer({
    'rule/a': { frontmatter: A_FM, body: '# A\n\n## Related\n\n- [[old]]\n' },
    'skill/b': { frontmatter: { name: 'b', description: 'B' }, body: '# B\n' },
  });
  assert.deepEqual(await loadSource(server.manage, rule('a')), { body: '# A\n\n## Related\n\n- [[old]]\n', locked: false });
  assert.deepEqual(await relateItems(server.manage, rule('a'), skill('b'), PAIR), { kind: 'both' });
  assert.equal(server.docs['rule/a']?.body, '# A\n\n## Related\n\n- [[old]]\n- [[b]]\n');
  assert.equal(server.docs['skill/b']?.body, '# B\n\n## Related\n\n- [[a]]\n');
  // Only the text changes: the frontmatter goes back exactly as it came.
  assert.deepEqual(server.saves().map((c) => [c.kind, (c.item as { frontmatter: unknown }).frontmatter]), [
    ['rule', A_FM],
    ['skill', { name: 'b', description: 'B' }],
  ]);
});

test('relate_read_only_target_one_way', async () => {
  const server = fakeServer({ 'rule/a': { frontmatter: A_FM, body: '# A\n' } });
  assert.deepEqual(await relateItems(server.manage, rule('a'), rule('locked', 'company'), PAIR), { kind: 'one' });
  assert.equal(server.docs['rule/a']?.body, '# A\n\n## Related\n\n- [[locked]]\n');
  assert.equal(server.saves().length, 1);
});

test('relate_second_save_fails', async () => {
  const server = fakeServer({
    'rule/a': { frontmatter: A_FM, body: '# A\n' },
    'skill/b': { frontmatter: { name: 'b' }, body: '# B\n' },
  }, ['skill/b']);
  assert.deepEqual(await relateItems(server.manage, rule('a'), skill('b'), PAIR), { kind: 'half', error: 'disk full' });
  assert.equal(server.docs['rule/a']?.body, '# A\n\n## Related\n\n- [[b]]\n');
  assert.equal(server.docs['skill/b']?.body, '# B\n');
});

test('relate_first_save_fails_changes_nothing', async () => {
  const server = fakeServer({
    'rule/a': { frontmatter: A_FM, body: '# A\n' },
    'skill/b': { frontmatter: { name: 'b' }, body: '# B\n' },
  }, ['rule/a']);
  await assert.rejects(relateItems(server.manage, rule('a'), skill('b'), PAIR), /disk full/);
  assert.equal(server.docs['skill/b']?.body, '# B\n');
  assert.equal(server.saves().length, 1);
});

test('relate_skips_links_that_exist', async () => {
  const server = fakeServer({
    'rule/a': { frontmatter: A_FM, body: '# A\n\nSee [[b]].\n' },
    'skill/b': { frontmatter: { name: 'b' }, body: '# B\n\n## Related\n\n- [[rules/a|the rule]]\n' },
  });
  assert.deepEqual(await relateItems(server.manage, rule('a'), skill('b'), PAIR), { kind: 'both' });
  assert.equal(server.saves().length, 0);
});

test('load_body_rejects_a_malformed_answer', async () => {
  const manage: Manage = async () => ({ structuredContent: { ok: true, item: { frontmatter: 'x' } } });
  await assert.rejects(loadSource(manage, rule('a')), /did not return/);
  // A missing text is never read as an empty one: saving it back would wipe the item.
  const noBody: Manage = async () => ({ structuredContent: { ok: true, item: { frontmatter: { id: 'a' } } } });
  await assert.rejects(loadSource(noBody, rule('a')), /did not return/);
  await assert.rejects(relateItems(noBody, rule('a'), skill('b'), PAIR), /did not return/);
});

test('a_link_does_not_span_lines', () => {
  assert.deepEqual(splitWikiLinks('a [[x\ny]] b [[z]]'), [
    { kind: 'text', text: 'a [[x\ny]] b ' },
    { kind: 'link', link: { text: '[[z]]', target: 'z', heading: null, label: null } },
  ]);
});

test('scopes_map_to_folders_as_on_the_server', () => {
  // Only company, global and private_user live in the global folders.
  const items: LinkTarget[] = [rule('p', 'private_project'), skill('p'), skill('u', 'private_user'), rule('u')];
  assert.deepEqual(resolveLink('p', items), rule('p', 'private_project'));
  assert.equal(linkTargetFor(rule('p', 'private_project'), items), 'p');
  assert.equal(linkTargetFor(skill('p'), items), 'skills/p');
  assert.deepEqual(resolveLink('rules/p', items), rule('p', 'private_project'));
  assert.equal(linkTargetFor(skill('u', 'private_user'), items), 'global/skills/u');
  assert.deepEqual(resolveLink('global/skills/u', items), skill('u', 'private_user'));
});

test('relate_target_in_a_policy_root_one_way', async () => {
  // Project scope, but it lives in a configured policy root: the server refuses to change it.
  const server = fakeServer({
    'rule/a': { frontmatter: A_FM, body: '# A\n' },
    'skill/b': { frontmatter: { name: 'b', rootId: 'team' }, body: '# B\n' },
  });
  assert.deepEqual(await relateItems(server.manage, rule('a'), skill('b'), PAIR), { kind: 'one' });
  assert.equal(server.docs['rule/a']?.body, '# A\n\n## Related\n\n- [[b]]\n');
  assert.equal(server.docs['skill/b']?.body, '# B\n');
  assert.equal(server.saves().length, 1);
  // When it links back already, the two are linked and nothing more is written.
  const linkedBack = fakeServer({
    'rule/a': { frontmatter: A_FM, body: '# A\n' },
    'skill/b': { frontmatter: { name: 'b', rootId: 'team' }, body: '# B\n\nSee [[a]].\n' },
  });
  assert.deepEqual(await relateItems(linkedBack.manage, rule('a'), skill('b'), PAIR), { kind: 'both' });
  assert.equal(linkedBack.saves().length, 1);
});

test('source_in_a_policy_root_is_locked', async () => {
  const server = fakeServer({
    'skill/b': { frontmatter: { name: 'b', rootId: 'team' }, body: '# B\n' },
    'skill/c': { frontmatter: { name: 'c', root_id: 'team' }, body: '# C\n' },
    'skill/d': { frontmatter: { name: 'd', rootId: '' }, body: '# D\n' },
  });
  assert.deepEqual(await loadSource(server.manage, skill('b')), { body: '# B\n', locked: true });
  assert.deepEqual(await loadSource(server.manage, skill('c')), { body: '# C\n', locked: true });
  assert.deepEqual(await loadSource(server.manage, skill('d')), { body: '# D\n', locked: false });
});

test('split_can_skip_inline_code', () => {
  assert.deepEqual(splitWikiLinks('`[[x]]` and [[y]]', true), [
    { kind: 'text', text: '`[[x]]` and ' },
    { kind: 'link', link: { text: '[[y]]', target: 'y', heading: null, label: null } },
  ]);
  assert.equal(splitWikiLinks('`[[x]]`').some((part) => part.kind === 'link'), true);
});

test('a_prose_line_of_backticks_is_not_a_fence', () => {
  // What the page shows as text is text for finding and writing links too.
  const body = '```ax sync``` refreshes the index\n\n## Related\n\n- [[x]]\n';
  assert.deepEqual(linksIn(body).map((l) => l.target), ['x']);
  assert.equal(linksTo(body, rule('x'), ITEMS), true);
  assert.equal(addRelated(body, 'startup'), '```ax sync``` refreshes the index\n\n## Related\n\n- [[x]]\n- [[startup]]\n');
  // A fence with a language is still a fence, and so is a tilde fence with backticks after it.
  assert.deepEqual(linksIn('```ts\n[[a]]\n```\n~~~ `x`\n[[b]]\n~~~\n[[c]]').map((l) => l.target), ['c']);
});

test('link_operations_run_one_at_a_time', async () => {
  const log: string[] = [];
  const wait = (ms: number) => new Promise((resolve) => setTimeout(resolve, ms));
  const first = inTurn(async () => { log.push('a start'); await wait(30); log.push('a end'); return 1; });
  const second = inTurn(async () => { log.push('b start'); throw new Error('refused'); });
  const third = inTurn(async () => { log.push('c start'); return 3; });
  assert.equal(await first, 1);
  await assert.rejects(second, /refused/);
  // A failed one does not hold up the next.
  assert.equal(await third, 3);
  assert.deepEqual(log, ['a start', 'a end', 'b start', 'c start']);
});

test('a_save_that_never_answers_does_not_block_the_next_for_ever', async () => {
  const log: string[] = [];
  void inTurn(() => new Promise<never>(() => { log.push('hung start'); }), 20);
  const started = Date.now();
  assert.equal(await inTurn(async () => { log.push('next start'); return 'done'; }, 20), 'done');
  assert.deepEqual(log, ['hung start', 'next start']);
  assert.ok(Date.now() - started >= 15, 'the next one waited its turn first');
});

test('the_wait_limit_counts_from_when_the_one_before_starts', async () => {
  // Three healthy links of 30 ms each with a limit of 45 ms: none may overlap,
  // although the third waits 60 ms in all.
  const wait = (ms: number) => new Promise((resolve) => setTimeout(resolve, ms));
  let running = 0;
  let overlap = false;
  const task = async () => {
    running += 1;
    if (running > 1) overlap = true;
    await wait(30);
    running -= 1;
  };
  await Promise.all([inTurn(task, 45), inTurn(task, 45), inTurn(task, 45)]);
  assert.equal(overlap, false);
});
