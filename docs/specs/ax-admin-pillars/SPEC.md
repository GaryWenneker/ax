# ax-admin: organised around the five pillars

Status: **phases 1 and 2 approved; phase 3 is a draft** (see the end of this document). Phase 1 was approved by the owner on 2026-11-27 ("bouw", after the phase-1 question and the design direction). At that time phases 2-4 were drafts. Decision D (background service) defaults to *no*: ax-admin can be installed as an app window, but is not started as a service. Written on 2026-11-27 after the owner asked for "a complete overhaul of the user interface" because the five things Ax gives every agent (website: Persistent Memory, Code Intelligence, Spec-Driven Development, Shared Intelligence, AI Independence) are missing from the remote interface, and pages such as Skills are flat ("I can't do anything there"). Nothing in this document is built until the owner approves it. Open decisions are marked **Decision**.

This extends [the ax-admin spec](../ax-admin/SPEC.md). Where the two disagree, this document says so explicitly; the approved text there is not rewritten.

## Problem

ax-admin today is a thin layer of forms around tools: one text box, one tool, the raw answer below it. The navigation follows the tools (Graph, Knowledge, Management, System), not what Ax is for. Concretely:

- **Skills:** you must already know a skill's name to open it. There is no list, no edit, no enable/disable.
- **Rules:** a raw dump of all rules plus a prompt matcher. No detail view, no edit, no enable/disable.
- **Memory:** search only. No overview of what the organisation has learned, no confirm/correct/forget.
- **Specs:** absent. The remote server exposes no spec tool at all.
- **AI independence:** absent. Nothing shows which agents use this Ax, or how to connect another one.

## What the remote server can do today (facts)

Researched on 2026-11-27 (file references in the research notes of this chat):

| Pillar | Remote today | Missing remotely | Exists locally |
|---|---|---|---|
| Persistent Memory | `ax_recall` (query/cue/id, max 25), `ax_history`, `ax_remember` (+confirm; purge/useful/wrong handled but not advertised), `ax_session`, `ax_durable` | list all, edit, enable/disable | `ax_memory::{list, get, update, set_enabled, delete}` behind `/api/memory` in ax-web |
| Code Intelligence | explore, search, node, callers, callees, impact, path, cycles, api, insights, report, affected, context, status | — | — |
| Spec-Driven Development | nothing | all 14 `ax_spec_*` tools | `ax_spec_*` tools (stdio), `/api/specs/*`; approval by a human only (`/api/specs/member-approval`) |
| Shared Intelligence | `ax_rules` without prompt lists all rules with metadata; `ax_skill` by name; `ax_policy_capture` save (write + share:write, project scope) | list skills; edit, enable/disable, delete rules and skills; review queue | `PolicyStore::{list_rules, list_skills, save_rule, save_skill, set_enabled, delete_rule, delete_skill}` behind `/api/policy` |
| AI Independence | `ax_logs` (tool, time, sizes; no client) | which client/agent called; client setup snippets | `remote/export.rs` generates Cursor, VS Code, Cline, Claude Code, ChatGPT and proxy configs (no credentials) |

## Solution

### 1. Navigation and home

The sidebar follows the pillars. Each pillar is a section; pages within it are tasks, not tools.

```text
Overview                 one screen: health of each pillar + what needs attention
Persistent Memory        Vault · Candidates · Sessions
Code Intelligence        Search & explore · Symbol · Impact · Architecture
Spec-Driven Development  Specs · Review queue
Shared Intelligence      Rules · Skills · Capture
AI Independence          Connect an agent · Agent activity · Portability
Environment (admin)      Index & sync · Files · Usage · Call log
Tools                    every listed tool (unchanged: keeps unknown tools usable)
```

- **Overview:** one card per pillar with its key numbers and the next useful action (e.g. "3 memory candidates to confirm", "2 plans awaiting review", "index 4 h old", "5 rules disabled"). Each card links into its pillar.
- Pages still appear only when their tools are listed, so older servers and weaker grants simply show less (unchanged principle).
- The look stays the Command Center's (`outline-badges`, `calm-lists`, `modal-forms`, `wcag-contrast`).

