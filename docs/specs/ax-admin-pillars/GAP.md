# ax-admin vs Command Center: functional gap overview

Written on 2026-11-27 for [the pillars spec](SPEC.md). Draft; nothing here is approved.

## Purpose and how to read this

The owner asked for "no concessions on functionality": everything a person can do in the Command Center (`ax web`) should be possible in ax-admin, unless it cannot make sense against a remote server. This document lists each user-facing capability of the Command Center and says whether ax-admin has it. It compares functions only. The Command Center's look is not a model for ax-admin (see "Design direction" in the spec).

The two applications reach Ax differently:

- The Command Center runs on the same computer as the project and calls its own REST API (`crates/ax-web/src`, `/api/...`).
- ax-admin talks to a remote MCP server and can call only the tools that server lists. `crates/ax-mcp/src/remote/server.rs` decides which ones: `CONTEXT_TOOLS` (any key), `WRITE_TOOLS` (`ax_remember`; plus write actions of `ax_policy_capture` and `ax_memory_manage`), and `ADMIN_TOOLS` (`ax_sync`, `ax_index`, `ax_policy_index`, `ax_files`, `ax_cost`, `ax_tool_economics`, `ax_budget`, `ax_optimization_advice`, `ax_logs`, `ax_policy_manage`, `ax_sessions`). Its own small server (`crates/ax-admin/src`) only discovers, starts and restarts local MCP servers, keeps saved connections and handles sign-in.

Columns:

- **Capability**: what the user can do.
- **CC where**: the Command Center file that offers it (paths under `crates/ax-web/web-ui/src/`).
- **Admin**: `have` (works in ax-admin today, checked in `crates/ax-admin/web-ui/src`), `partial` (some of it), `missing`.
- **What it takes**:
  - `UI only: tool` means the named tool is already callable remotely with the stated grant (checked against `remote/server.rs`).
  - `Server: ...` means a tool must be added to the remote lists or a new tool or action must be written. Tool names marked *new* do not exist yet.
  - `LOCAL only: reason` means it does not make sense against a remote server.
- **Phase**: P3, P4 or P5. P3 finishes managing rules, skills and specs; P4 memory and code; P5 agents, savings and operations. `-` means no work (have, or local only).

Tools that exist in `crates/ax-mcp/src/tools.rs` but are not remotely listed today: all 14 `ax_spec_*`, `ax_lsp`, `ax_ship`, `ax_diagnostics`, `ax_memories`, all `ax_neural_*`.

## Capability matrix

### 01 Persistent Memory

