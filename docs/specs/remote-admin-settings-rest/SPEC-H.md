# SPEC: Slice H of the remaining settings (vault folders)

Status: **decided by the owner on 2026-11-29: "admin must be able to do anything".** That is option C below: a credential with the admin grant adds any absolute path, and sees the paths. Detail of slice H of `SPEC.md` in this folder. Tier 3: with indexing on, a vault folder's files become memories that every agent of the project can recall.

**What option C means, stated plainly:** a credential with the project admin grant can make Ax read any folder the server process can read, and read its text files back through recall. The section "H1 with option C" below is what is built; the table for option A is kept for the record.

## What exists today

The Command Center section **Vault connection** has two cards.

| Card | What it really does | Code |
|---|---|---|
| Vault mount | Mounts rules, skills and memories as a WebDAV drive **on that computer** (for Obsidian or an editor), served by the `ax web` process | `crates/ax-web/src/dav/` |
| Vault folders | A list of extra folders of that machine, each with a name, an **absolute path** and an "index" switch. A folder with index on is imported: its text files become memories of the project, in the archive (found by a recall with `depth: "archive"`, never injected). Actions: replace the list, sync one folder, remove one | `crates/ax-web/src/vault_folders.rs`, list kept in `.ax/vault-folders.json`, import by `ax_memory::sync_folder` |

- Only the local browser on that machine may use these addresses ("only the local browser on this machine can manage vault folders").
- The time and result of the last sync are kept in the memory of the `ax web` process, not on disk.
- Turning index off, or removing a folder, deletes the memories that came from it.

## What cannot be built

**The vault mount** is a drive on the computer where the Command Center runs, served by that process. The remote server serves no such drive. It stays on the machine.

## The open decision: may a remote admin add a folder?

Adding a folder with index on makes Ax read every file in it and store the text as memories. A credential that can add `/Users/someone/.ssh` or `/etc` can afterwards read those files through `ax_recall`. No remote tool today lets an admin read files outside the project.

| Option | What an admin can do from the admin | Risk |
|---|---|---|
| **A. No adding (recommended)** | See the folders, sync one, switch its indexing on or off, remove one. A new folder is added on the machine itself | None beyond today: only folders the owner chose on the machine are ever read |
| B. Adding under allowed roots | As A, and add a folder whose path lies under a root the owner lists in the server's configuration file. Without such a list, as A | Limited to what the owner allowed; one more setting to maintain |
| C. Adding any path | As A, and add any absolute path | An admin credential can read any file the server process can read |

The scope approved on 2026-11-29 said "add by typed path" and named this risk as an open point. This draft recommends A.

## H1. The tool `ax_vault_folders` (with option A)

Remote MCP, admin grant only, for the project of the connection.

| Action | Arguments | Result |
|---|---|---|
| `list` (default) | | Per folder: `name`, `index`, the number of memories that came from it, and `exists` (the folder is still there). **Not the path**: it describes the server machine |
| `sync` | `name` | Imports the folder again and returns the counts. Refused when indexing is off, as today |
| `set_index` | `name`, `index` | Switches indexing. Off deletes the memories of that folder; on imports it |
| `remove` | `name` | Removes the folder from the list and deletes its memories. The folder on disk is not touched |

- The list file, its format and its validation are the Command Center's; a list written by either side is read by the other.
- One change at a time per project; a second is refused, not queued. A sync runs to its end when the request is cancelled.
- `sync`, `set_index`, `remove` and every call refused for a missing grant are written to the audit table with `via: remote-mcp`.
- No answer and no audit row holds a path.
- The admin gets a section **Vault folders**: the list, a switch per folder, Sync and Remove. Switching indexing off and Remove ask first, name the environment, and say how many memories will be deleted.

## H1 with option C (what is built)

As the table above, with these changes:

| Action | Arguments | Result |
|---|---|---|
| `list` (default) | | Per folder: `name`, `path`, `index`, `exists` |
| `add` | `name`, `path`, optional `index` | Adds the folder under the Command Center's own rules: a name of 1 to 32 letters, digits, spaces, `-` or `_`, used once; an absolute path of a folder that exists; at most 64 folders. With `index` it is imported at once |
| `sync`, `set_index`, `remove` | as above | as above |

- Only the project admin grant. A client token never holds it, so it cannot add a folder.
- Paths are shown to that credential, in answers and in the admin. Audit rows hold the folder's name and its path: the owner must be able to see afterwards which folder was added and by whom.
- Every `add`, `sync`, `set_index` and `remove` is audited, and so is every call refused for a missing grant.

## Failure model

| What can go wrong | Guard | Check |
|---|---|---|
| A weaker credential changes folders | Admin grant | Remote test per credential kind |
| A credential without the admin grant makes Ax read a folder | Admin grant only; a client token never holds it | Remote test per credential kind, with `add` |
| A folder is added unnoticed | Audit row with name, path and who asked | Remote test reads the audit table |
| A bad folder is saved | The Command Center's own validation, shared | The original's tests move with the code; tests for a relative path, a missing folder, a file, a name used twice, a 65th folder |
| Memories of a removed folder stay | The original's removal | Test: remove, then recall finds nothing from it |
| The two sides corrupt the list | One writer at a time, atomic write | Test with a change from each side |
| A sync is cut off | Detached run | Test with a cancelled request |
| `ax web` behaves differently | Shared code, pages unchanged | The existing `ax-web` tests pass unchanged |

## Open points for the owner

1. Option A, B or C for adding a folder?
2. The path of a folder is not shown in the admin. Agreed, or should an admin see it?
