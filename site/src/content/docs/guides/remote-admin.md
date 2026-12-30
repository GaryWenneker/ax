---
title: ax-admin
description: The visual interface of Ax. Start it with ax admin from headless ax. It looks after any Ax, including headless ax, through its remote MCP endpoint.
---

ax-admin is the interface of Ax. `ax` itself is headless: the CLI and the MCP server. ax-admin is what you open to look at an Ax and to look after it: status, search, symbols, insights, rules, skills, memory, sessions, usage and the MCP call log.

You get it with `ax admin`. Headless ax downloads the interface the first time and serves it on your own computer. There is nothing else to install.

![ax admin version: the version of ax admin and the interface it serves](/screenshots/cli-admin-version.png)

The interface runs on your own computer and connects to an Ax through that Ax's [remote MCP](/guides/remote-mcp/) address, wherever it runs: in a container, in a sandbox, on a server or on another computer. One ax-admin can hold connections to several environments.

:::note[Direction]
ax-admin is the only visual interface of Ax. The Command Center (`ax web`) and the desktop client are being phased out together with the full ax. ax-admin works the same against the [headless ax](/guides/headless-ax/) and against a full ax. See [Headless ax and ax-admin](/guides/phase-out/) for what moves where.
:::

![ax-admin connected to a headless Ax, with sync and rebuild index](/screenshots/ax-admin-operations.png)

## How it connects

```text
browser (this computer only)  ->  ax admin  ->  HTTPS  ->  ax mcp remote serve
                                                           /projects/<id>/mcp
```