### 2. Pages per pillar

**Persistent Memory**
- *Vault:* list of memories (title, kind, tags, triggers, confidence, last used), filter by kind/tag/text; detail pane with body and linked files; actions: edit, enable/disable, forget (with confirmation), mark useful/wrong. Add memory in a dialog.
- *Candidates:* memories waiting for confirmation, with Confirm / Discard.
- *Sessions:* working context (objective, facts, decisions, open questions) and durable tasks as readable cards instead of a raw form.

**Code Intelligence**
- *Search & explore:* one search box; results as a list; selecting a result opens the symbol.
- *Symbol:* source with line numbers, callers and callees as clickable lists (navigating the graph by clicking), impact (blast radius) and affected tests on demand.
- *Architecture:* communities, god nodes and surprising links from `ax_insights` as lists with drill-down; cycles; full report.

**Spec-Driven Development**
- *Specs:* tree of specs → plans → revisions with status (draft, approved, superseded); detail with the text rendered as Markdown; compare two revisions side by side; provenance (which session/turn produced a revision).
- *Review queue:* finished plans waiting for their parent spec.
- *Actions (write grant):* new spec + first plan, new plan revision, spec amendment — each in a dialog, with the conflict view when someone else changed it first.
- *Approval:* **Decision A** below.

**Shared Intelligence**
- *Rules:* calm list of all rules (id, level badge, scope, enabled, always/trigger), filters by level/scope/status/text; detail pane with the rendered body and metadata; "Which rules match this prompt?" stays as a tool on the page. Actions (admin grant): edit in a dialog (frontmatter fields as a form, body as text), enable/disable, delete with confirmation.
- *Skills:* the same list/detail/edit model for skills. This is what "Skills is flat" asks for.
- *Capture:* turn a sentence ("always …", "never …") into a rule with the existing propose → interview → save flow of `ax_policy_capture`.

**AI Independence**
- *Connect an agent:* for the active environment, ready-to-copy configurations for Cursor, VS Code, Cline, Claude Code and ChatGPT (from `remote/export.rs`), never containing a key. This makes "not tied to one model, vendor or IDE" concrete.
- *Agent activity:* which clients (by MCP `clientInfo.name`/version) called this environment, when last, how often, which tools; from the call log.
- *Portability:* what the organisation owns here (counts of rules, skills, memories, specs, indexed files) and how to take it along (export routes that exist; **Decision C**).

### 3. Remote MCP extension

Reusing the existing core functions; each new tool is listed and callable only with the stated grant, the same way the admin tools work today. Without the grant, `tools/list` and every response stay byte-for-byte as they are (the N1 promise of the approved spec).

| Tool | Grant | Backed by |
|---|---|---|
| `ax_spec_tree`, `ax_spec_compare`, `ax_spec_provenance`, `ax_spec_review` (read) | context | existing handlers |
| `ax_spec_create`, `ax_spec_plan`, `ax_spec_revise`, `ax_spec_amend`, `ax_spec_link` | write | existing handlers |
| `ax_skill` without `name` lists all skills (metadata, no bodies) | context | `PolicyStore::list_skills` |
| **new** `ax_policy_manage`: `get`, `save_rule`, `save_skill`, `set_enabled`, `delete` for rules and skills, project scope only | admin | `PolicyStore::*` |
| **new** `ax_memory_manage`: `list` (paged, filters), `get` | context; `update`, `set_enabled`, `purge` | write | `ax_memory::*` |
| `ax_logs` gains `client` (name/version from `initialize`) per call | admin | remote session records `clientInfo` |

Still not available remotely: global-scope policy, policy restore/history, spec approval (see Decision A), shell-running tools, server configuration.

## Design direction (owner, 2026-11-27)

The owner asked for a **high-end interface with animation that behaves like a persistent application**, and for the Command Center to be used **as a source of functionality only, not of UI**.

