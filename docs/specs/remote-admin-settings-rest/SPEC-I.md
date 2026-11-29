# SPEC: Slice I of the remaining settings (review of received rules and skills)

Status: **approved by the owner on 2026-11-29 ("yes"), with the stricter check.** The owner then asked to work the remaining slices out in full without stopping in between. Detail of slice I of `SPEC.md` in this folder, written after reading the code. Tier 3: approving an item makes a rule or skill from elsewhere active for every agent of the project.

## What exists today

`SPEC.md` called this "conflict review". In the code it is the **policy review queue**: rules and skills that arrived from a replication Primary or a policy pack and wait in a staging folder until somebody decides.

| Part | What it does | Code |
|---|---|---|
| The queue | Lists every waiting item with its kind, id, scope, where it came from, and its effect: `new`, `duplicate` of what is active, or `replacement` of an active item | `GET /api/policy/review`, `ax_policy::list_pending` |
| One item | The received text, the active text when there is one, and the lines that differ | `GET /api/policy/review/{id}`, `ax_policy::pending_diff` |
| Approve | Makes the received version active. Refused when the item or the active version changed since it was shown ("Policy changed since inspection") | `POST .../approve` |
| Reject | Removes the received version; the active one stays | `POST .../reject` |

The page is `/policy/review` in the Command Center; the Replication section links to it when a Replica received changes. Part of the logic (the details of an item, the check that nothing changed since inspection) lives in `ax-web` and has to move so that the server can use it.

## I1. The tool `ax_policy_review`

Remote MCP, for the project admin grant, for the project of the connection.

| Action | Arguments | Result |
|---|---|---|
| `list` (default) | | The waiting items: kind, id, scope, origin, effect. Without the texts |
| `show` | `id`, optional `kind` | One item with the received text, the active text, and the differing lines |
| `approve` | `id`, optional `kind`, `expected_incoming`, `expected_current` | Makes the received version active. Refused when either text differs from what the caller saw |
| `reject` | `id`, optional `kind`, `expected_incoming` | Removes the received version |

- `approve` and `reject` need `expected_incoming`: nobody decides on a text they did not see. The Command Center makes it optional; the tool does not.
- One implementation: the details and the snapshot check move to `ax-policy`; the Command Center keeps its page, addresses and answers.
- Audit: `policy.review_approved` and `policy.review_rejected` with the kind, the id, the effect and who decided; never the text. A call refused for a missing grant is recorded too.
- The admin gets a page section **Review** under Rules and skills: the queue, an item with both versions side by side and the differing lines marked, **Approve** and **Reject**. Approving a replacement asks first and says which active item is replaced.
- The Replication section's "This node" card links to it when the node says a review is required.

## Failure model

| What can go wrong | Guard | Check |
|---|---|---|
| A weaker credential activates a rule | Admin grant | Remote test per credential kind |
| An item is approved that changed after it was shown | `expected_incoming` and `expected_current` are compared | Test: change the staged file, approve with the old text: refused, nothing active |
| A decision without having seen the text | `expected_incoming` is required | Test without it |
| A rejected item becomes active, or an approved one stays in the queue | The original's functions | Tests: after each decision, the queue and the active rules |
| The wrong one of two items with one id (a rule and a skill) | `kind` | Test with both |
| `ax web` behaves differently | Shared code, pages unchanged | The existing `ax-web` tests pass unchanged |

## What is left after this slice

| Section | What it really is |
|---|---|
| Policy pack and package (on the Command Center's Policy sync page) | Export the active policy to a pack folder in the project and import one; create, preview, compare and restore a zip package. Slice E ported only the three switches of that page |
| Policy sharing | Share policy through a Microsoft account: a device-code sign-in started on the server, a share configuration, sync |
| Login sessions | The sessions and users of the Command Center's own login |

## Open points for the owner

1. `expected_incoming` required for a decision (stricter than the Command Center). Agreed?
2. After this slice: policy pack and package, then policy sharing, then login sessions. Agreed, or another order?
