# DRAFT: proposed revision to docs/specs/ax-admin/SPEC.md (awaiting owner review)

Status: draft, not approved. `SPEC.md` is approved (2026-11-26) and stays unchanged until the owner reviews this text. Proposed by P13-R09.

### Pages added by AX-SPEC-INTELLIGENCE-001 P13 (note)

This is a note, not a revision of the approved text above: the pages below
are specified and approved in `specs/AX-SPEC-INTELLIGENCE-001` (phase P13,
AX Admin), and that spec is the agreement for them. They follow the rules of
this spec (local API, request token, connection id on every call, read-only
calls marked as an observer, V21).

| Page | Route | Group | Shown when | Tools |
|---|---|---|---|---|
| Learned memory: Overview | `/learned/overview` | Learned memory | always (says why it is off) | `ax_learned_memory` `status`, `ax_capabilities` |
| Knowledge, Conflicts, Datasets, Training, Evaluations | `/learned/knowledge`, `/learned/conflicts`, `/learned/datasets`, `/learned/training`, `/learned/evaluations` | Learned memory | learned memory is on for the project | `ax_learned_memory` |
| Admin log | `/activity/admin-log` | Activity | the connection has the admin grant | `ax_admin` `log` |
| Governance | `/system/governance` | System | the connection has the admin grant and the answer is not `disabled` | `ax_admin` `governance` |

- **Switching.** Learned memory and training are switched under **Settings >
  Learned memory** with `ax_settings`, admin grant only; the banner
  (`module-learned-memory`) reports the server's own gate. The module pages
  appear and disappear without a reload. The trainer process and the limits
  are read only here: they are set in the server machine's config file.
- **Advisory.** A derived record is labelled *Derived (advisory)* or
  *Generated* and never styled as verified evidence. Knowledge opens a
  record with its lineage.
- **Admin log.** Administrative actions only (settings keys, seeding
  writes, learned-memory admin actions, refused admin calls), never a value
  and never an operational row; separate from the call log of the Logging
  page.
- **Governance.** Read only. Pink Gate is shown PAUSED from code whatever
  the state file says; there is no control that changes it. Without
  `governance.stateFile` in `ax.json` the page says the view is disabled.
- **Discovery.** `ax_capabilities` is answered for any project grant but is
  not in the server's `tools/list`. ax-admin calls it by name: it is the one
  entry of `ax_admin::mcp::UNLISTED_CALLS`, the tools ax-admin may call
  although they are not listed. Every other unlisted tool is still refused
  by ax-admin itself (404 `unknown_tool`) without a request to the server.
- **Tests.** `crates/ax-admin/tests/learned_memory.rs` (discovery through the
  proxy; off, switched on, then read by a reader connection, an admin action
  refused with the server's message) and the browser story
  `web-ui/e2e/learnedMemory.spec.ts`, written in P13-R09 and not yet run
  (OD-35).
