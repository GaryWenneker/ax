---
title: Global rules and skills
description: Who may change the rules and skills that apply to every project of a machine, how an owner appoints a global policy manager, and where to manage them in ax-admin, the Command Center and over remote MCP.
---

A rule or skill at the **global level** lives in `~/.ax/global.db` and reaches every project on that machine (see [Policy Engine](/guides/policy-engine/#policy-scopes)). One change there changes what every agent on the machine receives, so changing it needs more than write access to one project.

![Adopting a global rule whose id the project already has asks first](/screenshots/ax-admin-shared-routes-replace.png)

## Who may do what

| Who | Read | Create, change, delete | Appoint or revoke managers |
|---|---|---|---|
| Owner | yes | yes | yes |
| Global policy manager (a member an owner appointed) | yes | yes | no |
| Any other member, key or share link | yes, as agents do | no | no |

- **Owner** is the role from [Team members, clients and tokens](/guides/standalone-ax/#team-members-clients-and-tokens). Over remote MCP a credential with the project admin grant has an owner's rights, as it has for `ax_access`.
- **Global policy manager** is an appointment on top of a member's role, not a role of its own. An owner can appoint any active member who is not read-only. A manager who is later disabled or made read-only keeps the appointment but loses the capability until that is undone.
- Revoking works at once, also for sessions and tokens that are in use.
- A share link is not an identity and never changes global policy.

Nothing changes for a machine with one user: the person at the computer is the owner. The local CLI (`ax policy …`), the local MCP server and `ax global sync` act as that person and are not restricted.

![ax global sync --help](/screenshots/cli-help-global-sync.png)

## Manage them in ax-admin

Connect [ax-admin](/guides/remote-admin/) to the environment and open **Settings → Global policy**. The section appears when the server offers the `ax_global_policy` tool.

![Global policy](/screenshots/ax-admin-page-system-settings-section-global-policy.png)

- The list shows every global rule and skill in one compact row each: the kind, the name, a rule's level (critical, warning or info), a skill's description, whether it is active, its version and when it last changed. Type in the filter box to narrow it by name, level or description, and choose **All**, **Rules** or **Skills** to show one kind.
- Click a row to open it in a blade, a panel that slides in from the right over the list. The blade shows the settings (id or name, level or description, triggers, file patterns, Always apply), the text in colour beside its preview, and the kind, level, version, state and last change at the top. **Save** and **Cancel** are at the bottom, and **Delete** on the left. **New global rule** and **New global skill** open an empty blade. The pencil and bin icons at the end of a row, shown when you point at it or tab to it, open and delete as well.
- Escape, the close button, a click beside the blade and **Cancel** all close it. With unsaved changes, it asks first: **Keep editing** or **Discard**.
- Every change asks first and says that it reaches every project on that machine. A rule needs a trigger, a file pattern or Always apply; otherwise no agent would ever get it.
- A connection that administers something else on the machine (a client token with `admin:team`, `admin:clients` or `admin:nodes`) sees the same list and can open an item to read it: the blade is then read-only and has a **Close** button only. The buttons that change something are disabled and the page says why.
- A connection without any of these has no Global policy section. It reads global rules and skills on the Rules and Skills pages, as before.
- A save names the version you opened. When somebody else changed the item in the meantime, the save is refused, the blade says so and keeps your text, and nothing is overwritten.
- **Who can change global policy** lists the owners and the appointed managers. An owner sees **Appoint as manager** and **Revoke**; everybody else sees the list only.

![Settings, Global policy in ax-admin: the list of global rules and skills, with the filter, the kind tabs and one row per item](/screenshots/ax-admin-detail-global-policy.png)

![A global rule open in the blade: its settings, the Markdown text in colour beside the preview, and Delete, Cancel and Save](/screenshots/ax-admin-detail-global-policy-blade.png)

A command in a rule or skill is coloured in the preview, also in a fence without a language, and the block shows its copy button on hover:

![A global skill open in the blade: a shell command in its preview in colour, with placeholders such as <pr-id>, and the copy button of the block](/screenshots/ax-admin-detail-skill-command.png)

![Settings, Global policy in ax-admin: who may change global rules and skills, with Appoint and Revoke for an owner](/screenshots/ax-admin-detail-global-policy-managers.png)

## Appoint managers from the command line

On the machine itself, the owner appoints and revokes with `ax policy managers`. The CLI acts as the person who owns `~/.ax`, which is an owner, so it needs no sign-in.

![ax policy managers](/screenshots/cli-run-policy-managers.png)

```bash
ax policy managers list            # owners, appointed managers, and who could be appointed
ax policy managers grant dana      # dana may change global rules and skills
ax policy managers revoke dana     # and no longer may
```

`list --json` gives the same as JSON. A member that does not exist, an owner (who already holds the capability) and a read-only member are refused, and nothing is stored. Each change is written to the audit log as `global_policy.manager_granted` or `global_policy.manager_revoked`, with `"via": "cli"`.

![ax policy managers list, and a grant to a member that does not exist being refused](/screenshots/cli-policy-managers.png)

## Two people saving at once

A save or delete names the version that was read (`expected_version`). That version is compared inside the same database transaction as the write, so of two managers who opened the same version only the first save goes through. The second is refused with "changed since it was read (version 2, not 1)", nothing of it is written, and it can read the item again and redo the change.

![A rule opened, with the rules and skills it names](/screenshots/ax-admin-shared-policy-item.png)

## Change other scopes on the Rules and Skills pages

A rule or skill has a scope: project, company, workspace, private user or private project. The Rules and Skills pages of ax-admin list them all. A connection with the admin grant, which counts as an owner, can change every one of them there, not only the project's: open the item and choose **Edit**, or right click its row. The detail names the scope and how far a change reaches, and saving, switching off or deleting asks first.

![The editor of ax-admin on a rule of the private user scope](/screenshots/ax-admin-detail-rule-private-edit.png)

The pages work through `ax_policy_manage`, which only a connection with the admin grant is offered. An appointed manager, whose client token has no admin grant, changes the global level under **Settings › Global policy** as before.

![Users & roles: what a connection may do is decided by the server](/screenshots/ax-admin-page-system-settings-section-users-roles.png)

## Tokens

A client token (`axc_…`) changes global policy only when it carries the scope `admin:global-policy`. That scope can be given only to a client of an owner or of an appointed manager, and it stops working the moment the appointment is revoked. After the member is appointed, tick `admin:global-policy` for the member's client under **Settings → Clients & tokens**.

![Settings > Clients & tokens](/screenshots/ax-admin-page-system-settings-section-clients-tokens.png)

## Command Center

With web sign-in off (see the [Web API reference](/reference/web-api/)), only requests from the computer that runs `ax web` change global rules and skills. With sign-in on, the signed-in member must be an owner or an appointed manager; sitting at the computer does not replace that. A share token is never an identity: it reaches the vault, and changes a global page only from that computer itself (the drive the owner mounted there). This covers saving a global rule or skill, moving one between a project and the global level, deleting a global copy, and writing a page under `global/` in the [vault](/guides/obsidian-vault/). A refused change answers `403` with `"code": "global_policy_forbidden"`.

![ax web --help](/screenshots/cli-help-web.png)

The Command Center is the old interface and gets no new screens. Appoint managers in ax-admin (**Settings → Global policy**), with `ax policy managers`, the remote tool, or the `/api/access/global-policy` endpoints in the [Web API reference](/reference/web-api/#global-policy-managers).

![ax policy managers --help](/screenshots/cli-help-policy-managers.png)

## Remote MCP

`ax_global_policy` is offered to a credential with the admin grant, to a client token that carries `admin:global-policy`, and (to read) to a client token with another admin scope. `describe`, `list`, `get` and `managers.list` read; `save` and `delete` need the capability; `managers.grant` and `managers.revoke` need an owner. Every other credential keeps reading global rules and skills through `ax_rules` and `ax_skill`. See the [MCP server reference](/reference/mcp-server/#global-policy-ax_global_policy).

![Settings > Skills and rules in AX Admin](/screenshots/ax-admin-page-system-settings-section-skills-rules.png)

## Audit

Every change is written to the security audit log of `global.db` with who made it and how it arrived: `global_policy.rule_saved`, `global_policy.rule_deleted`, `global_policy.skill_saved`, `global_policy.skill_deleted`, `global_policy.manager_granted` and `global_policy.manager_revoked`. A refused attempt is recorded as `authorization.denied`. The text of a rule or skill is never written there; its versions are kept in the global revision history.

![~/.ax/config.json with defaults for every project](/screenshots/cli-config-global.png)

A change to a company, workspace or private item from the Rules or Skills page is recorded as `policy_scope.rule_saved`, `policy_scope.rule_enabled`, `policy_scope.rule_disabled`, `policy_scope.rule_deleted` (and the same with `skill`), with the caller, the scope and the project.

![The Rules page with Shared with you closed to one line above the project's own rules](/screenshots/ax-admin-shared-routes-closed.png)

## Upgrading

An existing `global.db` gains one table, `global_policy_managers`, the first time a new `ax` opens it. Nothing else changes: nobody is a manager until an owner appoints one, and existing rules, skills, members and tokens stay as they are.

![A colleague's new agent marked New since your last visit](/screenshots/ax-admin-shared-policy-new.png)