- The only thing ax-admin talks to is the environment's [remote MCP](/guides/remote-mcp/) address. It uses no `ax web` API, no replication API and no local `.ax` database.
- The `ax admin` process makes the calls, not the browser page. The server therefore needs no CORS setting and no `allowed_origins` entry.
- The interface is served on `127.0.0.1` only. There is no option to bind another address. To reach it from elsewhere, put a tunnel in front of it and turn on a [public address](#open-it-at-a-public-address): that address needs a sign-in.
- Pages follow the tools the connected server offers. An Ax without a tool simply shows fewer pages, so one ax-admin works with different Ax versions.

## Install

[Install headless ax](/getting-started/installation/). Then start the interface:

![The install command on getax.wenneker.io](/screenshots/home-install-desktop.png)

```bash
ax admin
```

That is all. The first start downloads the pages of the interface, about 0.8 MB, and later starts need no network. See [`ax admin` in headless ax](#ax-admin-in-headless-ax) for the options, the download and a computer without internet.

### Separate ax-admin program (optional)

The interface also exists as a separate program, `ax-admin`. Use it only on a computer that has no `ax`. It holds the same pages, takes the same options and uses the same saved connections, and it downloads nothing on first start.

![The install commands on a phone](/screenshots/home-install-mobile.png)

- **Release archives.** Every release on [GitHub Releases](https://github.com/GaryWenneker/ax/releases) has one `ax-admin` archive per platform, next to the headless ax archives and listed in the same `SHA256SUMS`: `ax-admin-<os>-<cpu>.tar.gz` for `darwin` and `linux`, and `ax-admin-win32-<cpu>.zip` for Windows, with `x64` or `arm64` as the CPU. For example `https://github.com/GaryWenneker/ax/releases/latest/download/ax-admin-linux-x64.tar.gz`. Check the archive against `SHA256SUMS`, unpack it and put `ax-admin` on your `PATH`. See [Signatures and privacy](/reference/code-signing/).
- **Homebrew** (macOS and Linux): `brew install garywenneker/ax/ax-admin`. Upgrade with `brew upgrade`, remove with `brew uninstall ax-admin`.
- **Chocolatey** (Windows): `choco install ax-admin -y`. Upgrade with `choco upgrade ax-admin -y`, remove with `choco uninstall ax-admin -y`.

Start it with `ax-admin` instead of `ax admin`. An `ax-admin` you installed earlier with its install script keeps working; run that script again to upgrade it, or with `--uninstall` (PowerShell: `-Uninstall`) to remove it. Saved connections and keys stay.

![ax admin connections: the saved connections that ax admin and ax-admin share](/screenshots/cli-help-admin-connections.png)

## Start

```bash
ax admin
```

This serves the interface on `http://127.0.0.1:7080/` and opens your browser. Use another port, or do not open the browser:

![ax admin --help: --port, --no-open, --allow-sleep and --verbose](/screenshots/cli-help-admin.png)

```bash
ax admin --port 0 --no-open
```

Port `0` picks a free port; the address is printed. Stop it with Ctrl+C.

![The port each ax listens on, in System > Environments](/screenshots/ax-admin-page-system-environments.png)

While it runs, `ax admin` keeps the computer awake: it does not sleep and the screen does not lock through idleness, so the work it shows goes on. On macOS this is `caffeinate`, on Windows `SetThreadExecutionState`, on Linux `systemd-inhibit`. The hold ends when `ax admin` stops, also after a crash. Pass `--allow-sleep`, or set `AX_ADMIN_ALLOW_SLEEP=1`, to let the computer sleep as usual. The separate `ax-admin` does the same.

### `ax admin` in headless ax

`ax admin` is the ax-admin server inside the `ax` program:

![ax doctor: checks the ax that serves the interface](/screenshots/cli-doctor.png)

```bash
ax admin
```

```bash
ax admin --port 0 --no-open
```

```bash
ax admin connections
```

It has the options `--port`, `--no-open` and `--verbose`, and keeps saved connections in `~/.ax-admin` (or `AX_ADMIN_HOME`) with keys in the key store of the computer. The [separate program](#separate-ax-admin-program-optional) uses the same folder and key store, so a connection you saved with one is there in the other. It serves on `127.0.0.1` only, and it reaches an Ax through its remote MCP address; it reads no project on the computer it runs on.

![ax admin in a terminal: the version, the saved connections and the options](/screenshots/cli-admin.png)

On a managed Windows computer there is one program to allow: application control (AppLocker, App Control for Business) decides per program, and `ax admin` needs nothing besides `ax.exe`.

![The ax-admin interface served by ax admin, connected to a headless Ax](/screenshots/ax-admin-in-ax.png)

#### The interface is downloaded on first start

To keep `ax` small, the program holds the server and not the pages. The first time you start `ax admin`, it downloads the pages of its own version, one archive of about 0.8 MB named `ax-admin-ui.tar.gz`, from the GitHub release of that version, and keeps them in `~/.ax-admin/ui/<version>/` (under `AX_ADMIN_HOME` when you set it). Later starts use that copy and need no network. A newer `ax` downloads the pages of its own version once.

![An environment opened, with its version and the commands for it](/screenshots/ax-admin-page-system-environments-open.png)

```text
ax admin: downloading the interface of ax 2026.5.0 from https://github.com/GaryWenneker/ax/releases/download/v2026.5.0/ax-admin-ui.tar.gz
```

What it downloads is files for the browser (HTML, scripts, styles and fonts), not a program: nothing from the archive is run on your computer, so policy that refuses unknown programs has nothing to refuse.

ax serves only the archive it was built for. The SHA-256 of that archive is fixed in the `ax` program when the release is built, and the release publishes the same file (it is listed in `SHA256SUMS`). An archive with another hash is refused and nothing is unpacked; a kept copy is used only when it was unpacked from the verified archive. `ax admin version` shows the hash:

![ax version and ax doctor in a terminal](/screenshots/cli-version-doctor.png)

```bash
ax admin version
```

```text
ax admin 2026.5.0
interface: ax-admin-ui.tar.gz sha256 2dc31829cab3ae1bbb121e799ea860b946deedf625626577b16bd825c448849e
```

The download uses the system's proxy settings (`HTTPS_PROXY`, `NO_PROXY`), like the other downloads of ax, and needs the same hosts as the installer: `github.com` and the host it redirects downloads to (`release-assets.githubusercontent.com`).

#### Without a download

When the computer cannot reach GitHub, `ax admin` stops and names the address it tried. Get the file another way:

![ax doctor --capabilities: what this ax can do without a network](/screenshots/cli-doctor-capabilities.png)

1. On a computer that can reach it, download `ax-admin-ui.tar.gz` from the release of your ax version and check it against `SHA256SUMS`.
2. Unpack it into a folder on the computer that runs `ax`.
3. Point `AX_ADMIN_UI_DIR` at that folder and start `ax admin`.

```powershell
mkdir "$env:LOCALAPPDATA\ax-admin-ui"
tar -xzf ax-admin-ui.tar.gz -C "$env:LOCALAPPDATA\ax-admin-ui"
$env:AX_ADMIN_UI_DIR = "$env:LOCALAPPDATA\ax-admin-ui"
ax admin
```

```bash
mkdir -p ~/ax-admin-ui && tar -xzf ax-admin-ui.tar.gz -C ~/ax-admin-ui
AX_ADMIN_UI_DIR=~/ax-admin-ui ax admin
```

| Variable | Meaning |
|---|---|
| `AX_ADMIN_UI_DIR` | A folder with the unpacked interface (it holds `index.html`). ax serves it as it is and downloads nothing. ax does not check these files: you chose them |
| `AX_ADMIN_UI_URL` | Another address for `ax-admin-ui.tar.gz`, for example a mirror inside your network. The file must still have the SHA-256 this ax was built for |

An `ax` you built yourself has no fixed hash and downloads nothing: build the interface (`npm ci && npm run build` in `crates/ax-admin/web-ui`) and set `AX_ADMIN_UI_DIR` to its `dist` folder. The separate `ax-admin` program holds its pages itself and downloads nothing.

![ax doctor --help](/screenshots/cli-help-doctor.png)

`ax admin` is in headless ax from the release after 2026.5.0 on. `ax admin version` prints the version of the interface in your `ax`; an older `ax` answers that it does not know the command.

![ax status in a terminal](/screenshots/cli-status.png)

### What ax-admin leaves in Ax

`ax-admin` watches Ax; it does not add to what it watches. Opening it, signing in, leaving a page open, and refreshing a dashboard write nothing to the call log on the **Logging** page, the session index, transcripts or telemetry of the environment. The Usage page does have the server read the agent transcripts into its usage database, which is how model use gets there; that is the agents' use, not a record of the visit. Each request carries the header `x-ax-event-source: observer`, and the server leaves that client's read-only calls out of its activity storage.

![ax session resume: the turns and calls of one session, without AX Admin's visits](/screenshots/cli-session-resume.png)

An operation you start from `ax-admin` (sync, rebuild, reload policy, saving a memory, rule, setting or budget) is Ax activity: it appears once, as that tool call, exactly as it would for an agent. Security audit rows (access, API keys, sign-ins) are written as before.

![ax sync in a terminal: the same operation as Sync in AX Admin](/screenshots/cli-sync.png)

![Sync, started from AX Admin, asks first and is logged as that tool call](/screenshots/ax-admin-page-system-operations-confirm.png)

`ax-admin` keeps its own diagnostics on standard error and never in Ax. By default it reports warnings and errors only. Turn on debug output while troubleshooting:

![CLI calls in the call log, next to the agents' calls](/screenshots/cli-call-log.png)

```bash
ax admin --verbose
```

`AX_ADMIN_LOG` takes a full filter and wins over `--verbose`:

```bash
AX_ADMIN_LOG=ax_admin=trace ax admin
```

Calls ax-admin made before this behaviour existed stay in the call log. Ax stored no client name with them, so they cannot be told apart from an agent's calls and are not removed.

![A turn in History with its calls](/screenshots/ax-admin-detail-history-turn.png)

## First start: connect to an environment

With no saved connection, `ax-admin` shows only the connect screen. Nothing else is reachable until one environment is connected. You need at least:

![Add connection: the address and the credentials, checked before anything is saved](/screenshots/ax-admin-detail-add-connection.png)

- **Address**: the project MCP address, `https://your-host/projects/<project>/mcp`. Plain `http://` is accepted only for an address on this computer.
- **Credentials**: an API key, or a browser sign-in.

**Test** checks the address and credentials without saving. **Connect** checks them and saves the connection only when the server accepts them. A wrong key, an unreachable host, an address that is not an Ax server and an address that redirects each give their own message. A redirect is never followed, so a key is never sent to another address.

![The connect screen shown on first start](/screenshots/ax-admin-connect.png)

### An Ax server on this computer

When you add an environment, `ax-admin` looks for remote MCP servers on this computer and lists their projects under **On this computer**. With exactly one such project not yet saved, its address is already filled in. **Use** puts a project's address in the form; you still enter its API key.

A server that was started with `ax mcp remote serve --config <file>` and has stopped is listed as stopped, with **Start**. That starts it again in the background with the same `ax` program, configuration file, bind address and port it last used, so a saved address keeps working. Its output goes to `~/.ax-admin/logs/remote-<id>.log`, and it keeps running when `ax-admin` stops; stop it as you would any process. If the program or configuration file has moved, or the port is taken, Start says so and nothing else happens.

![ax mcp remote serve --help](/screenshots/cli-help-mcp-remote-serve.png)

How it finds them: while it runs, `ax mcp remote serve` keeps a small file per server in `~/.ax/remote-mcp/runtime/` (`AX_REMOTE_RUNTIME_DIR` overrides the folder). It holds the local address, the project addresses and, for a later start, the paths above. It holds no key, token or project path. A server only counts as running when it answers its `/health` check, so a file left by a server that crashed shows it as stopped. Only `http://` addresses on this computer are offered. A server bound to a specific network address other than loopback, or running in a container, is not listed; enter its address by hand.

![ax mcp remote status: the stored connections, without credentials](/screenshots/cli-remote-status.png)

Below the form and below the list of saved connections, the connect screen shows **Ax on this computer** (the [Environments](#environments-every-ax-on-this-computer) list) and a **Quick start** card with the commands for a computer where Ax is already set up: start the Ax server (`ax mcp remote serve`), create an admin key (`ax mcp remote key`) and start `ax-admin` again on the port it runs on now. Each has a copy button, and the program name and its flags are shown in colour.

The commands are written for the computer AX Admin runs on, which AX Admin detects itself: on macOS and Linux for a POSIX shell (`ax`, `~/.ax/…`), on Windows for PowerShell (`ax.exe`, `"$env:USERPROFILE\.ax\remote-mcp.json"`). A command that has to run in the project folder starts with `cd "<folder>"`, quoted for that shell. The card names the folder it is for, the port, and that it is on this computer; it takes a saved environment (a running one first), else a server that announces itself, else a placeholder folder to replace.

![Ax on this computer on the connect screen: a started environment with its pid, version, uptime and health](/screenshots/ax-admin-environments.png)

![The Quick start card: the folder, the port and commands that start with cd into it](/screenshots/ax-admin-environments-quick-start.png)

The **information** button next to **On this computer**, and **First time? All set-up steps** in the Quick start card, show the steps to set up, configure and start such a server, each with a copy button and each starting in the project folder: index the project, create the configuration and an API key with `ax mcp remote init`, start the server on a fixed port, and connect with that key.

![ax mcp remote init --help: the configuration and the first API key](/screenshots/cli-help-mcp-remote-init.png)

### API key

Paste a key whose SHA-256 hash is listed under `api_keys` in the server's remote MCP configuration. See [Give a key the admin grant](#give-a-key-the-admin-grant) for a key that also shows the management pages.

![ax mcp remote key --help: a new key, its hash added to the configuration](/screenshots/cli-help-mcp-remote-key.png)

### Browser sign-in

Choose **Browser sign-in**, enter the public client ID of the environment and select **Sign in with browser**. Finish the sign-in in the tab that opens; `ax-admin` continues when access is granted, and saves the connection only then. **Paste connection details** fills in the address and client ID from connection details that the owner of the environment sent you. That text is produced by **Copy connection details** in the Command Center of a full ax; with a headless Ax, type the address and client ID yourself.

![Add connection with Browser sign-in: client ID, write and admin access](/screenshots/ax-admin-detail-browser-sign-in-form.png)

Tick **Also ask for admin access** when your account has the admin grant and you want the management pages; it asks for write access as well. An environment whose authorization server does not issue the admin scope refuses such a sign-in, so leave it off there.

![Settings > Sign-ins: who signed in to the environment](/screenshots/ax-admin-page-system-settings-section-sign-ins.png)

Browser sign-in needs an `https://` address. It uses the same sign-in as `ax mcp remote login` and shares its stored tokens for that address. Removing the connection in `ax-admin`, or a sign-in whose check fails, removes and revokes those tokens only when nothing else uses them: when `ax mcp remote login` or the Command Center also signed in to that address (or the tokens were stored by a version that did not record who uses them), they stay and `ax mcp remote` keeps working. `ax mcp remote logout` still signs the address out for everyone. Closing or cancelling the sign-in before it finishes stores nothing.

![ax mcp remote login --help: the same sign-in from a terminal](/screenshots/cli-help-mcp-remote-login.png)

## Several environments

The **Connections** button in the title bar is always visible. It lists the saved environments and lets you:

- **Add connection**: another address and credentials.
- **Switch to this**: make another environment the one you are looking at. The pages reload from that server.
- **Test**: check a saved connection without retyping its key.
- **Edit**: change the name, the address or the key. A changed key is checked before it replaces the saved one. A saved key is only ever sent to the address it was saved for, so another address needs its key entered again.
- **Remove**: delete the connection and its stored credential from this computer. A browser sign-in that `ax mcp remote` also uses stays for it. The environment itself is not changed.

![The Connections panel with saved environments](/screenshots/ax-admin-connections.png)

The Logging page lists what the environment was asked. The list itself holds no arguments and no answers; opening one call shows what was sent and the start of the answer, with secrets masked:

![The MCP call log of an environment](/screenshots/ax-admin-logging.png)

ax-admin's own reads (its pages polling the environment) are not listed: a read that ax-admin makes with an admin key writes no call row, no session event and no verbose-log line. Its changes are listed with the tag **internal** and count in no token, cost or savings total. See [Management tools over remote MCP](/reference/mcp-server/#management-tools-over-remote-mcp).

![A call opened: what was sent to ax and what ax answered](/screenshots/ax-admin-page-activity-logs-open.png)

The list reloads every 15 seconds. A call that arrives while you look has a highlight sweep its text once from left to right; with reduced motion its tool name shows in the accent color for a moment instead.

#### Prompts, follow-ups and noise

A call that carries the user's prompt (`ax_preflight` with `prompt` or `ax preflight --prompt`, `ax_answer` and `ax answer` with their question, `ax turn begin`) shows a prompt icon and the prompt as a second line under its tool. The line is cut to fit; hover it for the whole prompt.

![The calls of one tool, from ax_logs](/screenshots/cli-logs-tool.png)

Some calls continue an earlier one:

![Ask ax which calls belong together](/screenshots/ax-admin-detail-ask-ax-calls.png)

- A preflight that left the answer model's step pending answers `<ax_model_pending job="pf_…">`. The call that picks it up (`ax_preflight` with `modelJob`, or `ax preflight --model-job pf_… --wait` / `--skip`) is a follow-up of the call whose answer named that job.
- An `ax_expand` of an id is a follow-up of the call whose answer carried that id (best effort: the log matches the id in the part of the answer it kept).

A follow-up shows **follow-up of #47440**, a link that opens that call; the earlier call shows **follow-ups: #47441**. A follow-up carries no prompt of its own; its detail shows the prompt of the call it continues.

![A turn recorded by the agent hooks](/screenshots/cli-chat-turn.png)

An open call shows, in this order:

![ax delivery manifest: what a turn delivered](/screenshots/cli-delivery.png)

- **Prompt**: the whole user prompt; for a follow-up the prompt of its origin call, marked as such.
- **Sent to ax**: the arguments or the command line, secrets masked.
- **ax answered**: the start of the answer. The log keeps the first 4,096 bytes of each answer, so a longer answer reads, for example, "log keeps the first 4,000 of 7,127 chars the agent got": the agent got all 7,127, the log kept the start.
- The session, as a named session link, and the follow-up links.

The characters and tokens of a call are what the agent got: the whole reply text, any token-budget hint included, counted with the o200k tokenizer.

![A turn in the Vault, linked from its calls](/screenshots/ax-admin-detail-vault-turn.png)

A preflight reply measures its **noise**: the share of the reply with no relation to the prompt. A preflight row carries it as a small badge (**noise 12%**), the open call as a line, and the Call log header shows the average noise of the preflight calls under the current filter (tool and session).

![Preflight quality: relevance, noise and missing per call](/screenshots/ax-admin-page-activity-preflight.png)

The prompt, the origin call and the noise are stored with every new call (`prompt`, `origin_call_id` and `noise_ratio` in the call log of the usage database). For calls logged before ax stored them, the prompt and the follow-up link are read from the request the call kept (`preflight --prompt …`, `--model-job pf_…`, the JSON arguments), so older rows show them too; nothing is written back. Older calls have no noise figure.

![The call log with the calls the agent hooks recorded](/screenshots/ax-admin-hooks-call-log.png)

#### Preflight quality

**Activity › Preflight quality** (next to the Call log, and as a tile on the Overview) scores every `ax_preflight` call by what the agent did with it in the same turn. The turn is the session's later calls up to its next preflight, at most two hours.

![Preflight quality: the trend per agent and every preflight call of the period](/screenshots/ax-admin-preflight-quality.png)

The Overview tile shows the 14-day averages and a relevance sparkline; its link opens the page.

![The Overview tile: relevance, noise and missing over 14 days](/screenshots/ax-admin-detail-preflight-quality-tile.png)

ax splits each preflight reply into items: rules and skills with their bodies, rules named without a body, memories, indexed source snippets, cached answers listed in `<ax_session_context>`, and other blocks. Protocol lines (`<ax_chat>`, `<ax_ctx>`, `<ax_left_out>`, `<ax_budget>`) count in the size but are not scored. A later call **uses** an item when it:

![Preflight quality per agent](/screenshots/ax-admin-hooks-preflight-quality.png)

- expands it (`ax_expand` with a cached answer's id);
- opens it (`ax_rules` or `ax_skill` with its id or name, `ax_recall` with a memory id);
- touches its file (a graph call, `ax_files`, or `ax_guard` before an edit, naming the path of a snippet or of a cached answer);
- cites its id in its arguments;
- or the next preflight lists it in `used`; `ax turn finish --used rule:…,skill:…` does the same and is logged as an `ax_turn` call, so a hook-driven agent that never calls preflight again is scored too.

| Score | Definition | Good |
|---|---|---|
| Relevance | used items / scored items | high |
| Noise | (characters of unused items + characters of duplicates) / characters injected. A duplicate is an item sent twice in one reply, or a body of 200 characters or more that the previous preflight of the session (within four hours) already sent. Rule pointers (`<ax_policy_refs>`) and always-apply bodies are policy overhead: they count in the policy share, not in noise | low |
| Missing | fetches of the turn that matched no injected item (`ax_recall`, `ax_explore`, `ax_node`, `ax_search`, `ax_context`, `ax_callers`, `ax_callees`, `ax_impact`, `ax_path`, `ax_history`, `ax_rules`, `ax_skill`, `ax_project_memory`, `ax_files`), each target once / (those + used items) | low |
| Size and latency | tokens and characters the agent got, milliseconds | |

The page shows the averages of the period (7, 30 or 90 days), a trend of one score per day or week, per agent or client or for all, and every preflight call of the period as one virtual list. A row opens the call in a blade: each injected item marked used (and how, by which call) or unused, duplicates flagged, the fetches that were missing with their tokens, the first 4 KB of what preflight sent, and links to the session, its calls and the turn.

![A preflight call: what was injected, used or unused, and what the agent fetched later](/screenshots/ax-admin-detail-preflight-quality-blade.png)

What it can and cannot see:

- Since this version ax stores the list of items with every preflight call (`inject_items` in the call log of the usage database: kind, id and characters per item, a few hundred bytes). Calls logged before that are scored from the first 4 KB of the reply the log kept, and are marked **partial**.
- Reads and edits an agent makes with its own tools (Read, Edit, Grep) are not in the call log. ax reads them from the agent's own transcript where it can: Claude Code (`~/.claude/projects`) and GitHub Copilot CLI (`~/.copilot/session-state/<session>/events.jsonl`: its tool calls with their arguments, the files it viewed and edited, and its text). For other agents an item counts as used through them only when the agent also called `ax_guard`, a graph tool, or reported it in `used`. Relevance is therefore a lower bound.
- A hook's `ax turn begin --session <chat id> --agent …` runs a preflight whose reply its host never shows the model. Those calls are left out of every figure (an agent at the CLI, which passes no session or one ax issued, `axs_…`, is counted); a hook that only records the turn can use `ax turn begin --no-preflight`.

The same figures come from `ax_logs` with `quality`:

![The same scores from ax_logs with quality](/screenshots/cli-logs-quality.png)

```bash
ax tool ax_logs --args '{"quality": {"trend": "week", "byAgent": true}}'
ax tool ax_logs --args '{"quality": {"offset": 0, "limit": 50}}'
ax tool ax_logs --args '{"quality": {"callId": 48211}}'
```

**Per rule and skill.** `ax_logs` with `{"quality": {"items": true}}` (CLI `ax policy stats`) adds up the period per rule and skill: how many calls sent its body or only its name, in how many turns with evidence it was used and opened, how often an agent fetched it when the preflight had not sent it, its characters, its agents and how it was used. One call replaces one per preflight. The **Rules** and **Skills** pages show these figures for the item you open, under **Use in preflight · 30 days**.

```bash
ax policy stats --days 14
ax tool ax_logs --args '{"quality": {"items": true, "agent": "copilot-cli", "kind": "rule"}}'
```

**Try a prompt** on the page runs `ax_preflight` for a prompt you type, as a new chat would, and shows exactly what ax sends the agent with its tokens and time. It opens no turn and is not counted. `ax_logs` with `{"quality": {"probe": "<prompt>"}}` returns the same.

![Emoji rule violations from ax_logs](/screenshots/cli-logs-emoji.png)

**Disconnect**, next to Connections, stops using the current environment without removing anything. The connect screen then only lists the saved connections: select one and choose **Connect** (or press Enter). To add, test, edit or remove one, use **Connections** at the top right, the same panel as in the title bar; its **Add connection** also lists the Ax servers found on this computer.

Saved connections stay saved across restarts: names and addresses in `~/.ax-admin/connections.json`, keys in the OS credential store. After a restart, `ax-admin` opens the environment that was active last, also after a Disconnect: Disconnect only lasts until `ax-admin` stops.

![ax admin connections: the saved names and addresses](/screenshots/cli-admin-connections.png)

List the saved connections from a terminal (names and addresses only):

```bash
ax admin connections
```

## Environments: every ax on this computer

**System > Environments** (also on the connect screen as **Ax on this computer**) lists every `ax mcp remote serve` on this computer, one per folder and port, and lets you control several at the same time. For each it shows:

- **Folder** where ax runs, marked **This computer**, and the **port** it listens on (loopback only).
- **Status**: Running (its `/health` answers 200), Not healthy (it listens but health is not 200), Stopped, or Port in use (another program holds the port).
- **PID**, **version** (from `ax version` of the program that runs), **uptime** and the **health** answer or the reason there was none.
- **Started here** when AX Admin started that very process, and **Managed by launchd / systemd / windows-service / ax-stack** when a service manager keeps it alive.

![Environments: folder, port, status, pid, version, uptime and health, with Restart, Stop and In use](/screenshots/ax-admin-environments-page.png)

**Add environment** opens a blade with the folder (a text box with the folders AX Admin already knows as suggestions), the port with a free port suggested, an optional name and an optional configuration (by default `.ax/remote-mcp.json` in the folder). The list is kept in `~/.ax/admin-environments.json`, in your ax configuration and never in a project or in git. Servers that announce themselves but are not in the list are shown under **Other ax on this computer**, with **Add to list**. Those that run come first; stopped ones (a server that announced itself earlier but no longer answers) are folded under **N stopped**, each with a **Stopped** badge and one sentence on why. With an empty list and such a server running, the empty list offers to add that one.

![Add environment: folder, port with a free one suggested, name and configuration](/screenshots/ax-admin-environments-add.png)

What each action does:

![ax mcp remote --help: the commands behind each action](/screenshots/cli-help-mcp-remote.png)

- **Start** runs `ax mcp remote serve --config <configuration> --bind 127.0.0.1 --port <port>` in the folder, in the background, with the `ax` beside AX Admin (or on the PATH). Its output goes to `~/.ax-admin/logs/env-<id>.log`, and it keeps running when AX Admin stops. A folder without a configuration is not started; the drawer shows the commands to set it up.
- **Stop** and **Restart** stop a process AX Admin started itself (same pid and start time as recorded) at once. Any other `ax mcp remote serve` on the port is only stopped after you confirm it in a dialog that names its pid and command line. A program that is not `ax mcp remote serve` is never stopped.
![Stopping an ax that AX Admin did not start asks first, naming its pid and command line](/screenshots/ax-admin-environments-confirm.png)

- An ax that **launchd, systemd, a Windows service or ax-stack** manages is never stopped or restarted from here, because the manager would start it again. Its drawer shows the commands for that manager instead, such as `ax-stack restart` or `launchctl kickstart -k gui/<uid>/<label>` on a Mac.
- **Use in AX Admin** switches AX Admin to that environment. Without an ellipsis it uses the saved connection on that port at once; **Use in AX Admin…** has no saved connection yet, so it first opens the connection form with the project address filled in, for the API key. **In use** marks the environment AX Admin looks at now.

Each row has one main action in an outlined button: **Initialize**, **Start**, **Add to list** or **Use in AX Admin**, whichever applies first. The other actions are quiet buttons, and edit and remove are icons.

The arrow at the end of a row on the connect screen (in the table: **Open**) shows an environment in a drawer: folder, address, configuration, process, command line, version, health, log file, and every command for it for the shell of this computer, each starting with `cd` into its folder.

![An environment opened: what runs, and its commands for macOS, each starting with cd into the folder](/screenshots/ax-admin-environments-detail.png)

### When ax isn't running

When the ax AX Admin looks at does not answer, every page shows **ax isn't running · Start ax**. AX Admin notices it while you stay on a page: it looks at the environment's `/health` every 10 seconds while the tab is visible (one light request, no MCP call), waits longer, up to a minute, while ax stays away, and removes the banner by itself when ax answers again, also when it was started somewhere else. The banner sits above the usual "is unavailable" message, with the folder and the port. **Start ax** starts that environment the same way **Start** on the Environments page does and connects again once it answers; when it fails, the banner shows why, with the last lines of its log. An ax managed by launchd, systemd, a Windows service or ax-stack is not started from here: the banner names the manager instead. For a port on this computer that is not in the list yet, the banner uses the folder saved with the connection, and asks for it only when the connection has none; the folder is then added to Environments.

![ax isn't running · Start ax, with the folder and port of the environment](/screenshots/ax-admin-start-ax.png)

### Initialize a project

**Initialize a project…** (on the Environments page and the connect screen, and **Initialize project…** in an environment's drawer) runs `ax init` in a folder on this computer without a terminal. A saved environment whose folder has no ax project yet shows **Not initialized** and **Initialize** instead of **Start**.

![A folder that was never initialized: Not initialized, with Initialize instead of Start](/screenshots/ax-admin-init-not-initialized.png)

The blade asks for:

![ax init --help: the options the blade sets for you](/screenshots/cli-help-init.png)

- **Folder**: the full path, with the folders you initialized before and the ones AX Admin knows as suggestions.
- **Skills, rules and policy**: what `ax init` does with the bundled skills and rules. **Keep what is there** (`--profile existing`, the default for a folder that already has `.ax`) changes nothing: the selection and every rule, skill and policy file stay. **Clean** (the default for a new folder), **Recommended** and **Full** set a bundled selection; rules and skills you wrote yourself stay either way. **Only these** enables exactly the ids you list (`--select`), **Import a saved selection** reads a file from `ax configure --export` (`--import`), and **Also enable** adds ids to any choice. **Team policy** adds a shared policy folder or git repository (`--shared-policy`).
- **IDEs and agents to connect**: **Let ax choose** (the IDEs saved for the project, else the ones found on this computer), or tick them yourself; none ticked connects none.
- **Monorepo** (`--workspace`), and **Serve it for AX Admin on port** with a free port suggested: this also runs `ax mcp remote init`, which writes `.ax/remote-mcp.json` with an admin key. AX Admin keeps that key in memory to connect and never shows it or sends it to the browser.
- **Git hooks** (on by default): the hooks that run `ax sync` after commit, merge and checkout. Untick it to pass `ax init --no-hooks`; keep the index fresh with `ax sync` or `ax sync --watch` instead.
- **Claude Code status line** (on by default): when Claude Code is connected, `ax init` sets Claude Code's status line to [`ax statusline`](/reference/cli/#ax-statusline), which records Claude's plan limits for the Usage page; a status line you already have keeps running first. Untick it and the command gets `--no-statusline`, shown in **What runs**.

The blade also says what `ax init` changes outside the folder: the Cursor savings hook for your user account (`~/.cursor/hooks.json` with `ax-session-model.sh`), and the import of the Claude and Cursor savings logs. That hook is shared by every project and stays when the project is removed. See [Agent hooks](/guides/agent-hooks/) for every hook ax adds per agent.

![ax statusline --help: the status line that records Claude's plan limits](/screenshots/cli-help-statusline.png)

Under the options it shows the exact commands for the shell of this computer, starting with `cd` into the folder. **Initialize** runs them and shows their output while they run.

![Initialize a project: folder, skills and rules, IDEs, monorepo and serving port](/screenshots/ax-admin-init-blade.png)

When it is done, **Start and connect** adds the folder to Environments (or uses the one that is there), starts it and switches AX Admin to it.

![Done: the commands and their output, with Start and connect](/screenshots/ax-admin-init-done.png)

Safety:

- A folder that already has `.ax` is refused unless you tick **Re-run on an existing project**. The choice then switches to **Keep what is there**, so a re-run keeps your skills, rules and policy; pick another choice only to replace the bundled selection. `.ax`, `ax.db` and an existing `.ax/remote-mcp.json` stay as they are. AX Admin never passes `--force`.
- The folder must be an existing absolute path; the root of the disk and your home folder are refused.
- Init runs through AX Admin's own loopback API with its request token, like Start and Stop, and only on this computer.

![An existing project: refused until Re-run on an existing project is ticked](/screenshots/ax-admin-init-rerun.png)

Every action is a request to AX Admin's own loopback address with its request token, like every other change; nothing else on the network can start or stop an ax. Tested on macOS; the Linux (`ss`, `/proc`, systemd) and Windows (`netstat`, PowerShell, `tasklist /svc`) paths are written for those systems but not yet run there.

![ax init in a new project: what Initialize runs](/screenshots/cli-init.png)

## Open it at a public address

ax-admin answers on loopback only. To use it from another computer or a phone, let a tunnel on this computer (Cloudflare Tunnel, for example) forward an HTTPS address to its port, and turn that address on in ax-admin. Until you do, ax-admin refuses every request for another address.

```bash
ax-admin public enable --origin https://admin.example.com --key-file ~/.ax-admin/public-key.txt
```

The command prints the address and writes a new access key to the file (only you can read it). Without `--key-file` it prints the key once. ax-admin keeps only the SHA-256 of the key, in `~/.ax-admin/public-access.json`. Restart ax-admin to use the address.

![ax admin public --help: enable, disable and status](/screenshots/cli-help-admin-public.png)

Point the tunnel at the loopback port, for Cloudflare Tunnel a public hostname with the service `http://127.0.0.1:<port>`. Then open the address:

- A browser without a session gets a sign-in page. Enter the access key once; a secure, HTTP-only cookie keeps that browser signed in for 30 days, across restarts of ax-admin.
- Ten wrong keys in ten minutes pause the sign-in for the rest of those ten minutes.
- Requests from another origin are refused, and every change still needs the page's request token, as on loopback.
- `ax-admin public enable` again makes a new key and signs out every browser. `ax-admin public disable` closes the address; `ax-admin public status` shows it. `ax admin public …` does the same from headless ax.

Actions that open something on the computer that runs ax-admin (a browser sign-in, a folder picker) still open there, not on the device you use.

![ax admin public enable writes the key to a file; ax admin public status shows the address, never the key](/screenshots/cli-admin-public-status.png)

:::caution
The public address gives the full ax-admin, with the keys of its saved connections, to whoever has the access key. Keep the key private. You can add Cloudflare Access (or another sign-in at the tunnel) in front of the address as a second lock.
:::

## Where credentials are kept

| What | Where |
|---|---|
| Names, addresses, which one is active | `~/.ax-admin/connections.json` (readable by you only). Set `AX_ADMIN_HOME` to use another folder |
| API keys | The operating system's credential store: macOS Keychain, Windows Credential Manager or the Linux Secret Service |
| Browser sign-in tokens | The same credential store, shared with `ax mcp remote login` |

Several ax-admin processes may share one folder (for example two `--port` values): each change is made to `connections.json` as it is on disk at that moment, under a lock, so one process never drops a connection another one saved.

A key is never written to a file, a log or the browser, and the interface never shows a saved key. There is no plaintext fallback: when the credential store is unavailable, saving a connection fails with a message.

![Settings > API keys: the server keeps only a hash of each key](/screenshots/ax-admin-page-system-settings-section-api-keys.png)

## Pages

The sidebar follows the Command Center (`ax web`): first what you manage (policy and specs), then the code, the memory as reference, what happened, and the environment itself. Each page carries the pillar it belongs to as its eyebrow. A page appears only when the server offers its tools, so an older server or a weaker credential simply shows fewer pages.

![Jump to (⌘K): every page by name](/screenshots/ax-admin-detail-palette.png)

| Group | Page | Shown when the server offers | What it does |
|---|---|---|---|
| | [Overview](/admin/overview/) | `ax_status` | One card per pillar with live numbers and a link onwards; ask the memory a question straight from it |
| Policy | [Rules](/admin/shared-rules/) | `ax_rules` | Every rule with level, scope and state; filters; the full text; which rules match a prompt |
| | [Skills](/admin/shared-skills/) | `ax_skill` | Every skill with its text, without typing a name (needs an Ax that lists skills) |
| | [Agents](/admin/shared-agents/) | `ax_agents` | Every agent definition with its model, tools and state, and whether its file in `.claude/agents` is written or in conflict; agent files on the server's computer that policy does not hold, with **Import agents** (Pro mode) |
| | [Specs & plans](/admin/policy-specs/) | `ax_specs` (admin) | Every registered spec with its state (approved, waiting for approval, never approved), the text of any revision, what changed since the approved one, and the revision history. A spec's plans are rows under it in the list: collapse or expand them with the chevron (or the left and right arrow keys), find one by typing its name in the filter, and open one to read it and its own revision history at its own address. Plans are read here, not edited or approved. In Pro mode: edit as a new draft, approve a revision, and **Import project plans** from the project's agent plan folders |
| | [Capture](/admin/shared-capture/) | `ax_policy_capture` | Turn a sentence such as "Always …" into a rule; saving needs write access |
| Orchestration | [Overview](/admin/agent-overview/) | `ax_orchestration` (admin), module on | Whether runs can execute here (module, orchestration service, vendor runtimes, kill switch), the health model, and the run figures: running, queued, waiting for approval, blocked, failures, cost and the next scheduled runs |
| | [Schedules](/admin/agent-schedules/) | same | When agents and workflows run: each schedule in words, its last fire and its next fire times; create, edit, pause, run now and delete |
| | [Workflows](/admin/agent-workflows/) | same | Several agents in a checked graph: the workflow designer, start a run and follow it on the canvas |
| | [Runs](/admin/agent-runs/) | same | What ran, with state, output and cost; cancel, retry and approve |
| | [Events](/admin/agent-events/) | same | The recorded events that can start schedules, with their payload and what each listening schedule did |
| | [Workers](/admin/agent-workers/) | same | Whether the orchestration service runs and what can execute runs |
| | [Vendors](/admin/agent-vendors/) | same | What ax can do with each vendor runtime found on the server |
| | [Budgets](/admin/agent-budgets/) | same | Limits on runs and money per scope and period, with what is used and what is left |
| | [Audit trail](/admin/agent-audit/) | same | Who changed, started or stopped what |
| Code | [Search](/admin/code-search/) | `ax_search` | Symbol search with kinds and files; a result opens the symbol. With a search model on, also by meaning; with an answer model, search terms and a short answer |
| | [Symbol](/admin/code-symbol/) | `ax_node`, `ax_callers`, `ax_callees`, `ax_impact` | Source, callers, callees and impact of one symbol |
| | [Explore](/admin/code-explore/) | `ax_explore` | Ask how something works |
| | [Architecture](/admin/code-architecture/) | `ax_graph`, `ax_insights`, `ax_report` | Map: the code graph as a live force layout (hover, select, filter, density, as-of, domain overlay, export); Insights: subsystems, the most connected symbols and surprising links; Report: the architecture report |
| | [Files](/admin/code-files/) | `ax_files` (admin) | The indexed files as a tree, with language, size, symbols and parse problems per file |
| Reference | [Vault](/admin/memory-vault/) | `ax_memory_manage`, `ax_recall`, `ax_history`, `ax_remember` | The memories kept on purpose, newest first, each with the icon and name of its kind. **Scope** switches to the records ax writes by itself (turns, graph changes, file changes) or to everything; the kind menu lists every kind with its count, next to filters by text and on/off, and a memory opens with its full text; a memory names the session it was stored in, with jumps to that session, to its other memories and to its calls; with write access switch off, edit, forget and add; **Ask by meaning** finds memories that answer a question; an open memory shows "Context per recall": its tokens split into title, text, tags and files |
| | [History](/admin/memory-history/) | `ax_history`, `ax_recall` | What was done when: one search box for a question in your own words, a topic, file, symbol or commit; period buttons (All time, Today, Yesterday, This week, Last week, Last 30 days, This month, Last month, Dates) and filters for agent, folder or project, commit and session. With an empty box a timeline per day, its header sticky with the day's counts: chats with agent, folder and requests, commits with short hash, subject and repository, and three or more commits in a row folded into a burst; an open chat shows its requests and answers, the files it touched, the commits that followed, its memories and its session by name; older weeks are read as they scroll into view. A question gets a written answer above the chats, commits and memories it found. See [What did I do when?](/guides/memory/#what-did-i-do-when) |
| | [Project memory](/admin/memory-notes/) | `ax_project_memory` | The [project memory](/guides/project-memory/) of `.ax/memory/`: the index, open, edit and delete a note, **New note**, and **What an agent gets** to preview the preflight block for a prompt. Changes need write access |
| | [Project intelligence](/admin/memory-intel/) | `ax_intel` | Per topic: the note, memories, artifacts and turns; proposed memories to accept, edit or dismiss; the earlier-work block for a prompt (Pro mode) |
| | [Artifacts](/admin/memory-artifacts/) | `ax_artifact` | Versioned plans, reports and overviews, with the changes between versions (Pro mode) |
| | [Sessions](/admin/memory-sessions/) | `ax_sessions` (admin), else `ax_session`, `ax_durable` | With the admin grant: every agent session of the project with its objective, agent, model, decisions, open questions, files and the memories it left behind. A session opens with "Context from ax": the tokens ax put into the agent's context, as a total, one stacked bar and a row per part (policy, code graph, memory, session notes, cache reads, specs, other) that opens to its tools; turns and list rows carry the same count as a badge. A session also shows its own rows of the call log, with a jump to the Call log and to its memories in the Vault. Without it: this connection's own working context |
| Activity | [Call log](/admin/activity-logs/) | `ax_logs` (admin) | MCP calls handled for this project: time, tool, result, duration, tokens and characters sent, tokens saved and file reads avoided; filter by tool, session or failures, a compact table per tool; a call of a known session opens with "Context at this call": what ax had put into that session's context up to and including the call, split the way a session's "Context from ax" is, with the part and the tool of the call marked and opened; a call opens with what was sent to ax and what ax answered, secrets masked and shown as what it is: JSON pretty-printed and coloured, also a piece of a larger JSON that does not parse on its own (an `ax_expand` page, a clipped preview), XML coloured (a long line of it put on lines, also a piece of a document, and XML tags around plain text such as a wrapped prompt), YAML front matter coloured, and Markdown formatted with headings, lists, coloured code blocks and links that open in a new tab; its savings and jumps to its session and to that session's memories; every session shows by its name (its title or first request) with its short id beside it, never as a bare id; in Hardcore mode **Raw data** shows the whole record as a tree that scrolls both ways inside its frame; a call an ax part made itself (ax-admin, `ax_sync`, `ax_offline` and the other upkeep tools) carries the tag **internal** and counts in no total |
| | [Preflight quality](/admin/activity-preflight/) | `ax_logs` (admin) | Per `ax_preflight` call: relevance (share of injected items the agent used in the same turn), noise (unused and duplicate characters), missing context (fetches preflight could have given), tokens and time; a trend per day or week by agent, every call as a virtual list, a call in a blade with each item used or unused. See [Preflight quality](#preflight-quality) |
| | [Stats](/admin/activity-stats/) | `ax_status`, `ax_cache_status` | Index size, languages, symbol and link kinds, freshness, unresolved references and cache counts, on one screen |
| | [Usage](/admin/activity-usage/) | `ax_logs`, `ax_cost`, `ax_tool_economics`, `ax_budget`, `ax_optimization_advice` (admin) | Dashboard (one screen on a tall window, a scrolling page on a laptop): on top, **Plan limits (according to Claude)** with each window Claude Code reported to `ax statusline` (percentage, reset time, a 7/30/90-day sparkline with reset markers), **Claude vs ax** (according to Claude next to according to ax) (Claude's week percentage next to ax's tokens in the same week with and without cache reads, and why they differ) and **Top threads** (Claude Code sessions by token share, with their own titles; see [Plan limits](/guides/token-savings/#plan-limits-according-to-claude)); then savings figures for a chosen period (last 100 or 500 calls, today, 7 days) with the exact time span, totalled by ax over every call of the period (`ax_logs` with `summary`), internal calls left out; a **How these figures are calculated** list with the formula behind each figure; a chart of saved and sent tokens per time slice with axes, a tooltip per bar and the running total; savings per tool (calls, sent, without ax, saved, % saved); the best call, average and median saving; the budget with month-to-date cost at API list prices in the budget's currency (from twice the budget the ring shows the multiple, such as 12x, and the amount over; on a subscription it shows the API value and compares nothing), and in Pro mode an Edit budget form (how you pay: subscription or API, amount, currency, dollar rate, working days, on or off) that calls `ax_budget` `action: "set"` after a confirmation, plus Reset and Undo reset, which restart or restore budget counting with `action: "reset"` after a confirmation and delete nothing; what this project saved this month in tokens and in money (at the input price of the reference model), with the number of graph calls, and a sentence that says why when it is 0; tokens and cost for this month (model calls, tokens split by input, output, cache read and cache write, and cost per model) with the latest Pi session below it when there is one, the transcript folders that use was read from (agent, path, found or not, transcripts in it) and an **Import now** button; the busiest tools; and savings advice that names the tool called, what to use instead, one sentence of advice and the avoidable tokens |
| System | [Index & sync](/admin/system-operations/) | `ax_sync`, `ax_index`, `ax_policy_index`, `ax_files` with `action: "exclusions"` (admin) | Sync, rebuild the index, reload policy, with the outcome of each run. Each one asks first and names the environment. The card Excluded from the index shows the folders that are always skipped, your `exclude` patterns with the file that sets them (`ax.json` or `~/.ax/config.json`), whether git ignore applies and which ignore files it reads, and the dot folders that are indexed anyway |
| | [Offline & recovery](/admin/system-offline/) | `ax_offline` (admin) | The offline event spool of the project (memory an agent wrote while ax could not be reached). State: pending, processing, conflicts, rejected and synced counts, the oldest pending event, storage against its limit, snapshot age and the project. Imports: the last try and the last success, outcome, duration, trigger, how many failed in a row and the last error, and which triggers are on. Recovery: **Sync now**, **Validate**, **Prune acknowledged** (asks first, names how many) and **Export diagnostics** (a JSON file without payloads or credentials). Events: one tab per folder with filters by type, status, agent, session, turn, spec, plan, step and project; a row opens the event with its reason in plain words, its receipt and its payload (withheld when it holds a credential). Conflicts and rejected events can be retried or dismissed with a note; a delete is applied only on the server machine with the `ax offline resolve … --apply --yes` command the page shows. Decisions lists the audit trail; Doctor names problems. Clients shows the last state each uploading client reported and how old it is: a number nobody reported reads UNKNOWN, never 0. Settings edits the `"offline"` section of the project's `ax.json` and says which keys the user file also sets. Pro mode |
| | [Settings](/admin/system-settings/) | `ax_settings` (admin), `ax_access` | Project settings on the server: agent output, review language, ship and PR provider. Access: users and roles, clients and tokens, replication nodes, API keys and browser sign-ins. The entry an IDE needs to connect. And the theme, accent color and experience mode of this browser |
| | [Environments](/admin/system-environments/) | always | Every ax on this computer: folder, port, status, pid, version, uptime and health; add one in a blade, start, stop, restart and switch AX Admin to it. See [Environments](#environments-every-ax-on-this-computer) |
| | [Tools](/admin/tools/) | always | Every tool the server offers, with a form built from its input schema |

The Orchestration group belongs to the optional module [agent orchestration](/guides/agent-orchestration/#ax-admin-and-remote-mcp) and appears, in Pro mode, only while that module is on (Settings > Optional modules). Pages marked admin appear only when the connection has the admin grant. The status line at the bottom shows the version of the connected Ax server, the version of AX Admin itself (`AX Admin 2026.7.0`), the number of tools, and the access level of the active connection: read, write or admin. The two versions differ when the server and AX Admin were not updated together. Old addresses such as `#/environment/logs` and `#/code/index` still open the right page.

![Settings > Optional modules: switch agent orchestration on](/screenshots/ax-admin-page-system-settings-section-optional-modules.png)

### Every page in a picture

Every page also has its own page in this documentation, with what it shows, what you can do there and at least three pictures: start with the [Overview page](/admin/overview/) and follow the AX Admin group in the sidebar.

![Ask ax from a page about the code](/screenshots/ax-admin-detail-ask-ax-code.png)

The pictures show ax-admin in Hardcore mode, connected with the admin grant to a small sample project with agent orchestration on. They are made by the browser story `crates/ax-admin/web-ui/e2e/docs-screenshots.spec.ts`, which takes one picture per page.

![ax policy index on the sample project the pictures use](/screenshots/cli-policy-index.png)

**Overview**

Overview:

![ax-admin One card per pillar with live numbers](/screenshots/ax-admin-page-overview.png)

![Jump to with an answer model: a question opens as a chat](/screenshots/ax-admin-detail-palette-ask.png)

**Policy**

Rules:

![ax-admin The Rules page with a rule open: level, scope, triggers and text](/screenshots/ax-admin-page-shared-rules.png)

![ax policy rules: the same rules from a terminal](/screenshots/cli-policy-rules.png)

Skills:

![ax-admin The Skills page with the startup skill open](/screenshots/ax-admin-page-shared-skills.png)

![New skill](/screenshots/ax-admin-page-shared-skills-new.png)

Agents:

![ax-admin The Agents page with an agent definition open](/screenshots/ax-admin-page-shared-agents.png)

![ax agent --help: agents from a terminal](/screenshots/cli-help-agent.png)

Specs & plans:

![ax-admin Specs & plans: a spec with its plans as rows under it](/screenshots/ax-admin-page-policy-specs.png)

![ax spec --help: specs from a terminal](/screenshots/cli-help-spec.png)

Capture:

![ax-admin Capture: a sentence that becomes a rule](/screenshots/ax-admin-page-shared-capture.png)

![A proposed rule in Capture](/screenshots/ax-admin-page-shared-capture-proposal.png)

**Orchestration**

Overview:

![ax-admin Orchestration overview: whether runs can execute, health and run figures](/screenshots/ax-admin-page-agent-overview.png)

![ax run --help: runs from a terminal](/screenshots/cli-help-run.png)

Schedules:

![ax-admin Schedules, each described in words, with the upcoming fire times](/screenshots/ax-admin-page-agent-schedules.png)

![A schedule opened](/screenshots/ax-admin-page-agent-schedules-open.png)

Workflows:

![ax-admin Workflows with the designer canvas](/screenshots/ax-admin-page-agent-workflows.png)

![A workflow opened](/screenshots/ax-admin-page-agent-workflows-open.png)

Runs:

![ax-admin Runs with state, trigger, vendor and cost](/screenshots/ax-admin-page-agent-runs.png)

![A run opened](/screenshots/ax-admin-page-agent-runs-open.png)

Events:

![ax-admin Events that can start schedules](/screenshots/ax-admin-page-agent-events.png)

![An event opened](/screenshots/ax-admin-page-agent-events-open.png)

Workers:

![ax-admin Workers: what can execute runs](/screenshots/ax-admin-page-agent-workers.png)

![ax worker --help](/screenshots/cli-help-worker.png)

Vendors:

![ax-admin Vendors: what ax can do with each vendor runtime](/screenshots/ax-admin-page-agent-vendors.png)

![A vendor runtime opened](/screenshots/ax-admin-page-agent-vendors-open.png)

Budgets:

![ax-admin Budgets: use, cost per agent and limits](/screenshots/ax-admin-page-agent-budgets.png)

![Add a limit](/screenshots/ax-admin-page-agent-budgets-new.png)

Audit trail:

![ax-admin Audit trail: who changed, started or stopped what](/screenshots/ax-admin-page-agent-audit.png)

![The audit trail filtered by one worker](/screenshots/ax-admin-page-agent-audit-filtered.png)

**Code**

Search:

![ax-admin Search with ranked results and the selected symbol](/screenshots/ax-admin-page-code-search.png)

![A search result opened](/screenshots/ax-admin-page-code-search-open.png)

Search finds symbols by name as you type. When a search model is on (**Settings → Local models**), it also finds code by meaning: a question in plain words, in English or Dutch, brings up the functions and types that do it, marked **by meaning**. With an answer model on too, the question also gets search terms (marked **via terms**) and a short written answer over the top results, with links to the symbols it cites. The row under the search box names the models the search used and how many symbols are indexed so far. With no model on, Search is the plain name search. See [Local models](/guides/semantic-search/#code-search-by-meaning).

![ax-admin Search by meaning: results marked by meaning, the models used and the written answer](/screenshots/ax-admin-detail-search-meaning.png)

The answer is a chat with ax, the same as on History: ask a follow-up in the box under it and the model answers with the earlier turns and the same top results, every answer checked against those symbols. A follow-up that is not about code (what you did, rules, calls, status, specs) is looked up by [Ask ax](/guides/memory/#ask-ax-anything-about-your-project) with ax's own tools instead. The chat sits in one centred column, each answer in a card; the panel grows with the conversation and the composer stays in view; its chips name what the chat is about (the top results and their first symbols), and it shows the answer model's name. Each message takes emoji reactions (ax adds none itself), and pointing at it shows a bar to react, reply with a quote, copy, or (under **More**) copy as Markdown, edit and resend your question, regenerate an answer or delete it from the chat. **New chat** starts again; a new search starts a new chat. See [What did I do when?](/guides/memory/#what-did-i-do-when).

![ax-admin Search: the answer as a chat with a follow-up, a reaction and the emoji picker open](/screenshots/ax-admin-detail-search-chat.png)

Symbol:

![ax-admin Symbol: source, callers, callees and impact of one symbol](/screenshots/ax-admin-page-code-symbol.png)

![The callers of a symbol](/screenshots/ax-admin-page-code-symbol-tab-callers.png)

Explore:

![ax-admin Explore: a question answered with source and the path that calls it](/screenshots/ax-admin-page-code-explore.png)

![Another question in Explore](/screenshots/ax-admin-page-code-explore-another.png)

Architecture:

![ax-admin Architecture map with communities](/screenshots/ax-admin-page-code-architecture.png)

![Architecture: the domain view](/screenshots/ax-admin-page-code-architecture-tab-domain.png)

Files:

![ax-admin Files: the indexed files as a tree with details per file](/screenshots/ax-admin-page-code-files.png)

![A file opened, with its symbols](/screenshots/ax-admin-page-code-files-file.png)

A long list never has pages to turn and never grows while you scroll. The Call log, the Vault, Sessions, History and every table (runs, events, audit trail) are one virtual list each: the server says how many rows there are, so the scrollbar spans all of them from the start, and only the rows in view are drawn and read. Drag the scrollbar to the end and only the last rows are read; grey placeholder rows show while they come. A window that failed to read stays visible with **Try again**. The Files page reads the whole file list in one call (`ax_files` with `action: "table"`) and draws only the rows on screen, so a project of more than ten thousand files opens at once, also with every folder open.

![The Call log as one virtual list](/screenshots/ax-admin-detail-virtual-call-log.png)

**Reference**

Vault:

![ax-admin Vault: kept memories with an open memory and its context per recall](/screenshots/ax-admin-page-memory-vault.png)

![ax remember and ax recall in a terminal](/screenshots/cli-memory.png)

Sessions:

![ax-admin Sessions: what an agent did, with the context ax put in](/screenshots/ax-admin-page-memory-sessions.png)

![Cleaning up sessions](/screenshots/ax-admin-detail-sessions-clean.png)

History:

![ax-admin History: one search box over all history, with the period buttons](/screenshots/ax-admin-page-memory-history.png)

![A written answer above what History found](/screenshots/ax-admin-detail-history-answer.png)

![ax-admin History: a question in plain words, answered from chats, commits and memories](/screenshots/ax-admin-detail-history-question.png)

Project memory:

![ax-admin Project memory: the notes of .ax/memory with a preview of what an agent gets](/screenshots/ax-admin-page-memory-notes.png)

![A project memory note opened](/screenshots/ax-admin-detail-project-memory-note.png)

![Project intelligence: per topic the note, memories, artifacts and turns](/screenshots/ax-admin-page-memory-intel.png)

![Artifacts: versioned plans and reports](/screenshots/ax-admin-page-memory-artifacts.png)

**Activity**

Call log:

![The Call log](/screenshots/ax-admin-page-activity-logs.png)

![A call opened: what was sent to ax and what ax answered](/screenshots/ax-admin-detail-call-exchange.png)

An `ax_preflight` answer opens as a structured view: the project as a path chip, the policy as one card with its rules and skills as chips coloured by level (critical red, warning amber, info blue; a click opens the rule or skill, a redacted one stays muted), each audit of a skill or rule as a warning card with its findings, the chat with its session by name, and the other sections as cards that fold. A tag ax does not know stays a coloured tag around its own framed block. **Raw** shows the answer exactly as ax sent it. A command line that was sent, such as `preflight --prompt …`, is coloured as a shell command:

![An ax_preflight answer as a structured view](/screenshots/ax-admin-detail-call-preflight.png)

In Hardcore mode an open call also has **Raw data**: the whole log entry as a JSON tree. It is a box of its own that scrolls with the wheel, the trackpad and, once clicked or tabbed into, the arrow keys, both ways, with a scrollbar that stays visible. Its copy button copies the entry as JSON, and **Tree | List** shows it as one line per value with its full path (`files[0].path: "src/a.rs"`):

![Raw data: the whole log entry as a JSON tree](/screenshots/ax-admin-detail-call-raw.png)

Every code, command or data block in AX Admin is coloured by its language: shell (program, flags, strings, placeholders such as `<id>`), JSON, XML, YAML, TOML and Markdown, also a block without a language named, which is recognised by its content. Hover a block, or move the keyboard focus into it, for the copy button in its top-right corner; it copies the exact text and says **Copied**.

![A command in a skill, coloured by its language](/screenshots/ax-admin-detail-skill-command.png)

A JSON answer that is a slice of a larger one is indented and coloured all the same; the raw data of the call follows below it:

![A JSON answer that is a slice of a larger one, indented and coloured](/screenshots/ax-admin-detail-call-json.png)

Stats:

![ax-admin Stats: index size, languages, symbol and link kinds](/screenshots/ax-admin-page-activity-stats.png)

![ax insights in a terminal](/screenshots/cli-insights.png)

Usage:

![ax-admin Usage: savings, budget, tokens and cost](/screenshots/ax-admin-page-activity-usage.png)

![Plan limits according to Claude](/screenshots/ax-admin-hooks-plan-limits.png)

Every figure of a period is totalled by ax over all calls of that period. **How these figures are calculated** opens the formula behind each one:

![ax-admin Usage: the formula behind each figure](/screenshots/ax-admin-detail-usage-formulas.png)

Tokens and cost come from the transcripts of Claude Code and Cursor on the machine that runs Ax. The page reads them by itself, at most once per 5 minutes; no `ax costs` run is needed. Under the figures the card lists every folder it looked in and what it found there, so an empty card says why: the folder is missing, it holds no transcripts, or the agent in use is one Ax does not read. **Import now** reads the folders at once. Set `CLAUDE_CONFIG_DIR` for the server when Claude Code keeps its files somewhere other than `~/.claude`.

![ax-admin Usage: plan limits according to Claude, the same week in ax's tokens, and the top threads](/screenshots/ax-admin-detail-usage-limits.png)

![ax-admin Usage: tokens and cost with the transcript folders they were read from, and this month's savings](/screenshots/ax-admin-detail-usage-cost.png)

Savings are counted for graph answers that replace reading files (`ax_explore`, `ax_node`, `ax_search`, `ax_context` and their command-line twins). A project whose agent only calls `ax_preflight` shows 0 saved, and the **Savings detail** card says so with the calls it did see.

![ax explore --help: a graph answer that replaces reading files](/screenshots/cli-help-explore.png)

Agent bridge: tasks, findings and messages between agents, and the approvals only you give. See [Agent bridge](/admin/activity-bridge/).

![ax-admin Agent bridge: a task waits for approval](/screenshots/ax-admin-page-activity-bridge.png)

**System**

Index & sync:

![ax-admin Index & sync: sync, rebuild index and reload policy](/screenshots/ax-admin-page-system-operations.png)

![ax sync --help](/screenshots/cli-help-sync.png)

Offline & recovery:

![ax-admin Offline & recovery: the offline event spool](/screenshots/ax-admin-page-system-offline.png)

![Offline & recovery: conflicts](/screenshots/ax-admin-page-system-offline-tab-conflicts.png)

Settings:

![ax-admin Settings: project settings on the server](/screenshots/ax-admin-page-system-settings.png)

![Settings > Local models](/screenshots/ax-admin-detail-local-models.png)

Environments:

Tools:

![ax-admin Tools: every tool the server offers, with a form](/screenshots/ax-admin-page-tools.png)

![A tool with the form built from its schema](/screenshots/ax-admin-page-tools-form.png)

Details that a list alone does not show: an agent's Run tab, an open spec, an open schedule and an open run.

![ax-admin: the Run tab of an agent, with what it runs with](/screenshots/ax-admin-detail-agent-run.png)

![ax-admin: an open spec with its revision, approval and plans](/screenshots/ax-admin-detail-spec.png)

![ax-admin: an open schedule with what it does and its next fire times](/screenshots/ax-admin-detail-schedule.png)

![ax-admin: an open run with its state changes and output](/screenshots/ax-admin-detail-run.png)


### The first row is open

The Vault, Sessions and the Call log point at each other through the session. A memory names the session it was stored in; a session lists its memories and its calls; a call names its session. Each of the three can narrow its list to one session, shown as a chip above the list that you clear with its cross, and offers the jump to the other two. The Call log keeps the session in its address (`#/activity/logs/<session id>`), so Back returns to where you came from. Calls recorded before ax kept the session with a call stay unlinked; an older environment shows its recent calls in the session without the jump.

![Sessions with their calls, next to the Vault and the Call log](/screenshots/ax-admin-hooks-sessions.png)

A page with a list and a detail (Rules, Skills, Specs & plans, Vault, Sessions, Call log, Files) opens its first row when you arrive and no row is open, so the detail is never empty while the list has rows. The first row is the top one under your filters and sorting; the Call log opens the newest call, Files the first file in the tree, Specs & plans the first spec.

![A memory open in the Vault, linked to its commit](/screenshots/ax-admin-detail-vault-commit.png)

- An address that names a row, such as a bookmark or a link from another page, opens that row.
- It happens once each time you arrive. Close the detail and it stays closed until you leave the page and come back. A filter, a refresh or new rows do not open a row and do not move the open one.
- The Call log and the Vault grow while you look, so they follow: after the first row opened, each newer top row opens in its place. Click a row, also the open one, or close the detail, and the page stops following until you arrive again.
- It adds no step to the browser's Back history, does not move the keyboard focus, and does not tick the row.

### Rules and skills

Rules and Skills are a list with a detail pane. Filter by text, level, on/off and scope; the selected item is part of the address (`#/shared/skills/startup`), so it can be bookmarked. With the admin grant (`ax_policy_manage`) each item has an on/off switch, and **Edit**, **Delete** and **New rule** / **New skill** change the project's policy directly: level, triggers, file patterns, tags, priority, "always applied" and the Markdown text. Agents get the change on their next turn. Items of the project scope can always be changed from here.

![Rules with their detail pane](/screenshots/ax-admin-shared-policy-rules.png)

Company, workspace and private items can be changed from the same page when the connection may change [global policy](/guides/global-policy/): a connection with the admin grant, which counts as an owner, on a server with a current Ax. The detail then shows which scope the item is in and how far a change reaches, the editor shows the scope as a fixed field, and saving, switching off or deleting such an item asks first, because the change applies to more than this project. A new item can be given one of those scopes in the editor. An item is never moved between scopes, and an item that comes from a configured policy root stays read-only. Without that right the detail says why the item cannot be changed here. Each change outside the project scope is written to the audit log as `policy_scope.rule_saved`, `policy_scope.skill_disabled` and so on, with who made it and never the text.

![The Rules page with the editor open on a rule of the private user scope: the scope field is fixed and a note says how far the change reaches](/screenshots/ax-admin-detail-rule-private-edit.png)

#### Right click a row

A right click on a row of Rules, Skills or Agents opens a menu for that row: **Open**, **Edit**, **Enable** or **Disable**, **Duplicate**, **Link to…** (rules and skills), **Select**, **Copy name**, **Copy link**, **Copy text** and **Delete**. The menu holds what the buttons of the detail do, so nothing is only in the menu. An entry that does not apply stays in the menu, greyed out, with the reason under it: a connection without the admin grant sees why it cannot edit, and a company item sees why it cannot be linked.

On the keyboard, move to a row and press <kbd>Shift</kbd>+<kbd>F10</kbd> or the menu key. The arrow keys, <kbd>Home</kbd> and <kbd>End</kbd> move through the entries, a letter jumps to the next entry that starts with it, <kbd>Enter</kbd> chooses and <kbd>Esc</kbd> closes; the focus goes back to the row. **Duplicate** opens the editor with a copy under a new name, and stores nothing until you save.

![The Rules page with the right-click menu open on a rule: open, edit, disable, duplicate, link, select, the three copy entries and delete](/screenshots/ax-admin-detail-rule-menu.png)

A text can name a related rule or skill as `[[name]]` (or `[[skills/name]]`, `[[name|shown text]]`). The detail pane and the editor preview show it as a link that opens that item; a name that matches nothing is shown muted. **Link** on a project item opens a list of every other rule and skill: pick one and both get a `- [[…]]` line under `## Related`, so each links to the other. **Link** is offered on project items only, as it writes to both items.

![A rule opened, with the rules and skills it names](/screenshots/ax-admin-shared-policy-item.png)

### Agents

Agents is a page in the Policy group, after Skills. An agent definition is policy like a rule or a skill: a file in `.agents/agents/` with a name, a description, a model, tools and instructions. The page is a list with a detail pane, filtered by text and on/off, and the open agent is part of the address (`#/shared/agents/spec-validator`).

With the admin grant (`ax_policy_manage`) each agent has an on/off switch, and **New agent**, **Edit** and **Delete** change the project's policy directly. Delete and switching off ask first; switching off waits for the answer and says when it is refused. A right click on an agent, or <kbd>Shift</kbd>+<kbd>F10</kbd> on its row, opens the same kind of [menu](#right-click-a-row) as on Rules and Skills: open, edit, enable or disable, duplicate (with orchestration on), the copy entries and delete. Agents exist in the project scope only, so there is no other scope to change here. An agent that is on is also written to `.claude/agents/<name>.md`, where Claude Code reads it; switching it off or deleting it removes that file again. Ax only touches a file there that it wrote itself and that was not changed since. When another file has that name, the row shows an **IDE file conflict** badge, the detail names the path, and the file is left alone.

![The Agents page with the right-click menu open on an agent](/screenshots/ax-admin-detail-agent-menu.png)

The detail has five tabs. **Definition** shows the text; **Show source** shows the fields and the text together (the fields need the admin grant). **Run**, **Schedules**, **History** and **Logs** belong to [agent orchestration](/guides/agent-orchestration/#ax-admin-and-remote-mcp): what the agent runs with and its latest run (**Run** asks for the prompt first), its schedules (edit, pause, run now, delete), its stored versions, and its runs with their output. They need a key with the admin grant. While orchestration is off they say so and make no call; the Definition tab works either way. This is the only Agents page: the old address `#/agents/list` opens it.

![Agents with their definitions](/screenshots/ax-admin-shared-policy-agents.png)

With orchestration on, **From a template** installs one of the templates (disabled), and **Global agents** lists the machine's global agents. A global agent can be read and run from here; it is changed on the machine (`ax agent …`), so it offers no edit.

![ax agent and ax schedule in a terminal](/screenshots/cli-agents.png)

#### Personal agents and scope

Every row says where the agent lives: **project** (the project's `.agents/agents`), **personal** (`~/.ax/private_policy/agents`, scope `private_user`, yours in every project and never in the repository) or **global** (the machine's orchestration agents). Personal agents have their own list, **Personal agents**; opening one shows its text, where it is kept and its host copies: the GitHub Copilot file ax generates in `~/.copilot/agents/<name>.agent.md`, whether it is current, and a warning when a hand-written file is in the way. When a personal agent has the name of a project agent, both rows carry a warning: for you the personal one wins (it *shadows* the project agent). **Switch off** and **Delete** on a personal agent need the right to change global policy (an owner or manager key); a delete keeps a backup. The page follows changes live: a personal agent added, changed or removed on the computer (by `ax`, an agent or by hand) shows within seconds, because the live feed watches `~/.ax/private_policy` and `~/.ax/global_policy` too.

#### Import agents you already have

Ax looks for agent files that policy does not hold yet every time the page reads the list. It looks in:

| Folder | What happens on import |
|---|---|
| `.claude/agents/<name>.md` in the project | Ax becomes the owner of the file; the file is not changed |
| `.claude/agents` in the project, in a subfolder or under a name Ax cannot use (`Code_Reviewer.md`, or a `name:` with capitals or spaces) | The agent gets a usable name (`code-reviewer`) and the file moves to `.claude/agents/<name>.md`, so Claude Code does not see it twice |
| `~/.claude/agents` of the user the server runs as | Becomes a **personal** agent (`~/.ax/private_policy/agents`), not a project agent; the file is backed up and becomes the copy ax generates |
| `~/.copilot/agents` of the user the server runs as, listed as *GitHub Copilot, your personal agents* | Becomes a **personal** agent, as above; its Copilot file is then generated from ax |
| `.cursor/agents`, `.github/agents`, `.codex/agents`, `.gemini/agents`, `.opencode/agents`, `.kiro/agents`, `.qwen/agents` in the project | Copied into the project's policy; the file stays |

![ax policy import --from-host copilot --dry-run: a Copilot agent found in .github/agents](/screenshots/cli-policy-import-host.png)

When there is something to import, a note above the list says how many files Ax found, and **Import agents** in the page header shows the number. The dialog lists every file by folder, with the name the agent gets and what the import does to the file. **Import** brings in one file, **Import all** every file that can be imported, and **Look again** reads the folders once more. Nothing is imported without one of those actions.

![The Import agents dialog: files found in the project, the user folder and another client's folder](/screenshots/ax-admin-agents-import.png)

A file whose name policy already has for another agent is marked **name taken**. **Import as `<name>-2`** keeps both; **Replace** stores the file as a new version of the existing agent. A file that cannot be read as text is listed with the reason and has no import button. A file without frontmatter or without a description is still imported: the name comes from the file name and the description from the first line of the text. An imported agent keeps where it came from in `importedFrom`, and a file that was imported once is not offered again. Symbolic links are never followed, and only Markdown files (`.md`) are read.

![A name that is already taken, shown as a conflict](/screenshots/ax-admin-shared-policy-conflict.png)

On a server older than this feature the page shows the files in `.claude/agents` that no agent is named after under **Found in the IDE folder**, each with an **Import** button. Policy files Ax could not use (a file that cannot be read, one changed both in the database and on disk, a symbolic link) are listed under **Files Ax could not use**, each with the reason. When a delete leaves a file in place, the message names it. On a server that does not offer `ax_agents` yet, the page says it needs a newer Ax.

### Editors

Every editor uses the same form layout. A field has its label above it, the control, and one line of help below it that says what the value does and what an empty field means. An error appears under the field it belongs to.

- A list (triggers, file patterns, tags, tools, hosts, fallbacks) is a row of tags. Type a value and press Enter or a comma to add it; Backspace in the empty field removes the last one, and each tag has its own remove button. Pasted text is split on commas and line breaks.
- A number carries its unit (seconds, USD, days) inside the field, and the placeholder shows what applies when it is left empty.
- A switch or a check box is a row with a name and a sentence that says what it does.
- The footer stays in view. On the left it says **Unsaved changes** or **No changes**, or names what stops the save; **Cancel** and **Save** are on the right.

![ax-admin: the agent editor on its Context section, with tag fields, help lines and the footer](/screenshots/ax-admin-detail-agent-editor.png)

![ax-admin: the rule editor with level, triggers, file patterns and tags above the Markdown text](/screenshots/ax-admin-detail-rule-editor.png)

### Long lists

Every list in ax-admin is a virtual list: you scroll through all of it at once, and only the part on screen is fetched and drawn.

![History, read as it scrolls into view](/screenshots/ax-admin-detail-history-chat-list.png)

- **The whole list in one scrollbar.** The server sends the total with the first rows (`ax_logs`, `ax_sessions`, `ax_memory_manage` and `ax_orchestration` runs take `offset` and answer `total`), so the scrollbar has its full height from the start. There are no page numbers, no **Load more** and no list that grows page after page.
- **Only the window in view is read.** Scrolling reads the page of rows that comes into view, at its offset, and keeps it, so scrolling back reads nothing again. Dragging the scrollbar or pressing <kbd>End</kbd> jumps straight there: the rows in between are skipped, and only the window where the scrollbar stops is read. Placeholder rows hold the place until it arrives.
- **Only the rows in view are drawn**, plus a few above and below, so a Vault of 435,000 memories scrolls as smoothly as one of ten. Selection, the arrow keys, the context menu, hover cards and row links work as before; the arrow keys walk on into rows that are not read yet.
- **The scrollbar stays under your cursor.** The height of a list is fixed by its count from the start and never changes while you scroll or drag, so dragging the thumb to the bottom shows the last rows.
- **New rows do not move what you read.** The Call log and Runs are pinned to the newest row when you opened them. Calls and runs that come later join at the top when the top of the list is in view; while you are further down, the Call log says **Newer calls arrived** and **Show newer calls** takes them in.
- **An empty Session cell** means ax recorded no session for that call: it was logged before ax kept the session with each call, or its client named none.
- **Sorting and filters start the list again** at the top, with the new total. On the Call log, **Only failed** and **Only saving** are filtered by the server, over every call.
- **History** is one list of weeks from the first chat or commit ax knows of (`ax_history` with `first: true`) to today; only the weeks in view are read, each with one `ax_history` call for its dates (never a model answer). A week without chats or commits is one compact **No activity** line, a week that could not be read in 15 seconds says so with **Try again**, and the list ends with **Start of history** and its date.
- **Reads wait their turn.** A list reads at most three windows at once; a window that leaves the view before its turn is not read. AX Admin gets whole answers from ax, without the context-cache stub an agent gets, so a window is one call.

Lists the page already holds (search results, a file's symbols, usage per tool) are drawn the same way once they have more than 80 rows. Only sets that are small by nature, such as the sections of Settings or the legend beside a chart, are shown whole.

![The Vault halfway down a virtual list: the scrollbar spans every memory, and only the rows in view were read](/screenshots/ax-admin-detail-infinite-scroll.png)

### Select several rows

Rules, Skills and the Vault can change several rows at once. With the grant that allows changes (`ax_policy_manage` for rules and skills, `ax_remember` for the Vault) every row has a tick box.

![Rules in one list, each row with its source](/screenshots/ax-admin-shared-routes-rules.png)

| To | Do |
|---|---|
| Select one row | Click its tick box, Cmd+click the row (Ctrl+click on Windows and Linux), or press Space on the focused row. A plain click on the row still opens it, and so does Enter |
| Select a range | Tick one row, then Shift+click another row or its tick box. With the keyboard: Shift+Arrow Down or Shift+Arrow Up; moving back shrinks the range |
| Select everything shown | The tick box above the list, or Cmd/Ctrl+A with the focus in the list |
| Select one section | The tick box on the section header (Rules and Skills, with grouping on) |
| Clear the selection | **Clear**, or Escape |

A range starts at the row you ticked last; when you have ticked none yet, it starts at the open row. Arrow Up and Arrow Down without Shift move through the list and open each row, also in the Vault, and leave the selection as it is.

With a selection, the bar above the list shows the count and the actions: **Switch on**, **Switch off**, and in Pro mode **Delete** (Rules and Skills) or **Forget** (Vault). Delete and Forget ask first and name the rows.

![Several memories changed at once](/screenshots/ax-admin-detail-memory-cleanup.png)

- A rule or skill outside the project scope is read-only and cannot be selected.
- The selection holds only rows that are on screen. A row that a filter, the search text or a collapsed section hides leaves the selection, so an action never changes a row you cannot see. In the Vault, "everything shown" means the rows loaded so far.
- Rows that already have the wanted state are skipped.
- The rows are changed one after the other, and the bar shows the progress. If one fails, the others are still tried: a message gives the counts and the first reason, and the rows that failed stay selected.

### Experience modes

How much of all this you see is your choice, under the gear icon (top right), the mode button at the bottom of the sidebar, or **Settings → This browser**:

![The mode menu: Novice, Pro or Hardcore, and the accent color](/screenshots/ax-admin-detail-mode-menu.png)

| Mode | | Shows |
|---|---|---|
| Novice | *Training wheels on.* | Overview, Rules and Skills (read, switch on and off), Specs & plans (read), Search, Explore and Vault |
| Pro (default) | *The good stuff, no clutter.* | Adds editing and approving, Capture, Symbol, Architecture, Files, Sessions, Call log, Preflight quality, Stats, Usage, Index & sync and Settings |
| Hardcore | *Every switch, every wire. You asked for it.* | Everything: Tools and the raw data of every answer |

A mode only hides things; what a connection is allowed to do is decided by the server. The mode is remembered in this browser.

![Users & roles: what a connection may do is decided by the server](/screenshots/ax-admin-page-system-settings-section-users-roles.png)

### Theme

The interface is dark by default. Under **Settings → This browser** you choose **Dark** or **Light**. The light theme uses the same layout with dark text on a light ground, and a darker shade of your accent color so that text and buttons stay readable. The choice is remembered in this browser only; nothing is sent to the server.

![Settings > This browser: theme, accent and mode](/screenshots/ax-admin-page-system-settings-section-this-browser.png)

### Accent color

The accent is lime by default. Under the gear icon or **Settings → This browser** you choose one of seven: Lime, VS Code blue, Cursor frost (in the style of Cursor's dark theme), one of three greys with a small tint (Graphite, Steel and Sand), or Multi color. The whole interface follows at once, including the connect screen, the dot grid and the Ax mark. The colors for ok, warning, error and information do not change.

**Multi color** gives every navigation group its own color: Overview lime, Policy violet, Orchestration orange, Code cyan, Reference pink, Activity yellow and System blue. The sidebar shows each group in its color, and the page you open takes the color of its group, so the color tells you where you are. Each color meets the same contrast thresholds as the single accents, in the dark and the light theme.

![ax-admin with the Multi color accent: each group of the sidebar in its own color](/screenshots/ax-admin-detail-accent-multi.png)

The choice is remembered in this browser, for every environment you open in it. Another browser or another machine starts on lime.

When you place the cursor in a text box, a light in the accent color goes once around its border; after that the box shows its normal focus look. With reduced motion switched on in your system, there is no light.

![A question typed in Search](/screenshots/ax-admin-detail-search-question.png)

### Navigation icons

A navigation item plays its icon once when you click it: the gear turns, the rocket lifts off, a chart rises. With reduced motion switched on in your system, the icon stays still.

### Working like an application

- **Cmd/Ctrl+K** opens a palette: jump to any page, rule or skill by typing part of its name, or switch mode or accent color. Closing it with Escape gives the keyboard focus back to what had it; a page chosen in it puts the focus on that page's content, and a command that stays on the page (a mode or accent color) gives the focus back too.
- Pages stay open once visited: switching away and back keeps filters, the selection, scroll position and text you typed.
- Answers are cached per environment and shown at once, then refreshed in the background; a dot in the top bar shows when something is loading. The last page and filters per environment are remembered across restarts (in browser storage, never keys).
- Switching a rule or skill on or off shows the change at once and puts it back with a message if the server refuses.
- `ax-admin` can be installed as an app (the install button in the browser's address bar), so it opens in its own window.
- On a narrow window (below 860 px, such as a tablet or a phone) the sidebar is behind the **Navigation** button at the top left. It opens over the page and closes when you pick a page, press Escape or tap outside it. Pages do not scroll sideways at 390 px; a wide table scrolls inside its own frame.
- When the server cannot be reached, the page says so with the name of the connection (for example *Alpha could not be reached for the runs*) and **Try again**; it never shows an empty list instead. A fresh load that cannot connect says *Alpha is unavailable.*

Every page belongs to the environment it was opened for. If another window switches `ax-admin` to a different environment, a page that still shows the old one refuses to run anything and reloads.

![Settings > Answer model, kept per environment](/screenshots/ax-admin-detail-answer-model.png)

## Settings

The **Settings** page changes the settings of the project on the server. They apply to every agent that connects to that environment.

| Section | Settings |
|---|---|
| Agent output | MCP output, context budget, timezone for log timestamps |
| Reviews | Language of the comments an agent posts on a pull request |
| Ship | Target branch, test runner, index scope |
| PR provider | Azure DevOps or GitHub, and the Azure DevOps organization, project, repository and token variable |
| Policy | Policy sync, review required, the default storage for new rules and skills, and the name of the rules folder |
| Neural Intelligence | Switch the parts of Neural Intelligence on or off for the project: feedback collection, prediction (and how sure a prediction must be before it is shown), the statistical graph, and semantic search. Kept in the project's `ax.json`; the Status section shows the state that applies |
| Optional modules | Agent orchestration: the master switch and its machine settings (automatic start, maximum concurrent runs, default runtime, timeout, turn limit and cost limits), and what a project restricts. Machine rows are marked **whole machine**. Switching it off asks first. The **Orchestration** group (Overview, Schedules, Workflows, Runs, Events, Workers, Vendors, Budgets and Audit trail; see [Agent orchestration](/guides/agent-orchestration/#ax-admin-and-remote-mcp)) and the run tabs of Policy > Agents appear only while it is on |
| Review | Rules and skills received from a replication Primary or a policy pack: see both versions, approve or reject |
| Policy pack | Export and import the policy pack of the project, and create or restore a zip package of rules and skills |
| Policy sharing | Share rules, skills and memories through OneDrive or a git repository: settings, sync now, and the Microsoft sign-in of the server |
| Command Center sign-ins | Who is signed in to the Command Center of that machine and which passkeys exist there: end a session, sign a member out everywhere, remove a passkey |
| Knowledge export | Write the Open Knowledge Format bundle of the project on the server, check it, and publish it to the project's wiki |
| Plugins | The extractor plugins of the project, what each runs, and trusting or untrusting one |
| Vault folders | Folders of the server machine that the project lists and can import into memory: add, sync, switch importing, remove |
| Status | The environment, its embeddings model, what the server reports about itself (public address, project address, how people sign in, whether replication can run there), and the state of Neural Intelligence. One action: **Stop this server** |
| Users & roles | Members, their roles, add, disable, enable, remove |
| Clients & tokens | Applications per member, their permissions, issue, rotate and revoke tokens |
| Replication | This node: set up as Primary or Replica, start, stop, credential, remove. Trusted nodes: block, allow re-enrollment, remove |
| API keys | The server's API keys for this project: create, change access, remove |
| Connect an IDE | The MCP address of this project and the entry to copy for Cursor, VS Code, Claude Code and the Ax proxy |
| This browser | The theme, the accent color (one of six, or **Multi color**, which gives every navigation group its own colour) and the experience mode. All three are kept in the browser; nothing is sent to the server |

![Settings, Neural Intelligence: each part with its own switch and the key it sets](/screenshots/ax-admin-settings-neural.png)

An edited row is marked as modified and a bar shows how many changes are unsaved. **Save changes** sends them in one call. If the server refuses a value, nothing is saved and the row says why. **Discard** drops the edits, and the arrow on a row sets it back to its default. Leaving the page with unsaved changes asks first; choosing **Leave** drops them.

![Settings > Agent output](/screenshots/ax-admin-page-system-settings-section-agent-output.png)

### Policy

**Review required** makes a new or changed rule or skill wait for approval before agents receive it. **Default storage** decides where a new rule or skill is kept; existing ones stay where they are. Saving another name for the **Rules folder** moves that folder on the server machine, with every rule and skill in it; the admin asks before it does. A name that is already a folder there is refused and nothing moves.

![Settings > Policy: review required](/screenshots/ax-admin-page-system-settings-section-policy.png)

### Review

A Replica does not hand received rules and skills to agents at once: they wait under **Settings → Review**, and so does what a policy pack brought in. The queue says for each item where it came from and what approving would do: add something new, replace the active version, or nothing because the active version already says the same.

![Settings > Review: received rules and skills that wait](/screenshots/ax-admin-page-system-settings-section-review.png)

**Review** opens one item with the active text and the received text side by side and the fields that differ. **Approve** makes the received version active for every agent; **Reject** removes it and leaves the active version alone. Both ask first. The decision is sent together with the texts you were shown: when either changed on the server in the meantime, the server refuses it and you look again. A received file that is not a valid rule or skill is listed with the reason; it cannot be approved.

![Settings > Reviews](/screenshots/ax-admin-page-system-settings-section-reviews.png)

### Global policy

**Settings → Global policy** lists the rules and skills that apply to every project on the machine behind the environment, and shows who may change them. An owner or an appointed global policy manager creates, edits and deletes them here; a client token with another admin scope reads them. The section is not shown to other connections. An owner appoints and revokes managers in the same section. Every change asks first and names the environment. See [Global rules and skills](/guides/global-policy/).

![Settings > Global policy](/screenshots/ax-admin-page-system-settings-section-global-policy.png)

![ax-admin: Settings, Global policy, with a global rule and who can change it](/screenshots/ax-admin-detail-global-policy.png)

### Policy pack

**Settings → Policy pack** shares rules and skills in two ways. The **pack** is a folder in the project that travels with the repository: **Export to the pack** writes the shared rules and skills there, **Import from the pack** reads them in. Imported items that differ from active ones wait under Review, unless you tick the box to overwrite them, which the admin asks you to confirm.

![Settings > Policy pack](/screenshots/ax-admin-page-system-settings-section-policy-pack.png)

A **package** is a zip file. Name the rules and skills (or fill in all of them) and **Create and download**. To bring one in, choose the file under **Restore a package**: you see every item and how it compares with the project, choose per item to add or overwrite it or leave it, and confirm. A package of more than about 88 kB cannot be sent through the admin; restore it in the Command Center on the machine.

![Settings > Skills & rules](/screenshots/ax-admin-page-system-settings-section-skills-rules.png)

### Policy sharing

**Settings → Policy sharing** sets where the project shares its rules, skills and memories: a OneDrive share link, or a git repository with its branch, folder and an optional access token. The token goes to the credential store of the server and is never shown again; the page only says whether one is stored. **Bring in**, **Send** and **Both ways** run a sync now and ask first.

![Settings > Policy sharing](/screenshots/ax-admin-page-system-settings-section-policy-sharing.png)

OneDrive needs the server to be signed in at Microsoft. **Sign in at Microsoft** shows a code and an address: open the address, type the code and sign in with the account that owns the share, then press **I have signed in**. That sign-in is kept on the server machine and serves every project on it, so **Sign out** asks first.

### Knowledge export

**Settings → Knowledge export** shows the export folder of the project and whether a bundle is there. **Export** asks first, then writes the bundle on the server; **Check the bundle** reports the number of pages and any links that lead nowhere. The folder is the one in the project's `ax.json` (`okf.outDir`) and cannot be chosen in the admin. The bundle is not downloaded through the admin.

![Settings > Knowledge export](/screenshots/ax-admin-page-system-settings-section-knowledge-export.png)

When the project sets a wiki remote (`okf.azdoWiki` in `ax.json`), **Preview** says how many pages a publish would copy, and **Publish to wiki** copies the bundle into that wiki, commits and pushes. The push uses the git credentials of the server machine, so the admin asks first. The address of the remote is not shown.

### Plugins

**Settings → Plugins** lists the extractor plugins in the project's `.ax/plugins` folder: the name, the file types each handles, what it runs (the command with its arguments, or the WebAssembly module), and whether it may run. **Trust** asks first and shows that command again: a trusted program is started by the server, with the server's own rights, for every matching file. **Stop trusting** ends that. Trust is bound to the plugin's files, so a changed plugin stops running until it is trusted again.

![Settings > Plugins](/screenshots/ax-admin-page-system-settings-section-plugins.png)

### Vault folders

**Settings → Vault folders** shows the folders of the server machine that the project lists, with their paths. **Add folder** takes a name and an absolute path on that machine. With **Import its text files as memories** on, every text file in the folder becomes a memory in the project's archive, which agents find with an archive recall. Switching importing off, or removing the folder, deletes those memories; the folder on disk is never touched. Each of these asks first.

![Settings > Vault folders](/screenshots/ax-admin-page-system-settings-section-vault-folders.png)

An admin can add any folder the server process can read, also one outside the project, and read its text files back through recall. Give the admin grant only to people who may read that machine. Every change is in the audit trail with the folder's path and who made it. The vault drive itself (the WebDAV mount) is set up in the Command Center on the machine.

### Dashboard port and git repositories

A headless Ax shows two more rows under **Ship**: the dashboard port and (read-only) the git repositories found in the project, which ship compares. A headless Ax has no dashboard and only keeps the port number. The port cannot change while a program listens on the current port on that machine. A full ax sends these two rows in a section of their own, which the admin shows as **Dashboard (full Ax)**.

![Settings > Ship](/screenshots/ax-admin-page-system-settings-section-ship.png)

### Connect an IDE

**Settings → Connect an IDE** shows the MCP address of the project and a ready entry for each client, in the formats of the [remote MCP guide](/guides/remote-mcp/#copy-a-projects-remote-configuration). Merge the entry into the client's file. An entry names the address only: it holds no key or token, the client signs in itself, and nothing is installed on the server.

![ax mcp remote proxy --help: the bridge for an IDE that speaks only stdio](/screenshots/cli-help-mcp-remote-proxy.png)

![Settings > Connect an IDE](/screenshots/ax-admin-page-system-settings-section-connect-an-ide.png)

### Access

**Users & roles**, **Clients & tokens** and **Replication** manage the access database of the machine behind the environment. A change there applies to **every project on that host**, and each section says so.

![Settings > Clients & tokens](/screenshots/ax-admin-page-system-settings-section-clients-tokens.png)

They appear for a connection with the admin grant, and for a client token that carries `admin:team`, `admin:clients` or `admin:nodes` (then only the sections its scopes name). Unlike the project settings, these actions apply at once; the ones that take access away ask first and name the environment.

![Settings > Replication](/screenshots/ax-admin-page-system-settings-section-replication.png)

- A new token is shown once, in a dialog with **Copy**. Ax keeps only a hash, so it cannot be shown again; afterwards the page shows its first characters. The admin never stores it.
- Only an owner, or a connection with the admin grant, can give the owner role or change an owner, an owner's clients and their tokens. A client token of another role cannot.
- A revoked token stays in the list until you choose **Remove** on it. An active token has no Remove: revoke it first.
- The last active owner, your own member and the client you are connected with cannot be disabled, removed or revoked from here.

Member passwords and passkeys belong to the login of the Command Center of a full ax; a headless Ax has no such login.

### Sign-ins

**Settings → Sign-ins** appears when the server runs the built-in sign-in and the connection has the admin grant (an API key, or a subject of an external provider). It lists the browser sign-ins for this project: the name the client gave itself, the request ID, the access it asks for, its state and when it expires. The list refreshes on its own.

![Settings, Sign-ins: an empty list, the address a client signs in at and the note that ax-admin reaches the server at another address](/screenshots/ax-admin-detail-sign-ins.png)

- A person who connects with the browser sign-in sees a request ID on the page that waits. **Approve** asks first and names that ID: approve only when it is the one the person reads to you. The client name is what the program calls itself; the server does not check it.
- **Deny** refuses a waiting sign-in. **Revoke** ends an approved one: the client is refused from its next request. **Remove** deletes a denied, revoked or expired one from the list.
- Under the list stands the address a client signs in at: the `public_url` of the server with the project. A browser sign-in starts only there, over HTTPS. When `ax-admin` reaches the server at another address, such as `http://127.0.0.1:7081` on the same computer, the page says so: a client that connects to that address cannot sign in with a browser, and when the public address does not lead to this server the list stays empty. Give that client an API key, or set `public_url` to the HTTPS address of a tunnel or proxy in front of the server; see [Remote MCP](/guides/remote-mcp/#configure-the-server).
- A sign-in gives read or read & write access, never the admin grant. A sign-in of another project is not shown and cannot be decided from this connection.
- Each decision is written to the audit log of the server, with the key that made it.

### This node

At the top of **Replication**, the card **This node** sets the Ax behind the environment up as a replication Primary or Replica for this project. It appears when the server can run the replication service: headless ax and the full ax both can. A headless build made without the `replication` feature shows the trusted nodes only.

![Settings > Neural Intelligence](/screenshots/ax-admin-page-system-settings-section-neural-intelligence.png)

- **Make this a Primary** asks who can connect (this computer only, or the machines on one of its private networks) and a port. A new Primary's credential is shown once, with **Copy**.
- **Connect as a Replica** asks for the Primary's address and its replication credential. **Find on the server's network** looks for Primaries near the server for about 12 seconds. Connecting asks first: the Primary's memories, rules and skills are applied to this project. The credential field is cleared afterwards.
- Once set up, the card shows the role, who can reach it, the cluster and project id, and whether it runs, with **Start**, **Stop**, **Show credential** and **Remove**. Stop and Remove ask first.
- The service runs on the server machine and keeps running when the page or the remote server closes.
- **Show credential** and **Connect as a Replica** need a connection with the admin grant. A client token with only `admin:nodes` can do the rest.

### API keys

**API keys** lists the keys of the server that open the project of this environment, and lets you make, change and remove them without editing the server's configuration file. It appears for a connection with the admin grant, and for a client token that carries `admin:clients`.

![Settings > Local models](/screenshots/ax-admin-page-system-settings-section-local-models.png)

- **New key** asks for a name and an access level: **Read**, **Read & write** or **Admin**. The server makes the key and the page shows it once, in a dialog with **Copy**. The server keeps only a hash.
- Changing a key's access is a draft until **Save access**. Giving admin access asks first.
- **Remove** asks first. A removed key is refused from its next request.
- A change is saved in the server's configuration file and applies at once. The server does not restart and open connections stay open.
- A key always belongs to the project of the environment. A key that also opens another project is shown but locked; change it in the configuration file.
- The key you are connected with keeps its admin access and cannot be removed from here. You cannot give a key more access than your own connection has.
- If the server was not started with `--config`, the keys are shown and cannot be changed.

The token variable is the name of an environment variable on the server. The token itself is never shown or stored by `ax-admin`.

### Command Center sign-ins

**Settings → Command Center sign-ins** lists the sessions of the Command Center on that machine and its passkeys. **End** stops one session, **Sign … out everywhere** stops all sessions of one member, and **Remove** deletes a passkey; each asks first. The last way an owner can sign in is never removed. A new passkey is added in the Command Center itself, because a passkey is bound to that address; a member's password is set there too.

![Settings > Command Center sign-ins](/screenshots/ax-admin-page-system-settings-section-command-center-sign-ins.png)

### Stop the server

**Settings → Status → Stop this server** shuts the server down, for every project it serves and every connected agent, after running index operations finished. The admin asks first. It then loses its connection and cannot start the server again: somebody at the machine, or its service manager, does that.

![Settings > Status, with Stop this server](/screenshots/ax-admin-page-system-settings-section-status.png)

What installs or mounts something on the machine itself is done there with the `ax` command: IDE installers (`ax install`) and the vault drive. Passkeys and member passwords belong to the Command Center of a full ax. Starting a stopped server is done on the machine as well.

![ax tool --list: every tool from a terminal](/screenshots/cli-tool-list.png)

## Give a key the admin grant

On the server, one command creates a key with the admin grant, adds its hash to the remote MCP configuration and prints the token to paste into `ax-admin`:

```bash
ax mcp remote key --config /absolute/path/remote-mcp.json
```

The token is shown once. Restart `ax mcp remote serve` to load the key. `--id` names the key (default `admin`) and `--project` limits it to one project. To change an existing key by hand instead:

![ax policy managers: who may change policy](/screenshots/cli-policy-managers.png)

Management tools are off unless the server's remote MCP configuration grants them. Add `"admin": true` to an API key; it also needs `"write": true`:

![Settings > Answer model, one of the management sections](/screenshots/ax-admin-page-system-settings-section-answer-model.png)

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

![Settings > PR provider](/screenshots/ax-admin-page-system-settings-section-pr-provider.png)

## Updating

AX Admin checks once every six hours whether a newer ax release exists. It asks the same places as the installers, the latest release on GitHub and `getax.wenneker.io/releases/latest.txt`, and takes the newer answer, so a pointer that has not moved yet does not hide a release. Proxies come from `HTTPS_PROXY` and `HTTP_PROXY`, as for other ax downloads. Offline, or behind a firewall that blocks both, it shows nothing and tries again after an hour. Pre-releases are never offered. `AX_NO_UPDATE_CHECK=1` turns the check off.

![Settings > Chat style](/screenshots/ax-admin-page-system-settings-section-chat-style.png)

When a release is newer than what runs here, a bar at the top of every page says so, and the footer shows a badge next to the AX Admin version. Click the badge to bring the bar back after **Later**.

![AX Admin: the update bar with the new version, the version you have, the update button and the release notes link](/screenshots/ax-admin-detail-update-banner.png)

**Update ax and AX Admin** first shows which ax processes on this computer will be stopped, and waits for **Stop, update and restart**. It then updates everything on the computer where AX Admin runs, in one go, and shows each step:

![ax version: the version that runs after the update](/screenshots/cli-version.png)

1. **Stop**: every process of your user that runs one of the programs being replaced is recorded (program, arguments, folder) and handled by what it is:
   - servers (`ax mcp remote serve`, `ax server run`, `ax serve --mcp --daemon`, `ax watch`, another `ax admin` or `ax-admin`) are stopped, and started again in step 4 with the same command line;
   - MCP servers that an editor or agent started (`ax serve --mcp`) are stopped. They cannot be started from here: reload the editor or agent, and its next call starts the new ax;
   - short calls (hooks, turns, CLI commands) are waited for, up to five seconds;
   - processes of other users, and ax programs in other folders, are never touched.
2. **ax**: runs the headless installer (`install-slim.sh`, or `install-slim.ps1` on Windows) into the folder of the ax that runs now, pinned to the new version. Every download is checked against the release's `SHA256SUMS`, as when you install by hand.
3. **AX Admin**: under `ax admin`, the new ax downloads and checks the interface of its own version (`ax admin prepare`). The separate `ax-admin` program runs its own installer (`install-admin.sh` or `install-admin.ps1`).
4. **Start again**: the stopped servers start with the command lines they had, in their own folders: remote MCP servers first, then `ax server`, then other AX Admins. The step lists what started and what did not. When `ax-stack` is installed, its status is written to the installer output. When ax itself was already current but the local Ax server of the active connection is older, only that server is restarted (macOS and Linux).
5. **AX Admin itself** starts again on the same port, in the background. The page waits and reloads by itself. Its output goes to `~/.ax-admin/logs/ax-admin-restart.log`.

When the update fails after the stop, the old programs are still in place and the stopped servers are started again.

![The installer puts the old programs back when an update fails](/screenshots/install-slim-ps1-rollback.png)

On Windows it works without administrator rights: the installers install per user under `%LOCALAPPDATA%` (`ax-slim\bin\ax.exe`, `ax-admin\bin\ax-admin.exe`) and run with PowerShell for this process only. A running program cannot be overwritten there, so it is moved aside (`ax-admin.exe.old-…`) and the new one is put in its place; AX Admin removes the moved file on its next start. Processes are stopped with `taskkill`.

The update is a local action: only this page can start it (loopback address and request token). It never changes a server on another computer. When the connected Ax server is older and runs elsewhere, the bar shows the command to run there, then restart `ax mcp remote serve`:

![ax install --help](/screenshots/cli-help-install.png)

```bash
curl -fsSL https://getax.wenneker.io/install-slim.sh | sh
```

```powershell
irm https://getax.wenneker.io/install-slim.ps1 | iex
```

From a terminal, `ax upgrade --check --json` gives the same answer for scripts:

![ax upgrade --help](/screenshots/cli-help-upgrade.png)

```bash
ax upgrade --check --json
```

The button is not offered for a local build (a program in a Cargo `target` folder: build it again) or for the full ax (run `ax upgrade` in a terminal).

## Limits

- `ax-admin` cannot change server settings, edit rules or skills in an editor, edit specifications, show the graph canvas, or run ship, LSP or a shell command on the server. The remote MCP server offers no tools for those.
- The built-in authorization server of Ax issues context and write access only. Its sign-in requests are approved under [Sign-ins](#sign-ins) by a connection with the admin grant (on a full ax also in its Command Center). Use an API key, or an external OAuth provider, for admin access.
- `ax mcp remote serve` listens on `127.0.0.1` unless it is started with `--bind`. Making it reachable over HTTPS stays part of deploying the environment: a tunnel or ingress in front of it, or one of the [hosted deployments](/guides/headless-ax/#deploy-to-the-cloud), whose address and `AX_API_KEY` are what you enter in `ax-admin`. A static host such as Netlify cannot run Ax.
- Management calls wait up to ten minutes for the server; other calls just over two minutes. A management tool is one the server lists with the `ax:admin` scope; the same mark decides when the title bar says **admin access**. An index run that takes longer keeps running on the server: `ax-admin` then says the server is still working on it, and Status and Logging show when it is done.
- While an index operation runs, other calls to the same project are told that the project is being re-indexed and to try again; they do not queue. One index operation runs at a time per project, and a server accepts a few of them at once across all projects.
- A browser sign-in that finishes while no page is waiting for it (the page was closed or reloaded) is dropped after a minute, together with its tokens. Start the sign-in again from the form.
- Reload policy re-imports the project's own policy files. **Index & sync → Removed policy** lists the bundled rules and skills that were removed from the project and restores one after a question. A rule of the machine's global policy, and the policy audit, are not available remotely.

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
| No update bar although a release is out | The check runs every six hours and waits an hour after a failure. Check that `getax.wenneker.io` or `github.com` is reachable (proxy: `HTTPS_PROXY`), and that `AX_NO_UPDATE_CHECK` is not set |
| The update stopped: install-slim.sh failed … | The installer's own message follows. **Installer output** under the steps shows all of it. Run the installer by hand to see more |
| This is a local build … Build it again to update it. | The program runs from a Cargo `target` folder. Build it again, or install the released ax |
| Started again: … not started: … | A stopped server did not start again. Its output is in `~/.ax-admin/logs/restart-<pid>.log`; start it by hand with the command shown |
| Reload your editor or agent | Its MCP server (`ax serve --mcp`) was stopped for the update. The next call after the reload starts the new ax |
| AX Admin has not come back yet. | The restart did not answer within 90 seconds. Start `ax admin` (or `ax-admin`) again; `~/.ax-admin/logs/ax-admin-restart.log` says why |
