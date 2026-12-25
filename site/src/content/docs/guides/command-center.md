---
title: Command Center
description: Local web UI for policy, memory, the code graph, MCP logging, and savings.
banner:
  content: |
    This page describes part of the full ax, which is no longer released. <a href="/guides/phase-out/">ax-admin is the visual interface</a>.
---

ax ships a **Command Center** (`ax web`) — a local web UI for policy (rules, skills, memory), the code graph, MCP logging and savings, with CLI quality gates and optional draft PRs (Azure DevOps or GitHub). The API answers the browser that loaded it. Another website cannot read it.

![ax web --help](/screenshots/cli-help-web.png)

Follow the [page-by-page walkthrough](/guides/command-center-walkthrough/) for every page and Settings group.

![Settings > This browser: theme, accent and mode](/screenshots/ax-admin-page-system-settings-section-this-browser.png)

## On a phone or tablet

Below 900 pixels, open the hamburger menu for a navigation drawer. Tap **Filters** for page searches and filters, or **Sort and filter** for loaded-row column controls. Sheets retain your selections after **Done**; **Close**, Escape or tapping the backdrop dismisses them. On narrow phones, the header search icon opens **Search**.

![A search result opened as a symbol](/screenshots/ax-admin-page-code-search-open.png)

Lists stack their metadata and keep row actions visible for touch. Selecting a node, memory, policy item, file, log event or quality entry opens its details across the screen. Close the panel to return to the list. **Graph controls** opens search, kind, community, density and export options; **Graph settings** opens the graph display settings.

![Settings > Knowledge export](/screenshots/ax-admin-page-system-settings-section-knowledge-export.png)

Settings shows the current section in a selector. Tap it to open **Settings sections**, filter the list if needed, then choose a section. Forms and status panels use scrollable sheets with reachable footer actions. Appearance and saved column widths remain browser-local; mobile layouts do not overwrite desktop widths.

![Settings > Status: the version of ax and the interface](/screenshots/ax-admin-page-system-settings-section-status.png)

In **Savings**, **Period** opens the time-range controls. **Review** uses a filter sheet and an **Inspect content and source** sheet for current/incoming comparisons. Full-page Markdown editors offer **Markdown** and **Preview** tabs on mobile so each view has the full screen width; switching tabs preserves the draft.

![Settings on a phone](/screenshots/cc-mobile-settings.png)

![Page filters in a mobile sheet](/screenshots/cc-mobile-filters.png)

![Node details on a phone](/screenshots/cc-mobile-details.png)

![Review comparisons in a sheet](/screenshots/cc-mobile-review-details.png)

![A full-width mobile editor](/screenshots/cc-mobile-editor.png)

These screenshots use the compiled UI and public synthetic data. They demonstrate layout and controls, not a production deployment or measured activity.

![A session opened from the call log](/screenshots/ax-admin-page-activity-logs-open.png)

Run it after `ax init`; configuration lives in `.ax/ship.toml` (seeded automatically on init when missing).

![ax init --help](/screenshots/cli-help-init.png)

Page headers and filters share compact spacing so more rows fit on screen. Rules, Skills, Memory and shared lists adapt to the width of their panel: wide rows place names, descriptions and tags together; smaller panels stack readable metadata with labels and wrap instead of forcing horizontal scrolling. Hover a shortened description or tag to see its full value, or open the item for complete content. Focused fields and keyboard controls use a soft accent glow; system high-contrast mode retains a thin focus outline. Savings metrics use equal label rows and aligned numeric values, adapting to smaller screens.

![Settings > Skills and rules in AX Admin](/screenshots/ax-admin-page-system-settings-section-skills-rules.png)

The header and sidebar use the public homepage’s Archivo/lime wordmark. Click either logo to return to the admin homepage. Quality Gates has been removed from the UI and navigation; old `/ship` and `#ship` bookmarks return to **Stats**. CLI quality gates and Settings configuration remain available.

![Settings > Ship](/screenshots/ax-admin-page-system-settings-section-ship.png)

In **Settings → Appearance**, choose **Light** or **Dark**, then **Lime**, **Blue**, **Teal**, **Violet**, **Orange** or **Rose**. Lime is the default and matches the website in Dark. Each color uses a darker shade in Light and a brighter shade in Dark. The browser remembers your choice; header/footer backgrounds and semantic error/warning colors keep their existing meaning.

![Light/Dark and accent color controls](/screenshots/cc-accent-colors.png)

In **Policy → Review**, filter by type and effect, inspect current and incoming content, then select individual or filtered items. **Approve selected**, **Reject selected**, and **Approve filtered type** show a confirmation of the affected items. New items add policy; duplicates match existing content and settings; replacements save a differing version. Comparisons include database-backed policies. Changes since inspection stop the decision and require a refresh. Bulk processing stops on failure and keeps unprocessed items in the queue. When an import did not record its originating peer, the screen says so. This queue reviews policy imports; graph, memory and logging replication runs separately.

![Policy review with change classification and readable content](/screenshots/cc-policy-review-desktop-chrome.png)

![Current and incoming policy content](/screenshots/cc-policy-review-detail.png)

Prefer a native GPU window instead of the browser? Use `ax desktop` — see the [Desktop Client](/guides/desktop-client/) guide (same `/api` surface with an embedded `ax-web` server).

![ax desktop --help](/screenshots/cli-help-desktop.png)

Embedding Command Center in an IDE webview? Append `?embed=1` to hide the browser titlebar.

![Settings > Command Center sign-ins](/screenshots/ax-admin-page-system-settings-section-command-center-sign-ins.png)

Each full page load and hard refresh plays a short green edge glow (Green Vessel) with a startup chime. The overlay is removed when that animation ends, so the dashboard is usable again. Moving between pages inside the app does not replay it. `prefers-reduced-motion: reduce` skips the glow. If the browser blocks the chime until a gesture, the first click or key plays it.

![Compact Rules rows on a wide screen](/screenshots/cc-policy-rules-dark.png)

![Memory metadata wraps on a narrow screen](/screenshots/cc-memory-vault-dark-mobile.png)

![Soft accent focus glow](/screenshots/cc-focus-glow-dark.png)

### Adjust list columns

