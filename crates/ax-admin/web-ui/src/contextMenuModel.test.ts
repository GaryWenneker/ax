import assert from 'node:assert/strict';
import { test } from 'node:test';
import { agentMenu, copyName, linkOf, placeMenu, policyMenu, stepIndex, typeAhead, type PolicyMenuContext } from './contextMenuModel.ts';

const FULL: PolicyMenuContext = { one: 'rule', enabled: true, canManage: true, editBlocked: null, readOnly: null, linkBlocked: null, picked: false, busy: false };
const ids = (entries: readonly { id: string }[]) => entries.map((e) => e.id);
const blocked = (entries: readonly { id: string; blocked?: string }[]) => Object.fromEntries(entries.filter((e) => e.blocked).map((e) => [e.id, e.blocked]));

test('B1: a rule or skill lists every action, in fixed groups', () => {
  const menu = policyMenu(FULL);
  assert.deepEqual(ids(menu), ['open', 'edit', 'toggle', 'duplicate', 'link', 'select', 'copy-name', 'copy-link', 'copy-text', 'delete']);
  assert.deepEqual(blocked(menu), {});
  assert.equal(menu.find((e) => e.id === 'toggle')?.label, 'Switch off');
  assert.equal(policyMenu({ ...FULL, enabled: false }).find((e) => e.id === 'toggle')?.label, 'Switch on');
  assert.equal(policyMenu({ ...FULL, picked: true }).find((e) => e.id === 'select')?.label, 'Deselect');
  assert.equal(policyMenu({ ...FULL, one: 'skill' }).find((e) => e.id === 'copy-text')?.label, 'Copy skill text');
  assert.equal(menu.find((e) => e.id === 'delete')?.danger, true);
  // Groups only ever grow down the list, so a separator never splits one.
  const groups = menu.map((e) => e.group);
  assert.deepEqual(groups, [...groups].sort((a, b) => a - b));
});

test('B2: an action that cannot run stays listed and says why', () => {
  const lock = 'This rule is in a private scope (private_user).';
  const readOnly = policyMenu({ ...FULL, readOnly: lock });
  assert.deepEqual(ids(readOnly), ids(policyMenu(FULL)));
  // Reading, copying and a copy into the project never need the item to be writable.
  assert.deepEqual(blocked(readOnly), { edit: lock, toggle: lock, link: lock, select: lock, delete: lock });

  // Novice mode: on and off stay, the rest says to switch to Pro.
  const novice = policyMenu({ ...FULL, editBlocked: 'Switch to Pro to edit.' });
  assert.deepEqual(blocked(novice), { edit: 'Switch to Pro to edit.', duplicate: 'Switch to Pro to edit.', link: 'Switch to Pro to edit.', delete: 'Switch to Pro to edit.' });

  // A reading connection: nothing changes, nothing is selected.
  const reader = policyMenu({ ...FULL, canManage: false, editBlocked: 'Needs the admin grant.' });
  assert.equal(reader.some((e) => e.id === 'select'), false);
  assert.deepEqual(Object.keys(blocked(reader)), ['edit', 'toggle', 'duplicate', 'link', 'delete']);
  assert.equal(blocked(reader).toggle, 'Needs the admin grant.');

  assert.equal(blocked(policyMenu({ ...FULL, linkBlocked: 'Waiting for the list' })).link, 'Waiting for the list');
  assert.deepEqual(Object.keys(blocked(policyMenu({ ...FULL, busy: true }))), ['toggle', 'select', 'delete']);
});

test('B1: an agent lists its actions; a copy needs the orchestration module', () => {
  const menu = agentMenu({ enabled: false, canManage: true, editBlocked: null, canDuplicate: true });
  assert.deepEqual(ids(menu), ['open', 'edit', 'toggle', 'duplicate', 'copy-name', 'copy-link', 'copy-text', 'delete']);
  assert.deepEqual(blocked(menu), {});
  assert.equal(menu.find((e) => e.id === 'toggle')?.label, 'Switch on');
  assert.match(blocked(agentMenu({ enabled: true, canManage: true, editBlocked: null, canDuplicate: false })).duplicate ?? '', /orchestration module/);
  const reader = agentMenu({ enabled: true, canManage: false, editBlocked: 'Needs the admin grant.', canDuplicate: true });
  assert.deepEqual(blocked(reader), { edit: 'Needs the admin grant.', toggle: 'Needs the admin grant.', duplicate: 'Needs the admin grant.', delete: 'Needs the admin grant.' });
});

test('B3: the menu opens at the pointer and stays inside the window', () => {
  const menu = { width: 200, height: 300 };
  const view = { width: 1000, height: 800 };
  assert.deepEqual(placeMenu({ x: 100, y: 100 }, menu, view), { left: 100, top: 100 });
  // Near the right and bottom edges it opens to the other side of the pointer.
  assert.deepEqual(placeMenu({ x: 950, y: 700 }, menu, view), { left: 750, top: 400 });
  // In a window smaller than the menu it keeps the margin at the top left.
  assert.deepEqual(placeMenu({ x: 50, y: 50 }, menu, { width: 150, height: 200 }), { left: 8, top: 8 });
  assert.deepEqual(placeMenu({ x: 0, y: 0 }, menu, view), { left: 8, top: 8 });
});

test('B4: arrow keys wrap, Home and End jump, a letter finds the next entry', () => {
  assert.equal(stepIndex(3, 0, 'ArrowDown'), 1);
  assert.equal(stepIndex(3, 2, 'ArrowDown'), 0);
  assert.equal(stepIndex(3, 0, 'ArrowUp'), 2);
  assert.equal(stepIndex(3, 1, 'Home'), 0);
  assert.equal(stepIndex(3, 1, 'End'), 2);
  assert.equal(stepIndex(3, -1, 'ArrowUp'), 2);
  assert.equal(stepIndex(0, 0, 'ArrowDown'), -1);
  const menu = policyMenu(FULL);
  assert.equal(menu[typeAhead(menu, 0, 'd')]?.id, 'duplicate');
  assert.equal(menu[typeAhead(menu, 3, 'D')]?.id, 'delete');
  assert.equal(menu[typeAhead(menu, 0, 'c')]?.id, 'copy-name');
  assert.equal(menu[typeAhead(menu, 6, 'c')]?.id, 'copy-link');
  assert.equal(typeAhead(menu, 0, 'z'), -1);
});

test('a copy gets a free name, and a link keeps the page address', () => {
  assert.equal(copyName('english-only', ['english-only']), 'english-only-copy');
  assert.equal(copyName('a', ['a', 'a-copy', 'a-copy-2']), 'a-copy-3');
  assert.equal(linkOf('http://127.0.0.1:7090/admin/#/shared/rules/old', '#/shared/rules/new'), 'http://127.0.0.1:7090/admin/#/shared/rules/new');
  assert.equal(linkOf('http://host/', '#/shared/skills/x'), 'http://host/#/shared/skills/x');
});