This replaces one point of the approved ax-admin spec: "Imports the Command Center stylesheet and theme tokens from `crates/ax-web/web-ui/src` so both look the same". ax-admin gets its own design system and no longer imports Command Center styles or components (`@cc/...`). Rules that are about behaviour still apply (`wcag-contrast`, `calm-lists` for list density, `modal-forms`); `outline-badges` applies to the badge shape only.

### Visual language

The Ax brand as on the website, not the Command Center:

- Ground: near-black with the lime halftone grid (already on the connect screen) behind the whole application, calmer behind content.
- Type: Oxanium for headings and numbers, Archivo for text, IBM Plex Mono for labels, ids and code. Fonts are bundled in the binary (no requests to font services; the app runs on loopback).
- Colour: lime `#b9ff6a` as the one accent; level colours for rules (CRITICAL, WARNING, INFO) as outline badges; all text pairs meet WCAG AA.
- Surfaces: glass-free dark cards with a hairline border that lights up on hover/focus, mono "eyebrow" labels (`01 · PERSISTENT MEMORY`), generous spacing. Each pillar has its own small icon and numbered eyebrow, as on the website.

### Motion

- Page changes: a short cross-fade + rise (≤ 220 ms) through the View Transitions API, falling back to CSS.
- Lists: rows enter with a short stagger the first time; filtering animates removal and reorder (FLIP); the selected row's detail pane slides in.
- Numbers on the Overview count up once; status dots pulse only while something runs (index, start).
- Dialogs scale in from their trigger; toasts slide in and stack.
- All motion is off with `prefers-reduced-motion` and while the tab is hidden; nothing animates layout-critical content after the first paint; no animation library (CSS, Web Animations and View Transitions only).

### Experience modes (owner, 2026-11-27)

The owner asked to make the interface feel less complex by letting people choose how much they see, "and make it fun, e.g. novice and hardcore". Three modes, chosen in Settings (top bar) or the command palette, remembered per browser (not per connection), default **Pro**:

| Mode | Tagline | Shows |
|---|---|---|
| Novice | Training wheels on. | Overview, Memory vault, Code search and explore, Rules and Skills (read, enable/disable) |
| Pro | The good stuff, no clutter. | + editing and deleting rules/skills, Capture, Symbol, Architecture, Index status, Sessions, Index & sync, Usage |
| Hardcore | Every switch, every wire. You asked for it. | + Tools (any tool), Call log, Files, raw JSON of every answer, the durable store |

