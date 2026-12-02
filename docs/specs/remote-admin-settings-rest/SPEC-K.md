# SPEC: Slice K, policy sharing

Status: **built on the owner's word of 2026-11-29** to work the remaining slices out in full, under the rule "admin must be able to do anything". No separate approval of this text was asked.

## What exists today

The Command Center section **Policy sharing** (`crates/ax-web/src/policy_share.rs`, crate `ax-share`):

| Part | What it does |
|---|---|
| Share settings | Where the project shares to: OneDrive (a share link) or a git repository (address, branch, folder, optional access token), what is shared (rules, skills, memories), what happens to received items (review, merge, force) and how often to sync |
| Sync | Pull, push or both, now |
| Microsoft sign-in | A device-code sign-in of the machine at Microsoft, which OneDrive needs; an optional application id; sign-out. **Only the browser on the machine may change it** in the Command Center |

A git token is accepted on input, kept in the credential store of the machine, and never returned.

## K1. The tool `ax_policy_share`

Remote MCP, project admin grant. Actions: `status` (default), `set_config` (`config`), `sync` (`direction`: pull, push or both), `ms_start`, `ms_poll`, `ms_set_client` (`client_id`), `ms_sign_out`.

- `status` returns the settings without any token, the last sync and the Microsoft state.
- `ms_start` returns the code a person types at Microsoft and the address to open. The device code the server polls with stays on the server.
- **Lifted limit, stated plainly.** The Microsoft sign-in belongs to the server machine and serves every project on it. In the Command Center only the local browser may change it. Here the project admin grant may start a sign-in, sign out and set the application id, by the owner's rule.
- Audit: `policy_share.config_changed` (with whether a token was given or cleared, never the token), `policy_share.synced`, `policy_share.microsoft_sign_in_started`, `policy_share.microsoft_signed_in`, `policy_share.microsoft_client_changed`, `policy_share.microsoft_signed_out`, and `policy_share.denied`.
- No answer holds an absolute path of the server or a token.

## K2. Admin UI

A section **Policy sharing**: the settings form (a password field for the git token, with a line that says whether one is stored); **Bring in**, **Send** and **Both ways**, each asking first and saying what happens to received items in the chosen mode; and the Microsoft sign-in of the server: state, **Sign in at Microsoft** (shows the code and the address, then **I have signed in**), **Sign out** (asks first, says it affects every project on that machine) and the application id.

## Not verified

The Microsoft actions and a successful sync cannot run in a test here: they need Microsoft's servers, a real share, and the credential store of this computer. They are thin calls into `ax-share`, the code the Command Center uses, and were compiled but never executed.
