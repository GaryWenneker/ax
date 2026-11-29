# SPEC: related rules and skills as links, with a Link button (ax-admin)

Status: draft, waiting for approval. Tier 2 (normal feature, web UI only).

## Problem

A rule or skill text can name related items as `[[astro-content]]`. In ax-admin
(Rules and Skills pages) these show as literal `[[astro-content]]` text. They
cannot be clicked, and there is no way to relate two items without hand-editing
Markdown.

## Scope

Only `crates/ax-admin/web-ui`. No server, MCP or CLI change: reading uses
`ax_rules` / `ax_skill`, writing uses the existing `ax_policy_manage`
(`get`, `save`).

## Behavior

### A. Links are shown as links

Applies wherever a rule or skill text is rendered: the detail card and the
preview pane of the edit drawer.

| # | Given | Then |
|---|---|---|
| A1 | `[[astro-content]]`, and a rule `astro-content` exists | An `<a>` with text `astro-content` and href `#/shared/rules/astro-content`. Clicking it opens that rule. |
| A2 | `[[startup]]`, no rule with that id, a skill `startup` exists | Link to `#/shared/skills/startup`. |
| A3 | A rule and a skill share the name `x`; `[[x]]` | The rule wins (same order as the server's resolver). `[[skills/x]]` reaches the skill. |
| A4 | `[[rules/x]]`, `[[skills/x]]`, `[[global/rules/x]]`, `[[global/skills/x]]`, `[[x.md]]` | Resolve to that kind; folder prefix and `.md` are dropped from the shown text. |
| A5 | `[[pr\|the PR skill]]` | Link text is `the PR skill`. |
| A6 | `[[pr#Steps]]` | Links to `pr`; text is `pr › Steps`. |
| A7 | `[[nope]]` with no such item, or `[[memories/…]]` | Not a link: the name in a muted style with the title "No rule or skill with this name". No brackets. |
| A8 | `` `[[x]]` `` in inline code, or `[[x]]` inside a fenced block | Left as literal text. |
| A9 | `[[]]`, `[[ ]]`, `[[a[[b]]`, `[[unclosed` | Left as literal text. |
| A10 | Markdown used elsewhere (tool results, memory, logs) without a resolver | Unchanged output. |

### B. Link button

| # | Given | Then |
|---|---|---|
| B1 | Pro mode, admin grant, a project-scope item is open | The detail actions show a `Link` button next to `Edit`. |
| B2 | Novice mode, no admin grant, or the item is read-only (company or private scope) | No `Link` button. |
| B3 | `Link` is pressed | A modal lists every other rule and skill (kind badge, name, description) with a filter box. Items already linked from this item are marked "linked" and cannot be picked again. |
| B4 | An item is picked, and the text has a `## Related` heading | `- [[target]]` is appended as the last bullet under that heading. |
| B5 | An item is picked, and there is no `## Related` heading | `\n## Related\n\n- [[target]]\n` is appended at the end of the text. |
| B6 | The picked item's bare name would resolve to another item (A3) | The folder form is written, e.g. `[[skills/x]]`. |
| B7 | The picked item is itself an editable project item | It gets the link back (`[[this item]]`) by the same B4/B5 rule, unless it already links here. One toast: "a and b are linked." |
| B8 | The picked item is read-only | Only this item is changed. Toast: "a links to b. b is read-only, so it has no link back." |
| B9 | Saving the second item fails | The first save stays. An error toast names the item that was not changed. |
| B10 | After linking | The lists are refetched; the new link shows as a link (A1) without a reload. |

Saving loads the full item with `ax_policy_manage get` first and sends its
frontmatter back unchanged, so only the text changes.

## Must not change

- The Markdown parser stays markup-safe: links are React elements built from
  the model, never injected HTML. hrefs come only from `hashFor`.
- Existing `markdownModel` and `policyModel` tests stay green unmodified.
- No new dependency.
- Badges, list rows and contrast follow the `outline-badges` and
  `wcag-contrast` rules; the dialog follows `modal-forms`.

## Out of scope

- Backlinks ("linked from") panel, link removal button, links to memories.
- The Command Center (`ax web`) already has these links.

## Tests (named)

`src/linkModel.test.ts` (new, added to `npm test`):
`parses_plain_label_heading`, `skips_code_and_malformed`,
`resolves_rule_before_skill`, `resolves_folder_prefixes_and_md`,
`unresolved_and_memory_targets`, `link_target_uses_folder_when_ambiguous`,
`adds_bullet_under_existing_related`, `creates_related_section`,
`already_linked_is_detected`.

`src/markdownModel.test.ts`: one added test, `inline_links_only_with_wikilinks_on`
(A8, A10).

`e2e/admin.spec.ts`: one scenario if the existing harness can serve a rule
list; otherwise a real-browser check recorded in EVIDENCE.

## Gauntlet

`npm test`, `npm run typecheck`, `npm run build` in `crates/ax-admin/web-ui`,
`cargo test -p ax-admin`, 4 manual mutants on `linkModel.ts`, one run in the
browser against this project's rules.

## Setup plan

- Isolation: none (in place). `policy.tsx` and `policyModel.ts` are untracked
  on this branch, so a worktree would not contain them. No commits.
- Files added: `src/linkModel.ts`, `src/linkModel.test.ts`,
  `src/components/LinkDialog.tsx`.
- Files edited: `src/markdownModel.ts`, `src/components/Markdown.tsx`,
  `src/pages/policy.tsx`, `src/admin.css`, `package.json` (test list),
  `site/src/content/docs/guides/remote-admin.md` (document links and the
  Link button).
