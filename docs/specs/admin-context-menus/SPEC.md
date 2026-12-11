# Context menus and other policy scopes in ax-admin

Status: draft. Not approved; the implementation in the same change follows it.

## Why

The Rules, Skills and Agents pages of ax-admin offered their actions only as buttons in the detail pane, and rules and skills outside the project scope were read-only, also for a person who owns the machine's policy and could change the same item under Settings > Global policy.

## What

### A. Server: other scopes through `ax_policy_manage`

- A1. Remotely, a caller that may change global policy (`global_policy_actor(...).manage`: the admin grant counts as an owner) may `save`, `set_enabled` and `delete` rules and skills of the scopes `company`, `workspace`, `private_user` and `private_project`.
- A2. The right travels as a task-local grant set by the remote server around the call. It is not an argument, so no caller can set it. A local call (stdio, CLI) has no grant and behaves as before.
- A3. A stored item keeps its scope. A save that names another scope is refused ("cannot be moved"). A new item takes the scope of its frontmatter; an unknown scope is refused.
- A4. A `rootId`, an item of a configured policy root and a caller-set `source` stay refused for everybody.
- A5. Each change outside the project scope writes a row to `security_audit_log`: `policy_scope.{rule|skill}_{saved|enabled|disabled|deleted}`, with the actor, `via: remote-mcp`, the tool, the scope and the project. The text is never written. A project-scope change writes no such row.
- A6. `ax_global_policy` `describe` returns `policyScopes`: the four scopes for a caller that may, an empty list otherwise. ax-admin reads it to decide what it offers.

### B. The menu

- B1. A right click on a row of Rules, Skills or Agents opens a menu for that row. Shift+F10 and the menu key open it from the keyboard.
- B2. Entries, rules and skills: open, edit, enable/disable, duplicate, link to, select, copy name, copy link, copy text, delete. Agents: open, edit, enable/disable, duplicate (orchestration on), copy name, copy link, copy text, delete.
- B3. An entry that does not apply stays visible, `aria-disabled`, with its reason as text.
- B4. `role="menu"` with `role="menuitem"`; arrows, Home, End, type-ahead, Enter; Escape, Tab, a click outside, scroll, resize and blur close it; focus returns to the row. It stays inside the window.
- B5. Every entry does what a visible control already does. Destructive entries go through the same confirmation.

### C. The pages

- C1. With A6 present, items of the four scopes get the switch, Edit and Delete. The detail names the scope and how far a change reaches.
- C2. The editor shows the scope: fixed for a stored item, a choice for a new one. Saving, switching off or deleting outside the project scope asks first and names the scope.
- C3. Without the right, the detail says why the item cannot be changed here and where it can.

## Must not change

- Project-scope behaviour of `ax_policy_manage`, locally and remotely.
- Who is offered `ax_policy_manage` (the admin grant only).
- Settings > Global policy and `ax_global_policy` actions other than the added `policyScopes` field.
- Agents stay project scope.

## Known limits

- An appointed global policy manager signs in with a client token, which never carries the admin grant, so is not offered `ax_policy_manage`. Managers keep using Settings > Global policy. Opening the Rules and Skills pages to them needs a narrower tool offer and is not part of this change.
- No move between scopes. Link is offered on project items only.
- `ax_policy_manage` has no version check; two people saving the same item at once, the last one wins, as for project items today.
