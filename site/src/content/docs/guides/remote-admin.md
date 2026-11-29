---
title: ax-admin
description: The visual interface of Ax. A separate application that looks after any Ax, including headless ax, through its remote MCP endpoint.
---

`ax-admin` is the interface of Ax. `ax` itself is headless: the CLI and the MCP server. `ax-admin` is the application you open to look at an Ax and to look after it: status, search, symbols, insights, rules, skills, memory, sessions, usage and the MCP call log.

It is a separate application. It runs on your own computer and connects to an Ax through that Ax's [remote MCP](/guides/remote-mcp/) address, wherever it runs: in a container, in a sandbox, on a server or on another computer. It is not part of `ax` and does not need `ax` installed. One `ax-admin` can hold connections to several environments.

:::note[Direction]
`ax-admin` becomes the only visual interface of Ax. The Command Center (`ax web`) and the desktop client are being phased out together with the full ax. `ax-admin` works the same against the [headless ax](/guides/headless-ax/) and against a full ax. See [Headless ax and ax-admin](/guides/phase-out/) for what moves where.
:::

![ax-admin connected to a headless Ax, with sync and rebuild index](/screenshots/ax-admin-operations.png)

## How it connects

```text
browser (this computer only)  ->  ax-admin  ->  HTTPS  ->  ax mcp remote serve
                                                           /projects/<id>/mcp
```

- The only thing `ax-admin` talks to is the environment's [remote MCP](/guides/remote-mcp/) address. It uses no `ax web` API, no replication API and no local `.ax` database.
- The `ax-admin` process makes the calls, not the browser page. The server therefore needs no CORS setting and no `allowed_origins` entry.
- The interface is served on `127.0.0.1` only. There is no option to bind another address.
- Pages follow the tools the connected server offers. An Ax without a tool simply shows fewer pages, so one `ax-admin` works with different Ax versions.

## Install

macOS and Linux:

```bash
curl -fsSL https://getax.wenneker.io/install-admin.sh | sh
```

Windows (PowerShell):

```powershell
irm https://getax.wenneker.io/install-admin.ps1 | iex
```

The installer puts one binary, `ax-admin`, in `/usr/local/bin` (as root) or `~/.local/bin`, and on Windows in `%LOCALAPPDATA%\ax-admin\bin`. It verifies the download against the release's `SHA256SUMS`. It never installs, replaces or removes `ax`.

Options for `install-admin.sh`: `--version vX.Y.Z`, `--bin-dir DIR` and `--uninstall`. For `install-admin.ps1`: `-Version vX.Y.Z` and `-Uninstall`. Run the installer again to upgrade. Uninstalling removes the binary and leaves saved connections and keys in place.

### Download without the installer

