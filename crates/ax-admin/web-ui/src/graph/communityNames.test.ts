import assert from 'node:assert/strict';
import { test } from 'node:test';
import { areaOf, nameCommunities, type CommunityMember } from './communityNames.ts';

const node = (community_id: number, file_path: string, name: string, degree = 1, community_label?: string): CommunityMember =>
  ({ community_id, file_path, name, degree, community_label });

test('areaOf keeps the folders that say what the code is', () => {
  assert.deepEqual(areaOf('crates/ax-mcp/src/remote/server.rs'), ['ax-mcp', 'remote']);
  assert.deepEqual(areaOf('crates/ax-admin/web-ui/src/graph/GraphView.tsx'), ['ax-admin', 'graph']);
  assert.deepEqual(areaOf('main.rs'), []);
  assert.deepEqual(areaOf('docs\\specs\\SPEC.md'), ['docs', 'specs']);
});

test('a community is named after the folder most of it lives in, with its hub', () => {
  const [c] = nameCommunities([
    node(3, 'crates/ax-mcp/src/remote/server.rs', 'serve', 9, 'push'),
    node(3, 'crates/ax-mcp/src/remote/keys.rs', 'key', 2, 'push'),
    node(3, 'crates/ax-mcp/src/remote/config.rs', 'load', 4, 'push'),
  ]);
  assert.deepEqual(c, { id: 3, name: 'ax-mcp / remote', hub: 'serve', size: 3, share: 1 });
});

test('below a majority one level down the crate alone names it', () => {
  const [c] = nameCommunities([
    node(1, 'crates/ax-mcp/src/remote/a.rs', 'a'),
    node(1, 'crates/ax-mcp/src/tools.rs', 'b'),
    node(1, 'crates/ax-mcp/src/server.rs', 'c'),
  ]);
  assert.equal(c!.name, 'ax-mcp');
});

test('a community spread over crates names its two largest', () => {
  const [c] = nameCommunities([
    node(2, 'crates/ax-cli/src/a.rs', 'a'),
    node(2, 'crates/ax-cli/src/b.rs', 'b'),
    node(2, 'crates/ax-mcp/src/c.rs', 'c'),
    node(2, 'crates/ax-core/src/d.rs', 'd'),
  ]);
  assert.equal(c!.name, 'ax-cli + ax-core');
});

test('repeated names get the hub, and without files the index label is used', () => {
  const named = nameCommunities([
    node(1, 'crates/ax-web/src/a.rs', 'push', 5),
    node(1, 'crates/ax-web/src/b.rs', 'x', 1),
    node(2, 'crates/ax-web/src/c.rs', 'len', 3),
    node(4, '', 'readme', 1, 'docs'),
  ]);
  assert.deepEqual(named.map((c) => c.name), ['ax-web · push', 'ax-web · len', 'docs']);
});

test('largest first, and unassigned nodes are left out', () => {
  const named = nameCommunities([
    node(-1, 'a/x.rs', 'free'),
    node(5, 'alpha/x.rs', 'a'),
    node(6, 'beta/x.rs', 'b'),
    node(6, 'beta/y.rs', 'c'),
  ]);
  assert.deepEqual(named.map((c) => [c.id, c.size]), [[6, 2], [5, 1]]);
});