| Capability | CC where | Admin | What it takes | Phase |
|---|---|---|---|---|
| List memories at once, paged, newest first | pages/Memory.tsx | have | - | - |
| Filter by text, kind, on/off | pages/Memory.tsx | have | - | - |
| Filter by source (git, manual, CLI turn) and tier | pages/Memory.tsx, memoryTier.ts | missing | Server: `ax_memory_manage list` gains `source`, `tier` filters | P4 |
| Memory detail: body, tags, files, confidence, tier, source | pages/Memory.tsx, memoryDetail.ts | have | - | - |
| Edit title, body, tags, kind | pages/Memory.tsx | have | - | - |
| Switch a memory on/off | pages/Memory.tsx | have | - | - |
| Delete (forget) a memory | pages/Memory.tsx | have | - | - |
| New memory | pages/Memory.tsx | have | - | - |
| Recall by meaning (hybrid search) with scores | pages/Memory.tsx | have | - | - |
| Search the permanent archive (hits marked archive) | pages/Memory.tsx | missing | UI only: `ax_recall` `depth=archive` (context) | P4 |
| Review inbox: list candidates, confirm, reject | pages/Memory.tsx (`fetchMemoryReview`) | partial | Confirm is UI only: `ax_remember action=confirm` (write). Listing candidates: Server: `ax_memory_manage list` filter `candidate` | P4 |
| Memory health (counts, stale, duplicates) | pages/Memory.tsx (`fetchMemoryHealth`) | missing | Server: `ax_memory_manage action=health` | P4 |
| Related memories of one memory | pages/Memory.tsx (`fetchMemoryRelated`) | missing | Server: `ax_memory_manage action=related` | P4 |
| Linked files and their git changes and diff | pages/Memory.tsx, MemoryDiffHover.tsx | missing | Server: `ax_memory_manage action=files` / `diff` | P4 |
| Images attached to a memory (lightbox) | ImageLightbox.tsx, `/api/memory/{id}/image` | missing | Server: `ax_memory_manage action=image` (base64) | P4 |
| `[[wikilinks]]` and backlinks between memories, rules, skills | wikilinks.ts, LinkedBody.tsx, LinkPicker.tsx | missing | Server: *new* `ax_links` (context; `links`, `backlinks`, `graph`) | P4 |
| Markdown/WYSIWYG editor with link picker | MarkdownEditor.tsx, WysiwygEditor.tsx | partial | UI only (text editor with preview exists; link picker needs `ax_links`) | P4 |
| Capture memories from git commits | pages/Memory.tsx (`captureGitMemories`) | missing | Server: *new* `ax_memory_manage action=capture_git` (admin, runs git on the host) | P4 |
| Sync the docs catalog into memory | pages/Memory.tsx (`syncDocsCatalog`) | missing | Server: *new* admin action, e.g. `ax_memory_manage action=sync_docs` | P4 |
| History: when a file, symbol or topic changed | pages/Memory.tsx (turn memories) | partial | UI only: `ax_history` (context). Only on the fallback page today | P4 |
| Embedding status of the vault | EmbedSettingsSection.tsx | missing | Server: add `ax_neural_status` to `ADMIN_TOOLS` (read) or extend `ax_status` | P5 |
| OKF export, validate, publish | OkfSettingsSection.tsx | missing | Server: *new* admin `ax_okf` (`export` returns the file, `validate`, `publish`) (spec Decision C) | P5 |
| Vault folders (extra folders as vault sources) | VaultFoldersCard.tsx | missing | LOCAL only: uses a folder picker on the host's file system | - |
| Mount the vault as a WebDAV drive | VaultMountCard.tsx, src/dav | missing | LOCAL only: mounts a drive on the user's own computer | - |

### 02 Code Intelligence

| Capability | CC where | Admin | What it takes | Phase |
|---|---|---|---|---|
| Index overview: nodes, edges, files, DB size, languages, unresolved | pages/Stats.tsx | have | - (`ax_status` on Index and Overview) | - |
| Symbol full-text search | pages/Search.tsx | have | - | - |
| Ask how something works (explore) | (agents only; CC has no page) | have | - | - |
| Browse all symbols, filter by kind and language | pages/Nodes.tsx | missing | Server: `ax_search` gains `kind`, `language`, `limit`, `offset` and an empty query | P4 |
| Symbol detail: source, callers, callees | NodeDetail.tsx | have | - | - |
| Navigate by clicking callers and callees | NodeDetail.tsx | partial | UI only: `ax_node`, `ax_callers`, `ax_callees` (results are raw today) | P4 |
| Impact of a change | `/api/impact` | have | - | - |
| Graph canvas (force layout, density slice, centre on node) | pages/Graph.tsx, ForceGraphCanvas.tsx | missing | Server: *new* `ax_graph` (context; nodes and edges by density, around a node) | P4 |
| Graph display settings (forces, groups, colours, labels, filters) | GraphSettingsPanel.tsx | missing | UI only once `ax_graph` exists | P4 |
| Graph as of a past time | pages/Graph.tsx (`fetchGraphAsOf`) | missing | Server: `ax_graph` `asOf` | P4 |
| Newly added nodes highlighted (recent) | pages/Graph.tsx (`fetchRecentGraph`), node_tracker.rs | missing | Server: `ax_graph` `since` | P4 |
| Live graph updates while indexing | `streamGraph`, `/api/graph/stream` | missing | Server: `ax_graph since` polled (no push over MCP today) | P4 |
| Graph export in several formats | `/api/graph/export`, graph_export.rs | missing | Server: `ax_graph action=export format=` | P4 |
| Business-domain overlay on the graph | domain_graph.rs (`fetchDomainGraph`) | missing | Server: `ax_graph layer=domain` | P4 |
| Policy graph (rules, skills, memories and their links) | PolicyGraphOverlay.tsx | missing | Server: `ax_links action=graph` | P4 |
| Insights: communities, hubs, surprising links | `/api/insights` | have | - | - |
| Full architecture report | (CLI) | have | - | - |
| File list | pages/Files.tsx | have | - (`ax_files`, admin) | - |
| File tree explorer with language and path filter | pages/Files.tsx, FileTree.tsx | partial | UI only: `ax_files` (admin) gives the list; tree and filters are UI. Context users need `ax_files` in `CONTEXT_TOOLS` | P4 |
| Source viewer with line numbers | SourceViewer.tsx (`fetchSource`) | missing | Server: `ax_files action=source path=` (context) | P4 |
| Symbol outline of a file | SymbolOutline.tsx | missing | Server: `ax_files action=outline path=` | P4 |
| File preview (images, Markdown) | FilePreview.tsx, PreviewZoom.tsx | missing | Server: `ax_files action=source` with base64 for binaries | P4 |
| Unresolved references: summary by kind, list, filter | pages/Unresolved.tsx | missing | Server: *new* `ax_unresolved` (context; `summary`, `list`) | P4 |
| Reconcile unresolved references | `reconcileUnresolved` | missing | Server: `ax_unresolved action=reconcile` (admin, mutating) | P4 |
| Language servers: status | pages/Unresolved.tsx, lspServers.ts | missing | Server: add `ax_lsp` to `ADMIN_TOOLS` (`status`) | P4 |
| Enrich with LSP, progress, cancel | pages/Unresolved.tsx | missing | Server: `ax_lsp` to `ADMIN_TOOLS` and `ADMIN_MUTATING_TOOLS` (`enrich`); *new* `progress`, `cancel` actions | P4 |
| Install a language server | pages/Unresolved.tsx (`/api/lsp/install`) | missing | LOCAL only: runs a package installer on the host | - |

