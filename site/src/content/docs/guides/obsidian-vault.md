---
title: Obsidian Vault
description: Open your ax rules, skills, and memories in Obsidian as normal notes, served straight from ax.db over WebDAV. No note files on disk.
---

`ax web` serves your project's rules, skills, and memories as a WebDAV share at `http://127.0.0.1:7070/dav/`. Mount it on macOS and open it in Obsidian as a vault. You get the normal Obsidian editor, backlinks, search, and graph, and every save goes straight into `ax.db`. Agents see the change on their next `ax_preflight`.

## Open the vault

1. Start the Command Center:

   ```bash
   ax web
   ```

2. In Finder, choose **Go → Connect to Server** (<kbd>⌘K</kbd>), enter `http://127.0.0.1:7070/dav/`, and click **Connect**. Choose **Guest** if Finder asks. The share mounts at `/Volumes/dav`.
3. In Obsidian, choose **Open folder as vault** and pick `/Volumes/dav`.

## What is in the vault

| Path | What it is |
|---|---|
| `rules/<id>.md` | One page per policy rule, with the same frontmatter as a `.agents/rules/*.mdc` file |
| `skills/<name>.md` | One page per skill |
| `memories/<title>.md` | One page per memory, with `id`, `kind`, `tags`, and `files` in the frontmatter |
| `global/rules/<id>.md`, `global/skills/<name>.md` | Your global rules and skills from `~/.ax/global.db`, which apply to every project |
| `DRAFTS.md` | Pages that did not save, and why (read-only) |
| `.obsidian/` | Obsidian's own settings, stored in `ax.db` |

## Editing

- **Save a page** and it goes through the same save path as the Command Center. A policy revision is recorded, and rules and skills stored as files update their `.agents/` file as before.
- **Leave out the frontmatter** and ax keeps the stored frontmatter, replacing only the body.
- **New note** in `rules/`: name it with a kebab-case id (`my-rule.md`) and type the rule. ax creates it with `level: INFO` and the id as its trigger. Edit the frontmatter to change that.
- **New note** in `memories/`: the file name becomes the memory title.
- **Rename** a page to rename the rule, skill, or memory. **Delete** a page to delete it.

### New notes land in `memories/`

A note at the vault root is kept as a plain file and does not become a rule, skill, or memory. So the vault tells Obsidian to file new notes under `memories/` (**Settings → Files and links → Default location for new notes**). This takes effect the next time you open the vault. A setting you already chose is never changed.

### When a save fails

If a page has invalid frontmatter, or its `id` does not match the file name, ax does **not** change the stored rule. Your text is kept as a draft at the same path, so nothing you typed is lost, and `DRAFTS.md` lists the page with the reason. Fix the page and save again; the draft disappears.

## Links

Link rules, skills, and memories to each other the way you link notes in Obsidian:

| You write | Links to |
|---|---|
| `[[pre-pr-check]]` | The rule, skill, or memory with that name |
| `[[skills/pr]]`, `[[rules/english-only]]`, `[[memories/Use SQLite]]` | That exact page, when a name is used in more than one place |
| `[[global/skills/review-loop]]` | A global skill (`global/rules/…` for a global rule) |
| `[[pr\|the PR skill]]`, `[[pr#Steps]]` | The same item, shown with a label or pointing at a heading |

A bare name is looked up in this order: project rule, global skill, project skill, memory, global rule. Links inside code blocks and `inline code` are ignored.

What links do in ax:

- **Agents get the linked items.** When `ax_preflight` delivers a rule, skill, or memory, it also delivers the items that one links to, one hop deep and at most five per turn. A linked rule shows up with the reason `link:rule/<id>`. Disabled or unapproved items are never delivered through a link.
- **The Command Center shows them.** Links in a rule, skill, or memory are clickable and open that item. A link to something that does not exist is shown dimmed, with the tooltip "No rule, skill or memory named …". Under the body, **Linked from** lists every item that links here.
- **Renaming in Obsidian updates links.** The vault turns on Obsidian's *Automatically update internal links*, so renaming a page rewrites the links to it in other pages, and those edits are saved like any other. Renaming in the Command Center or through MCP does not rewrite links.

## Global rules and skills

`global/rules/` and `global/skills/` show the global items from `~/.ax/global.db`. When several projects hold a copy of the same global item, you see the one that wins (the most complete copy).

- **Save** a global page to update it for every project. Invalid frontmatter becomes a draft, just like project pages.
- **New note** in `global/skills/` or `global/rules/` creates a new global item.
- **Delete, rename, and copy are refused** (403) for saved global items, so a slip in one vault cannot remove something every project uses. Delete or rename them in the Command Center. A new note that never saved can still be renamed or deleted.

## Safety

- The vault root and the `rules/`, `skills/`, `memories/`, `global/`, `global/rules/`, and `global/skills/` folders cannot be deleted or moved.
- `/dav` sends no CORS headers, so other websites in your browser cannot read or change it.
- In read-only mode (`AX_WEB_READONLY=1`) and in share sessions, every write returns 403. Share sessions also require the share token, as the rest of the Command Center does.
- A single save is capped at 5 MB.

## Limits

- Changes made elsewhere (an agent through MCP, the Command Center) show up in Obsidian after you reopen the note. A WebDAV mount does not push change events. Changes you make in Obsidian reach ax as soon as Obsidian saves.
- When two editors save the same rule, the last save wins. Earlier versions stay in the rule's revision history.
- Obsidian may resolve an ambiguous bare name differently from ax (for example, a rule and a skill with the same name). Use a path link such as `[[skills/x]]` to be exact.
- A heading link (`[[pr#Steps]]`) still delivers the whole item to agents.
- Code symbols are not pages. Use the [Command Center](/guides/command-center/) graph for code.
