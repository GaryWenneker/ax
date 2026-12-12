---
title: Shared by colleagues
description: Agents, skills and rules that colleagues commit for Claude Code, GitHub Copilot, Cursor, Codex or ax show up in AX Admin after a pull, with who shared them, where they come from, what is new and where two versions clash.
---

When a colleague commits an agent, a skill or a rule to the repository, you get it with your next `git pull`. Ax reads it again by itself, and [AX Admin](/guides/remote-admin/) shows it on the **Agents**, **Skills** and **Rules** pages under **Shared through the repository**: who shared it, in which client's format, since when it is new for you, and whether it clashes with another version.

![The Agents page with agents a colleague shared through the repository](/screenshots/ax-admin-shared-policy-agents.png)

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

## Conflicts

Two files that give the same id a different text, such as a Cursor rule `style` and a Copilot instruction `style.instructions.md`, are a conflict. So is a file whose text differs from the rule, skill or agent ax uses now. **Compare** opens both versions side by side.

![Two versions of the rule style side by side](/screenshots/ax-admin-shared-policy-conflict.png)

Ax never picks one. Keep one by editing or removing the other file and committing that, or change the item in ax.

Ax compares ids and texts. It does not read two rules with different ids to find out whether they contradict each other.

## When ax reads them again

`ax sync` looks at git `HEAD`. When it moved since the last look (a pull, a merge, a checkout), ax:

1. imports the policy files again when policy lives in the database (`policy.storage: database`), so a colleague's committed ax rule is active without `ax policy index --force` (with file storage that happens on every sync already);
2. reads the clients' folders again and records what is new or changed.

The git hooks ax installs run `ax sync` after a merge and a checkout, so a `git pull` is enough. The **Shared through the repository** card also reads the folders each time you open the page.

The catalogue of what was seen when is kept in `.ax/shared-policy.json`, next to the project's database; it is never committed.

## From an agent or a script

`ax_policy_index` with `action: "shared"` returns the same list: `items` (kind, id, format, path, `shared`, `byColleague`, `author`, `date`, `commit`, `subject`, `maps`, `readOnlyReason`, `mapped`, `body`, `firstSeen`, `changedAt`) and `conflicts` (kind, id, `reason` `same-id` or `overrides-local`, `summary`, and the `sides` with their text). It only reads, and is available over [remote MCP](/guides/remote-mcp/) to a key with the admin grant.

![The Rules page with a colleague's Cursor rule and a conflict](/screenshots/ax-admin-shared-policy-rules.png)
