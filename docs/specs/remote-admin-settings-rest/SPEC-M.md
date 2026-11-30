# SPEC: Slice M, sign-ins of the Command Center

Status: **built on the owner's word of 2026-11-29** to work the remaining slices out in full, under the rule "admin must be able to do anything". No separate approval of this text was asked.

## What exists today

The Command Center section **Security & passkeys** (`/api/web-auth`): passkeys, sessions and member passwords of the Command Center login. Only a signed-in owner in the Command Center may change them.

## M1. The tool `ax_login`

Remote MCP, project admin grant (the same gate as `ax_server`). Actions: `status` (default), `revoke_session` (`id`), `revoke_member_sessions` (`member_id`), `revoke_passkey` (`id`).

- `status` lists members, sessions that have not ended, and passkeys. No session token, password hash or key material.
- `revoke_session` acts on a session that has not ended; an ended one is reported as not found.
- `revoke_passkey` keeps the Command Center's guard: the last way an active owner can sign in is not removed.
- **Lifted limit, stated plainly.** A remote caller with the admin grant can sign any member out of the Command Center and remove a passkey. Before, only a signed-in owner at the Command Center could.
- Audit: `web_auth.session_revoked`, `web_auth.sessions_revoked`, `web_auth.passkey_revoked`, and `web_auth.remote_denied`.

## M2. Admin UI

A section **Sign-ins** under Access, shown when the server lists `ax_login`: a summary, the sessions with **End**, one **Sign … out everywhere** button per member, and the passkeys with **Remove**. Each asks first.

## Not built

| Item | Why |
|---|---|
| Adding a passkey | A passkey is bound to the address of the Command Center; the admin runs on another address |
| Setting a member's password | Not built in this slice. It would send a password through the admin and the remote server; that needs its own decision |
| Recovery codes | Not built. The Command Center keeps them per member (`web_recovery_codes`); the tool neither lists nor revokes them |

## Verified

- Remote test `command_center_sign_ins_are_listed_and_revoked_by_the_admin_grant`, unit tests of the tool's arguments, and the node tests of `loginModel`.

## Not verified

- No browser run of the panel, no e2e step, no mutation run and no evidence report: the owner tests this slice himself.