A mode only hides; it never grants. What the server allows (the credential's grants) still decides which actions work, and a hidden page's address falls back to the Overview.

### Behaves like a persistent application

- **Nothing reloads:** pages stay mounted once visited (keep-alive), so switching pillars keeps filters, selection, scroll position and unsent form text.
- **Instant from cache:** each tool result is cached per connection and shown at once, then refreshed in the background (stale-while-revalidate); a small indicator shows when data is refreshing or stale.
- **Remembered:** the last page, selection and filters per connection survive closing the browser tab and restarting ax-admin (browser storage, no secrets, cleared when a connection is removed).
- **Deep links:** every view has an address (`#/shared/skills/startup`), so back/forward and bookmarks work.
- **Live:** the Overview and Environment pages refresh on a calm interval while visible; changes made in ax-admin update every view that shows the same item (one store per connection).
- **Optimistic actions:** enable/disable and similar toggles change at once and roll back with a message if the server refuses.
- **Command palette:** Cmd/Ctrl+K opens a palette to jump to any page, rule, skill, memory or symbol.
- **App window:** ax-admin can be installed as an app (web app manifest + icon), so it opens in its own window from the dock/start menu instead of a browser tab. **Decision D** covers whether ax-admin itself also keeps running in the background.

## Decisions taken with the owner (2026-11-27)

| Question | Answer |
|---|---|
| A. Spec approval in ax-admin | **Approve via admin**: a new admin-only remote approval that records the signed-in human (OAuth subject or API-key id) as the approver. Gets its own review in the Specs phase. |
| B. Delivery | **In phases**: (1) navigation + Overview + Shared Intelligence, (2) Persistent Memory, (3) Spec-Driven Development, (4) AI Independence. Each phase is tested on a local build before the next starts. |
| C. Portability | **Remote export too**: an admin tool that exports knowledge (OKF / policy pack), in phase 4. |
| Design | **Own high-end design with motion, behaves like a persistent application; Command Center for functionality only** (see Design direction). |

## Phase 1: navigation, Overview, Shared Intelligence

### Server (crates/ax-mcp)

- `ax_skill` without `name` returns all skills: `{skills:[{name, description, level?, scope, enabled, alwaysApply, priority, tags, status, group}]}`, no bodies. Context grant (same as `ax_skill` today). With `name` it behaves exactly as today.
- New `ax_policy_manage`, admin grant only, added to `ADMIN_TOOLS` (and `ADMIN_MUTATING_TOOLS` for the writing actions):
  - `get` `{kind: rule|skill, id}` → full item (frontmatter + body).
  - `save` `{kind, item:{frontmatter, body}, basedOn?}` → creates or replaces a **project-scope** item through `PolicyStore::save_rule` / `save_skill`. Refuses any other scope, a `rootId`, and `projectPath`.
  - `set_enabled` `{kind, id, enabled}` → `PolicyStore::set_enabled`.
  - `delete` `{kind, id}` → `PolicyStore::delete_rule` / `delete_skill`, project scope only.
  - After a write the policy index is refreshed the same way the Command Center does it, so the next `ax_rules` / `ax_skill` / preflight sees the change.
- Without the admin grant, `tools/list` and all responses stay as they are (N1). The stdio server gets `ax_policy_manage` too (same handler), so CLI/IDE parity holds (rule `cli-mcp-parity-ide-rules`).

### ax-admin

- Sidebar by pillar (section names as in "Navigation and home"); phase-1 pages: Overview, Code Intelligence pages (the existing Status/Search/Nodes/Explore/Insights moved under it, unchanged inside), Shared Intelligence (Rules, Skills, Capture), Persistent Memory (the existing Memory and Sessions pages moved, unchanged inside), Environment (existing admin pages), Tools. Specs and AI Independence appear in later phases.
- **Overview:** cards for Code Intelligence (nodes, files, last index, pending files), Shared Intelligence (rules and skills by enabled/disabled, CRITICAL count), Persistent Memory (search entry), Environment (admin only: last index, call volume). Each card links to its pages.
- **Rules:** list (id, level badge, scope, enabled, always/triggers), filters (level, scope, enabled, text), detail pane with rendered body and metadata. Admin: Edit (dialog: id, level, scope fixed to project, alwaysApply, triggers, globs, priority, tags, body), Enable/Disable, Delete (confirmation). "Which rules match this prompt?" stays.
- **Skills:** same as Rules for skills.
- **Capture:** sentence → `ax_policy_capture` propose → the interview questions as a form → save (write grant).

### Acceptance criteria phase 1

- F1. With a context-only key, Skills lists every skill of the project without typing a name, and a skill opens with its text. No edit controls are shown.
- F2. With an admin key: editing a skill's body and saving it is visible in `ax_skill` straight away and in the next `ax_preflight` inject; disabling it removes it from preflight; deleting asks first and removes it.
- F3. F1/F2 hold for rules; filters by level, scope and enabled work.
- F4. `ax_policy_manage` refuses: a non-admin credential (not listed, direct call denied), `scope` other than project, a `rootId`, `projectPath`, and an id containing path separators.
- F5. A context-only and a write-only credential get exactly today's `tools/list` (recorded list), and `ax_skill` with `name` answers byte-for-byte as before.
- F6. Overview shows live numbers for each visible card and every card's link opens its page.
- F7. Navigation shows pillars; a pillar without any listed tool is hidden; `#/old-page` addresses from before still open the moved page.
- F8. Tested on a local release build in the browser against a real `ax mcp remote serve` (test setup and your own server), plus Rust tests for F1-F5 and UI unit tests.

## Acceptance criteria (summary; detailed per phase once B is decided)

- P1. Navigation shows the five pillars plus Environment and Tools; a pillar is hidden when none of its tools are listed.
- P2. Overview shows one card per visible pillar with live numbers from the server and at least one action link.
- P3. Skills: all skills are listed without typing a name; a skill opens in a detail pane; with the admin grant it can be edited, disabled and deleted, and the change is visible through `ax_skill` and in the next preflight.
- P4. Rules: same as P3 for rules; filters by level, scope and enabled.
- P5. Memory: the vault lists memories with paging; with write access a memory can be edited, disabled and forgotten; candidates can be confirmed.
- P6. Specs: the tree, a revision's text, a comparison of two revisions and provenance are shown with context access; create/revise/amend work with write access and show the conflict view on a stale base.
- P7. Agent activity lists clients by name with last call time and call count; Connect an agent produces configurations without credentials.
- N1. Credentials without the new grants see exactly today's tool list and responses (recorded-list test, as E1).
- N2. Every new write tool is refused without its grant (direct-call tests), and refuses global scope and `projectPath`.
- N3. No key or token appears in any page, log or exported configuration (as A9).

## Not in scope

- Graph canvas, LSP, ship, the agent terminal, server settings and prices (unchanged from the approved spec).
- Editing global (company/private) policy remotely.
- Team sharing (`/api/policy/share`).

## Phase 1: what was built (2026-11-27)

Delivered as approved, with these differences and notes:

- **Server** (`crates/ax-mcp`): `ax_skill` without `name` lists all skills (metadata only); `ax_policy_manage` with `get`, `save`, `set_enabled`, `delete`, admin grant only, on stdio and remote (not in the default local catalogue; callable by name). Writes go through `PolicyStore`, whose database generation refreshes the matcher; no separate re-index is needed. `get` takes no index slot. Extra refusal not in the spec: a caller-supplied `frontmatter.source` (it would allow writing a file anywhere). `basedOn` (stale-write check) is not implemented.
- **Design system**: own tokens, components and fonts (`@fontsource-variable/oxanium`, `@fontsource-variable/archivo`, `@fontsource/ibm-plex-mono`, versions as the website); the `@cc` link to the Command Center is removed and the strict TypeScript options now apply to all of `src/`.
- **Pages**: pillar navigation with legacy addresses redirected; Overview; Rules and Skills (list, filters, detail, switch, edit, new, delete, match tester); Capture; the existing pages moved under their pillar unchanged inside.
- **Behaviour**: keep-alive pages, per-connection result cache with background refresh and a restart snapshot, remembered route and filters, optimistic switches, command palette, view transitions, experience modes, installable app window (manifest + icon).
- **Tests**: UI unit tests 56 (page model, modes, routes, cache, policy model); Rust: ax-admin 45, remote_admin 21 (F1-F4), remote_mcp 14; Playwright browser story 10/10 on a local release build, including a new step for rules, skills, palette and modes.
- **Not covered**: phases 2-4; a test of the restart snapshot in a real browser restart; Windows and Safari (view transitions fall back to no animation there).
- **Found in passing, not fixed here**: remote `ax_policy_capture` save very likely accepts `frontmatter.source` the same way (absolute paths are accepted by `resolve_source_path`), which would let a caller with write access write a policy file outside the project.

## Phase 2: Persistent Memory (approved 2026-11-27)

The owner, after using phase 1: "memory en sessions zie ik niet terug, dus dat moet beter" (I don't see memory and sessions, that has to improve). Taken as the go-ahead for phase 2.

### Problem

The Vault shows nothing until you search, and Sessions shows only the working context of ax-admin's own connection, not the sessions of the agents that use the environment.

### Server (crates/ax-mcp)

| Tool | Grant | Actions |
|---|---|---|
| **new** `ax_memory_manage` | context: `list`, `get`; write: `update`, `set_enabled`, `forget` | `list {limit ≤ 100 (50), offset, kind?, text?, session?, enabled?}` → `{total, memories:[{id, kind, title, summary (≤ 200 chars), tags, files, confidence, source, enabled, tier, sessionId?, createdAt, updatedAt}]}`; `get {id}` → `{memory:{… , body}}`; `update {id, title?, body?, tags?, kind?}`; `set_enabled {id, enabled}`; `forget {id}` |
| **new** `ax_sessions` | admin | `list {limit ≤ 100 (50), offset}` → `{total, sessions:[{id, objective, updatedAt, counts:{facts, decisions, openQuestions, files, symbols}, memories, calls?, lastCallAt?}]}` newest first, only this project; `get {id}` → `{session:{id, objective, facts, files, symbols, decisions, openQuestions, updatedAt}, memories:[list rows], calls:[{tool, at, ok, durationMs}] (latest 50, when the call log knows the session)}` |

- Memories are project-wide already (`ax_recall` returns any memory), so listing them needs no new grant. Changing them needs write, as `ax_remember` does.
- Sessions of other connections are private to their connection on the remote server; listing them is therefore admin-only, and only for the pinned project. `ax_session` keeps working as today.
- Same refusals as the other remote tools (`projectPath`, ids with path characters), and N1: without the grants, `tools/list` and answers stay unchanged.

### ax-admin

- **Vault**: the memory list is shown at once (newest first, paged), with filters (text, kind, on/off) and the Overview question as the starting text filter; detail pane with the body as Markdown, tags, files, confidence, tier, source and the session it came from (link to the session for admins). Pro: edit (title, kind, tags, body), switch off, forget (asks first). Add memory stays (write).
- **Sessions** (admin): list of the agents' sessions (objective, last activity, counts), detail with objective, decisions, open questions, facts, files and symbols as readable sections, the memories made in that session, and its recent calls. Without the admin grant the page shows this connection's own working context, as today.
- Overview: the memory card shows the number of memories and the newest titles; with admin, the number of active sessions today.

### Acceptance criteria phase 2

- M1. With a context-only key the Vault lists memories without typing anything, pages through them, and filters by text, kind and on/off; a memory opens with its full text.
- M2. With a write key: edit, switch off and forget work and show in `ax_recall`; without write the controls are hidden and the tool refuses.
- M3. With an admin key the Sessions page lists this project's sessions newest first; a session opens with its working context, its memories and its recent calls.
- M4. A non-admin credential does not see `ax_sessions` and a direct call is refused; no session of another project is ever listed.
- M5. Tested on a local release build (unit, remote tests, browser story).

### Phase 2: what was built (2026-11-27)

- **Server**: `ax_memory_manage` (list/get with context; update/set_enabled/forget with write) and `ax_sessions` (admin, read-only, this project only). Differences from the contract above: the memory list filter by session is `fromSession` (the remote server overwrites `session` with the connection's chat id); sessions report `lastActivityAt`; a session's `calls` are its activity events (turns and hooks from `ax_activity_event`), because the MCP call log has no session column; `agent` and `model` come from `agent_session_log` where the session id matches; `forget` purges (cues, links and vectors too, with a tombstone so sync cannot restore it); write answers carry `memoryId`, not `id`. Both tools are never replaced by a context-cache stub.
- **Fixed in passing**: `ax_recall` treated the caller's `session` as a memory filter, so remote callers and agents that pass their chat id only got memories from the current chat. The filter is now `fromSession`; callers that relied on the old behaviour get project-wide results.
- **ax-admin**: Vault (list at once, paging, filters by text, kind and on/off, detail, switch, edit, forget, add, "Ask by meaning"), Sessions (agent sessions with objective, agent, model, activity and badges; detail with decisions, open questions, facts, files, symbols, memories left behind and activity), Overview memory card with counts and the newest titles. Without the new tools both pages fall back to the previous forms.
- **Tests**: remote_admin 25 (M1-M4), remote_mcp 15, ax-mcp lib 192 (the known live-repo failure aside), ax-usage 348, ax-memory 49; UI unit tests 64; browser story 11/11 on a local release build, including a memory and sessions step.
- **Not done**: a CLI equivalent (`ax memory list/get/...`, asked for by the `memory-mcp-cli-parity` rule); README and memory guide; case-insensitive text filter beyond ASCII. Memories made through remote chats usually show no session link, because a memory takes its session id from the hook's turn file.

## Phase 3: Command Center parity (DRAFT, awaiting the owner's approval)

Status: **draft, not approved.** Written on 2026-11-27. Part of it was built before this draft existed (see "Already built" below); that work is recorded here so it can be reviewed and, where the owner disagrees, changed or removed. Nothing listed under "Still to build" starts before approval.

### Why

The owner asked twice for the Command Center (`ax web`) to be the measure: "review the full Command Center application again, compare it with ax-admin, and make no concessions on functionality", and "go through all ax web functionality again, make sure the menus are positioned well and that the pages in ax web come back, with a different UI: a professional one with animation". The full comparison is in [GAP.md](GAP.md): 148 capabilities, of which 31 were present, 16 partial and 101 missing before this phase; 15 only make sense locally.

### Changes to earlier parts of this spec (proposed)

- **Navigation** (replaces "Navigation and home"): the sidebar follows the Command Center's order, not the pillars. Groups: Overview · Policy (Rules, Skills, Specs & plans, Capture) · Code (Search, Symbol, Explore, Architecture, Files) · Reference (Vault, Sessions) · Activity (Call log, Stats, Usage) · System (Index & sync, Tools). The pillar stays the page eyebrow and the Overview card. Earlier addresses redirect.
- **Not in scope** (narrows the list): the graph canvas, LSP, server settings and prices move into scope (P4 and P5 below). Still out of scope: editing company or private policy remotely, and the 15 LOCAL-only capabilities of GAP.md.
- **Spec tools** (replaces the `ax_spec_*` rows of "Remote MCP extension"): instead of listing the fourteen `ax_spec_*` agent tools remotely, one admin tool `ax_specs` serves people. The agent tools keep their own contract and stay local until a later decision.

### Already built (in review, not approved)

- **Server** (`crates/ax-mcp`): `ax_specs`, admin grant only, with `list`, `get` (all revisions of a spec), `plan` (all revisions of a plan), `save` (new draft from `basedOn`), `approve` (one revision) and `import` (finished plans from the project's own `.claude`, `.cursor`, `.codex`, `.gemini` and `.kiro` plan folders; never the home folder or other projects). `save`, `approve` and `import` count as index-changing calls; for OAuth clients the reads need `share:read`, the changes `share:write`. CLI: `ax specs list|get|plan|save|import|approve`. Docs: MCP reference, CLI reference, remote-admin guide.
- **ax-admin**:
  - Navigation as proposed above.
  - Specs & plans: list by state (approved, waiting for approval, never approved), reader for any revision, changes since the approved revision as a line diff, history, plans, edit in the slide-out editor (saves a draft), approve with confirmation, import project plans.
  - Rebuilt with their own interface instead of tool forms: Search (kinds, files, filters, recent searches), Symbol (source with line numbers and colouring, neighbourhood diagram, callers, callees, impact), Explore (answer cards with source and call path, suggested questions), Architecture (interactive map of communities and most-connected symbols, community list, report), Files (folder tree, language filter, file detail with symbols), Stats (index figures, languages, kinds, freshness, caches), Index & sync (operation cards with running state, outcome and run history).
  - Answers that a server sends as JSON text only are read as data.
  - Later in the same round: one badge style for the whole app (quiet square outline, faint border); the Architecture map redrawn for speed (no constant animation or filters, hover kept inside the map, pan and zoom without redrawing the page, the communities list paged) with a pulsing orbit on the selected node and a fuller detail panel; Stats on one screen; token savings on Usage; detailed rows and a compact per-tool table in the Call log; calls queued per connection with retry on HTTP 429.
- **Server, also in this round**: `ax_insights` takes `communityLimit`; `ax_expand` pages report `chars` and `total`; a JSON reply never gets the pending-files note; `ax_logs` rows add the savings estimate (`savingsEligible`, `tokensSaved`, `counterfactualFiles`, `counterfactualTokens`, `counterfactualExactFiles`, `replicaOrigin`). This changes the field list that E7 of the ax-admin spec pinned; it stays numbers only, never arguments or bodies.
- **Tests at the time of writing**: UI unit tests 112; browser story 11/11 on a local release build; ax-mcp lib 195 with the known live-repo failure aside (`unchanged_catalog_and_memory_titles_are_sent_once_per_session`, fails without these changes too); remote_admin 25; remote_mcp 15.

### Open points in what is built

- **Decision A is not met yet**: `ax_specs approve` approves without recording the signed-in person (OAuth subject or API-key id) as the approver. Proposed: the remote server passes the principal to the tool and the revision stores it; the Specs page shows who approved.
- Approving writes `docs/specs/<id>/SPEC.md` into the project, as the Command Center does. Proposed: keep, and say so in the approve confirmation.
- No stale-write check beyond `basedOn` on save; two people approving different revisions at once is last-write-wins.

### Still to build in phase 3 (after approval)

**Specs**
- Create a spec with its first plan, add a plan revision, amend a spec, choose between alternative plans and compare two plans, each in the slide-out editor with the conflict view on a stale base.
- Provenance per revision (session and turn) and the import review queue.
- New `ax_specs` actions for these, admin grant, backed by the existing `spec_hierarchy` functions with `projectId` pinned to the connection's project.

**Rules and skills**
- Revision history and restore (`ax_policy_manage` `revisions`, `restore_revision`) and the `basedOn` stale check on save.
- The review queue of proposed policy changes (`ax_policy_review`, admin).
- Policy packs from git and zip packages: build, preview, diff, restore (`ax_policy_pack`, `ax_policy_package`, admin).
- The skill catalog: search, install, audit, publish (`ax_skill_catalog`, admin).

### Later phases (outline, each needs its own approval)

- **P4, memory and code**: memory review inbox, health, related, files and diff; wikilinks and backlinks (`ax_links`); a full graph canvas with as-of and export (`ax_graph`); file source viewer and outline (`ax_files` actions); unresolved references and LSP status and enrich (`ax_unresolved`, `ax_lsp` admin).
- **P5, agents, savings and operations**: connect an agent and clients per call; savings timeline and prices (`ax_savings`, `ax_pricing`); live trace and MCP quality (`ax_trace`, `ax_mcp_quality`); settings (`ax_config`); access management and sharing behind an owner grant.

### Decisions for the owner

| Question | Options |
|---|---|
| E. Remote live trace | Show call metadata only (default) / also show call payloads to admins |
| F. `ax_ship` remotely | Not offered (default) / admin may run the quality gate, which runs commands on the host |
| G. Company and private policy | Stay local only (as now) / editable remotely behind a new owner grant |

### Acceptance criteria phase 3

- S1. The sidebar shows the groups above in that order; every address used before phase 3 still opens its page.
- S2. With an admin key, Specs & plans lists every registered spec with its state; any revision can be read; the changes since the approved revision are shown; a draft can be saved and a revision approved, and the approved version is what the next preflight binds.
- S3. An approval records the approving person, and the Specs page shows it.
- S4. Create, plan revision, amendment and plan choice work from the Specs page and refuse a stale base with the conflict view.
- S5. Rules and skills show their revision history and can be restored; a save on a stale base is refused.
- S6. Without the admin grant `ax_specs` and the new policy tools are not listed and a direct call is refused; `tools/list` for other credentials is unchanged (N1).
- S7. Every page named under "Already built" works against a real `ax mcp remote serve` on a local release build: unit tests, remote tests and the browser story, with a browser step for Specs & plans.
- S8. Docs and CLI equivalents for every new tool and action, in the same change.
