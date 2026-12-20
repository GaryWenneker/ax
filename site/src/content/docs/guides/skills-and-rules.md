---
title: Optional skills and rules
description: Choose which bundled skills and rules a project or machine uses. Clean by default, reversible, and never deletes your own changes.
---

ax ships a catalog of skills and rules (TDD, systematic debugging, UTF-8 without BOM, Kubernetes safety, the review loop, and more). They are **optional content**. ax itself (the index, preflight, memory, specs, the MCP server and the IDE bootstrap files) works without any of them.

![A rule opened, with the rules and skills it names](/screenshots/ax-admin-shared-policy-item.png)

A new project starts **clean**: no bundled skill or rule is written until you choose it. You can change the choice at any time, and every change can be undone.

![The New skill modal](/screenshots/ax-admin-page-shared-skills-new.png)

## Profiles

![ax policy skills in a terminal](/screenshots/cli-policy-skills.png)

| Profile | What it enables |
|---|---|
| `clean` | Nothing. The default for a new project and a new machine. |
| `recommended` | What `ax init --with policy` enables without a terminal. A small maintained selection: `explore-before-grep`, `mcp-callmcp-shape`, `prefer-mcp-ops`, `subagents`, `utf8-no-bom`, `generated-files`, `policy-capture` (rules) and `startup`, `subagents`, `systematic-debugging`, `tdd`, `design-first` (skills). On a machine: `review-loop` and `pr-review-comments`. |
| `full` | Every bundled skill and rule. |
| `custom` | Your own pick. Any change by id makes the selection custom. |
| `existing` | Keep what is there. An install from before profiles migrates to this. |

## Choose during `ax init`