### 03 Spec-Driven Development

No spec tool is remotely listed today. Every row below needs the spec tools in the remote lists, with `projectId` pinned to the connection's project (as `projectPath` is refused today).

| Capability | CC where | Admin | What it takes | Phase |
|---|---|---|---|---|
| List specs and their plans, search, filter by kind and status | pages/Specs.tsx, pages/SpecWorkspace.tsx | missing | Server: `ax_spec_tree` to `CONTEXT_TOOLS` | P3 |
| Read a spec or plan version as Markdown, with sections | pages/SpecsDetail.tsx | missing | Server: *new* `ax_spec_revisions` (context; spec or plan id, with bodies) | P3 |
| Version history of a spec and of a plan | pages/Specs.tsx (`/{id}/revisions`, `/plan/{id}/revisions`) | missing | Server: `ax_spec_revisions` | P3 |
| Compare two versions (diff) | pages/SpecsDetail.tsx | missing | UI only once `ax_spec_revisions` exists; plans also `ax_spec_compare` to `CONTEXT_TOOLS` | P3 |
| Provenance: session, turn and spec version behind a plan | `/api/specs/provenance` | missing | Server: `ax_spec_provenance` to `CONTEXT_TOOLS` | P3 |
| Review queue (finished plans waiting) and import review | pages/SpecWorkspace.tsx ("Needs review"), `/review` | missing | Server: `ax_spec_review` to `CONTEXT_TOOLS` | P3 |
| Create a spec with its first plan | `/api/specs/with-plan` | missing | Server: `ax_spec_create` to `WRITE_TOOLS` | P3 |
| Edit a spec (save a new revision) | pages/Specs.tsx (`POST /{id}/revisions`) | missing | Server: `ax_spec_amend` to `WRITE_TOOLS` | P3 |
| New plan under a spec, plan revision | pages/SpecWorkspace.tsx (`/plan-revision`) | missing | Server: `ax_spec_plan`, `ax_spec_revise` to `WRITE_TOOLS` | P3 |
| Alternative plan and choosing the selected plan | pages/Specs.tsx (`/alternative-plan`, `/plan-selection`) | missing | Server: `ax_spec_plan`, `ax_spec_select` to `WRITE_TOOLS` | P3 |
| Approve a spec version as a human | pages/Specs.tsx (`/{id}/approve`, `/member-approval`) | missing | Server: *new* admin approval recording the signed-in principal (spec Decision A); `ax_spec_approve` today records an agent | P3 |
| Flag a spec or plan as needing review | `/api/specs/flag` | missing | Server: `ax_spec_flag` to `WRITE_TOOLS` | P3 |
| Link a spec to a rule or skill | `/api/specs/policy-link` | missing | Server: `ax_spec_policy` to `WRITE_TOOLS` | P3 |
| Confirm compatibility of a plan with a new spec version | `/api/specs/compatibility` | missing | Server: `ax_spec_compatibility` to `WRITE_TOOLS` | P3 |
| Link a session to a plan | `/api/specs/session-link` | missing | Server: `ax_spec_link` to `WRITE_TOOLS` | P3 |
| Import and classify existing documents as specs | `/api/specs/import`, `/classify` | missing | Server: *new* `ax_spec_import` (write; `classify`, `import`) | P3 |
| Context and evidence pane (memories, log lines of a plan) | pages/SpecWorkspace.tsx | missing | UI only: `ax_memory_manage list fromSession`, `ax_logs`; plus `ax_spec_provenance` | P3 |
| Continuity panel: copy session, chat and turn ids, copy prompt | ContinuityPanel.tsx, SessionHop.tsx | missing | UI only once `ax_spec_tree` and `ax_sessions` are listed | P3 |
| Context authority: manifests and replay scorecard | ManifestAuthorityPanel.tsx | missing | Server: *new* `ax_context_authority` (admin; `manifests`, `replay`) | P5 |