Drag the divider beside a column heading to change that column's width. Use Left/Right arrow keys when the divider has keyboard focus. Widths are remembered in this browser per page and column layout. Double-click a divider or press Home to return to automatic widths.

![The impact of a change](/screenshots/ax-admin-page-code-symbol-tab-impact.png)

Click a heading to cycle through ascending, descending and original order. Open the heading's filter icon to match text in that column; multiple column filters intersect. **Columns** provides the same sort/filter controls on narrow screens and **Reset columns** clears the column settings. These controls sort and filter **loaded rows**, alongside the page's existing server filters and pagination; they do not search unseen pages. Action columns keep their existing controls.

![Users & roles: what a connection may do is decided by the server](/screenshots/ax-admin-page-system-settings-section-users-roles.png)

The shared controls apply to Rules, Skills, Memory, code lists, Logging, Review, Savings, Prices, Stats, plugin tables and policy-package previews. Policy groups retain their groups. Single links, graph edges and prose cards remain compact links/cards. Logging keeps the event headline and direction details together, with separate Time and Context columns. Incoming events honor active column sorting/filtering, and keyboard navigation follows the visible order. Opening an event still shows its full payload and call steps.

![Logging event, time and context columns](/screenshots/cc-logging-columns.png)

![Logging cards on a narrow screen](/screenshots/cc-logging-columns-mobile.png)

## Azure Portal appearance

Open **Settings → Appearance** and choose **Light** or **Dark**. The selection is saved in this browser. Both modes apply across pages, editors, Logging, quality panels and dialogs. The header search opens pages or searches code; Settings has its own grouped, filterable navigation.

![Logging with one header and compact filters](/screenshots/cc-logging-dark.png)

Action rows have a clear gap from their explanatory text. Single-choice dropdowns use the same theme-colored chevron and reserve space for it; keyboard and touch selection remain native.

![Local MCP controls with consistent spacing and dropdown chevron](/screenshots/cc-settings-remote-dark.png)

![Dark appearance and accent selection](/screenshots/cc-settings-appearance-dark.png)

![Azure Portal Dark — code graph](/screenshots/cc-graph-dark.png)

The screenshots use synthetic public example data, not a real team's activity or measured savings.

