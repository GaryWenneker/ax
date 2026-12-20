---
title: Project memory
description: A short index and one Markdown note per topic in .ax/memory/, kept outside git for one person and shown to the agent in every preflight.
---

Project memory is what every agent in the project should know before it starts: how the project is released, which conventions hold, what was decided. It is plain Markdown in the project's `.ax` folder. That folder is outside git, so the notes are yours, like your history: each person who works in the project has their own.

![ax notes lists the project memory notes and previews the preflight block for a prompt](/screenshots/cli-notes.png)

## What it is

Project memory lives in `.ax/memory/` of the project:

![The Project intelligence page](/screenshots/ax-admin-page-memory-intel.png)

| File | What it holds |
|---|---|
| `MEMORY.md` | The index: one line per note with its topic and description. ax writes it; do not edit it by hand |
| `<topic>.md` | One note per topic, such as `release-flow.md`. Front matter with `description` and `updated`, then the text |

A note looks like this:

![ax recall finds nothing for a Dutch question until the model is on; then it finds the English memory about the SQLite lock](/screenshots/cli-semantic-recall.png)

```markdown
---
description: How this project is released
updated: 2026-12-11
---

Run the Release workflow by hand after CI is green.
Publish the site after each release
```

`.ax/memory/` is not committed: `.ax/.gitignore` keeps it out of git. What the whole team must follow belongs in a [rule or skill](/guides/policy-engine/) under `.agents/`, which git does share.

![ax memory list](/screenshots/cli-run-memory-list.png)

ax 2026.11.0 kept the notes in `.agents/memory/`, inside git. A newer ax moves every note from there into `.ax/memory/` the next time it reads the notes, and removes the old folder. A topic that exists in both places keeps the `.ax` note, with the old text added below it. Commit the removal of `.agents/memory/` so it leaves git too.

![A topic open](/screenshots/ax-admin-page-memory-intel-open.png)

Project memory is not the [memory vault](/guides/memory/). The vault is a database of memories, turns and history on one machine. Project memory is a few short files that you and your agents read and edit.

![The History timeline](/screenshots/ax-admin-page-memory-history.png)

## What an agent gets

Every `ax_preflight` shows the project memory inside `<ax_section name="project_memory">`:

![ax tool recall: counts from a terminal](/screenshots/cli-memory-count.png)

- the index, so the agent knows which notes exist;
- the notes the prompt is about. A note counts when its words appear in the prompt. Words of the topic name count double.

The block holds at most 6000 characters. A note that is about the prompt but does not fit is named, not cut silently:

![Earlier work for a prompt](/screenshots/ax-admin-detail-intel-earlier-work.png)

```text
Also about this prompt, not shown for size: deploy-azure, release-flow
```

The agent can then read such a note with `ax notes show <topic>` or `ax_project_memory` `action: "get"`.

![ax notes show --help](/screenshots/cli-help-notes-show.png)

## CLI

```bash
ax notes
ax notes show release-flow
ax notes set release-flow --description "How this project is released" --body "Run the Release workflow by hand after CI is green."
ax notes append release-flow "Publish the site after each release"
ax notes delete release-flow
ax notes preflight "how do we release?"
```

| Command | Does |
|---|---|
| `ax notes` | List the notes: topic, description and date |
| `ax notes show <topic>` | Print one note |
| `ax notes set <topic> --description "..." --body "..."` | Create or replace a note. Without `--body`, the body is read from standard input |
| `ax notes append <topic> "line"` | Add one line to a note, and create it when it does not exist |
| `ax notes delete <topic>` | Remove a note and its line in the index |
| `ax notes preflight "<prompt>"` | Show the block that `ax_preflight` would add for this prompt |