Releases from v10.1.2 on publish one `ax-admin` archive per platform on [GitHub Releases](https://github.com/GaryWenneker/ax/releases), next to the `ax` archives and listed in the same `SHA256SUMS`. The installers pick the newest release that has the archive for your platform.

| Platform | File |
|---|---|
| Windows x64 | `ax-admin-win32-x64.zip` |
| Windows arm64 | `ax-admin-win32-arm64.zip` |
| macOS Apple Silicon | `ax-admin-darwin-arm64.tar.gz` |
| macOS Intel | `ax-admin-darwin-x64.tar.gz` |
| Linux x64 | `ax-admin-linux-x64.tar.gz` |
| Linux arm64 | `ax-admin-linux-arm64.tar.gz` |

The newest one is always at this address (replace the file name):

```text
https://github.com/GaryWenneker/ax/releases/latest/download/ax-admin-linux-x64.tar.gz
```

Each archive holds one folder with the `ax-admin` program (`ax-admin.exe` on Windows). Check the download against `SHA256SUMS` of the same release, unpack it and put the program in a folder on your `PATH`. The binaries are not code-signed: macOS and Windows may ask you to confirm the first start.

To build from source instead (Node.js and Rust required):

```bash
cargo build --release -p ax-admin
```

## Start

```bash
ax-admin
```

This serves the interface on `http://127.0.0.1:7080/` and opens your browser. Use another port, or do not open the browser:

```bash
ax-admin --port 0 --no-open
```

Port `0` picks a free port; the address is printed. Stop the application with Ctrl+C.

## First start: connect to an environment

With no saved connection, `ax-admin` shows only the connect screen. Nothing else is reachable until one environment is connected. You need at least:

- **Address**: the project MCP address, `https://your-host/projects/<project>/mcp`. Plain `http://` is accepted only for an address on this computer.
- **Credentials**: an API key, or a browser sign-in.

**Test** checks the address and credentials without saving. **Connect** checks them and saves the connection only when the server accepts them. A wrong key, an unreachable host, an address that is not an Ax server and an address that redirects each give their own message. A redirect is never followed, so a key is never sent to another address.

![The connect screen shown on first start](/screenshots/ax-admin-connect.png)

### An Ax server on this computer

When you add an environment, `ax-admin` looks for remote MCP servers on this computer and lists their projects under **On this computer**. With exactly one such project not yet saved, its address is already filled in. **Use** puts a project's address in the form; you still enter its API key.

A server that was started with `ax mcp remote serve --config <file>` and has stopped is listed as stopped, with **Start**. That starts it again in the background with the same `ax` program, configuration file, bind address and port it last used, so a saved address keeps working. Its output goes to `~/.ax-admin/logs/remote-<id>.log`, and it keeps running when `ax-admin` stops; stop it as you would any process. If the program or configuration file has moved, or the port is taken, Start says so and nothing else happens.

How it finds them: while it runs, `ax mcp remote serve` keeps a small file per server in `~/.ax/remote-mcp/runtime/` (`AX_REMOTE_RUNTIME_DIR` overrides the folder). It holds the local address, the project addresses and, for a later start, the paths above. It holds no key, token or project path. A server only counts as running when it answers its `/health` check, so a file left by a server that crashed shows it as stopped. Only `http://` addresses on this computer are offered. A server bound to a specific network address other than loopback, or running in a container, is not listed; enter its address by hand.

The **information** button next to **On this computer** shows the steps to set up, configure and start such a server, each with a copy button: index the project, create an API key and its hash, write the configuration, start the server on a fixed port, and connect.

### API key

Paste a key whose SHA-256 hash is listed under `api_keys` in the server's remote MCP configuration. See [Give a key the admin grant](#give-a-key-the-admin-grant) for a key that also shows the management pages.

### Browser sign-in

Choose **Browser sign-in**, enter the public client ID of the environment and select **Sign in with browser**. Finish the sign-in in the tab that opens; `ax-admin` continues when access is granted, and saves the connection only then. **Paste connection details** fills in the address and client ID from connection details that the owner of the environment sent you. That text is produced by **Copy connection details** in the Command Center of a full ax; with a headless Ax, type the address and client ID yourself.

Tick **Also ask for admin access** when your account has the admin grant and you want the management pages; it asks for write access as well. An environment whose authorization server does not issue the admin scope refuses such a sign-in, so leave it off there.

Browser sign-in needs an `https://` address. It uses the same sign-in as `ax mcp remote login` and shares its stored tokens for that address. Removing the connection in `ax-admin`, or a sign-in whose check fails, removes and revokes those tokens only when nothing else uses them: when `ax mcp remote login` or the Command Center also signed in to that address (or the tokens were stored by a version that did not record who uses them), they stay and `ax mcp remote` keeps working. `ax mcp remote logout` still signs the address out for everyone. Closing or cancelling the sign-in before it finishes stores nothing.

## Several environments

The **Connections** button in the title bar is always visible. It lists the saved environments and lets you:

- **Add connection**: another address and credentials.
- **Switch to this**: make another environment the one you are looking at. The pages reload from that server.
- **Test**: check a saved connection without retyping its key.
- **Edit**: change the name, the address or the key. A changed key is checked before it replaces the saved one. A saved key is only ever sent to the address it was saved for, so another address needs its key entered again.
- **Remove**: delete the connection and its stored credential from this computer. A browser sign-in that `ax mcp remote` also uses stays for it. The environment itself is not changed.

![The Connections panel with saved environments](/screenshots/ax-admin-connections.png)

The Logging page shows what the environment was asked, never the content:

![The MCP call log of an environment](/screenshots/ax-admin-logging.png)

The list reloads every 15 seconds. A call that arrives while you look has a highlight sweep its text once from left to right; with reduced motion its tool name shows in the accent color for a moment instead.

**Disconnect**, next to Connections, stops using the current environment without removing anything. The connect screen then only lists the saved connections: select one and choose **Connect** (or press Enter). To add, test, edit or remove one, use **Connections** at the top right, the same panel as in the title bar; its **Add connection** also lists the Ax servers found on this computer.

Saved connections stay saved across restarts: names and addresses in `~/.ax-admin/connections.json`, keys in the OS credential store. After a restart, `ax-admin` opens the environment that was active last, also after a Disconnect: Disconnect only lasts until `ax-admin` stops.

List the saved connections from a terminal (names and addresses only):

```bash
ax-admin connections
```

## Where credentials are kept

| What | Where |
|---|---|
| Names, addresses, which one is active | `~/.ax-admin/connections.json` (readable by you only). Set `AX_ADMIN_HOME` to use another folder |
| API keys | The operating system's credential store: macOS Keychain, Windows Credential Manager or the Linux Secret Service |
| Browser sign-in tokens | The same credential store, shared with `ax mcp remote login` |

Several ax-admin processes may share one folder (for example two `--port` values): each change is made to `connections.json` as it is on disk at that moment, under a lock, so one process never drops a connection another one saved.

A key is never written to a file, a log or the browser, and the interface never shows a saved key. There is no plaintext fallback: when the credential store is unavailable, saving a connection fails with a message.

## Pages

The sidebar follows the Command Center (`ax web`): first what you manage (policy and specs), then the code, the memory as reference, what happened, and the environment itself. Each page carries the pillar it belongs to as its eyebrow. A page appears only when the server offers its tools, so an older server or a weaker credential simply shows fewer pages.

| Group | Page | Shown when the server offers | What it does |
|---|---|---|---|
| | Overview | `ax_status` | One card per pillar with live numbers and a link onwards; ask the memory a question straight from it |
| Policy | Rules | `ax_rules` | Every rule with level, scope and state; filters; the full text; which rules match a prompt |
| | Skills | `ax_skill` | Every skill with its text, without typing a name (needs an Ax that lists skills) |
| | Specs & plans | `ax_specs` (admin) | Every registered spec with its state (approved, waiting for approval, never approved), the text of any revision, what changed since the approved one, and the revision history. A spec's plans are rows under it in the list: collapse or expand them with the chevron (or the left and right arrow keys), find one by typing its name in the filter, and open one to read it and its own revision history at its own address. Plans are read here, not edited or approved. In Pro mode: edit as a new draft, approve a revision, and **Import project plans** from the project's agent plan folders |
| | Capture | `ax_policy_capture` | Turn a sentence such as "Always …" into a rule; saving needs write access |
| Code | Search | `ax_search` | Symbol search with kinds and files; a result opens the symbol |
| | Symbol | `ax_node`, `ax_callers`, `ax_callees`, `ax_impact` | Source, callers, callees and impact of one symbol |
| | Explore | `ax_explore` | Ask how something works |
| | Architecture | `ax_insights`, `ax_report` | The graph of subsystems and their links, the most connected symbols and the architecture report |
| | Files | `ax_files` (admin) | The indexed files as a tree, with language, size, symbols and parse problems per file |
| Reference | Vault | `ax_memory_manage`, `ax_recall`, `ax_history`, `ax_remember` | The memories kept on purpose, newest first, each with the icon and name of its kind. **Scope** switches to the records ax writes by itself (turns, graph changes, file changes) or to everything; the kind menu lists every kind with its count, next to filters by text and on/off, and a memory opens with its full text; with write access switch off, edit, forget and add; **Ask by meaning** finds memories that answer a question |
| | Sessions | `ax_sessions` (admin), else `ax_session`, `ax_durable` | With the admin grant: every agent session of the project with its objective, agent, model, decisions, open questions, files and the memories it left behind. Without it: this connection's own working context |
| Activity | Call log | `ax_logs` (admin) | MCP calls handled for this project: time, tool, result, duration, tokens and characters sent, tokens saved and file reads avoided; filter by tool or failures, a compact table per tool; a call opens with its savings |
| | Stats | `ax_status`, `ax_cache_status` | Index size, languages, symbol and link kinds, freshness, unresolved references and cache counts, on one screen |
| | Usage | `ax_logs`, `ax_cost`, `ax_tool_economics`, `ax_budget`, `ax_optimization_advice` (admin) | One-screen dashboard: savings figures for a chosen period (last 100 or 500 calls, today, 7 days) with the exact time span; a chart of saved and sent tokens per time slice with axes, a tooltip per bar and the running total; savings per tool (calls, sent, without ax, saved, % saved); the best call, average and median saving; the budget with month-to-date spend (from twice the budget the ring shows the multiple, such as 12x, and the amount over), and in Pro mode an Edit budget form (amount, currency, dollar rate, working days, on or off) that calls `ax_budget` `action: "set"` after a confirmation, plus Reset and Undo reset, which restart or restore budget counting with `action: "reset"` after a confirmation and delete nothing; tokens and cost for this month (model calls, tokens split by input, output, cache read and cache write, and cost per model) with the latest Pi session below it when there is one; the busiest tools; and savings advice that names the tool called, what to use instead, one sentence of advice and the avoidable tokens |
| System | Index & sync | `ax_sync`, `ax_index`, `ax_policy_index`, `ax_files` with `action: "exclusions"` (admin) | Sync, rebuild the index, reload policy, with the outcome of each run. Each one asks first and names the environment. The card Excluded from the index shows the folders that are always skipped, your `exclude` patterns with the file that sets them (`ax.json` or `~/.ax/config.json`), whether git ignore applies and which ignore files it reads, and the dot folders that are indexed anyway |
| | Settings | `ax_settings` (admin), `ax_access` | Project settings on the server: agent output, review language, ship, PR provider and the Command Center port. Access: users and roles, clients and tokens, replication nodes. The entry an IDE needs to connect. And the theme, accent color and experience mode of this browser |
| | Tools | always | Every tool the server offers, with a form built from its input schema |

Pages marked admin appear only when the connection has the admin grant. The status line at the bottom shows the access level of the active connection: read, write or admin. Old addresses such as `#/environment/logs` and `#/code/index` still open the right page.

### Rules and skills

Rules and Skills are a list with a detail pane. Filter by text, level, on/off and scope; the selected item is part of the address (`#/shared/skills/startup`), so it can be bookmarked. With the admin grant (`ax_policy_manage`) each item has an on/off switch, and **Edit**, **Delete** and **New rule** / **New skill** change the project's policy directly: level, triggers, file patterns, tags, priority, "always applied" and the Markdown text. Agents get the change on their next turn. Only project-scope items can be changed from here; company and private policy stay as they are.

A text can name a related rule or skill as `[[name]]` (or `[[skills/name]]`, `[[name|shown text]]`). The detail pane and the editor preview show it as a link that opens that item; a name that matches nothing is shown muted. **Link** on a project item opens a list of every other rule and skill: pick one and both get a `- [[…]]` line under `## Related`, so each links to the other. A company or private item is read-only, so only the open item gets the link.

### Experience modes

How much of all this you see is your choice, under the gear icon (top right), the mode button at the bottom of the sidebar, or **Settings → This browser**:

| Mode | | Shows |
|---|---|---|
| Novice | *Training wheels on.* | Overview, Rules and Skills (read, switch on and off), Specs & plans (read), Search, Explore and Vault |
| Pro (default) | *The good stuff, no clutter.* | Adds editing and approving, Capture, Symbol, Architecture, Files, Sessions, Call log, Stats, Usage, Index & sync and Settings |
| Hardcore | *Every switch, every wire. You asked for it.* | Everything: Tools and the raw data of every answer |

A mode only hides things; what a connection is allowed to do is decided by the server. The mode is remembered in this browser.

### Theme

The interface is dark by default. Under **Settings → This browser** you choose **Dark** or **Light**. The light theme uses the same layout with dark text on a light ground, and a darker shade of your accent color so that text and buttons stay readable. The choice is remembered in this browser only; nothing is sent to the server.

### Accent color

The accent is lime by default. Under the gear icon or **Settings → This browser** you choose one of six: Lime, VS Code blue, Cursor frost (in the style of Cursor's dark theme), or one of three greys with a small tint: Graphite, Steel and Sand. The whole interface follows at once, including the connect screen, the dot grid and the Ax mark. The colors for ok, warning, error and information do not change.

The choice is remembered in this browser, for every environment you open in it. Another browser or another machine starts on lime.

When you place the cursor in a text box, a light in the accent color goes once around its border; after that the box shows its normal focus look. With reduced motion switched on in your system, there is no light.

### Working like an application

- **Cmd/Ctrl+K** opens a palette: jump to any page, rule or skill by typing part of its name, or switch mode or accent color.
- Pages stay open once visited: switching away and back keeps filters, the selection, scroll position and text you typed.
- Answers are cached per environment and shown at once, then refreshed in the background; a dot in the top bar shows when something is loading. The last page and filters per environment are remembered across restarts (in browser storage, never keys).
- Switching a rule or skill on or off shows the change at once and puts it back with a message if the server refuses.
- `ax-admin` can be installed as an app (the install button in the browser's address bar), so it opens in its own window.

Every page belongs to the environment it was opened for. If another window switches `ax-admin` to a different environment, a page that still shows the old one refuses to run anything and reloads.

## Settings

The **Settings** page changes the settings of the project on the server. They apply to every agent that connects to that environment.

| Section | Settings |
|---|---|
| Agent output | MCP output, context budget, timezone for log timestamps |
| Reviews | Language of the comments an agent posts on a pull request |
| Ship | Target branch, test runner, index scope |
| PR provider | Azure DevOps or GitHub, and the Azure DevOps organization, project, repository and token variable |
| Policy | Policy sync, review required, the default storage for new rules and skills, and the name of the rules folder |
| Command Center | The dashboard port of the Command Center on that machine, and (read-only) the git repositories it found in the project |
| Review | Rules and skills received from a replication Primary or a policy pack: see both versions, approve or reject |
| Policy pack | Export and import the policy pack of the project, and create or restore a zip package of rules and skills |
| Policy sharing | Share rules, skills and memories through OneDrive or a git repository: settings, sync now, and the Microsoft sign-in of the server |
| Sign-ins | Who is signed in to the Command Center of that machine and which passkeys exist there: end a session, sign a member out everywhere, remove a passkey |
| Knowledge export | Write the Open Knowledge Format bundle of the project on the server, check it, and publish it to the project's wiki |
| Plugins | The extractor plugins of the project, what each runs, and trusting or untrusting one |
| Vault folders | Folders of the server machine that the project lists and can import into memory: add, sync, switch importing, remove |
| Status | The environment, its embeddings model, what the server reports about itself (public address, project address, how people sign in, whether replication can run there), and the state of Neural Intelligence. One action: **Stop this server** |
| Users & roles | Members, their roles, add, disable, enable, remove |
| Clients & tokens | Applications per member, their permissions, issue, rotate and revoke tokens |
| Replication | This node: set up as Primary or Replica, start, stop, credential, remove. Trusted nodes: block, allow re-enrollment, remove |
| API keys | The server's API keys for this project: create, change access, remove |
| Connect an IDE | The MCP address of this project and the entry to copy for Cursor, VS Code, Claude Code and the Ax proxy |
| This browser | The theme, the accent color and the experience mode. All three are kept in the browser; nothing is sent to the server |

An edited row is marked as modified and a bar shows how many changes are unsaved. **Save changes** sends them in one call. If the server refuses a value, nothing is saved and the row says why. **Discard** drops the edits, and the arrow on a row sets it back to its default. Leaving the page with unsaved changes asks first; choosing **Leave** drops them.

### Policy

**Review required** makes a new or changed rule or skill wait for approval before agents receive it. **Default storage** decides where a new rule or skill is kept; existing ones stay where they are. Saving another name for the **Rules folder** moves that folder on the server machine, with every rule and skill in it; the admin asks before it does. A name that is already a folder there is refused and nothing moves.

### Review

A Replica does not hand received rules and skills to agents at once: they wait under **Settings → Review**, and so does what a policy pack brought in. The queue says for each item where it came from and what approving would do: add something new, replace the active version, or nothing because the active version already says the same.

**Review** opens one item with the active text and the received text side by side and the fields that differ. **Approve** makes the received version active for every agent; **Reject** removes it and leaves the active version alone. Both ask first. The decision is sent together with the texts you were shown: when either changed on the server in the meantime, the server refuses it and you look again. A received file that is not a valid rule or skill is listed with the reason; it cannot be approved.

### Policy pack

**Settings → Policy pack** shares rules and skills in two ways. The **pack** is a folder in the project that travels with the repository: **Export to the pack** writes the shared rules and skills there, **Import from the pack** reads them in. Imported items that differ from active ones wait under Review, unless you tick the box to overwrite them, which the admin asks you to confirm.

A **package** is a zip file. Name the rules and skills (or fill in all of them) and **Create and download**. To bring one in, choose the file under **Restore a package**: you see every item and how it compares with the project, choose per item to add or overwrite it or leave it, and confirm. A package of more than about 88 kB cannot be sent through the admin; restore it in the Command Center on the machine.

### Policy sharing

**Settings → Policy sharing** sets where the project shares its rules, skills and memories: a OneDrive share link, or a git repository with its branch, folder and an optional access token. The token goes to the credential store of the server and is never shown again; the page only says whether one is stored. **Bring in**, **Send** and **Both ways** run a sync now and ask first.

OneDrive needs the server to be signed in at Microsoft. **Sign in at Microsoft** shows a code and an address: open the address, type the code and sign in with the account that owns the share, then press **I have signed in**. That sign-in is kept on the server machine and serves every project on it, so **Sign out** asks first.

### Knowledge export

**Settings → Knowledge export** shows the export folder of the project and whether a bundle is there. **Export** asks first, then writes the bundle on the server; **Check the bundle** reports the number of pages and any links that lead nowhere. The folder is the one in the project's `ax.json` (`okf.outDir`) and cannot be chosen in the admin. The bundle is not downloaded through the admin.

When the project sets a wiki remote (`okf.azdoWiki` in `ax.json`), **Preview** says how many pages a publish would copy, and **Publish to wiki** copies the bundle into that wiki, commits and pushes. The push uses the git credentials of the server machine, so the admin asks first. The address of the remote is not shown.

### Plugins

**Settings → Plugins** lists the extractor plugins in the project's `.ax/plugins` folder: the name, the file types each handles, what it runs (the command with its arguments, or the WebAssembly module), and whether it may run. **Trust** asks first and shows that command again: a trusted program is started by the server, with the server's own rights, for every matching file. **Stop trusting** ends that. Trust is bound to the plugin's files, so a changed plugin stops running until it is trusted again.

### Vault folders

**Settings → Vault folders** shows the folders of the server machine that the project lists, with their paths. **Add folder** takes a name and an absolute path on that machine. With **Import its text files as memories** on, every text file in the folder becomes a memory in the project's archive, which agents find with an archive recall. Switching importing off, or removing the folder, deletes those memories; the folder on disk is never touched. Each of these asks first.

An admin can add any folder the server process can read, also one outside the project, and read its text files back through recall. Give the admin grant only to people who may read that machine. Every change is in the audit trail with the folder's path and who made it. The vault drive itself (the WebDAV mount) is set up in the Command Center on the machine.

### Command Center port

The dashboard port cannot change while a program listens on the current port on that machine: the Command Center itself refuses that change too. Stop the Command Center there, save the new port, and start it again. The list of git repositories is found by the Command Center and cannot be edited here.

### Connect an IDE

**Settings → Connect an IDE** shows the MCP address of the project and a ready entry for each client, in the formats of the [remote MCP guide](/guides/remote-mcp/#copy-a-projects-remote-configuration). Merge the entry into the client's file. An entry names the address only: it holds no key or token, the client signs in itself, and nothing is installed on the server.

### Access

**Users & roles**, **Clients & tokens** and **Replication** manage the access database of the machine behind the environment. A change there applies to **every project on that host**, and each section says so.

They appear for a connection with the admin grant, and for a client token that carries `admin:team`, `admin:clients` or `admin:nodes` (then only the sections its scopes name). Unlike the project settings, these actions apply at once; the ones that take access away ask first and name the environment.

- A new token is shown once, in a dialog with **Copy**. Ax keeps only a hash, so it cannot be shown again; afterwards the page shows its first characters. The admin never stores it.
- Only an owner, or a connection with the admin grant, can give the owner role or change an owner, an owner's clients and their tokens. A client token of another role cannot.
- A revoked token stays in the list until you choose **Remove** on it. An active token has no Remove: revoke it first.
- The last active owner, your own member and the client you are connected with cannot be disabled, removed or revoked from here.

Member passwords and passkeys stay in the Command Center on the machine.

### This node

At the top of **Replication**, the card **This node** sets the Ax behind the environment up as a replication Primary or Replica for this project. It appears when the server is a full build of `ax`; a headless server shows the trusted nodes only.

- **Make this a Primary** asks who can connect (this computer only, or the machines on one of its private networks) and a port. A new Primary's credential is shown once, with **Copy**.
- **Connect as a Replica** asks for the Primary's address and its replication credential. **Find on the server's network** looks for Primaries near the server for about 12 seconds. Connecting asks first: the Primary's memories, rules and skills are applied to this project. The credential field is cleared afterwards.
- Once set up, the card shows the role, who can reach it, the cluster and project id, and whether it runs, with **Start**, **Stop**, **Show credential** and **Remove**. Stop and Remove ask first.
- The service runs on the server machine and keeps running when the page or the remote server closes. The Command Center on that machine shows and controls the same service.
- **Show credential** and **Connect as a Replica** need a connection with the admin grant. A client token with only `admin:nodes` can do the rest.

### API keys

**API keys** lists the keys of the server that open the project of this environment, and lets you make, change and remove them without editing the server's configuration file. It appears for a connection with the admin grant, and for a client token that carries `admin:clients`.

- **New key** asks for a name and an access level: **Read**, **Read & write** or **Admin**. The server makes the key and the page shows it once, in a dialog with **Copy**. The server keeps only a hash.
- Changing a key's access is a draft until **Save access**. Giving admin access asks first.
- **Remove** asks first. A removed key is refused from its next request.
- A change is saved in the server's configuration file and applies at once. The server does not restart and open connections stay open.
- A key always belongs to the project of the environment. A key that also opens another project is shown but locked; change it in the configuration file.
- The key you are connected with keeps its admin access and cannot be removed from here. You cannot give a key more access than your own connection has.
- If the server was not started with `--config`, the keys are shown and cannot be changed.

The token variable is the name of an environment variable on the server. The token itself is never shown or stored by `ax-admin`.

### Sign-ins

**Settings → Sign-ins** lists the sessions of the Command Center on that machine and its passkeys. **End** stops one session, **Sign … out everywhere** stops all sessions of one member, and **Remove** deletes a passkey; each asks first. The last way an owner can sign in is never removed. A new passkey is added in the Command Center itself, because a passkey is bound to that address; a member's password is set there too.

### Stop the server

**Settings → Status → Stop this server** shuts the server down, for every project it serves and every connected agent, after running index operations finished. The admin asks first. It then loses its connection and cannot start the server again: somebody at the machine, or its service manager, does that.

Settings that act on the machine itself stay in the Command Center (`ax web`) on that machine: IDE installers, the vault drive, passkeys and member passwords, and sharing the Command Center on the local network. Starting a stopped server is done on the machine as well.

## Give a key the admin grant

On the server, one command creates a key with the admin grant, adds its hash to the remote MCP configuration and prints the token to paste into `ax-admin`:

```bash
ax mcp remote key --config /absolute/path/remote-mcp.json
```

The token is shown once. Restart `ax mcp remote serve` to load the key. `--id` names the key (default `admin`) and `--project` limits it to one project. To change an existing key by hand instead:

Management tools are off unless the server's remote MCP configuration grants them. Add `"admin": true` to an API key; it also needs `"write": true`:

```json
{
  "id": "ops-laptop",
  "sha256": "REPLACE_WITH_64_HEX_CHARACTERS",
  "projects": ["my-project"],
  "write": true,
  "admin": true
}
```

For an external OAuth provider, list the subject under `admin_subjects` of the project (it must also be in `write_subjects`) and issue the token with the `ax:admin` scope. Restart `ax mcp remote serve` after changing the configuration by hand. See [Admin access](/guides/remote-mcp/#admin-access) for the rules.

The first admin key is made this way. Once you are connected with it, further keys are made, changed and removed on the **Settings** page under [API keys](#api-keys), without a restart.

## Limits

- `ax-admin` cannot change server settings, edit rules or skills in an editor, edit specifications, show the graph canvas, or run ship, LSP or a shell command on the server. The remote MCP server offers no tools for those.
- The built-in authorization server of Ax issues context and write access only, and its sign-in requests are approved in the Command Center of a full ax. Use an API key, or an external OAuth provider, for admin access. On a headless Ax these two are also the only ways to sign in.
- `ax mcp remote serve` listens on `127.0.0.1` unless it is started with `--bind`. Making it reachable over HTTPS stays part of deploying the environment: a tunnel or ingress in front of it, or one of the [hosted deployments](/guides/headless-ax/#deploy-to-the-cloud), whose address and `AX_API_KEY` are what you enter in `ax-admin`. A static host such as Netlify cannot run Ax.
- Management calls wait up to ten minutes for the server; other calls just over two minutes. A management tool is one the server lists with the `ax:admin` scope; the same mark decides when the title bar says **admin access**. An index run that takes longer keeps running on the server: `ax-admin` then says the server is still working on it, and Status and Logging show when it is done.
- While an index operation runs, other calls to the same project are told that the project is being re-indexed and to try again; they do not queue. One index operation runs at a time per project, and a server accepts a few of them at once across all projects.
- A browser sign-in that finishes while no page is waiting for it (the page was closed or reloaded) is dropped after a minute, together with its tokens. Start the sign-in again from the form.
- Reload policy re-imports the project's own policy files. Restoring removed rules and the policy history are not available remotely.

## Troubleshooting

| Message | Meaning and next step |
|---|---|
| The server rejected these credentials. | The key or token is wrong or expired. Check the key against the server's `api_keys`, or sign in again |
| Access denied by the server | The credential is valid but has no grant for this project |
| The server does not know this project. | The project in the address is not in the server's configuration |
| The address did not answer as an Ax remote MCP server | Something else answers there: a login page, a proxy error. Check the route to `ax mcp remote serve` |
| The address redirects somewhere else. | Enter the final address. Credentials are not sent to a redirect |
| The server could not be reached. | DNS, network or TLS. Check the address from a terminal with `curl` |
| The key for this connection is no longer in the OS credential store. | Edit the connection and enter the key again |
| The server is still working on this. | An index run outlasted the wait. It continues on the server; look at Status or Logging in a moment |
| The environment is re-indexing this project. | An index operation has the project to itself. Try again when it is done |
| Enter the key again to use another address. | A saved key is not sent to a different address. Type the key for the new address |
| … is the active environment now. Reload to continue. | Another window switched environments. The page reloads for the active one |