![A task's blade: decisions, Move, durable task and thread](/screenshots/ax-admin-page-activity-bridge-task.png)

## Quick start

```bash
ax init                          # creates .ax/ship.toml if missing
# Edit .ax/ship.toml — set org/project/repo_id for your AzDO repo

ax ship --evaluate               # one-shot quality gate (index → diff → TIA → tests → policy)
ax ship --ci                     # headless CI: JSON on stdout, exit 1 if gate failed
ax ship --evaluate --auto-commit --revert-on-fail  # opt-in checkpoint for this run only
ax ship --watch --port 7070      # dashboard + git watcher at http://localhost:7070
ax ship --draft --title "feat: …"  # draft PR after quality gate passes (needs PAT)
ax share --open                  # LAN share with token (read-only) — see Share guide
```

## Commands

| Command | Purpose |
|---|---|
| `ax diff --base main` | Symbol-level git diff vs base branch (`--json`) |
| `ax test-impact --base main` | Git diff + reverse reachability to test functions |
| `ax affected [files…]` | Find test files affected by changed sources (`--stdin`, `--depth`, `--filter`) |
| `ax ship --evaluate` | Run the full quality-gate pipeline once |
| `ax ship --ci` | Headless CI mode — JSON report, non-zero exit on failure |
| `ax ship --watch` | Start web dashboard + git event watcher |
| `ax ship --draft` | Create a draft PR via configured remote provider |
| `ax share` | Share Command Center on the LAN with a token |

The git watcher looks at `.git/HEAD`, `.git/index` and `.git/refs` of each git root. After a change it waits until git has been quiet for 300 ms, then runs the gate once and shows the result in the dashboard. It runs again only when the branch, HEAD commit or staged content differs from what the previous run evaluated, so the gate's own checkpoint commits, rollbacks and index refreshes do not start another run. When you commit, stage or switch branch while a run is in progress, the gate runs again as soon as that run ends and git is quiet, so the dashboard never keeps showing a report for the state before your change.

![A run open](/screenshots/ax-admin-page-agent-runs-open.png)

## Configuration (`.ax/ship.toml`)

Seeded by `ax init` when the file does not exist. Never overwritten on re-init.

![A file open](/screenshots/ax-admin-page-code-files-file.png)

```toml
[ship]
target_branch = "main"
web_port = 7070

[quality_gate]
steps = ["index", "tia", "tests", "sonar", "policy"]

[quality_gate.tests]
runner = "cargo test"
timeout_secs = 1800

[remote]
provider = "azure_devops"   # or "github"

[remote.azure_devops]
org = "your-org"
project = "your-project"
repo_id = "your-repo-uuid"  # AzDO → Project Settings → Repositories → Repository ID
token_env = "AZDO_PAT"

[sonar]
enabled = false
host = "http://localhost:9000"
project_key = "your-project"
token_env = "SONAR_TOKEN"
scanner_path = "sonar-scanner"
podman_container = "sonarqube"

[ui]
show_savings = true
# MCP traces → `.ax/mcp-verbose-YYYY-MM-DD.log` (always on).
verbose_mcp = true
# IANA timezone for Logging Date/time (e.g. "Europe/Amsterdam").
# Empty / "local" = browser local timezone in Command Center.
timezone = ""

[retention]
# Opt-in cleanup of history ax otherwise keeps forever. Every key is off by
# default; a missing or 0 value keeps everything. See "History retention" below.
# activity_days = 180
# activity_max_bytes = 50000000
# durable_days = 365
# durable_max_bytes = 0
# verbose_log_days = 30
# verbose_log_max_bytes = 0
# The MCP call log is limited by default; 0 keeps everything:
# call_log_days = 180
# call_log_preview_days = 30

[auto_commit]
# Opt-in Aider-style checkpointing — disabled by default. When enabled,
# uncommitted working-tree changes are committed before the gate runs (so
# diff/TIA/Sonar evaluate them as part of history).
enabled = false
message = "ax: auto-checkpoint before quality gate"
# On failure, undo *only* that checkpoint commit via `git reset --mixed`
# (never --hard) — file contents stay on disk, just uncommitted again.
revert_on_fail = false
```

### Git repositories (`git_root`, `git_roots`)

When the workspace is not itself a git repository, the gate works on the repositories under it. With neither `git_root` nor `git_roots` set, ax fills `git_roots` with the immediate child folders that hold a `.git` and saves it. With `git_roots` set, ax keeps every listed entry that is still a git repository, nested paths such as `services/api` included, in the order you wrote them, and appends repositories newly cloned directly under the workspace. With only `git_root` set, ax uses that one repository and does not add others.

![Settings > API keys](/screenshots/ax-admin-page-system-settings-section-api-keys.png)

```toml
[ship]
git_roots = ["services/api", "services/web"]
```

### SonarQube scanner token

Sonar setup saves the generated scanner token in `.ax/sonar.token`. On Unix the file is readable and writable by its owner only (mode 0600). The scanner reads the token from that file and gets it passed explicitly; ax does not export it into its own process environment. ax passes it to the scanner in the `SONAR_TOKEN` environment variable of the scanner process only, never on its command line. A native `sonar-scanner` on PATH must be SonarScanner CLI 5.0 or newer, because older versions do not read `SONAR_TOKEN`: ax checks `sonar-scanner --version` and refuses an older one with a message, instead of scanning without the token. Without a native scanner, ax runs the scanner container, which is always new enough. On Windows ax also stores the token in the user environment variable named by `token_env`. That name must be a plain variable name (letters, digits and `_`, not starting with a digit); any other name is skipped with a warning.

![The Add a limit modal](/screenshots/ax-admin-page-agent-budgets-new.png)

### SonarQube network exposure

When `host` is a loopback address (`localhost`, `127.0.0.1` or `[::1]`), ax publishes the SonarQube container on `127.0.0.1` only, so other machines on the network cannot reach it or try the default `admin` login. A container scanner joins the `ax-sonar-net` network and talks to the SonarQube container directly: the container named by `podman_container` (`sonarqube` when it is unset), found on whichever installed runtime holds it when `container_runtime` is `auto`. To reach SonarQube from other machines, set `host` to a name or address other than loopback (for example `http://sonarqube.vsc:9000`); the port is then published on all interfaces. A container created before this change keeps its old port binding until you reset the stack.

![Processing events](/screenshots/ax-admin-page-system-offline-tab-processing.png)

### SonarQube containers ax manages

ax labels the SonarQube and PostgreSQL containers it creates with `ax.managed=true`. Install replaces an existing SonarQube container that still uses the embedded H2 database only when it carries that label. A container with the configured name that ax did not create (for example your own `sonarqube` container) is never removed: Install stops with a message instead. To let ax set up its own stack, back up what you need, remove the container yourself (`podman rm -f sonarqube`, or `docker rm -f sonarqube`) and run Install again, or set `podman_container` in `.ax/ship.toml` to another name.

![A workflow run on the canvas](/screenshots/ax-admin-page-agent-workflows-open.png)

Every `podman`/`docker` command ax runs has a time limit (30 seconds for status queries, 2 minutes for start, stop and remove, 5 minutes for creating a container, 30 minutes for an image pull), and its output is captured in the install log rather than printed to the terminal.

![The Agent output section](/screenshots/ax-admin-page-system-settings-section-agent-output.png)

### SonarQube project keys

ax records the SonarQube projects it creates in `.ax/sonar-projects.json`. When `project_key` changes, a project that ax created under the old workspace key (`<folder>-<repo>`) is renamed to the new key (`<project_key>-<repo>`) before a scan. Projects that ax did not create are never renamed, and ax never deletes a project: when both the old and the new key exist, the old project stays and the log says so, so you can delete it in SonarQube yourself.

![The New skill modal](/screenshots/ax-admin-page-shared-skills-new.png)

Older ax versions created `<folder>-<repo>` projects without keeping that record, so those projects are not renamed by default and a scan creates a new project under the current key next to them. To move their analysis history to the current key, set `migrate_legacy_keys = true` under `[sonar]` in `.ax/ship.toml`. The next scan or project setup then records every existing `<folder>-<repo>` project of this workspace's repos in `.ax/sonar-projects.json` as created by ax and renames it the same way (the log lists each adopted project). It still deletes nothing, and you can set the option back to `false` afterwards.

![The Call log](/screenshots/ax-admin-page-activity-logs.png)

A scan of one repo in a workspace with several git repos writes to `<project_key>-<repo>`, and its quality gate is read from that same key.

![Settings, Neural Intelligence: each part with its own switch and the key it sets](/screenshots/ax-admin-settings-neural.png)

### Reading the SonarQube quality gate

After a scan, ax waits until SonarQube has processed the uploaded report (it polls `/api/ce/component` every 3 seconds, for at most 10 minutes) and then reads the gate of that analysis, not the previous one. The gate passes on `OK` or `WARN`. It fails on `ERROR`, on `NONE` (no gate was computed), when the analysis task failed (`ANALYSIS_FAILED`), and when the report is still queued at the deadline (`PENDING`). If the token may not read the Compute Engine status, ax polls the gate for about 30 seconds while it reports `NONE`.

![IDE connection status](/screenshots/cc-settings-agents-dark.png)

### Auto-commit / rollback (`[auto_commit]`)

Off by default — a deliberate automation feature, not a silent behavior change. With `enabled = true`, every `ax ship --evaluate` commits the current uncommitted diff as a checkpoint before running index/diff/TIA/tests/Sonar/policy, across every git root under this workspace. If the gate passes, the checkpoint stays. If it fails, or a step stops the run with an error after the checkpoint, and `revert_on_fail = true`, ax undoes *that exact commit* with `git reset --mixed HEAD~1` — never `--hard` — so the edits remain on disk, uncommitted, for the agent or user to fix and re-run. Rollback refuses if `HEAD` has moved since the checkpoint (e.g. something else was committed in between), rather than resetting the wrong commit.

![ax ship --help](/screenshots/cli-help-ship.png)

Override for a single run without touching `ship.toml`:

![ax settings get](/screenshots/cli-run-settings-get.png)

```bash
ax ship --evaluate --auto-commit                  # force-enable for this run
ax ship --evaluate --auto-commit --revert-on-fail # + rollback on failure
```

The report's `auto_commit` field (`ax ship --evaluate` JSON output) reports `status`: `clean` (nothing to commit), `committed`, `kept-failing` (failed but `revert_on_fail` is off), `reverted`, or `revert-failed`.

![Settings on Agent output](/screenshots/ax-admin-page-system-settings.png)

### History retention (`[retention]`)

By default ax deletes none of this project's history except the MCP call log (see `call_log_days` below): the activity events behind **Logging**, durable conversation transcripts (`ax_durable`), and the dated MCP verbose log files (`.ax/mcp-verbose-YYYY-MM-DD.log`, which contain tool arguments and reply previews) all stay until you remove them. To limit them, set one or both limits per kind:

![Approve or deny a task request](/screenshots/ax-admin-page-activity-bridge-decide.png)

| Key | What it limits |
|---|---|
| `activity_days` | Activity events of this project older than this many days are deleted. |
| `activity_max_bytes` | The newest activity events are kept up to this much stored text (summary, operation, files, symbols, commits, error); older ones are deleted. |
| `durable_days` | Durable transcript entries of this project's conversations older than this many days are deleted. |
| `durable_max_bytes` | The newest durable entries are kept up to this many body bytes; older ones are deleted. |
| `verbose_log_days` | A dated log file for day D is deleted when D is before today minus this many days (in the `[ui].timezone` rotation day). |
| `verbose_log_max_bytes` | The newest log files are kept up to this total size; older files are deleted. |
| `call_log_days` | MCP call log rows of this project older than this many days are deleted. Default 180; `0` keeps them all. |
| `call_log_preview_days` | MCP call log rows older than this many days lose their request and answer text; the numbers stay. Default 30; `0` keeps the text. |

- The call log is written on every tool call and was the largest table of `~/.ax/usage.db`, so it is the one kind with a default limit; it is applied when this project writes a call, at most once every five minutes over all ax processes (a prompt hook and a CLI call are a process each; the time of the last cleanup is kept in a small file under `~/.ax/retention/`). SQLite reuses the freed space, so the file stops growing; it does not shrink by itself.
- For the other keys, a missing key, `0`, or a value that does not parse (for example a negative number or a string) means no limit for that key only; the other keys still apply, and ax logs a warning naming the ignored key. If `ship.toml` cannot be parsed at all, nothing is deleted.
- Cleanup runs at the same points as the cache TTL cleanup: activity and durable limits when this project writes an activity event or a durable entry (an `ax_durable` call that only reads, such as `read`, `search`, `doc_get` or `task_resume`, does not start it; at most once every five minutes over all ax processes), and log limits when the log rotates to a new day. Today's log file is never deleted, and an unmigrated legacy `mcp-verbose.log` is left alone. In the same way, neither the age limit nor the byte cap deletes the activity event or durable entries that were just written, even when one alone is over the cap: the write succeeds and its id stays valid, and the older rows are deleted. For a durable write this covers every entry the write stored, so an entry a hook adds after an `append`, a `compact` or a tool note never pushes the written entry out. Dated files received from other nodes under `.ax/server/replicated-logs/` count toward the same limits.
- Only this project's rows are deleted. Durable transcripts written before project scoping existed are never touched. Deleted rows and files cannot be recovered.

Set the PAT in your environment before draft PR or review commands:

![An environment open with its commands](/screenshots/ax-admin-page-system-environments-open.png)

```powershell
# Windows — persistent
[System.Environment]::SetEnvironmentVariable('AZDO_PAT', 'your-pat', 'User')
```

For GitHub, uncomment `[remote.github]` and set `GITHUB_TOKEN`.

![ax settings set --help](/screenshots/cli-help-settings-set.png)

## Command Center pages (`ax web`)

Light and Dark use the full viewport with a fixed sidebar, a themed header, breadcrumbs and a content area that grows with the window. Choose one of six accent colors in either mode; legacy preferences migrate to Dark.

![Ax Command Center Memory Vault interface](/screenshots/cc-memory-vault-dark.png)

**Mobile (≤899px):** hamburger drawer (aligned with the shell breakpoint), status bar keeps Project / Logging / Activity (Activity and Logging open as full-width sheets above the dock — Logging sheet has kind filters, scroll-to-newest, quality), Logging events stack as cards, with sort/filter controls in the Columns menu, project browser does not autofocus the filter, modals become bottom sheets. Graph is still best on desktop. Agents verify with `.\scripts\web-ui-mobile-smoke.ps1` (Playwright Pixel 5 + screenshots).

![A thread's session, opened in Sessions](/screenshots/ax-admin-page-activity-bridge-open.png)

The sidebar has four groups, most-used first:

![Sync asks first](/screenshots/ax-admin-page-system-operations-confirm.png)

| Group | Pages |
|---|---|
| **Policy** | Rules, Skills, Memory, Sync, Review |
| **Code** | Graph, Search, Nodes, Files |
| **Activity** | Logging, Stats, Savings (hidden when turned off in Settings), Unresolved |
| **System** | Settings, Prices, and the **Reload MCP** action |

The Agent terminal and Quality Gates pages have been removed. Old `/agent` and `/ship` links open **Stats**. SonarQube is available through its `/sonar` route when configured; it is not a main sidebar item.

![An event open](/screenshots/ax-admin-page-agent-events-open.png)

| Page | Purpose |
|---|---|
| **Graph** | Interactive knowledge graph of the **selected workspace** index only — Leiden communities, god-node tour, suggested questions; optional **Domain** view from `.ax/domain-graph.json`. Other workspaces in `~/.ax/global.db` are not drawn here. |
| **Nodes** | Symbol table with kind/file filters and detail blade |
| **Search** | FTS over indexed symbols |
| **Stats** | Index overview for the active project |
| **Files** | Indexed file tree — folders expand lazily; root-level files (`README.md`, `Cargo.toml`, …) show as files, not folders |
| **Memory** | Browse, search, compose memories (modal composer); capture from git |
| **Savings** | Token and dollar savings from graph queries; activity heatmap, trends, tool audit |
| **Prices** | OpenRouter rates grouped by provider (jump legend), plus the Cursor Composer rates OpenRouter does not list. The server adds those rows from the same price table Savings uses, so a `~/.ax/pricing.toml` override shows here too (source `user`; otherwise `builtin`). Chart legend uses distinct input/output colors |
| **Unresolved** | Unresolved graph references with kind filters and a scrolling list |
| **Logging** | Live verbose log for the active project in the app chrome, newest first by default. Event keeps the headline and direction details together (**Inbound** / **Outbound** / **Internal**); Time and Context show timestamps, kinds and tools. MCP and CLI both write here — CLI uses the same `inbound tool=` / `outbound tool=` bodies with an `[ax]` brand (from 8.4.4). Resize individual columns, sort headings and filter loaded rows. Incoming events honor those settings and keyboard navigation follows the visible order. Kind/tool/date/text filters and Scroll to new remain available. Narrow screens show cards with a Columns menu. Open an event for its full payload and call steps; Full expands the view. On connect it loads the last 4 MiB of today's log (whole lines only) and then follows new lines; earlier days load as you scroll. |
| **Policy** | View-first rule/skill editors with **Scope** (company → private); master-detail blade (slide-in on open, content reveal when switching rows); resizable list / metadata / source / preview columns (drag grips; double-click resets); Rules/Skills list **label autocomplete** (tag chips, multi-label AND filter, click table tags to toggle); **Rules and Skills grouped** by a shared catalog (collapsible folders with **Collapse all** / **Expand all**; **Groups** multiselect filter; empty groups hidden on the list but still assignable in the editor); Markdown **source** overlay and textarea share font-size / line-height so caret and selection match visible glyphs; tags required on save; layer filters; **Database** column plus teal (this project `ax.db`) vs gold (`~/.ax/global.db`) row bars and badges; right-click **context menu** (move between project and global.db); **History** (hash-on-change revisions, Restore); **Package** / **Restore package** (compose stays large; restore starts compact with drag-and-drop zip, then a near-full-width preview: select all, skill descriptions, one-line compare (red Local newer, orange Package newer, green Identical) plus Reject/Accept or **per-change** hunks labeled **Old** / **New** above the code, blake3 content hashes; re-index skips Cursor-native files in `.agents`); **Sync** (pack export/import + `policySync` hooks); **Review** queue for staged imports |

The Rules and Skills pages have a toolbar with **Graph** (link graph of rules, skills, and memories), **Auto-group**, **Test match**, **Package**, **Restore package**, **Capture**, and **New rule** / **New skill**. The **Default MD / DB** switch picks where new items are stored: Markdown files in the policy folder, or the project database.

![A proposed rule](/screenshots/ax-admin-page-shared-capture-proposal.png)

### Skill search

**Search more online** sits to the left of Filters on Skills. It opens a panel, searches the public skills catalog, and installs one skill at a time. Each result shows the summary, star count, first-seen date, and security audits that belong to that skill. The installed skill is usable immediately. The receipt prints the source, the pinned commit, and the content hash. Audit stays disabled until that skill is installed. **Report installs** is off until you turn the switch on.

![Search results for record](/screenshots/ax-admin-page-code-search.png)

From the terminal, skill search is `ax skill search react`. Add one hit with `ax skill add <source> --skill <name>`. See [ax skill](/reference/cli/#ax-skill).

![ax skill add --help](/screenshots/cli-help-skill-add.png)

### Policy search

Policy search looks through the rules and skills already in this project. It does not search the public catalog.

![Settings > Policy sharing](/screenshots/ax-admin-page-system-settings-section-policy-sharing.png)

On Rules and on Skills, **Filters** narrow the list you already have. Type a label to see suggestions, add tag chips (every selected tag must match), and click a tag in the table to toggle it. **Groups** filters by catalog folder.

![The Rules page with the list of rules](/screenshots/ax-admin-page-shared-rules.png)

**Test match** on the toolbar is the other policy search. Type a prompt and see which rules and skills would be injected, the same matcher `ax_preflight` uses. The CLI is `ax policy match "prompt text"`. `ax policy rules` and `ax policy skills` list what is indexed. See [Policy search](/guides/policy-engine/#policy-search).

![ax policy match](/screenshots/cli-run-policy-match.png)

**Audit** on an installed skill, or on a rule, stores a quality report and leaves the item enabled. **Copy report** on the green result copies an agent brief: the file to edit, the findings, and the edit instructions. A path such as `skills/<name>/SKILL.md` is present when that skill file exists in a policy folder or the skill is stored in the project or global database. Placeholder paths and directories are not reported as missing files. Clicking an action keeps a dark mark on that button and a darker wash on its row until you click elsewhere.

![Global policy](/screenshots/ax-admin-page-system-settings-section-global-policy.png)

The same checks are available from the CLI: `ax skill audit`, `ax skill brief`, and `ax policy quality <id>`.

![Review — staged policy imports waiting for Accept or Reject](/screenshots/cc-policy-review-dark.png)

![Prices — provider groups, jump legend, and input/output rate colors](/screenshots/cc-prices-dark.png)

![MCP Quality — correlation, enrichment, tool mix, findings, and Copy fixpack](/screenshots/cc-mcp-quality-dark.png)

Full walkthrough: [MCP Logging & Quality](/guides/mcp-quality/).

![The Preflight quality page](/screenshots/ax-admin-page-activity-preflight.png)

Open with `ax web --open` or `ax ship --watch --open`. If a newer GitHub release exists, `ax web` / `ax desktop` print an update notice on stderr **before** the UI stays running (`ax upgrade` to install).

![ax upgrade --help](/screenshots/cli-help-upgrade.png)

If pages render but stay empty / forever loading, close extra Command Center tabs and hard-refresh (`Ctrl+Shift+R`). Multiple long-lived SSE streams used to exhaust the browser’s ~6 HTTP/1.1 sockets per host; the UI now shares one EventSource per URL per tab. You can also hit `http://127.0.0.1:PORT/api/reset-client-cache` once if a stale service worker is involved.

![The map with the domain overlay](/screenshots/ax-admin-page-code-architecture-tab-domain.png)

Logging uses one heading with the project, connection state and event count. **Quality** opens the metrics panel; the project label’s tooltip shows the source log path. Kind filters are quiet text chips; on narrow screens they scroll horizontally. Date, tool and search stay together below them. The full event payload remains in the side inspector.

![A symbol with its source](/screenshots/ax-admin-page-code-symbol.png)

```bash
ax web --open
ax mcp audit                  # same quality engine as the Q chip
ax savings hook install       # Cursor sessionStart → model + session tags
```

### Live updates

Pages refresh on their own when the data behind them changes; there is no need to press F5. The server checks the index, memory vault, policy, and usage databases once per second and sends a short change event over `GET /api/changes` (Server-Sent Events). A page reloads only the area that changed:

![The Vault with a memory open](/screenshots/ax-admin-page-memory-vault.png)

| Change | Pages that refresh |
|---|---|
| Index (`graph`) | Graph, Search, Nodes, Files, Stats, Unresolved, status bar |
| Memory (`memory`) | Memory |
| Rules / skills | Rules, Skills, Sync, Review |
| Usage and prices (`usage`) | Savings, Prices, status bar |

New rows keep their title color. A narrow light moves once through the title and subtitle, the same kind of chase Cursor uses on streaming text. The row background stays still. New graph nodes get a two-ring spark; a node outside the current view gets an arrow at the canvas edge for three seconds, and more than 20 new nodes show one "N new nodes" notice instead. The graph never moves the camera or resets the layout on a live update. With reduced motion enabled, the title stays still and the spark does not grow. Logging and Ship already stream on their own; new Logging entries and new items in the activity feed chase too, while the history loaded on open or by scrolling does not. The light takes the color of the record type.

![The Agents page with an agent open](/screenshots/ax-admin-page-shared-agents.png)

Cache status lines (`ax_cache_status`, and a line when a context-cache body is stored) share a colored node and, when they sit next to each other, a rail. The same color means the same session group. A line on its own is not joined.

![Team roles and member status in Dark](/screenshots/cc-access-team-dark.png)

The graph shows the top nodes by degree (the **Density** slider), but newly indexed nodes are always added to the view on a live update, with their links, so you see each one arrive. They stay until you reload the page or change Density.

![Optional modules](/screenshots/ax-admin-page-system-settings-section-optional-modules.png)

### Project browser

![Project browser — browse your disk for indexed ax projects, filter, initialize, and switch workspace](/screenshots/cc-project-browser-dark.png)

The workspace picker in the Command Center status bar opens a **project browser** modal. From there you can:

![The Project memory page](/screenshots/ax-admin-page-memory-notes.png)

- See **recent ax projects** with quick-switch buttons
- Browse your file system (drive roots on Windows, `/` on Unix) — **all folders**, including empty ones
- Filter by name or show ax-initialized projects only
- Create new folders
- **Initialize** a folder with `ax init` directly from the browser
- Switch the active workspace without restarting the server

Browse is limited to configured `browse_roots` plus home, common project dirs, and filesystem roots. Extra roots can be added in workspace config.

![Saved Primary configuration with a masked credential and eye/copy controls](/screenshots/cc-replication-configured.png)

### Modal-based forms

![New memory modal — centered modal with blurred backdrop, title, kind selector, body field, and save action](/screenshots/cc-modal-composer-dark.png)

Create and edit flows in the Command Center (new memory, new agent profile, folder picker, project purge) open as **centered modals with a blurred backdrop** — never as inline page sections. The shared `ModalShell` component handles Escape-to-close, backdrop click, and scroll lock.

![A schedule open](/screenshots/ax-admin-page-agent-schedules-open.png)

## Quality gate pipeline

When you run `ax ship --evaluate` (or when git hooks trigger evaluation), ax runs:

![The Runs page](/screenshots/ax-admin-page-agent-runs.png)

1. **index** — incremental sync
2. **diff** — changed files and dirty symbols vs `target_branch`
3. **tia** — test-impact analysis via `Covers` edges in the graph
4. **tests** — runs impacted tests (when any are found). Rust tests run as `cargo test -- <name> <name>…`, each name a filter, so a test inside a module runs too; pytest, jest, vitest and go get their own filter flags. A test no built-in runner claims goes to `quality_gate.tests.runner`: a `{filter}` argument in that command is replaced by the test names joined with `|` (for example `runner = "npx mocha --grep {filter}"`); without `{filter}` the names are appended as separate arguments. Each runner gets its own process group and is stopped, children included, after `quality_gate.tests.timeout_secs` seconds (default `1800`; `0` means no limit). A runner that times out counts as failed. Pressing Ctrl+C during `ax ship --evaluate` or `--ci` also stops the runner and its children before ax exits, as does any other cancelled evaluate. Tests run without blocking the Command Center, so other requests keep being served while they run.
5. **sonar** — optional SonarQube scan + quality gate (when enabled). If SonarQube is offline but a Podman container already exists, the gate **always tries to start it** (up to **3** `podman start` retries, then waits until `/api/system/status` reports `UP`; `STARTING` and `DB_MIGRATION_NEEDED` count as not ready, and each status request is cut off after 5 seconds) before failing.
6. **policy** — business-rule and breaking-change warnings

CLI quality-gate output remains available through `ax ship`; the shared event API is retained.

![The Capture page with a sentence](/screenshots/ax-admin-page-shared-capture.png)

## Admin homepage and CLI gates

The admin homepage shows project statistics. Quality Gates is no longer a web page; use `ax ship` for the pipeline.

![The Project intelligence page](/screenshots/ax-admin-page-memory-intel.png)

The header project switcher lists every initialized ax project on this machine, not only the ones opened from Command Center. It keeps recently opened projects first, then adds any folder under your home directory (four levels deep) that contains `.ax/ax.db`. Hidden directories and build folders such as `node_modules` and `target` are skipped.

![Settings > Vault folders](/screenshots/ax-admin-page-system-settings-section-vault-folders.png)

The CLI pipeline reports:

![ax settings get --help](/screenshots/cli-help-settings-get.png)

- **Overview** — branch, changed files, impacted tests
- **Quality gate** summary and pipeline step progress
- Changed files, test impact, breaking changes, and business rules after a run
- Draft PR action (when remote is configured)

SonarQube install, setup, and scan buttons are no longer in the dashboard. The `sonar` quality-gate step still runs when `[sonar] enabled = true` in `.ax/ship.toml`.

![Settings > Policy pack](/screenshots/ax-admin-page-system-settings-section-policy-pack.png)

Default port: `7070` (override with `--port` or `[ship].web_port`).

![Settings > Connect an IDE](/screenshots/ax-admin-page-system-settings-section-connect-an-ide.png)

The same `ax web` UI includes **Memory**, **Savings**, and **Prices**. Skills and Rules support single- and multi-select (Shift/Ctrl or Cmd, header checkbox) with the context menu applying to the selection. Package/Restore can list global.db copies and optionally copy restored items into global.db. Clicking outside an open rule/skill editor returns to the list. See [`ax savings`](/reference/cli/#ax-savings), [`ax pricing`](/reference/cli/#ax-pricing), and [Token savings](/guides/token-savings/).

![ax savings](/screenshots/cli-run-savings.png)

### Editing a rule or skill body

The body card has three views: **Markdown** (the source), **WYSIWYG** (rich text), and **Preview**. Your choice is remembered in the browser.

![The Overview page with one card per pillar](/screenshots/ax-admin-page-overview.png)

- **WYSIWYG** has a formatting toolbar (bold, italic, strikethrough, code, headings, lists, task lists, quotes, code blocks, links) and the shortcuts ⌘B, ⌘I and ⌘K. Edits are saved as Markdown. Opening the view does not change the body; only a real edit does. `[[links]]`, HTML comments, tables, fenced code and task lists survive the round trip. Tables may come back with padded columns.
- **Link picker.** Type `[[` in the Markdown or WYSIWYG view to link a rule, skill or memory, from this project or global. In WYSIWYG, the toolbar's link button and ⌘K open the same picker with its own search box; with text selected, that text becomes the link label (`[[azdo-pr-review|the review skill]]`). Paste an `http(s)://` address there to make a normal web link instead.
  - An empty search lists every kind, grouped under Rules, Skills and Memory with a count each. The chips All · Rules · Skills · Memory narrow the list. At most 100 rows show; the rest are counted below the list.
  - Quick search: plain words match the name, title and tags, and every word must match (`azure review`). `#tag` searches tags only, by exact tag or prefix (`#az` finds `azure` and `azdo`). `rule:`, `skill:`, `memory:` (or `r:`, `s:`, `m:`) set the kind from the keyboard, so `[[s:#azure` lists skills tagged azure. Exact name matches come first, then names that start with the word, then the rest. Up to three tags show on each row, with the matched tag highlighted.
  - Use the arrow keys to move, Enter (or Tab after `[[`) to insert, and Esc to close. The picker writes the shortest link that still resolves: a bare name when it is unique, otherwise the folder path (`global/rules/review`); memories always use `memories/<title>`. The list comes from `GET /api/links/graph`, whose nodes carry that link text in `target` and their tags in `tags`.

![Settings — IDEs and coding agents found on this machine, with Connect and Disconnect](/screenshots/cc-settings-dark.png)

Settings also describes **MCP Output: Smart Output**. Output representation is chosen internally; there is no manual XML/JSON/Markdown selector. Cache status and measured savings are not claimed by this static description.

![Answer model](/screenshots/ax-admin-page-system-settings-section-answer-model.png)

Open **Settings** in the sidebar (or from Command Center) to manage `.ax/ship.toml`:

![Settings > Local models](/screenshots/ax-admin-page-system-settings-section-local-models.png)

- **IDEs & agents** — connect ax to the IDEs and coding agents found on this machine (writes the ax MCP server and hooks into their config). **Connect** also puts the Command Center inside the IDE — see [Command Center inside your IDE](#command-center-inside-your-ide)
- **Command Center** — target branch, git repositories, dashboard port, test runner, index scope, **Review comment language**, and the PR provider (Azure DevOps organization / project / repository ID / token env var, or GitHub)
- **Appearance** — choose Light/Dark and an accent; the browser remembers the selection. Header/footer backgrounds retain their theme; Dark is neutral and Light uses a blue header. Show Savings and log Timezone live here. Empty/local timezone uses browser-local display and host-local file rotation; line timestamps stay UTC. Verbose logging is always enabled.
- **Sharing** — policy sync, live share status card (badge, port, copy URL), How to share, Enable PWA / Install
- **Vault connection** — mount rules, skills, and memories as a WebDAV drive for Obsidian or any editor — see [Obsidian Vault](/guides/obsidian-vault/). With login on, the browser vault uses that session and a desktop mount needs the share token.
- **Open Knowledge Format (OKF)** — **Generate OKF bundle** / **Validate** (and optional wiki publish) via `/api/okf/*`; writes Markdown under `okf.outDir` from `ax.json` — see [OKF](/guides/okf/)
- **Plugins** — live extractor table from `GET /api/plugins` (name, mode, extensions, entry) with Refresh
- **Embeddings** — the one hash model (`hash-v1`) from `GET /api/memory/embed-status`
- **Remote policy share** — pull team rules, skills, and optional memory from a git host or OneDrive for this project — see [Remote Policy Share](/guides/policy-sharing/)

## Command Center inside your IDE

**Settings → IDEs & agents → Connect** installs the Command Center into the IDE, next to the MCP server. The ax binary carries the extension and plugin, so nothing is downloaded. Connect installs that IDE's extension when its own extension list does not already contain the bundled version, including after **Disconnect**. A leftover folder under the extensions directory does not count as installed.

![Settings > Sign-ins: who signed in to the environment](/screenshots/ax-admin-page-system-settings-section-sign-ins.png)

| IDE | What you get |
|---|---|
| Cursor, VS Code, Windsurf, Antigravity, Kiro | Extension **ax Command Center** is a local UI extension, so the command is available in every window of that editor, including SSH remotes. Click **ax** in the status bar, or run **ax: Open Command Center**. That switches Command Center to this window's project, even when localhost already has another project selected, then opens a pop-out. **Open Command Center** loads the panel. Another row switches to that project and then loads the panel. Esc keeps the workspace switch and leaves the panel closed. Quit and reopen the editor after Connect. If `ax web` is not running, the click starts it for this project. |
| JetBrains IDEs (IntelliJ IDEA, Rider, WebStorm, PyCharm, GoLand, …) | Plugin with an **ax** tool window on the right, installed in every JetBrains IDE found. Restart the IDE after Connect. |
| Zed | Zed has no web panels: the task **ax: Open Command Center** (`task: spawn`) opens it in the browser. |

The panel shows `http://127.0.0.1:7070/?embed=1`. The status-bar click selects the project with `POST /api/workspace/switch` before the panel opens. If `ax web` is not running, the extension or plugin starts it for the open project. Change the port with the `ax.webPort` setting (VS Code family). Each IDE row shows a **Panel** / **No panel** badge; **Disconnect** removes only the ax extension, plugin, or task.

![The callers of a symbol](/screenshots/ax-admin-page-code-symbol-tab-callers.png)

Set `AX_NO_IDE_PANEL=1` to connect MCP only, without the extension, plugin, or task.

![Reviews](/screenshots/ax-admin-page-system-settings-section-reviews.png)

## Git hooks

After `ax init`, git hooks keep the project current:

![Settings > PR provider](/screenshots/ax-admin-page-system-settings-section-pr-provider.png)

- **post-commit** — `ax sync --quiet`, `ax ship --evaluate`, `ax capture-git --limit 1 --quiet` (stores non-trivial commit messages as memories)
- **post-merge** — same sync/evaluate plus `ax capture-git --limit 20 --quiet` for merged commits
- **post-checkout** — sync and evaluate only

## Stale-run recovery

If the server restarts while an evaluation is in progress (e.g. `ax web` crashes mid-scan), the in-progress run log is finalized as failed on startup. This prevents the dashboard from showing a phantom "evaluating" state after a restart.

![Settings > Replication](/screenshots/ax-admin-page-system-settings-section-replication.png)

## Test impact vs affected

| Tool | What it traces |
|---|---|
| `ax affected` | Import/file dependency → test **files** |
| `ax test-impact` | Git diff → dirty symbols → reverse BFS on `Covers` edges → test **functions** |

Use `ax test-impact` when tests are mapped in the graph (Rust `#[test]`, Vitest/Jest, pytest patterns). Use `ax affected` for file-level CI filtering when graph coverage is incomplete.

![ax test-impact](/screenshots/cli-run-test-impact.png)

## CI mode (`ax ship --ci`)

Headless evaluation for pipelines: prints the quality-gate JSON on stdout, the test runner's own output and a one-line summary on stderr, and exits **1** when the gate fails. Impacted tests are executed via cargo / pytest / jest / vitest / go runners when the TIA step is enabled.

![Index summary and language distribution](/screenshots/cc-stats-dark.png)

```bash
ax init . --non-interactive --no-hooks --mode cli   # a fresh checkout has no index yet
ax ship --ci
```

On GitHub the [action](/guides/affected-tests/#github-action) does both. Workflow snippets: [GitHub](https://github.com/GaryWenneker/ax/blob/main/docs/examples/github-actions-ship.yml) · [GitLab](https://github.com/GaryWenneker/ax/blob/main/docs/examples/gitlab-ci-ship.yml) · [Azure Pipelines](https://github.com/GaryWenneker/ax/blob/main/docs/examples/azure-pipelines-ship.yml).

![Review](/screenshots/ax-admin-page-system-settings-section-review.png)

See also [Share Command Center](/guides/share/) for LAN/PWA collaboration.

![Synced events](/screenshots/ax-admin-page-system-offline-tab-synced.png)

## Azure DevOps (default)

`provider = "azure_devops"` is the default. You need:

![Rejected events](/screenshots/ax-admin-page-system-offline-tab-rejected.png)

- `org`, `project`, `repo_id` in `.ax/ship.toml`
- `AZDO_PAT` (or custom `token_env`) with Code (read & write) scope

Draft PRs call the AzDO REST API; the local git remote can be GitHub or AzDO — the remote provider only affects where PRs are created.

![Explore answering where totals are rounded](/screenshots/ax-admin-page-code-explore-another.png)


## Run the browser tests

The Command Center has Playwright tests in `crates/ax-web/web-ui/e2e`. `e2e/backends.ts` lists each spec as `mocked` (it answers every API call itself) or `live` (it needs a running `ax web` with project data). A unit test fails when a spec is missing from that list.

![Settings > Plugins](/screenshots/ax-admin-page-system-settings-section-plugins.png)

```bash
cd crates/ax-web/web-ui
npm ci
npm run test:e2e -- --project=desktop-chrome
```

By default this runs the `mocked` specs. Playwright starts its own Vite server on `127.0.0.1:5190` and sends API calls that a spec does not mock to a closed port, so the run never reads from or writes to a real `ax web`. CI runs the same set.

![The Specs & plans page](/screenshots/ax-admin-page-policy-specs.png)

To run the `live` specs, start `ax web` on a scratch project and set `AX_E2E_BACKEND=live` (or `all`). They use `AX_WEB_URL` (default `http://127.0.0.1:7070`). `memory-files` and `vault-folders` add a memory and a vault folder to that project and remove them when they finish. Setting `AX_WEB_URL` for a mocked run uses that server instead of starting one.

![A topic open](/screenshots/ax-admin-page-memory-intel-open.png)

## Recreate documentation screenshots

Build the UI and capture its production pages with Puppeteer and synthetic API responses. This mode does not require a Rust, backend or Docker build:

![Policy](/screenshots/ax-admin-page-system-settings-section-policy.png)

```bash
cd crates/ax-web/web-ui
npm ci
npm run build
cd ../../../..
AX_SCREENSHOT_DEMO=1 AX_THEME=azure-light node site/scripts/capture-screenshots.mjs
AX_SCREENSHOT_DEMO=1 AX_THEME=azure-dark AX_SHOTS=cc-policy-rules.png,cc-graph.png node site/scripts/capture-screenshots.mjs
```

Dark captures receive a `-dark` suffix. Set `AX_CHROME_PATH` to an installed Chromium browser when needed. Capturing a live environment still requires a redaction terms file and a visual privacy check.

![Clients, effective scopes and credential metadata](/screenshots/cc-access-clients-dark.png)
