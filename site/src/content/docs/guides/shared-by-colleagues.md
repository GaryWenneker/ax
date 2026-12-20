---
title: Shared by colleagues
description: Agents, skills and rules that colleagues share reach you three ways, through the repository, a shared global location or a shared ax server, and AX Admin shows them in one overview with where each came from, who shared it, what is new and where two versions clash.
---

What colleagues share reaches you by three routes:

![ax admin connections: the saved connections that ax admin and ax-admin share](/screenshots/cli-help-admin-connections.png)

- **Repository**: a colleague commits an agent, a skill or a rule for Claude Code, GitHub Copilot, Cursor, Codex or ax, and you get it with your next `git pull`.
- **Global**: a shared global location on your computer, for every project: a folder colleagues fill (a synced drive) or a team policy git repository that ax clones under `~/.ax/shared`. See [Shared global locations](#shared-global-locations).
- **Server**: a colleague's or the team's ax server that [AX Admin](/guides/remote-admin/) is connected to. AX Admin pulls its agents, skills and rules and keeps a copy. See [Shared ax servers](#shared-ax-servers).

[AX Admin](/guides/remote-admin/) shows all three on the **Agents**, **Skills** and **Rules** pages under **Shared with you**, with a filter per route and a badge on each item: **Repository**, **Global: &lt;name&gt;** or **Shared by server &lt;name&gt;**. Each item shows who shared it, in which client's format, since when it is new for you, and whether it clashes with another version.

![The New skill modal](/screenshots/ax-admin-page-shared-skills-new.png)

The card sits above the page's own list as one closed line with its counts and conflicts, so the project's own agents, skills and rules come first. **Show shared …** opens it, and the page remembers that per kind. Open, its list scrolls in a box of its own.

![The Rules page with Shared with you closed to one line above the project's own rules](/screenshots/ax-admin-shared-routes-closed.png)

![The Agents page with an agent from the repository, from a shared global location and from a shared ax server](/screenshots/ax-admin-shared-routes-agents.png)

## Which files ax reads

| Client | Agents | Skills | Rules |
|---|---|---|---|
| Claude Code | `.claude/agents/*.md` | `.claude/skills/<name>/SKILL.md` | |
| GitHub Copilot | `.github/agents/*.agent.md` | `.github/skills/<name>/SKILL.md` | `.github/copilot-instructions.md`, `.github/instructions/*.instructions.md` |
| Cursor | `.cursor/agents/*.md` | `.cursor/skills/<name>/SKILL.md` | `.cursor/rules/*.mdc` |
| Codex | `.codex/agents/*.toml` | | `AGENTS.md` |
| ax | `.agents/agents/*.md` | `.agents/skills/<name>/SKILL.md` | `.agents/rules/*.md` / `*.mdc` |

(`.agents` is the default name of ax's folder; `policy.agentsDir` in `ax.json` changes it.)

![ax policy import --from-host copilot --dry-run: a Copilot agent found in .github/agents](/screenshots/cli-policy-import-host.png)

Ax never opens `.ax/policy-private` or `.ax/policy-inactive`, nor any other folder named `policy-private` or `policy-inactive`. Nothing is read through a symbolic link.

![A global rule open](/screenshots/ax-admin-detail-global-policy-blade.png)

## Who shared it

Each item carries:

![The Agents page with an agent open](/screenshots/ax-admin-page-shared-agents.png)

- **Shared by &lt;name&gt;**: the file is committed, and the last commit that changed it is someone else's than your own git user (`git config user.email`). The blade names the date, the commit and its message.
- **Shared by you**: committed, and you changed it last.
- **Personal, not committed**: the file is only on your computer. Your colleagues do not have it.

**New since your last visit** marks what changed after you last opened that page in AX Admin. Your first visit marks nothing.

![A colleague's new agent marked New since your last visit](/screenshots/ax-admin-shared-policy-new.png)

## How the formats map onto ax

Ax shows each file as the ax rule, skill or agent it stands for: a Cursor rule's `globs` and `alwaysApply`, a Copilot instruction's `applyTo`, an agent's `model` and `tools`. A file that does not map one to one is shown **read-only**, with the reason in its blade:

![A proposed rule](/screenshots/ax-admin-page-shared-capture-proposal.png)

- `AGENTS.md` applies to its folder and everything below it, and nested files add to it. An ax rule has no folder inheritance.
- A Codex agent is a TOML profile (model, sandbox, approval policy), not a prompt.
- A Copilot agent with `handoffs` or `mcp-servers`, a Claude Code skill with `allowed-tools`, or any other key ax does not have.

![A colleague's Copilot agent with hand-offs, shown read-only with the reason](/screenshots/ax-admin-shared-policy-item.png)

## Shared global locations

A shared global location holds agents, skills and rules for every project on your computer. Put them in `rules/`, `skills/<name>/SKILL.md` and `agents/` at the top of the location, or in the clients' own folders from the table above. Register one in either of these ways:

![Global rules and skills](/screenshots/ax-admin-detail-global-policy.png)

```sh
ax policy shared add ~/Drive/team-policy --name "Team drive"   # a folder
ax policy shared add git@github.com:acme/ax-policy.git            # a git repository
ax init --shared-policy git@github.com:acme/ax-policy.git        # while setting up a project
ax install --shared-policy ~/Drive/team-policy                    # while installing ax
```

You can also use **Sources** on the **Shared with you** card in AX Admin. You do not type a path there:

![Agents with their definitions](/screenshots/ax-admin-shared-policy-agents.png)

- The blade names your synced drives (Google Drive, OneDrive, Dropbox, iCloud Drive, Box) without reading inside them. **Look for shared folders** then lists, under **Found on this computer**, the folders with rules, skills or agents on those drives and the folders in your home folder whose name says they are shared (`team-policy`, `shared-rules`). macOS may ask once whether AX Admin may read a drive; Desktop, Documents and Downloads are left alone. AX Admin looks a few levels deep, reads folder names only and answers within a few seconds with what it found. **Add** registers a found folder with one click.
- **Browse a synced drive** opens the folder picker on that drive; **Choose a folder…** opens it where you were. Click through, then **Choose this folder**.
- A git address is still pasted into the field; the button then reads **Add repository**.

![Sources finds a folder with rules on a synced Google Drive and adds it with one click](/screenshots/ax-admin-shared-routes-found.png)

- A git repository is cloned into `~/.ax/shared/<id>` and pulled (`--ff-only`) every 15 minutes, or at once with `ax policy shared sync` or **Sync**. Git uses your own credentials: an SSH key or a credential helper. Ax never asks for a password. An address with a password or token in it (`https://user:secret@…`, `?token=…`) is refused, so no secret ends up in the configuration.
- A folder is read where it is.
- The list lives in `~/.ax/shared-sources.json`, which is never part of a project or of git. `ax policy shared list` shows each location with when it was last synced and the last error. When a pull fails, the last copy stays in use. `ax policy shared remove <id>` forgets a location and leaves its files on disk.

Ax never reads `policy-private` or `policy-inactive` in a shared location, nor anything through a symbolic link.

![Sources: a team policy repository, a synced folder and a shared ax server](/screenshots/ax-admin-shared-routes-sources.png)

## Shared ax servers

When AX Admin is connected to a colleague's or the team's ax server (`ax mcp remote serve`, or a hosted ax), you can pull that server's team agents, skills and rules. Open **Sources** and tick the saved connection.

![ax mcp remote serve --help: the server a cloud deploy runs](/screenshots/cli-help-mcp-remote-serve.png)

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

Two files that give the same id a different text, such as a Cursor rule `style` and a Copilot instruction `style.instructions.md`, are a conflict. So is a file whose text differs from the rule, skill or agent ax uses now. The conflicts are counted on the closed **Shared with you** card and sit at the top of the open one, each with a checkbox and **Resolve**.

![Two versions of the rule style in the conflict view](/screenshots/ax-admin-shared-policy-conflict.png)

Across routes, the side marked **In effect** is the one your agents get now. The order is:

![Import agent chats](/screenshots/ax-admin-detail-history-import-agents.png)

1. ax's own policy in the project;
2. the repository, committed before personal;
3. a shared global location;
4. a shared server.

![A project rule and a team repository's rule with the same id; the project's is in effect](/screenshots/ax-admin-shared-routes-conflict.png)

Ax never picks one for you. You settle a conflict in AX Admin, or by editing or removing a file and committing that.

![Settings > Skills and rules in AX Admin](/screenshots/ax-admin-page-system-settings-section-skills-rules.png)

### The diff

**Resolve** opens the conflict as a diff, the way GitHub shows one: the left text and the right text side by side with their line numbers, unchanged lines in between folded behind **Show N unchanged lines**, and the words that differ inside a changed line marked. **Unified** puts the two texts under each other instead; **Wrap lines** turns wrapping off, and the diff then scrolls sideways as well as down. With three or more files you choose which two to compare under **Left** and **Right**.

![The skill deploy side by side: line numbers, changed words marked, a bar above each hunk](/screenshots/ax-admin-conflict-split.png)

![The same conflict as a unified diff](/screenshots/ax-admin-conflict-unified.png)

### Merging line by line

Each changed block (a hunk) has a bar with **Take left**, **Take right**, **Take both** and **Take none**, and each changed line has its own checkbox, as in GitKraken. A line you leave out is struck through. **Merged result** shows the text you are building; **Edit by hand** lets you change it before you save. **All left** and **All right** start again from one side.

![One hunk taken from both sides, one line of the next picked by hand, and the merged result below](/screenshots/ax-admin-conflict-merge.png)

### Keeping and trashing files

Under **Files** you choose per file: **Keep** writes the merged text into that file (its own frontmatter stays as it is), **Trash** moves it to `.ax/trash/policy/` (a skill goes with its whole folder) and **Leave** does nothing. Tick several files to give them the same choice at once. Only files of this project can be kept or trashed; a copy from a shared global location or a server is read-only here. **Save** asks first when a file goes to the trash, then imports the policy again.

![Keep for the Claude Code file, Trash for the Cursor copy](/screenshots/ax-admin-conflict-files.png)

Under **Trash** on the card every trashed file or folder is listed with **Put back**. A path that exists again is left in the trash.

![The trash with the Cursor copy of deploy and Put back](/screenshots/ax-admin-conflict-trash.png)

### Several conflicts at once

Tick conflicts in the list (or all of them) to settle them together: **Keep text in effect** gives every file of this project the text agents use now, **Keep in effect, trash the rest** keeps the file in effect and trashes the others, and **Ignore** hides them without touching a file. An ignored conflict comes back as soon as one of its texts changes; **Ignored** on the card shows them, with **Show again**.

![One conflict selected, with the actions for several at once](/screenshots/ax-admin-conflict-bulk.png)

Ax compares ids and texts. It does not read two rules with different ids to find out whether they contradict each other.

![The Rules page with the list of rules](/screenshots/ax-admin-page-shared-rules.png)

## When ax reads them again

`ax sync` looks at git `HEAD`. When it moved since the last look (a pull, a merge, a checkout), ax:

![ax sync --help](/screenshots/cli-help-sync.png)

1. imports the policy files again when policy lives in the database (`policy.storage: database`), so a colleague's committed ax rule is active without `ax policy index --force` (with file storage that happens on every sync already);
2. reads the clients' folders again and records what is new or changed.

The git hooks ax installs run `ax sync` after a merge and a checkout, so a `git pull` is enough. The **Shared with you** card also reads the folders each time you open the page.

![The Skills page](/screenshots/ax-admin-page-shared-skills.png)

The catalogue of what was seen when is kept in `.ax/shared-policy.json`, next to the project's database; it is never committed.

![~/.ax/config.json with defaults for every project](/screenshots/cli-config-global.png)

## From an agent or a script

`ax_policy_index` with `action: "shared"` returns the same list:

![Rules with their detail pane](/screenshots/ax-admin-shared-policy-rules.png)

- `items`: kind, id, format, path, `route` (`repo`, `global` or `server`), `sourceId`, `sourceName`, `sourceLocation`, `syncedAt`, `sameAsLocal`, `shared`, `byColleague`, `author`, `date`, `commit`, `subject`, `maps`, `readOnlyReason`, `mapped`, `body`, `firstSeen`, `changedAt`.
- `conflicts`: kind, id, `reason` (`same-id` or `overrides-local`), `summary`, and the `sides` with their text, `hash`, `truncated`, `route` and `inEffect`.
- `ignoredConflicts`: the conflicts someone ignored while their texts stayed the same.
- `sources`: the shared global locations.

The other actions:

![Global policy](/screenshots/ax-admin-page-system-settings-section-global-policy.png)

- `external` passes server items in, as AX Admin does.
- `action: "export"` returns a project's rules, skills and enabled agents as files, which is what a shared server answers.
- `action: "adopt"` (`kind`, `id`, and `text`, or `source` with `path`; `overwrite` only after asking) writes an item into the project.
- `action: "resolve"` (`kind`, `id`) settles a conflict: `body` is the merged text, `keep` the project files that get it, `trash` the project files to move to `.ax/trash/policy/`, `ignore` the `hash` of each side to hide it until a text changes, and `unignore: true` to show it again. The answer says what was `written` and `trashed`, and whether the conflict is `resolved`.
- `action: "trash"` lists the trashed batches; `action: "trash-restore"` with `id` puts one back.
- `sources`, `source-add`, `source-remove` and `source-sync` manage the global locations. `source-add` and `source-remove` work only on your own computer, not over remote MCP.

Over [remote MCP](/guides/remote-mcp/) these actions need a key with the admin grant.

![The Rules page with all three routes: the repository, two global locations and a team server](/screenshots/ax-admin-shared-routes-rules.png)
