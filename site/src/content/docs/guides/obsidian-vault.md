---
title: Obsidian Vault
description: Open your ax rules, skills, and memories in Obsidian as normal notes, served straight from ax.db over WebDAV. No note files on disk.
---

`ax web` serves your project's rules, skills, and memories as a WebDAV share at `http://127.0.0.1:7070/dav/`. Mount it on macOS and open it in Obsidian as a vault. You get the normal Obsidian editor, backlinks, search, and graph, and every save goes straight into `ax.db`.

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
| `DRAFTS.md` | Pages that did not save, and why (read-only) |
| `.obsidian/` | Obsidian's own settings, stored in `ax.db` |

## Editing

- **Save a page** and it goes through the same save path as the Command Center. A policy revision is recorded, and rules and skills stored as files update their `.agents/` file as before.
- **Leave out the frontmatter** and ax keeps the stored frontmatter, replacing only the body.
- **New note** in `rules/`: name it with a kebab-case id (`my-rule.md`) and type the rule. ax creates it with `level: INFO` and the id as its trigger. Edit the frontmatter to change that.
- **New note** in `memories/`: the file name becomes the memory title.
- **Rename** a page to rename the rule, skill, or memory. **Delete** a page to delete it.

### When a save fails

If a page has invalid frontmatter, or its `id` does not match the file name, ax does **not** change the stored rule. Your text is kept as a draft at the same path, so nothing you typed is lost, and `DRAFTS.md` lists the page with the reason. Fix the page and save again; the draft disappears.

## Safety

- The vault root and the `rules/`, `skills/`, and `memories/` folders cannot be deleted or moved.
- `/dav` sends no CORS headers, so other websites in your browser cannot read or change it.
- In read-only mode (`AX_WEB_READONLY=1`) and in share sessions, every write returns 403. Share sessions also require the share token, as the rest of the Command Center does.
- A single save is capped at 5 MB.

## Limits

- Changes made elsewhere (an agent through MCP, the Command Center) show up in Obsidian after you reopen the note. A WebDAV mount does not push change events.
- When two editors save the same rule, the last save wins. Earlier versions stay in the rule's revision history.
- Code symbols are not pages. Use the [Command Center](/guides/command-center/) graph for code.