### 04 Shared Intelligence (rules, skills, policy, sharing)

| Capability | CC where | Admin | What it takes | Phase |
|---|---|---|---|---|
| List rules and skills with counts | pages/PolicyRules.tsx, PolicySkills.tsx | have | - | - |
| Filter by level, scope, on/off, text | pages/PolicyRules.tsx | have | - | - |
| Filter by always apply, database, policy layer | pages/PolicyRules.tsx | partial | UI only: `ax_rules`, `ax_skill` (fields are in the list) | P3 |
| Detail with rendered body and metadata | PolicyBodyCard.tsx, PolicyMetaView.tsx | have | - | - |
| Switch on/off | pages/PolicyRules.tsx | have | - | - |
| Select several and switch or delete them together | pages/PolicyRules.tsx ("Select all visible") | missing | UI only: `ax_policy_manage set_enabled` / `delete` per item (admin) | P3 |
| New rule or skill | pages/PolicyRuleEditor.tsx, PolicySkillEditor.tsx | have | - | - |
| Edit id, level, description, always apply, triggers, globs, priority, tags, body | PolicyRuleInlineWorkspace.tsx, PolicySkillInlineWorkspace.tsx | have | - | - |
| Edit group and skill context task | PolicyPropertiesEditor.tsx | missing | UI only: `ax_policy_manage save` (frontmatter fields) | P3 |
| Autotag and auto-group skills | AutoGroupModal.tsx, skillGroups.ts | missing | UI only: `ax_policy_manage save` per item | P3 |
| Delete with confirmation | pages/PolicyRules.tsx | have | - | - |
| Stale-write check when someone else saved first | (CC reloads) | missing | Server: `ax_policy_manage save basedOn` (in spec, not built) | P3 |
| Revision history per item and restore an old revision | PolicyRevisionHistory.tsx (`/rules/{id}/revisions`) | missing | Server: `ax_policy_manage action=revisions` / `restore_revision` | P3 |
| Removed items: history and restore | (`ax policy`), `/package/restore` | missing | UI only: `ax_policy_index action=history` / `restore` (admin) | P3 |
| Hash audit of policy files vs database | (`ax policy audit`) | missing | UI only: `ax_policy_index action=audit` (admin) | P3 |
| Match simulator: which rules match a prompt and files | pages/PolicyMatch.tsx | partial | Rules: have (`ax_rules prompt`). Skills and files: UI only: `ax_preflight` (context) or `ax_rules files` | P3 |
| Capture a rule from a sentence (propose, interview, save) | pages/PolicyRules.tsx ("Capture from prompt") | have | - | - |
| Storage per item: project, company, private; move between them | PolicyRuleEditor.tsx ("Storage"), `/rules/{id}/storage`, `/relocate` | missing | Server: `ax_policy_manage` with non-project scope behind a *new* owner grant (spec excludes it; needs a decision) | P5 |
| Read and edit global (company/private) policy | global_policy.rs | partial | Reading: have (`ax_rules` lists every scope). Editing: same server change as storage | P5 |
| Remove a duplicate copy in another layer | `/copies/delete` | missing | Server: `ax_policy_manage action=delete_copy` (owner grant) | P5 |
| Project default storage setting | pages/PolicyRules.tsx | missing | Server: *new* `ax_config` (admin) | P5 |
| Review queue of incoming policy changes: approve, reject, in bulk | pages/PolicyReview.tsx | missing | Server: *new* `ax_policy_review` (admin; `list`, `approve`, `reject`) | P3 |
| Policy pack via git: status, export, import, settings | pages/PolicySync.tsx, PolicySyncSettingsSection.tsx | missing | Server: *new* `ax_policy_pack` (admin; `status`, `export`, `import`, `settings`) | P3 |
| Zip package: build and download, preview, diff per item, restore | PolicyZipPackageModals.tsx, policyPackage.ts | missing | Server: *new* `ax_policy_package` (admin; `build` returns base64, `preview`, `diff`, `restore` takes base64) | P3 |
| Skill catalog: search online, install, list installed | SkillCatalogBar.tsx, skill_catalog_api.rs | missing | Server: *new* `ax_skill_catalog` (admin; `search`, `install`, `installed`, `settings`) | P3 |
| Security audit of a rule or skill, catalog audits | SkillCatalogBar.tsx (`/audit`, `/catalog/audits`) | missing | Server: `ax_skill_catalog action=audit` / `audits` | P3 |
| Publish a skill to the catalog | SkillCatalogBar.tsx (`/skills/{name}/publish`) | missing | Server: `ax_skill_catalog action=publish` (admin) | P3 |
| Remote policy share: status and sync now | PolicyShareSettingsSection.tsx, StatusBar.tsx | missing | Server: *new* `ax_policy_share` (admin; `status`, `sync`) | P5 |
| Remote policy share: Microsoft sign-in setup | PolicyShareSettingsSection.tsx (device flow) | missing | LOCAL only: the device sign-in stores a token for the host's own share account | - |
| Git sharing of the project ("Sharing" settings) | SharingSettingsSection.tsx, shareApi.ts | missing | Server: `ax_policy_share` `settings` (admin) | P5 |

