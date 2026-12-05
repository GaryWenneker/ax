# SPEC: Slice D of the remaining settings (theme, two project settings, Connect an IDE, Remote MCP details)

Status: **detail of slice D, whose content the owner approved on 2026-11-29** ("approved.", after the question named these four parts). It adds no decision beyond `SPEC.md` in this folder. Tier 2: one new writable project setting; everything else is read-only or stays in the browser.

## D1. Theme

- Settings > This browser gets **Theme**: Dark (default) and Light. Kept in `localStorage` under `ax-admin:theme`, shown as `data-theme` on the root element. Nothing is sent to the server.
- An unknown or missing stored value is Dark. Storage that cannot be used leaves the choice for this page view.
- The light theme is a second set of the same design tokens. Text written in the accent color uses `--accent-text`, which is a darker shade of each accent in the light theme.
- Contrast (WCAG 2.2): in both themes, every text token on every surface token is at least 4.5:1, and for every accent, `--accent-text` on every surface and `--accent-ink` on the accent fill are at least 4.5:1. A unit test computes this from the token table.

## D2. Two project settings

The Command Center's own rows, in a new group **Command Center** ("Settings of the Command Center on the machine that runs Ax").

| Key | Type | Behavior |
|---|---|---|
| `ship.web_port` | integer 1 to 65535, default 7070 | Saved in `.ax/ship.toml`. A change is refused while a program listens on the current port on this machine: the Command Center refuses it for the same reason ("Cannot change dashboard port while Command Center web UI is running on this port") |
| `ship.git_roots` | read-only text, one folder per line | The repositories the Command Center found. `set` refuses it with "is read-only", as the Command Center shows it read-only |

- A read-only row has no control to edit, no reset button, and never counts as changed.
- An older admin drops a row whose type it does not know; a newer admin against an older server simply gets no such row.

## D3. Connect an IDE

A section **Connect an IDE** shows the MCP address of this project and the entry to copy for Cursor, VS Code, Claude Code and the Ax proxy, in the formats of the remote MCP guide. No entry holds a credential. Nothing is installed anywhere and no call is made.

The address is the one the server reports (`status.remote.project_url`); when the server reports none, the address of the connection.

## D4. Remote MCP details

The Status section shows what the server reports about itself, read-only: public address, project id and project address, how people sign in (built-in server, or the host of the external provider), and whether replication can run there.

- Source: the remote server adds `status.remote` to the answer of `ax_settings`. The local MCP server does not.
- It never holds an API key, a key hash, a signing key, a file path, or the control credential.

## Failure model

| What can go wrong | Guard | Check |
|---|---|---|
| The port is changed under a running Command Center | D2 | Unit test with a listener on the current port; test that the same change passes without one |
| A bad port is saved | D2 | Unit tests for 0, 65536, a fraction, text, null |
| A read-only setting is written | D2 | Unit test: `set` refuses it and writes no file |
| Server details leak a secret | D4 | Remote test: the answer holds no key hash, no path of the config file |
| Light theme text is unreadable | D1 | Contrast unit test over every pair; the browser story switches the theme and reads computed colors |
| The theme choice is lost or breaks without storage | D1 | Store unit tests with a throwing storage |
| A copied entry does not match the guide | D3 | Unit test per client against the documented shape |

## Must not change

- The twelve existing settings, their keys, defaults and validation.
- The dark theme: every existing token value stays.
- `ax web` behavior.

## Gauntlet

Rust unit and remote tests, UI unit tests and type check, the browser story in the sandbox on port 7099, mutation over the guards above, a local release build, then the evidence report.