`ax init` installs only what ax needs to run through MCP or the CLI. Rules and skills are an **extra**: on a terminal a new project is asked *Add extras?*, and the answer defaults to no. Only when you say yes and tick **Rules and skills** do you get the profile picker; **Custom** opens a checklist grouped by kind and category (arrow keys or j/k, space toggles, `a` all, `n` none, `g` the whole group, `/` find, enter confirms). Before anything is written you see the plan and confirm it. Items another item needs are added for you and listed. See [`ax init`](/reference/cli/#ax-init-path) for the MCP-or-CLI choice and the other extras.

![ax init --help](/screenshots/cli-help-init.png)

Without a terminal, or with `--non-interactive`, a new project is clean. `--with policy` asks for the `recommended` profile; `--profile`, `--select` and `--import` choose up front and count as choosing rules and skills:

![Global rules and skills](/screenshots/ax-admin-detail-global-policy.png)

```bash
ax init --with policy
ax init --clean
ax init --profile recommended
ax init --profile recommended --select kubernetes-safety,docker-images
ax init --select startup,tdd --non-interactive
ax init --import team-selection.json
```

Running `ax init` again in an existing project keeps its selection (and all memories, sessions, specs and other data). Pass `--profile` or `--select` to change it there and then, or use `ax configure`.

![ax configure --help](/screenshots/cli-help-configure.png)

## Change it later

```bash
ax configure                       # the same picker, for an existing project
ax configure --profile full --dry-run
ax configure --enable tdd --disable kubernetes-safety --yes
ax configure --export team-selection.json
ax configure --import team-selection.json

ax skills list                     # [x] enabled  [-] off  [ ] never selected  [!] enabled, file deleted
ax rules list --disabled --json
ax skills enable systematic-debugging tdd
ax rules disable utf8-no-bom
ax rules disable --all
```

Every command works without a terminal and has `--json` and `--dry-run`. `--machine` works on this machine's `~/.ax/global_policy` (and `~/.cursor/skills` when Cursor is installed) instead of a project; machine skills that ax also keeps in `~/.ax/global.db` follow the same choice.

![ax policy import --from-host copilot --dry-run: a Copilot agent found in .github/agents](/screenshots/cli-policy-import-host.png)

An id may be bare (`startup`) or prefixed (`skill:startup`, `rule:subagents`). `subagents` is both a rule and a skill, so `ax configure` needs the prefix for it; `ax skills` and `ax rules` know the kind already.

![ax rules --help](/screenshots/cli-help-rules.png)

## What happens to the files

| You do | ax does |
|---|---|
| Enable an item | Writes its files under `.agents/` (or your policy folder), records their hashes in `.ax/seeding.lock.json`, re-indexes once. |
| Switch off an item ax wrote and you never changed | Removes its files. Enabling it again writes them again. |
| Switch off an item you changed | Moves your version to `.ax/policy-inactive/` with `enabled: false`. It is never loaded there. Enabling it again brings your version back, unchanged. |
| Delete an enabled item's file yourself | ax leaves it deleted (`ax skills list` shows `[!]`) until you enable it again explicitly. |
| Write your own rule or skill | ax never touches it, even with the same id as a bundled item, unless you switch that bundled item on or off yourself. |

A file ax wrote and nobody changed since gets the newer bundled text when ax is upgraded. A file you changed is never overwritten.

![A colleague's new agent marked New since your last visit](/screenshots/ax-admin-shared-policy-new.png)

The selection is stored in `ax.json` under `policy.seeding` (machine: `~/.ax/config.json`) and is written first, atomically; the files then follow it. An apply that was interrupted is finished by the next `ax init` or `ax configure`. Two processes changing the same project wait for each other.

![ax policy managers: who may change policy](/screenshots/cli-policy-managers.png)

## Disabled means gone from context

A switched-off item is not in preflight, `ax_rules`, `ax_skill` or the agent's context: its file is not in the policy folder, so it is not indexed. The IDE bootstrap files mention `ax_skill("startup")` as a fallback; when the startup skill is off, that call returns a short core notice instead of an error.

![ax policy rules: the rules from a terminal](/screenshots/cli-policy-rules.png)

## Dependencies

Some items need others (for example the machine rule `old-coder-mandatory` needs the `old-coder` skill). Enabling the first alone is refused with the reason; `--with-deps` adds what it needs. Switching off something another enabled item needs is refused too; `--cascade` switches off the dependants as well. The picker always adds dependencies and lists them in the review. Dependency cycles are reported and never applied.

![Policy review with change classification and readable content](/screenshots/cc-policy-review-desktop-chrome.png)

## Replication and teams

A replica never brings back a bundled rule or skill that this project switched off. Your own rules and skills replicate as before. To share a selection, export it and commit the file, or import it in each project:

![Settings > Skills and rules in AX Admin](/screenshots/ax-admin-page-system-settings-section-skills-rules.png)

```bash
ax configure --export .ax/skills-and-rules.json
ax init --import .ax/skills-and-rules.json
```

## ax-admin and MCP

ax-admin shows the same list under **Settings → Skills & rules**, with profiles, a filter, export and import, and a review of every change before it is applied. It uses the `ax_seeding` MCP tool, which agents and scripts can call too (see [MCP server](/reference/mcp-server/#optional-skills-and-rules-ax_seeding)).

![ax skills list](/screenshots/cli-run-skills-list.png)

## Upgrading from an earlier ax

The first time a newer ax meets an existing project or machine it records what is there as the selection: every bundled item whose file exists is enabled, one in `.ax/policy-inactive/` or recorded as removed is off, and the rest stay unselected. The profile reads `existing`. No file changes, and running it again changes nothing.

![ax rules list](/screenshots/cli-run-rules-list.png)

Files written by an earlier ax have no hash in the lock yet. If their text differs from today's bundled version they count as changed: they are never overwritten, and switching them off keeps them in `.ax/policy-inactive/` rather than deleting them. To take today's bundled version of such an item, delete its file and run `ax skills enable <id>` (or `ax rules enable <id>`).

![ax skills enable --help](/screenshots/cli-help-skills-enable.png)
