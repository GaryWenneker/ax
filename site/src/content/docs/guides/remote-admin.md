---
title: ax-admin
description: The visual interface of Ax. A separate application that looks after any Ax, including the headless build, through its remote MCP endpoint.
---

`ax-admin` is the interface of Ax. `ax` itself is headless: the CLI and the MCP server. `ax-admin` is the application you open to look at an Ax and to look after it: status, search, symbols, insights, rules, skills, memory, sessions, usage and the MCP call log.

It is a separate application. It runs on your own computer and connects to an Ax through that Ax's [remote MCP](/guides/remote-mcp/) address, wherever it runs: in a container, in a sandbox, on a server or on another computer. It is not part of `ax` and does not need `ax` installed. One `ax-admin` can hold connections to several environments.

:::note[Direction]
`ax-admin` becomes the only visual interface of Ax. The Command Center (`ax web`) and the desktop client are being phased out together with the full ax. `ax-admin` works the same against the [headless build](/guides/headless-linux/) and against a full ax. See [Headless ax and ax-admin](/guides/phase-out/) for what moves where.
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

After a restart, `ax-admin` opens the environment that was active last.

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

| Page | Shown when the server offers | What it does |
|---|---|---|
| Status | `ax_status`, `ax_cache_status` | Index statistics, freshness and cache counts |
| Search | `ax_search` | Full-text symbol search |
| Nodes | `ax_node`, `ax_callers`, `ax_callees`, `ax_impact` | Source, callers, callees and impact of one symbol |
| Explore | `ax_explore` | Ask how something works |
| Insights | `ax_insights`, `ax_report` | Subsystems, most connected symbols, architecture report |
| Rules | `ax_rules` | Policy rules, and which rules match a prompt |
| Skills | `ax_skill` | Open a skill by name |
| Memory | `ax_recall`, `ax_history`, `ax_remember` | Search memories and history. **Add memory** appears only with write access |
| Sessions | `ax_session`, `ax_durable` | Working context and durable transcripts of this connection |
| Operations | `ax_sync`, `ax_index`, `ax_policy_index` | Sync, rebuild the index, reload policy. Each one asks first and names the environment |
| Files | `ax_files` | Indexed files |
| Usage | `ax_cost`, `ax_tool_economics`, `ax_budget`, `ax_optimization_advice` | Cost, tool economics, budget and advice |
| Logging | `ax_logs` | MCP calls handled for this project: time, tool, result, duration, size |
| Tools | always | Every tool the server offers, with a form built from its input schema |

Operations, Files, Usage and Logging are the management pages. They appear only when the connection has the admin grant. The status bar shows the access level of the active connection: read, write or admin.

The **Tools** page runs any tool the server lists, including tools this version of `ax-admin` has no page for. It asks first for the three tools that change the index.

Every page belongs to the environment it was opened for. If another window switches `ax-admin` to a different environment, a page that still shows the old one refuses to run anything and reloads.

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

For an external OAuth provider, list the subject under `admin_subjects` of the project (it must also be in `write_subjects`) and issue the token with the `ax:admin` scope. Restart `ax mcp remote serve` after changing the configuration. See [Admin access](/guides/remote-mcp/#admin-access) for the rules.

## Limits

- `ax-admin` cannot change server settings, edit rules or skills in an editor, edit specifications, show the graph canvas, or run ship, LSP or a shell command on the server. The remote MCP server offers no tools for those.
- The built-in authorization server of Ax issues context and write access only, and its sign-in requests are approved in the Command Center of a full ax. Use an API key, or an external OAuth provider, for admin access. On a headless Ax these two are also the only ways to sign in.
- `ax mcp remote serve` listens on `127.0.0.1` unless it is started with `--bind`. Making it reachable over HTTPS stays part of deploying the environment: a tunnel or ingress in front of it, or one of the [hosted deployments](/guides/headless-linux/#deploy-to-the-cloud), whose address and `AX_API_KEY` are what you enter in `ax-admin`. A static host such as Netlify cannot run Ax.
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
