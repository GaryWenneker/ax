# Plan 21: AX Admin integration

Status: **revision 1, 2026-11-29; in force with the spec approval of 2026-11-29.** Belongs to [SPEC.md](../SPEC.md) revision 2.

- Slice: B
- Depends on: [22 CLI, MCP and REST integration](PLAN-22-cli-mcp-rest.md)
- Spec scenarios: K4
- Request phase: 21 (see [REQUEST.md](../REQUEST.md))

## Tasks

- [ ] `pages.ts` section and group, seventeen pages, `PageView` cases
- [ ] Model files with tests; CSS in `styles/pages/intelligence.css`
- [ ] Overview dashboard; provider, model, credential, capability, budget, proposal management
- [ ] Playwright story

## Acceptance

A box is checked only with a reference to the test or evidence line that shows it.

- [ ] Every page of K4 renders against a mock-provider server
- [ ] Section hidden when the tool is not listed
- [ ] No credential value in the DOM (test)
- [ ] Lists scroll in their panel; badges follow `outline-badges`; contrast AA
- [ ] Loading, empty and failure states on every page

## Deferred, with reason

- Pages for capabilities not yet built show their real state, never placeholder data

## History

| Revision | Date | Change |
|---|---|---|
| 1 | 2026-11-29 | First draft |
