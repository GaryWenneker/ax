# Global policy managers

Status: draft. Spec approval: not obtained (autonomous run); the owner reviews this after the fact.

Tier 3 (authorization). Isolation: git worktree `feat/global-policy-admin`, cut from `origin/main`.

## Problem

Rules and skills at the global level (`global_policy_rules` and `global_policy_skills` in `~/.ax/global.db`, `level = 'global'`) apply to every project of the machine. Today:

- the Command Center REST API and the WebDAV vault write them for anyone who may write at all (a share link visitor, any signed-in member that is not read-only);
- remote MCP, which is all that ax-admin talks to, cannot write them: `ax_policy_manage` refuses every scope but `project`.

The owner wants them managed by the owner or by people the owner appoints, and wants ax-admin to offer that.

## Terms

- **Owner**: an active team member with the `owner` role; the person at this computer when web sign-in is off (the existing local owner rule); a remote credential with the project admin grant (the existing rule of `ax_access`: the admin of the machine may do what an owner may).
- **Global policy manager**: an active member, not read-only, that an owner appointed. Stored as one row in `global_policy_managers`.
- **The capability**: "may change global rules and skills". Held by every owner, and by every manager.
- **The scope** `admin:global-policy`: what a client token (`axc_`) must carry to use the capability. A token only carries it while its member holds the capability.

## Decisions

1. The capability is a per-member grant in a new table, not a new role. Roles are a fixed ranked set with `CHECK` constraints and a "first role holds every scope of the roles below" rule; a manager is orthogonal to that rank (an Approver or a Member may be one).
2. A client token needs the explicit scope. A token made for an IDE with `memory:write` does not silently gain the right to rewrite policy for every project when its member is appointed.
3. Only an owner appoints and revokes. An appointed manager cannot appoint others.
4. Reads are unchanged: everybody who could read global rules and skills still can.
5. Local processes of the machine owner are unchanged: the CLI (`ax init`, `ax policy dedup`, sync mirrors) and the local stdio MCP server have no principal; they run as the person who owns `~/.ax`.
6. A share link (`AX_SHARE_TOKEN`) is not an identity. With web sign-in off, only a request from this computer (socket peer, no proxy header) may change global policy through the Command Center. A remote person signs in.
7. Existing `global.db` files need no migration step: the table is created by the idempotent schema, no manager exists, and the owner keeps the capability.

## Acceptance criteria

### A. Access database (`ax_global_db::access`)

- A1 `may_manage_global_policy(owner)` is true without any row.
- A2 It is false for an admin, approver, member and read-only member that was not appointed.
- A3 After `grant_global_policy_manager(member)` it is true for that member; after `revoke_global_policy_manager(member)` it is false again.
- A4 Granting to an unknown member, a disabled member or a read-only member fails; nothing is stored.
- A5 A disabled manager, or one whose roles became read-only only, does not hold the capability, although the row remains.
- A6 Deleting a member removes its manager row.
- A7 `create_client` and `update_client_scopes` accept `admin:global-policy` for an owner and for a manager, and refuse it ("exceeds") for any other member.
- A8 `authenticate_client_token` and `list_clients` report `admin:global-policy` only while the member holds the capability: revoking the manager removes the scope from the token's effective scopes at the next request, without touching the token.
- A9 A `global.db` created before this change (no `global_policy_managers` table) opens, gains the table, keeps all members and policy rows, and its owner holds the capability.
- A10 `delete_global_policy_item` removes every `level = 'global'` row with that name and records one revision per removed row; `mirror` rows with the same name stay.

### B. Remote MCP tool `ax_global_policy` (what ax-admin calls)