### 05 AI Independence (agents, providers, sessions, savings)

| Capability | CC where | Admin | What it takes | Phase |
|---|---|---|---|---|
| Agent sessions: objective, agent, model, activity, memories | (none) | have | - | - |
| Connect an agent: copyable client configs without keys | LocalMcpConfigSection.tsx, RemoteMcpPublishSection.tsx | missing | ax-admin server route using `ax_mcp::remote::export` (no MCP change) | P5 |
| Install Ax into IDEs and agents on this computer | IdeInstallCard.tsx, ideInstall.ts | missing | LOCAL only: writes config files on the user's computer | - |
| Agent terminal (run an agent CLI in the browser) | components/agent/AgentPtyTerminal.tsx, agent_pty.rs | missing | LOCAL only: starts a process on the host | - |
| Agent chat stream | components/agent/AgentTerminal.tsx | missing | LOCAL only: starts a process on the host | - |
| Agent profiles: create, edit, activate, sign in | components/agent/ProfileEditor.tsx | missing | LOCAL only: stores CLI sign-ins on the host | - |
| Install agent CLIs | agentApi.ts (`streamAgentCliInstall`) | missing | LOCAL only: runs installers on the host | - |
| Which clients called (name, version, last call, count) | McpTraceLive.tsx (client column) | missing | Server: `ax_logs` gains `client` per call (spec) | P5 |
| Savings dashboard: saved tokens and cost, by tool, model, project, system | pages/Savings.tsx | partial | Server: *new* `ax_savings` (admin; `summary`). Today `ax_cost`, `ax_tool_economics`, `ax_optimization_advice` cover Pi sessions only | P5 |
| Savings over time (timeline, daily trends) | SavingsTimeline.tsx, SavingsCompareChart.tsx | missing | Server: `ax_savings action=timeline` | P5 |
| Activity heatmap per year | ActivityHeatmap.tsx | missing | Server: `ax_savings action=activity` | P5 |
| One call's token detail and call path graph | TokenPathGraph.tsx (`fetchCallTokenDetail`) | missing | Server: `ax_savings action=call` | P5 |
| Token playground (count tokens of a text) | pages/Savings.tsx (`tokenizeText`) | missing | Server: `ax_savings action=tokenize` | P5 |
| Import agent sessions into savings | pages/Savings.tsx (`importSavingsSessions`) | missing | Server: `ax_savings action=import` (admin, mutating; reads agent logs on the host) | P5 |
| Budget decision | (CLI) | have | - | - |
| Model prices by provider, price history, sync | pages/Prices.tsx, pricing_api.rs | missing | Server: *new* `ax_pricing` (admin; `catalog`, `history`, `sync`) | P5 |
| Coding agents and their prices | pages/Prices.tsx (`fetchCodingAgents`) | missing | Server: `ax_pricing action=agents` | P5 |
| Neural status, models, metrics | NeuralSettingsSection.tsx, neuralMetrics.ts | missing | Server: `ax_neural_status`, `ax_neural_model_status`, `ax_neural_model_list` to `ADMIN_TOOLS` | P5 |
| Connect to another Ax (remote MCP sign-in) | RemoteMcpSettingsSection.tsx | have | - (connections and sign-in) | - |
| Share this project: publish and host the remote server | RemoteMcpPublishSection.tsx, RemoteHostSetup.tsx | partial | LOCAL only: controls a service on this computer. ax-admin already starts and restarts discovered local servers | - |

