---
title: Indexing a Project
description: Full index, incremental sync, and the file watcher.
---

## Initialize and index

```bash
cd your-project
ax init      # creates .ax/ and builds the full graph — one step
```

`ax init` creates the local `.ax/` directory and builds the full graph in the same step — one command, done. Re-running `ax init` on an already-initialized project runs an incremental sync instead of a full re-index. From here the graph [stays fresh automatically](#stay-fresh-automatically).

![ax init --help](/screenshots/cli-help-init.png)

## Full vs. incremental

![ax-admin: Index & sync](/screenshots/ax-admin-page-system-operations.png)

```bash
ax index           # full index of the whole project
ax index --force   # re-index from scratch
ax sync            # incremental — only changed files
```

`sync` is fast because it only reparses what changed — it's what the file watcher runs for you on every edit (see [Stay fresh automatically](#stay-fresh-automatically)). Reference resolution is scoped the same way: only unresolved references from changed files are processed, not the entire project backlog. A full `ax index` still resolves everything. You rarely need to run `ax sync` by hand.

![ax sync --help](/screenshots/cli-help-sync.png)

The project-wide passes are scoped too. An incremental sync rescans Markdown and other docs only when a changed file is a doc, and API contracts only when a changed file is a `.proto`, `.graphql`/`.gql`, YAML or JSON file. Links from docs to code in a re-parsed file are kept. A new symbol that an unchanged doc already mentions is linked when that doc changes or on the next full `ax index`. An incremental sync runs SQLite `PRAGMA optimize` instead of a full `ANALYZE`, and the resolution totals in `ax status` come from the last full index.

![ax index --help](/screenshots/cli-help-index.png)

When an ax upgrade changes how files are extracted, the first `ax sync` after it runs a full index instead, so old and new rows never mix. That run records no changed symbols in the memory archive, because a symbol can differ there without an edit. Node ids are a fixed BLAKE3 hash of the file path and the symbol's qualified name, so the same symbol keeps its id across ax builds and Rust toolchains; the upgrade that introduced this hash re-indexes once and gives every node a new id.

![A folder that was never initialized: Not initialized, with Initialize instead of Start](/screenshots/ax-admin-init-not-initialized.png)

## Stay fresh automatically

**You don't need to run `ax sync` by hand during an agent session.** When your agent (Claude Code, Cursor, Codex, opencode, Hermes, Gemini, Antigravity, Kiro) launches `ax serve --mcp`, three layers cooperate to keep the index in step with your code — and to never give the agent a quiet wrong answer in the small window between an edit and the next sync.

![ax serve --help](/screenshots/cli-help-serve.png)

### 1. File watcher with debounced auto-sync (always on)

`ax serve --mcp` and Remote MCP (`ax mcp remote serve`) start the same Ax Sync file watcher automatically. A Remote MCP server watches only its explicitly registered projects.

![ax mcp remote serve --help: the server a cloud deploy runs](/screenshots/cli-help-mcp-remote-serve.png)

The native watcher (FSEvents on macOS, inotify on Linux, ReadDirectoryChangesW on Windows) captures source-file create / modify / delete events. A debounce timer collapses bursts of edits into a single sync. Startup also reconciles edits made while the service was stopped; no separate `ax sync` command is required.

![ax mcp remote init without flags writes .ax/remote-mcp.json and prints the key once and the serve command](/screenshots/cli-remote-init-defaults.png)

```
agent writes src/Widget.ts
  → watcher fires (event delivery: typically <100ms)
  → 2000ms debounce
  → sync runs; Widget.ts's nodes + edges are in the index
  → next agent query sees it
```

**Tunable**: `AX_WATCH_DEBOUNCE_MS` overrides the default 2000ms, clamped to `[100ms, 60s]`. Useful when a build step or formatter writes many files in a tight burst — bump it to `5000` or `10000` so the watcher coalesces them into one sync.

![A file open](/screenshots/ax-admin-page-code-files-file.png)

The watcher skips the paths Git ignores: every `.gitignore` from the project root down to the file's folder (a deeper file wins, `!pattern` re-includes, but like Git it never brings back a file inside an ignored folder), `.git/info/exclude` and your global excludes file. Each `.gitignore` is read once and read again only after it changes.

![~/.ax/config.json with defaults for every project](/screenshots/cli-config-global.png)

When the operating system drops events (an inotify queue overflow, a low `fs.inotify.max_user_watches`, or FSEvents asking for a rescan), the pending list can no longer name every changed file. The watcher then marks itself degraded, logs the reason, and runs one full `ax sync`, which compares content hashes and so finds whatever was missed. A successful catch-up clears the degraded state. A failed one is retried after a wait: the watch debounce window (`AX_WATCH_DEBOUNCE_MS`, 2 seconds by default), doubled after each failure in a row, at most 5 minutes.

![Synced events](/screenshots/ax-admin-page-system-offline-tab-synced.png)

If an auto-sync fails, for example because another process holds the index lock, its files stay pending and are retried after one more debounce window. A file saved again while its sync is running stays pending and is synced again.

![Keep one file, trash the other](/screenshots/ax-admin-conflict-files.png)

### 2. Per-file staleness banner — covers the debounce window

The watcher debounce introduces a small window (typically 2s) where a freshly-edited file is on disk but not yet in the index. ax closes that window with a per-file staleness banner: if any MCP tool response would reference a file that's currently pending re-index, the response prepends a `⚠️` banner naming the stale file:

![ax mcp remote init --help: the configuration and the first API key](/screenshots/cli-help-mcp-remote-init.png)

```
⚠️ Some files referenced below were edited since the last index sync —
their ax entries may be stale:
  - src/Widget.ts (edited 800ms ago, pending sync)
For accurate content of those specific files, Read them directly.
The rest of this response is fresh.

## Code Context
…
```

Agents read this and follow up with a direct `Read` on the named file — validated end-to-end with Claude Code, where the agent literally says "Reading the file directly for the live content" before opening it. So even during the 2-second debounce window, the agent never gets a silent wrong answer.

![ax offload status: the offload section of that file](/screenshots/cli-offload-status.png)

Pending files **not** referenced by the response surface as a small footer instead (`(Note: N file(s) elsewhere in this project are pending index sync but were not referenced above: …)`). Either way, the signal is explicit.

![Everything stays in .ax/ in the project](/screenshots/cli-init-files.png)

### 3. Connect-time catch-up — covers gaps when the MCP server wasn't running

When your editor / agent (re)connects to the MCP server, the first tool call starts a fast filesystem-based reconciliation (a `(size, mtime)` stat pre-filter, then a content hash on the rest) in the background, and fills an empty memory vault from git history. The first call is answered right away and does not wait for it. So files changed while no MCP server was running — a `git pull` from the terminal, an edit from another editor, an agent that finished and exited — are caught up automatically at the start of the next session.

![Files changed yesterday](/screenshots/ax-admin-detail-history-files.png)

While that catch-up runs, `ax_status` ends with `### Catch-up sync: in progress` and its JSON has `"catchUp": "running"`. It runs once per project in a server process, however many sessions connect. An `ax_sync` or `ax_index` call made while it runs waits for it to finish first. Remote MCP sessions start no catch-up of their own: the remote server syncs each registered project once when it starts and then keeps it current with its file watcher.

![A project ax.json with its own settings](/screenshots/cli-config-project.png)

### Verify what the watcher sees

`ax_status` exposes the pending set first-class — useful for an agent asking "is the index caught up?" in one call:

![Settings > Status: the version of ax and the interface](/screenshots/ax-admin-page-system-settings-section-status.png)

```
ax_status →
  ## ax Status
  …
  ### Pending sync:
  - src/Widget.ts (edited 1200ms ago)
```

If `### Pending sync:` isn't in the response, nothing is in flight.

![ax global sync --help](/screenshots/cli-help-global-sync.png)

### When manual `ax sync` makes sense

Almost never. The edge cases:

![ax mcp remote serve in a folder without a configuration names the places it looked and suggests ax mcp remote init](/screenshots/cli-remote-serve-no-config.png)

- **The watcher is disabled.** Sandboxes that block local fs watchers, or the daemon is not running (check with `ax daemon status`). In those cases `ax sync` is the manual fallback.
- **Pre-flight before a CI run.** If you're scripting against the index outside an agent session, a single `ax sync` at the start of the script guarantees the index reflects the current working tree.

Otherwise: just use it. The watcher + banner + connect-sync covers the AI-assisted workflow end-to-end. If files are missed after the debounce window, [open an issue](https://github.com/GaryWenneker/ax/issues) with a reproduction.

![Extras ticked: rules and skills open their profiles](/screenshots/ax-admin-init-extras.png)

## Check status

![ax status in a terminal](/screenshots/cli-status.png)

![ax-admin: the Stats page](/screenshots/ax-admin-page-activity-stats.png)

```bash
ax status
```

Reports node/edge/file counts, the active SQLite backend, and the journal mode. In an agent session, the MCP-side `ax_status` additionally surfaces the `### Pending sync:` block described above.

![ax daemon status](/screenshots/cli-run-daemon-status.png)

In [ax-admin](/guides/remote-admin/), the **Status** page shows the index statistics, freshness and cache counts of the connected environment. With the admin grant, its **Operations** page runs a sync or a full index rebuild there.

![ax-admin — sync and rebuild index on a connected environment](/screenshots/ax-admin-operations.png)

## Documentation files

In addition to source code, ax indexes documentation files as `Doc` nodes:

![Files changed in a chat](/screenshots/ax-admin-detail-history-chat-files.png)

| Category | Extensions | Parsing |
|---|---|---|
| Markdown | `.md`, `.mdx` | Full — title, outline, links, inline `` `symbol` `` mentions → code edges |
| Office | `.docx`, `.doc`, `.xlsx`, `.xls`, `.pptx`, `.ppt`, `.odt`, `.ods`, `.odp`, `.pages`, `.numbers`, `.keynote` | Opaque — presence only |
| PDF | `.pdf` | Opaque — presence only |
| Other opaque | `.csv`, `.tsv`, `.rtf`, `.txt`, `.tex`, `.epub`, `.json`, `.xml`, `.html`, `.htm` | Opaque — presence only |

Doc counts by extension appear automatically in every `ax_preflight` response (`<ax_index>` block) and in `ax status` / `ax_status` output (`stats.docsByExtension` in JSON). The HTML file from `ax export graph-html` draws doc nodes as squares next to the code.

![ax status --help](/screenshots/cli-help-status.png)

## What gets indexed (source code)

![ax files in a terminal](/screenshots/cli-files.png)

![ax-admin: the Files page](/screenshots/ax-admin-page-code-files.png)

Every file whose extension maps to a [supported language](/reference/languages/), minus dependency/build directories excluded by default (`node_modules`, `vendor`, `dist`, …), anything your `.gitignore` excludes, and files over 1 MB. See [Configuration](/getting-started/configuration/).

![ax files: the files in the graph](/screenshots/cli-files-list.png)

`ax files` lists the indexed files. In [ax-admin](/guides/remote-admin/), the **Files** page shows them for the connected environment; it needs the admin grant. The [headless ax](/guides/headless-ax/#languages) links only the core grammars by default: files in the other languages are listed but get no symbols.

![ax files --help](/screenshots/cli-help-files.png)