- B1 The tool is offered (listed and callable) to the project admin grant, to a client token whose effective scopes hold `admin:global-policy`, and to a client token with another admin scope. For those, `describe`, `list`, `get` and `managers.list` answer. Every other credential is not offered it (HTTP 403 "Tool is unavailable remotely", as for the other management tools; existing acceptance E1/E9 of docs/specs/ax-admin stay true) and keeps reading global rules and skills through `ax_rules` and `ax_skill`.
- B2 `save` and `delete` succeed for: the project admin grant; an owner's token with the scope; a manager's token with the scope.
- B3 `save` and `delete` are refused for: a token without the scope (also an owner's); a non-manager's token. The answer is an error that names the capability, nothing is written, and `authorization.denied` is audited.
- B4 `managers.grant` and `managers.revoke` succeed only for an owner (owner token with the scope, or the project admin grant). A manager's token is refused and audited.
- B5 `save` of a new name files it under the machine project (`~/.ax`); `save` of an existing name updates the leading global row in place. Both record a revision. The frontmatter is validated like a project item (kebab-case name, level, a rule needs always-apply, a glob or a trigger; a skill needs a description).
- B6 `delete` removes the item from the global level (A10). An unknown name is an error.
- B7 Every change writes one `security_audit_log` row (`global_policy.rule_saved`, `.skill_saved`, `.rule_deleted`, `.skill_deleted`, `.manager_granted`, `.manager_revoked`) with the actor and never the text of the item.
- B8 `save` takes `expected_version`; when the stored item changed since it was read, it is refused.

### C. Command Center (REST and WebDAV)

- C1 With web sign-in off, the person at this computer changes global items as before (zero configuration).
- C2 With web sign-in on, an owner and an appointed manager change global items; any other signed-in member gets `403` with a message that names the capability; nothing is written; `authorization.denied` is audited.
- C3 A request without a signed-in member (sign-in off, or a share token on the vault while sign-in is on) changes global items only when it comes from this computer itself: a share link through a tunnel or the LAN gets `403` on a global write.
- C4 The guarded writes: `PUT /api/policy/rules/{id}?origin=global`, `PUT /api/policy/skills/{name}?origin=global`, `POST /api/policy/relocate` (both directions), `POST /api/policy/copies/delete`, and WebDAV writes, deletes and moves of pages in the global rules and skills folders.
- C5 `GET /api/access/global-policy` reports the managers and whether the caller is an owner; `PUT /api/access/global-policy/{member}` and `DELETE` of the same appoint and revoke, for an owner only.

### D. ax-admin

- D1 Settings shows a "Global policy" section whenever the server lists `ax_global_policy`.
- D2 It lists global rules and skills. With the capability: New, Edit, Delete. Without: the controls are disabled and one sentence says who can change them.
- D3 An owner sees the managers with Appoint and Revoke; anyone else sees the list read-only.
- D4 Delete and Revoke ask for confirmation and say that the change applies to every project of the machine.

## Must not change

- N1 Project rules and skills, and `ax_policy_manage`, behave as before.
- N2 The schema change is additive; no existing table is rebuilt.
- N3 Client tokens that do not ask for the new scope keep exactly their scopes.
- N4 No write to the real `~/.ax` in any test: every test sets `AX_GLOBAL_DB` or opens a temporary file.

## Failure model

| Mode | Check |
|---|---|
| A write path to global policy is left unguarded | C4 lists them; one test per path |
| Revoked manager keeps working through a long-lived token | A8 |
| Manager escalates by appointing others or by granting the scope to another member's client | B4, A7 |
| A proxy on this computer passes for the local owner | C3 (uses the existing socket-peer rule, which already excludes forwarded requests) |
| Old database fails to open | A9 |
| Lost update between two managers | B8 |

Known limit: a process that can write `~/.ax/global.db` directly (the CLI, a local MCP server, anything running as the machine owner) is not restricted. That is the owner of the machine by definition.

## Setup plan

No new dependency. New files: `crates/ax-mcp/src/remote/global_policy.rs`, `crates/ax-web/src/global_policy_guard.rs`, `crates/ax-web/tests/global_policy_guard.rs`, `crates/ax-admin/web-ui/src/globalPolicyModel.ts` (+ test), `crates/ax-admin/web-ui/src/pages/settingsGlobalPolicy.tsx`, `site/src/content/docs/guides/global-policy.md`. Commits on the feature branch only; no push.
