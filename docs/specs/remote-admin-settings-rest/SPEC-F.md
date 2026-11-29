# SPEC: Slice F of the remaining settings (plugins), and what becomes of slice G (sharing)

Status: **approved by the owner on 2026-11-29 ("Yes"), with both changes as proposed:** plugins are a read-only list, and no Sharing section is built (slice G is dropped). Detail of slice F of `SPEC.md` in this folder.

## What exists today

| Command Center section | What it really does | Code |
|---|---|---|
| Plugins | A list: name, file extensions, kind (process or WebAssembly), and whether the plugin is trusted to run. **There is no switch.** A plugin is trusted on the machine with the CLI | `crates/ax-web/src/plugins_api.rs` (one GET), `ax_plugins::discover_plugins`, `ax_plugins::is_trusted` |
| Sharing | Says whether **the Command Center itself** is shared on the local network (the `ax web` process was started with a share token), and offers to install the Command Center as an app in that browser. It starts and stops nothing | `crates/ax-web/src/share_api.rs` (one GET that reads an environment variable of the `ax web` process) |

## Changes to the approved scope

1. **Plugins: a read-only list, no switch.** The scope said "list, switch on and off". The Command Center has no switch, and trusting a plugin means allowing its code to run on the server. Proposal: the admin shows the same list, read-only. Trust stays a step on the machine itself.
2. **Sharing: nothing to build (slice G is dropped).** The scope said "status, start, stop". The section only reports on the `ax web` process, which the remote server knows nothing about, and the app install belongs to the Command Center in that browser. Proposal: no Sharing section in the admin; the Status section already lists it under "Managed on the machine itself".

## F1. Plugins

A tool `ax_plugins` on the remote server, for the admin grant, read-only, for the project of the connection:

| Field per plugin | Meaning |
|---|---|
| `name` | The plugin's name |
| `extensions` | The file extensions it handles |
| `mode` | `process` or `wasm` |
| `trusted` | Whether it may run |

- The answer holds no command line, no file name of a module and no absolute path: those describe the server machine.
- It takes no argument and changes nothing. It is described as read-only.
- The admin gets a section **Plugins** with the list, the count, and one line that says how a plugin is trusted (on the machine, with the CLI). Shown only when the server offers the tool.
- Headless: the tool is listed only when the plugin code is part of that build.

## Failure model

| What can go wrong | Guard | Check |
|---|---|---|
| A weaker credential reads the list | Admin grant | Remote test per credential kind |
| The answer reveals a command or a path | Only the four fields | Remote test with a process plugin whose command holds a path; scan of the answer |
| A call changes trust | No argument is accepted | Remote test: any argument is refused; the trust store is unchanged |
| An untrusted plugin is shown as trusted | The original's own check | Test with one trusted and one untrusted plugin |
| `ax web` behaves differently | Its handler is untouched | No file of `ax-web` changes |

## Open points for the owner

1. Plugins as a read-only list (change 1). Agreed?
2. No Sharing section in the admin (change 2). Agreed?
