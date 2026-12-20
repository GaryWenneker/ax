---
title: Command Center walkthrough
description: Find every Ax page and setting, follow common workflows and understand which operations require the local host.
banner:
  content: |
    This page describes part of the full ax, which is no longer released. <a href="/guides/phase-out/">ax-admin is the visual interface</a>.
---

Start Ax in your project, then open Command Center:

![Settings > Command Center sign-ins](/screenshots/ax-admin-page-system-settings-section-command-center-sign-ins.png)

```bash
ax init
ax web --open
```

Choose the intended project in the header before searching code, editing policy or reading its log. **Stats** shows counts for that project. The screenshots below use public synthetic data; they illustrate controls and are not measured activity or savings.

![Index summary and language distribution](/screenshots/cc-stats-dark.png)

## Explore code

1. Open **Files**, expand a folder and choose a file to see its indexed symbols.
2. Open **Nodes** to filter by kind or language. Select a symbol for its source, callers and callees.
3. Use **Search** or the header search to find a named symbol. **Graph** shows relationships; its filters, density and insights help narrow a large project.
4. Use **Unresolved** to inspect missing relationships. Reconcile references or enrich through an available language server; those actions require write access.

![Code relationships in Graph](/screenshots/cc-graph-dark.png)

## Keep project knowledge

Open **Rules** or **Skills**, select an item to read it, and edit only when you intend to change team policy. Use scope, tags and groups to narrow the list. The package actions export or compare policy bundles; **Review** is the queue for incoming policy, not a queue for graph or memory replication.

![Current and incoming policy content](/screenshots/cc-policy-review-detail.png)

**Specs & Plans** sits between Skills and Memory and opens as a workspace with three panes:

![The Specs & plans page](/screenshots/ax-admin-page-policy-specs.png)

- **Explorer (left):** specifications, with their plans nested under them. **Needs review** holds documents whose type or parent is not stored yet, such as plans captured from plan mode. No parent is guessed for them.
- **Document (center):** the approved text, editing under **Content** (Markdown, WYSIWYG, Split, and Diff), and the version list under **History**.
- **Context & evidence (right):** the sessions bound to the open document, each with Logging and Memory links. Evidence that is not indexed yet says so, instead of showing an empty history.

The Specs page imports finished plans from the plan folders (`.cursor/plans`, `.claude/plans` and the like) each time it opens or saves, so a plan written on disk shows up after a reload. Other panels that list specs reuse an import from the last 30 seconds. A read-only Command Center (`ax share`) lists what is stored without importing, and its viewers can still open the tree, provenance and plan comparisons.

![ax share --help](/screenshots/cli-help-share.png)

**All documents** switches to the flat list. Below 1280 px the context panel becomes a drawer, and on a phone one pane shows at a time.

![Logging event, time and context columns](/screenshots/cc-logging-columns.png)

Use **Memory** to recall a decision or convention. **New memory** opens a composer; **Capture from git** imports relevant history. **Sync docs catalog** refreshes documentation knowledge. Column filters apply to loaded rows; use the page search for broader retrieval.

![Rules and their scopes](/screenshots/cc-policy-rules-dark.png)

![Memory recall and stored knowledge](/screenshots/cc-memory-vault-dark.png)

## Inspect an agent call

1. Open **Logging**. Confirm the project and live state in the heading. The status bar **in** / **out** / **int** counts track **Inbound**, **Outbound**, and **Internal** directions.
2. Open **Filters** to choose a kind, tool, date or search term. On desktop, resize a heading divider or use the heading filter; mobile uses the **Sort and filter** sheet for column controls.
3. Select a row to read the payload and call steps. Arrow keys move through the visible order; Enter opens details and Escape closes them.
4. **Newest** follows incoming events. Scroll into history to load earlier days. **Quality** opens correlation and findings; it does not change your log.

