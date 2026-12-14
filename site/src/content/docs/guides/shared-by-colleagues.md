---
title: Shared by colleagues
description: Agents, skills and rules that colleagues share reach you three ways, through the repository, a shared global location or a shared ax server, and AX Admin shows them in one overview with where each came from, who shared it, what is new and where two versions clash.
---

What colleagues share reaches you by three routes:

- **Repository**: a colleague commits an agent, a skill or a rule for Claude Code, GitHub Copilot, Cursor, Codex or ax, and you get it with your next `git pull`.
- **Global**: a shared global location on your computer, for every project: a folder colleagues fill (a synced drive) or a team policy git repository that ax clones under `~/.ax/shared`. See [Shared global locations](#shared-global-locations).
- **Server**: a colleague's or the team's ax server that [AX Admin](/guides/remote-admin/) is connected to. AX Admin pulls its agents, skills and rules and keeps a copy. See [Shared ax servers](#shared-ax-servers).

[AX Admin](/guides/remote-admin/) shows all three on the **Agents**, **Skills** and **Rules** pages under **Shared with you**, with a filter per route and a badge on each item: **Repository**, **Global: &lt;name&gt;** or **Shared by server &lt;name&gt;**. Each item shows who shared it, in which client's format, since when it is new for you, and whether it clashes with another version.

![The Agents page with an agent from the repository, from a shared global location and from a shared ax server](/screenshots/ax-admin-shared-routes-agents.png)

## Which files ax reads

| Client | Agents | Skills | Rules |
|---|---|---|---|
| Claude Code | `.claude/agents/*.md` | `.claude/skills/<name>/SKILL.md` | |
| GitHub Copilot | `.github/agents/*.agent.md` | | `.github/copilot-instructions.md`, `.github/instructions/*.instructions.md` |
| Cursor | `.cursor/agents/*.md` | `.cursor/skills/<name>/SKILL.md` | `.cursor/rules/*.mdc` |
| Codex | `.codex/agents/*.toml` | | `AGENTS.md` |
| ax | `.agents/agents/*.md` | `.agents/skills/<name>/SKILL.md` | `.agents/rules/*.md` / `*.mdc` |

(`.agents` is the default name of ax's folder; `policy.agentsDir` in `ax.json` changes it.)

Ax never opens `.ax/policy-private` or `.ax/policy-inactive`, nor any other folder named `policy-private` or `policy-inactive`. Nothing is read through a symbolic link.

## Who shared it

Each item carries:

- **Shared by &lt;name&gt;**: the file is committed, and the last commit that changed it is someone else's than your own git user (`git config user.email`). The blade names the date, the commit and its message.
- **Shared by you**: committed, and you changed it last.
- **Personal, not committed**: the file is only on your computer. Your colleagues do not have it.

**New since your last visit** marks what changed after you last opened that page in AX Admin. Your first visit marks nothing.

![A colleague's new agent marked New since your last visit](/screenshots/ax-admin-shared-policy-new.png)

## How the formats map onto ax

Ax shows each file as the ax rule, skill or agent it stands for: a Cursor rule's `globs` and `alwaysApply`, a Copilot instruction's `applyTo`, an agent's `model` and `tools`. A file that does not map one to one is shown **read-only**, with the reason in its blade:

- `AGENTS.md` applies to its folder and everything below it, and nested files add to it. An ax rule has no folder inheritance.
- A Codex agent is a TOML profile (model, sandbox, approval policy), not a prompt.
- A Copilot agent with `handoffs` or `mcp-servers`, a Claude Code skill with `allowed-tools`, or any other key ax does not have.

![A colleague's Copilot agent with hand-offs, shown read-only with the reason](/screenshots/ax-admin-shared-policy-item.png)

## Shared global locations

A shared global location holds agents, skills and rules for every project on your computer. Put them in `rules/`, `skills/<name>/SKILL.md` and `agents/` at the top of the location, or in the clients' own folders from the table above. Register one in either of these ways:

```sh
ax policy shared add ~/Drive/team-policy --name "Team drive"   # a folder
ax policy shared add git@github.com:acme/ax-policy.git            # a git repository
ax init --shared-policy git@github.com:acme/ax-policy.git        # while setting up a project
ax install --shared-policy ~/Drive/team-policy                    # while installing ax
```

You can also use **Sources** on the **Shared with you** card in AX Admin.

- A git repository is cloned into `~/.ax/shared/<id>` and pulled (`--ff-only`) every 15 minutes, or at once with `ax policy shared sync` or **Sync**. Git uses your own credentials: an SSH key or a credential helper. Ax never asks for a password. An address with a password or token in it (`https://user:secret@…`, `?token=…`) is refused, so no secret ends up in the configuration.
- A folder is read where it is.
- The list lives in `~/.ax/shared-sources.json`, which is never part of a project or of git. `ax policy shared list` shows each location with when it was last synced and the last error. When a pull fails, the last copy stays in use. `ax policy shared remove <id>` forgets a location and leaves its files on disk.

Ax never reads `policy-private` or `policy-inactive` in a shared location, nor anything through a symbolic link.

![Sources: a team policy repository, a synced folder and a shared ax server](/screenshots/ax-admin-shared-routes-sources.png)

## Shared ax servers

When AX Admin is connected to a colleague's or the team's ax server (`ax mcp remote serve`, or a hosted ax), you can pull that server's team agents, skills and rules. Open **Sources** and tick the saved connection.

- AX Admin calls `ax_policy_index` with `action: "export"` once when you tick it, every 15 minutes after that, and when you choose **Sync**. That one call needs the admin grant on that server.
- The result is kept in AX Admin's own folder (`shared-cache/`). When the server is unreachable, AX Admin goes on showing the last copy and shows the error next to **Synced …**. The key stays in your system's credential store and is never written to these files.
- What is pulled is read-only. An item whose text is the same as what your project already uses is not listed again.
- The connection AX Admin is looking at now cannot be ticked. Its policy is your own, not shared by a server.

## Adopting an item

An item from a shared global location or a server is read-only until you **adopt** it. Adopting writes it into the project's team folder (`.agents/rules/<id>.mdc`, `.agents/skills/<id>/SKILL.md` or `.agents/agents/<id>.md`) and imports it, so it is in use at once and ready to commit.

![A team server's agent in its blade, with Adopt into this project](/screenshots/ax-admin-shared-routes-item.png)

When the project already has a file with that name and another text, AX Admin asks before it replaces it. Ax never overwrites a local file without asking, and never writes into `.ax/policy-private` or `.ax/policy-inactive`.

![Adopting a global rule whose id the project already has asks first](/screenshots/ax-admin-shared-routes-replace.png)

## Conflicts

Two files that give the same id a different text, such as a Cursor rule `style` and a Copilot instruction `style.instructions.md`, are a conflict. So is a file whose text differs from the rule, skill or agent ax uses now. **Compare** opens both versions side by side.

![Two versions of the rule style side by side](/screenshots/ax-admin-shared-policy-conflict.png)

Across routes, the side marked **In effect** is the one your agents get now. The order is:

1. ax's own policy in the project;
2. the repository, committed before personal;
3. a shared global location;
4. a shared server.

![A project rule and a team repository's rule with the same id; the project's is in effect](/screenshots/ax-admin-shared-routes-conflict.png)

Ax never picks one for you. Keep one by editing or removing the other file and committing that, or change the item in ax.

Ax compares ids and texts. It does not read two rules with different ids to find out whether they contradict each other.

## When ax reads them again

`ax sync` looks at git `HEAD`. When it moved since the last look (a pull, a merge, a checkout), ax:

1. imports the policy files again when policy lives in the database (`policy.storage: database`), so a colleague's committed ax rule is active without `ax policy index --force` (with file storage that happens on every sync already);
2. reads the clients' folders again and records what is new or changed.

The git hooks ax installs run `ax sync` after a merge and a checkout, so a `git pull` is enough. The **Shared with you** card also reads the folders each time you open the page.

The catalogue of what was seen when is kept in `.ax/shared-policy.json`, next to the project's database; it is never committed.

## From an agent or a script

`ax_policy_index` with `action: "shared"` returns the same list:

- `items`: kind, id, format, path, `route` (`repo`, `global` or `server`), `sourceId`, `sourceName`, `sourceLocation`, `syncedAt`, `sameAsLocal`, `shared`, `byColleague`, `author`, `date`, `commit`, `subject`, `maps`, `readOnlyReason`, `mapped`, `body`, `firstSeen`, `changedAt`.
- `conflicts`: kind, id, `reason` (`same-id` or `overrides-local`), `summary`, and the `sides` with their text, `route` and `inEffect`.
- `sources`: the shared global locations.

The other actions:

- `external` passes server items in, as AX Admin does.
- `action: "export"` returns a project's rules, skills and enabled agents as files, which is what a shared server answers.
- `action: "adopt"` (`kind`, `id`, and `text`, or `source` with `path`; `overwrite` only after asking) writes an item into the project.
- `sources`, `source-add`, `source-remove` and `source-sync` manage the global locations. `source-add` and `source-remove` work only on your own computer, not over remote MCP.

Over [remote MCP](/guides/remote-mcp/) these actions need a key with the admin grant.

![The Rules page with all three routes: the repository, two global locations and a team server](/screenshots/ax-admin-shared-routes-rules.png)