Every command takes `--json`. See [`ax notes`](/reference/cli/#ax-notes).

![ax notes --help](/screenshots/cli-help-notes.png)

## MCP

`ax_project_memory` does the same over MCP:

![ax remember and ax recall in a terminal](/screenshots/cli-memory.png)

| Field | Meaning |
|---|---|
| `action` | `list`, `get`, `preflight`, `set`, `append` or `delete` |
| `topic` | The note, for `get`, `set`, `append` and `delete` |
| `body` | The text, for `set` and `append` |
| `description` | The one-line description, for `set` |
| `prompt` | The prompt, for `preflight` |

On a [remote server](/guides/remote-mcp/), `set`, `append` and `delete` need memory write access. See [`ax_project_memory`](/reference/mcp-server/#memory-tools).

![ax notes append --help](/screenshots/cli-help-notes-append.png)

## Decisions land in it

A decision you store with a topic is added to that note on its own, as a dated line with its title:

![ax sessions get with a page of three turns and the line that names the next page](/screenshots/cli-sessions-get-pages.png)

```bash
ax remember "Release only from main after CI is green" --kind decision --topic release-flow
```

Over MCP, pass `topic` to `ax_remember`. The decision is kept in the vault as before, and `release-flow.md` gets a line such as `- 2026-12-11: Release only from main after CI is green`.

![Sessions with their calls, next to the Vault and the Call log](/screenshots/ax-admin-hooks-sessions.png)

ax also fills the notes by itself after every turn, for every agent: a directive the user stated, approved specs and rules, and vault decisions with a trigger name, each line ending with its source, such as `(source: session … turn …)` or `(source: spec billing-v2 r3)`. A line without a source or from a draft is never written. See [Project intelligence](/guides/project-intelligence/#how-ax-writes-it).

![A turn in the Vault](/screenshots/ax-admin-detail-vault-turn.png)

## AX Admin

**Persistent Memory → Project memory** (`/memory/notes`) shows the same notes in the browser:

![ax notes list](/screenshots/cli-run-notes-list.png)

- **The numbers** on top: how many notes, their characters, the last update, and a meter of the preflight budget (6,000 characters) that the index alone takes in every preflight. The rest goes to the notes a prompt is about.
- **Notes**: one row per topic with its description, size and last update, and a filter by topic or description. A note that takes more than half the budget has its size marked.
- **Ask the memory**: type a question in the same box (it ends in `?`, or starts with a question word such as *how* or *hoe*). The notes listed are then the ones a preflight with that question picks, computed by ax, not a word filter. With an [answer model](/guides/semantic-search/#answers) on, a short answer sits above them, made only from the lines of those notes: every line cites the note lines it came from as numbered chips, a chip or a source opens the note, and a line the check cannot back with those notes (an invented note, a name or number not in them) is left out and counted. Without a model, or when nothing is left, you get the notes alone; when no note is about the question, it says *Nothing found in the notes*.
- **A note opens in a blade**, its Markdown rendered and its code coloured. **Edit** writes it in the same blade with a coloured Markdown editor; **Delete** asks first (the note is not in git, so it cannot be restored). **New note** opens an empty blade.
- **MEMORY.md**: the index ax writes from the notes, rendered, in a card that opens on a click.
- **What an agent gets**: type a prompt and see the exact project memory block its preflight gets, with a copy button and how much of the budget it takes. Under it, **why these notes**: each note is *shown* (the prompt's words that matched), *left out* (it matches but does not fit in the budget; the block names it so the agent can read it) or *index only* (no word of the prompt is in its topic or description). With an [answer model](/guides/semantic-search/#answers) on, ax's model also says this in words, checked against those same picks: a line it cannot back is left out. `ax_project_memory action=preflight` returns the picks as `picks`.

![AX Admin Project memory: the numbers and budget meter, the notes, MEMORY.md and the preview](/screenshots/ax-admin-page-memory-notes.png)

![AX Admin Project memory: a note in a blade, its Markdown rendered](/screenshots/ax-admin-detail-project-memory-note.png)

![AX Admin Project memory: a question in the notes box, a grounded answer citing note lines above the notes it picks](/screenshots/ax-admin-detail-project-memory-ask.png)

![AX Admin Project memory: what an agent gets for a prompt, and why each note is in or out](/screenshots/ax-admin-detail-project-memory-preview.png)

Editing needs write access on the connection.

![A commit in the Vault](/screenshots/ax-admin-detail-vault-commit.png)

## See also

- [Memory](/guides/memory/) — the vault, turns and history.
- [Project intelligence](/guides/project-intelligence/) — earlier work per topic in every preflight, versioned artifacts and proposed memories.
- [What did I do when?](/guides/memory/#what-did-i-do-when) — history by period, topic, agent, folder and commit.
- [Semantic search](/guides/semantic-search/) — find memories by meaning.
