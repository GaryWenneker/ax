# SPEC: Slice N, the admin grant has an owner's rights; removing revoked tokens

Status: **built on the owner's request of 2026-11-29** ("I cannot issue new tokens under Clients & tokens, and I want to remove revoked tokens"), under the owner's rule "admin must be able to do anything". It changes one rule of `docs/specs/remote-admin-access/SPEC.md` (approved); that text is not rewritten, this note records the change for review.

## What was wrong

`ax_access` let only an owner change an owner, an owner's clients and their tokens. A connection with the project admin grant (an API key or an OAuth subject) is no member and so never counted as an owner. On a machine whose only member is the owner, the admin could therefore not issue, rotate or revoke any token, and the page showed the buttons switched off.

## N1. The admin grant has an owner's rights

- A credential with the project admin grant may do what an owner may: give and take the owner role, change an owner, an owner's clients and their tokens.
- A client token keeps the old rule: only a token of an owner touches ownership, whatever `admin:*` scopes it carries.
- The guards on the data stay: the last active owner cannot be disabled, removed or lose the role; client scopes stay within the member's role.
- `describe` returns `caller.owner`; the page uses it to switch the controls on. With an older server the page falls back to the owner role.

**Lifted limit, stated plainly.** Whoever holds an admin API key of a project on the machine can now make any member an owner and issue tokens for an owner's client. Before, that needed a token of an owner.

## N2. `tokens.remove`

- `ax_access` action `tokens.remove` (`id`), scope `admin:clients`, same ownership rule as `tokens.revoke`.
- It deletes a token that is already revoked. An active token is refused ("revoke it first"), so a removal never takes access away.
- Audit: `client.token_removed` with the client and the token's first characters. Earlier audit rows of the token stay.
- Page: a revoked token shows **Remove**, which asks first.

## Verified

- Unit tests of `ax_access` (14), the remote suite (41), the node tests of the page model, clippy and the type check.

## Not verified

- No browser run and no mutation run. The mutation script has three entries for this slice that were not run.
- Removing a revoked **client** is not built; only its tokens can be removed.