### Environment, operations and settings

| Capability | CC where | Admin | What it takes | Phase |
|---|---|---|---|---|
| Incremental sync and full re-index | `/api/.../sync`, `/reindex` | have | - | - |
| Reload policy from files | PolicySync.tsx | have | - | - |
| MCP server health and reload | mcp_ops.rs | have | - (local discover, start, restart) | - |
| Call log: time, tool, outcome, duration, size, filter by tool | pages/Logging.tsx | have | - | - |
| Live MCP trace with payloads, direction, prompt text, context ranking | McpTraceLive.tsx, mcp_trace.rs | partial | Server: *new* `ax_trace` (admin; payloads are content, so needs a decision; `ax_logs` is content-free by design) | P5 |
| Trace filters by date and kind, keyboard navigation, maximise | McpTraceLive.tsx | partial | UI only for `ax_logs` fields; rest with `ax_trace` | P5 |
| Replicated log source (another node's log) | McpTraceLive.tsx | missing | Server: `ax_trace node=` | P5 |
| MCP quality: token waste, tool mix, correlation, copy fixpack | McpQualitySlideout.tsx, mcp_quality.rs | missing | Server: *new* `ax_mcp_quality` (admin; `snapshot`, `fixpack`) | P5 |
| MCP audit | `/api/usage/mcp-audit` | missing | Server: `ax_mcp_quality action=audit` | P5 |
| Live change feed (pages refresh when data changes) | changes.rs, workspaceEvents.ts | partial | UI only: polling exists; push needs MCP notifications (*new*) | P5 |
| Action stream and status bar counts | ActionStream.tsx, StatusBar.tsx | partial | UI only: `ax_status`, `ax_logs` | P5 |
| Quality gate: run ship (evaluate, CI) and see the pipeline | shipApi.ts, PipelineTrack.tsx | missing | Server: `ax_ship` to `ADMIN_TOOLS` and `ADMIN_MUTATING_TOOLS` (runs the test command on the host; needs a decision) | P5 |
| Ship settings: target branch, repositories, test runner, index scope | pages/Settings.tsx ("Command Center") | missing | Server: *new* `ax_config` (admin; `get`, `set`) | P5 |
| Pull request settings: provider, Azure DevOps fields, review language | pages/Settings.tsx | missing | Server: `ax_config` | P5 |
| Context budget override for this project | pages/Settings.tsx (`/api/context-budget`) | missing | Server: `ax_config` key `contextBudget` | P5 |
| MCP verbose output and timezone | pages/Settings.tsx | missing | Server: `ax_config` | P5 |
| Plugins (extractors) discovered | PluginsSettingsSection.tsx | missing | Server: *new* admin `ax_plugins` (read) or a field in `ax_status` | P5 |
| SonarQube: install, start, stop, scan, exclude, dashboard | pages/SonarQube.tsx, sonar_proxy.rs | missing | LOCAL only: runs containers on the host and proxies their UI | - |
| Users and roles of this environment | AccessSettingsSection.tsx (`team`) | missing | Server: *new* `ax_access` (owner-only grant) | P5 |
| Clients and tokens: list, scopes, rotate, revoke | AccessSettingsSection.tsx (`clients`) | missing | Server: `ax_access` (owner-only grant) | P5 |
| Replication nodes: status, re-enroll, revoke, remove | AccessSettingsSection.tsx (`nodes`) | missing | Server: `ax_access action=nodes` (owner-only grant) | P5 |
| Replication setup (make Primary or Replica) | ReplicationSetup.tsx | missing | LOCAL only: changes this computer's node role and keys | - |
| Command Center login: password, passkeys, recovery codes, sessions | SecuritySettingsSection.tsx | missing | LOCAL only: the CC's own login. ax-admin signs in with the server's OAuth or API key | - |
| Switch project, recent projects | WorkspacePicker.tsx | partial | Saved connections cover it: one connection per project | - |
| Browse folders, new folder, initialise a project | ProjectBrowserModal.tsx, workspaceApi.ts | missing | LOCAL only: file system of the host | - |
| Purge a project's Ax data | ProjectPurgeModal.tsx | missing | LOCAL only: deletes files on the host | - |
| Theme choice (light, dark) | ThemeChooser.tsx | missing | UI only: no tool needed (ax-admin is dark only) | P5 |
| Show or hide the Savings page | pages/Settings.tsx | partial | UI only (experience modes play this role) | - |

## What ax-admin has that the Command Center lacks

- Several environments side by side: saved connections, import and export of connection details, activation of one.
- Discovery of local remote servers, with start and restart.
- Sign-in to a remote server by OAuth or API key; access limited by grants, so pages show only what a credential allows.
- Agents' working-context sessions: objective, decisions, open questions, facts, files, symbols, memories left behind and activity (`ax_sessions`).
- Explore page (question to source and call path) and the full architecture report as pages.
- Tools page: run any listed tool with a form built from its schema, raw JSON of every answer.
- Experience modes (novice, pro, hardcore), command palette, keep-alive pages with cached results and a restart snapshot, deep links per item, installable app window.
- Usage from Pi sessions: budget decision, tokens and cost per session, savings advice.

## Proposed phases

### P3: finish rules and skills, add specs

- List the spec tools remotely: `ax_spec_tree`, `ax_spec_compare`, `ax_spec_provenance`, `ax_spec_review` in `CONTEXT_TOOLS`; `ax_spec_create`, `ax_spec_plan`, `ax_spec_revise`, `ax_spec_amend`, `ax_spec_select`, `ax_spec_flag`, `ax_spec_policy`, `ax_spec_compatibility`, `ax_spec_link` in `WRITE_TOOLS`; pin `projectId` to the connection.
- New `ax_spec_revisions` (read bodies of spec and plan versions), `ax_spec_import` (write), and an admin human approval (Decision A).
- Specs pages: tree, version reader, diff, provenance, review queue, create/edit/plan dialogs, approval, context and evidence pane, continuity ids.
- Rules and skills: revision history and restore (`ax_policy_manage revisions`), removed-item restore and audit (`ax_policy_index`), bulk actions, group and context task, `basedOn` stale check, match simulator with skills.
- New admin tools `ax_policy_review`, `ax_policy_pack`, `ax_policy_package`, `ax_skill_catalog`, with their pages.

### P4: complete memory and code

- Memory: archive search, candidate review, health, related, files and diff, images, git capture, docs sync, history (`ax_memory_manage` actions plus existing `ax_recall`, `ax_remember`, `ax_history`).
- New `ax_links` for wikilinks, backlinks, the policy graph and a link picker in the editors.
- New `ax_graph` (density slice, around a node, as-of, since, export, domain layer) and a graph canvas with settings.
- Symbol browser (`ax_search` with kind and language filters, empty query) and clickable caller/callee navigation.
- Files: `ax_files` to context grant, `source` and `outline` actions, tree, source viewer and preview.
- `ax_unresolved` and `ax_lsp` (admin) for the unresolved list, LSP status, enrich, progress and cancel.

### P5: agents, savings and operations

- Connect an agent (configs from `ax_mcp::remote::export` through the ax-admin server) and clients per call in `ax_logs`.
- New `ax_savings` (summary, timeline, activity, call detail, tokenize, import) and `ax_pricing` (catalog, history, sync, agents); neural status tools to `ADMIN_TOOLS`.
- New `ax_trace` and `ax_mcp_quality` for the live trace, quality metrics, fixpack and audit, after a decision on showing payloads remotely.
- New `ax_config` (ship and PR settings, context budget, default storage, verbose MCP) and `ax_ship` as an admin tool, after a decision on running commands remotely.
- Owner-grant tools: `ax_access` (users, clients, tokens, nodes), non-project policy scopes and storage moves, `ax_policy_share`, `ax_okf`, `ax_context_authority`, `ax_plugins`.