MCP tool calls and CLI graph/policy/memory commands both appear here. From **ax 8.4.4**, CLI writes the same `inbound tool=` / `outbound tool=` bodies MCP uses (branded `[ax]`), so inbound and outbound are not MCP-only. Domain lifecycle detail still shows as **Internal**. If you only see Internal after CLI work, upgrade the binary — see [MCP Logging & Quality](/guides/mcp-quality/#directions-inbound-outbound-internal).

![MCP Quality — correlation, enrichment, tool mix, findings, and Copy fixpack](/screenshots/cc-mcp-quality-dark.png)

Routine Workspace, Memory and Ship events use readable action titles with counts/timing on a quiet second line. The marker has its own gutter; unrelated events have no dotted connector. Kind/tool labels are not duplicated. **Raw line** in the inspector preserves the original entry, and searches still match raw fields such as `duration_ms=162`.

![New memory modal — centered modal with blurred backdrop, title, kind selector, body field, and save action](/screenshots/cc-modal-composer-dark.png)

The source log path is available in the project label tooltip. Existing rows remain readable while the stream reconnects. The app header/status bar switches the project. Timezone is under **Settings → Appearance**.

![Logging with one header and compact filters](/screenshots/cc-logging-dark.png)

![Logging on a phone](/screenshots/cc-logging-dark-mobile.png)

## Mobile navigation and controls

Open the hamburger menu to choose a page. **Filters** and **Sort and filter** open sheets with the same filtering and sorting behavior as desktop. Tap **Done** to return to the results; filters remain selected. Details fill the screen, so use **Close** or Escape before selecting another item. In Settings, tap the current section to choose another section from the sheet.

![Mobile navigation drawer](/screenshots/cc-mobile-navigation.png)

![Choose a Settings section](/screenshots/cc-mobile-settings-sections.png)

![Sort and filter loaded rows](/screenshots/cc-mobile-sort-filter.png)

![Logging filters on a phone](/screenshots/cc-mobile-logging-filters.png)

![File preview on a phone](/screenshots/cc-mobile-files-preview.png)

![Graph settings on a phone](/screenshots/cc-mobile-graph-settings.png)

![New memory form on a phone](/screenshots/cc-mobile-memory-form.png)

## All page destinations

| Destination | User task | More detail |
|---|---|---|
| `/stats` | Check the active index and language distribution | [First graph](/getting-started/your-first-graph/) |
| `/nodes` | Filter symbols and open their source/relationships | [Knowledge graph](/core-concepts/knowledge-graph/) |
| `/graph` | Explore relationships, communities and domain views | [Architecture insights](/guides/architecture-insights/) |
| `/files` | Browse indexed folders/files | [Indexing](/guides/indexing/) |
| `/search` | Find indexed symbols | [Knowledge graph](/core-concepts/knowledge-graph/) |
| `/memory` | Recall, create and import project knowledge | [Memory](/guides/memory/) |
| `/logging` | Follow tool calls and inspect payloads | [Logging and quality](/guides/mcp-quality/) |
| `/savings` | Inspect estimated savings and tool activity | [Token savings](/guides/token-savings/) |
| `/prices` | Inspect model rates and synchronize price data | [Command Center](/guides/command-center/) |
| `/unresolved` | Diagnose relationships without a resolved target | [Resolution](/core-concepts/resolution/) |
| `/policy/rules` | Browse and maintain rules | [Policy engine](/guides/policy-engine/) |
| `/policy/rules/edit` | Open the full rule editor | [Policy engine](/guides/policy-engine/) |
| `/policy/skills` | Browse and maintain workflows | [Policy engine](/guides/policy-engine/) |
| `/policy/skills/edit` | Open the full skill editor | [Policy engine](/guides/policy-engine/) |
| `/specs` | Read and edit specs and plans, and open the linked session in Logging or Memory | [Command Center](/guides/command-center/) |
| `/policy/match` | Test which policy matches a prompt | [Policy engine](/guides/policy-engine/) |
| `/policy/review` | Compare and decide incoming policy | [Policy sharing](/guides/policy-sharing/) |
| `/policy/sync` | Export/import the project's policy pack | [Policy engine](/guides/policy-engine/) |
| `/settings` | Configure appearance, connections, access and data | See the next table |
| `/sonar` | Inspect/configure SonarQube integration when available | [Quality pipeline](/guides/command-center/#quality-gate-pipeline) |

The sidebar's **Reload MCP** is an action, not a page. Old `/ship` and `/agent` bookmarks open Stats. Direct Match/editor/Sonar routes need not be sidebar items to exist.

![A workflow run on the canvas](/screenshots/ax-admin-page-agent-workflows-open.png)

## Find the right setting

Open **Settings** and use its second navigation column. **Filter settings** searches section names. To bookmark a section, use `/settings?section=ID` with the ID below.

![Users & roles: what a connection may do is decided by the server](/screenshots/ax-admin-page-system-settings-section-users-roles.png)

| Group | Section / ID | What to do there | Guide |
|---|---|---|---|
| General | Appearance / `appearance` | Choose Light/Dark and an accent, Savings visibility and log timezone; Smart Output is automatic | [Smart Output](/guides/smart-output/) |
| General | Command Center / `command-center` | Configure target branch, repositories, port, test runner, index scope and PR provider/language; save settings | [Pipeline](/guides/command-center/) |
| Connections | IDEs & agents / `agents` | Inspect detected apps and connect their MCP config/hooks | [Integrations](/reference/integrations/) |
| Connections | Remote MCP / `remote` | Copy local configuration, offer this project over HTTPS, or connect to another Ax | [Remote MCP](/guides/remote-mcp/) |
| Connections | Plugins / `plugins` | Inspect process/WASM extractors discovered under `.ax/plugins` | [Plugins](/guides/plugins/) |
| Access | Team / `team` | Add members and manage roles/status | [Team access](/guides/standalone-ax/#team-members-clients-and-tokens) |
| Access | Clients & tokens / `clients` | Assign scopes, issue/rotate credentials and revoke a client | [Client access](/guides/standalone-ax/#team-members-clients-and-tokens) |
| Access | Replication / `nodes` | Configure Primary/Replica, inspect synchronization and block/re-enroll peers | [Standalone Ax](/guides/standalone-ax/) |
| Data | Policy sync / `replication` | Configure Git policy-pack hooks, folder and review requirement | [Policy engine](/guides/policy-engine/) |
| Data | Sharing / `sharing` | Inspect LAN token-gated sharing and opt into the PWA | [LAN sharing](/guides/share/) |
| Data | Policy sharing / `policy-sharing` | Configure GitHub/OneDrive policy, content and import behavior | [Policy sharing](/guides/policy-sharing/) |
| Data | Vault connection / `vault` | Mount the WebDAV vault as a drive and manage extra folders | [Obsidian/WebDAV](/guides/obsidian-vault/) |
| Data | Knowledge export / `export` | Generate and validate an OKF bundle | [OKF](/guides/okf/) |
| Data | Embeddings / `embeddings` | Inspect the memory embedding backend and model/tokenizer availability | [Memory](/guides/memory/) |

![Grouped settings and appearance controls](/screenshots/cc-settings-appearance-dark.png)

![IDE connection status](/screenshots/cc-settings-agents-dark.png)

![Team and roles](/screenshots/cc-access-team-dark.png)

![Client scopes and token controls](/screenshots/cc-access-clients-dark.png)

![Configured replication and peer access](/screenshots/cc-access-nodes-dark.png)

## Connect safely from the right place

**Replication** synchronizes project data between a Primary and replicas. **Policy sync** moves a policy pack through Git. **Policy sharing** retrieves a team policy source. **Sharing** exposes Command Center on the LAN. **Remote MCP** serves project tools through authenticated HTTPS. Each has its own setup and access model.

![Ax Command Center policy review interface](/screenshots/cc-policy-review-dark.png)

Use the local Command Center on the hosting computer to create/export remote host configuration, authenticate an outbound connection or mount the vault. An externally accessed admin page can show **Local Command Center host required** or a local-browser restriction; open `http://127.0.0.1:7070/settings` on that host for those operations. Appearance choices are saved in the current browser. Access mutations need the appropriate permissions; a visible section is not a grant of access.

![Settings > This browser: theme, accent and mode](/screenshots/ax-admin-page-system-settings-section-this-browser.png)

For an unconfigured Primary, open **Replication → Set up replication → Start Primary**. Empty identifiers and credentials can be generated. A saved configuration replaces the setup form; its credential is masked with reveal/copy actions. Removing local configuration makes setup available again without deleting synchronized project data. Follow the [replication guide](/guides/standalone-ax/) for joining a replica and outage recovery.

![Saved Primary configuration with a masked credential and eye/copy controls](/screenshots/cc-replication-configured.png)

## Secure Command Center sign-in and passkeys

Command Center can optionally require a human sign-in. Existing loopback-only standalone installations keep their local Owner experience until an Owner enables web authentication. Configure a stable origin for the browser, especially when using HTTPS behind a reverse proxy:

![Project browser — browse your disk for indexed ax projects, filter, initialize, and switch workspace](/screenshots/cc-project-browser-dark.png)

```bash
AX_WEB_AUTH_ORIGIN=https://admin.example.com ax web --open
```

The configured origin must exactly match the address used in the browser. Passkeys must be registered on the same stable hostname where they will later be used. For local development, `http://localhost:7070` works with browsers' localhost secure-context exception. Do not use arbitrary forwarded Host values as RP identity.

![Explore answering where totals are rounded](/screenshots/ax-admin-page-code-explore-another.png)

1. Open **Settings → Security & passkeys** on the trusted local Command Center.
2. Set the existing Owner's password (at least 12 characters) or register a passkey.
3. Choose **Enable sign-in**. Existing browser sessions are revoked.
4. Sign in with user name/email and password, or **Sign in with passkey**.
5. In **My passkeys**, register additional device/platform passkeys; revoke lost keys. A registered passkey may be used for future passwordless sign-in.
6. Open **Settings → Users & roles** to assign multiple roles to a team member. Roles combine their permissions. At least one active Owner is always preserved.
7. To turn web sign-in off, reauthenticate as Owner and disable it from a trusted local management session. This does not delete users, roles, or passkeys.

**Security boundaries:** the interactive browser session is separate from MCP client tokens, OAuth, share tokens and Primary/Replica node credentials. Disabling web sign-in does not grant anonymous access to a remotely hosted Command Center. A client token (`axc_`) keeps working on the APIs its scopes allow (for example `memory:read` or `context:read`) whether web sign-in is on or off; without such a token, data APIs need a signed-in session.

![A session opened from the call log](/screenshots/ax-admin-page-activity-logs-open.png)

**Sign-in limits:** each address gets 5 password or recovery-code attempts per identity and 30 attempts in total every 5 minutes; further attempts get `429 Too Many Requests`. A successful sign-in clears the count for that identity. Behind a reverse proxy or tunnel on the same computer every client shares the proxy's address, so only the limit of 5 attempts per identity applies there; the 30-attempt limit would let one client lock everyone out.

![The Add a limit modal](/screenshots/ax-admin-page-agent-budgets-new.png)

## CLI, MCP and HTTP features

The web UI is one way to use Ax. The [CLI reference](/reference/cli/) covers installation, graph queries, memory, policy, indexing, LSP, exports, budgets, server/replica operation and remote MCP. The [MCP reference](/reference/mcp-server/) covers agent tools, preflight, source retrieval, conversation/durable context, policy and operations. The [HTTP reference](/reference/web-api/) describes the web endpoints, permissions and streaming responses. For an agent integration, start with [Integrations](/reference/integrations/) and [Smart Output](/guides/smart-output/).

![Local MCP controls with consistent spacing and dropdown chevron](/screenshots/cc-settings-remote-dark.png)
