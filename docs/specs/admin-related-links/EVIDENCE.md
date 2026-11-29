# EVIDENCE: related rules and skills as links, with a Link button (ax-admin)

Spec: `docs/specs/admin-related-links/SPEC.md`, approved by the owner in chat
("Yes, approved") before any implementation. Tier 2.

Rerun everything with one command:

```bash
tools/gauntlet-admin-related-links.sh target-dev/headless/debug/ax target-dev/debug/ax-admin
```

All numbers below come from one run of that command after the last edit.

## Source state

- Base commit `5c5aadf47de1ec399dce36b779dbd5add450e868`, working tree (no commits made; most ax-admin UI files are untracked on this branch).
- sha256: `linkModel.ts` eb43d662…, `linkModel.test.ts` 110ac4b1…, `markdownModel.ts` 761c48f9…, `Markdown.tsx` 41383519…, `LinkDialog.tsx` 04c01e52…, `policy.tsx` 2e8e70a3…, `e2e/admin.spec.ts` e40cd19a… (full values are printed by the gauntlet's first step).
- node v26.13.1. No dependency added.

## Spec rows and what verifies them

| Row | Verified by |
|---|---|
| A1, A2 link to a rule or skill | `resolves_rule_before_skill`; browser: href of the skill link, click opens the item |
| A3 rule wins, `skills/x` reaches the skill | `resolves_rule_before_skill`, `resolves_folder_prefixes_and_md` |
| A4 folder prefixes, `.md` | `resolves_folder_prefixes_and_md`, `scopes_map_to_folders_as_on_the_server` |
| A5 label | `parses_plain_label_heading`; browser: link named "the skill" |
| A6 heading | `parses_plain_label_heading` |
| A7 unknown name, memory target | `unresolved_and_memory_targets`; browser: muted text without brackets |
| A8 code stays literal | `skips_code_and_malformed`, `inline_links_only_with_wikilinks_on`, `links_respect_every_fence_tables_bold_and_lines`, `links_leave_code_in_bold_prose_backticks_and_syntax_tables_alone`, `a_prose_line_of_backticks_is_not_a_fence`; browser: `<code>` keeps `[[…]]` |
| A9 malformed | `skips_code_and_malformed`, `a_link_does_not_span_lines` |
| A10 other Markdown unchanged | `inline_links_only_with_wikilinks_on` (off path), last assertions of `links_respect_every_fence_tables_bold_and_lines`; all earlier `markdownModel` tests unmodified and green |
| B1 Link button | browser: button present, opens the dialog |
| B2 hidden in Novice / read-only | browser: no Link button in Novice. Read-only scope: by code (`readOnlyReason(item) === null`), not exercised in the browser |
| B3 list, filter, "linked" mark, self not offered | browser: one match for the other item, linked row disabled; `already_linked_is_detected` |
| B4, B5 where the bullet goes | `adds_bullet_under_existing_related`, `creates_related_section` |
| B6 folder form when ambiguous | `link_target_uses_folder_when_ambiguous` |
| B7 link back, one toast | `relate_links_both_ways`, `relate_skips_links_that_exist`; browser: toast, link back present after reload |
| B8 read-only target | `relate_read_only_target_one_way`, `relate_target_in_a_policy_root_one_way` |
| B9 second save fails | `relate_second_save_fails`, `relate_first_save_fails_changes_nothing` |
| B10 shows without reload | browser: new link visible before the reload |
| Frontmatter goes back unchanged | `relate_links_both_ways` (exact frontmatter compared), `load_body_rejects_a_malformed_answer` |
| No injected HTML, href from `hashFor` only | gauntlet step "markup safety" (with a negative control) |
| No new dependency | `package.json` dependencies unchanged; only the test list gained `src/linkModel.test.ts` |

## Gauntlet layers

| Layer | Result |
|---|---|
| Unit tests (`npm test`) | 199 tests, 199 pass, 0 fail |
| Same two files in random order, seeds 1-3 | 36 pass, 0 fail, three times |
| Types | application: 0 errors. Tests and browser story: 2 errors, both in `src/exclusionsModel.test.ts`, which failed before this change (same baseline the accent gauntlet records) |
| Production build | built |
| Markup safety gate | pass; control proved the gate can fail |
| Awaited browser assertions gate | pass; control proved the gate can fail |
| Rust `cargo test -p ax-admin` | 18 + 30 passed, 0 failed |
| Encoding (UTF-8, no BOM) | ok for all 14 changed files |
| Mutation (`tools/admin_related_links_mutants.py`) | 49/49 hand-written mutants killed. The runner refuses a mutant whose original text is not found exactly once, and counts a run that does not end within 60 s as failed |
| Browser story, real headless ax and real ax-admin on port 7099 | 16 passed, including `links: [[names]] in a rule are links, and Link relates two items in both directions`; keys not written to disk |

RED was observed for every behavior: the first 9 model tests failed against a
stub; each later group of tests was run and seen failing before its fix (6 for
the linking action, 5 after review round 1, 2 after round 2, 1 after round 3,
2 for the queue, 1 for the wait limit).

## Review rounds

One independent reviewer (fresh context, read-only), same reviewer resumed each round.

| Round | Findings | Outcome |
|---|---|---|
| 1 | 10 | all fixed, tests added |
| 2 | 5 new, 1 leftover | all fixed |
| 3 | 3 | all fixed |
| 4 | 1 | fixed |
| 5 | 3 (against the round 4 fix) | fix replaced by a shared queue |
| 6 | 1 | fixed |
| 7 | 0 | "No findings" |

## Deviations from the spec, and known limits

- **Editor preview links open in a new tab** (A1 says "opens that rule"). Following a link in the same tab would drop the unsaved draft.
- **The dialog closes on the pick** and the result arrives as a toast (B7-B9 unchanged in outcome). Links are saved one at a time through a queue shared by the Rules and Skills pages.
- **Unknown names** carry a screen-reader text "(no rule or skill with this name)" in addition to the title of A7.
- **B2, policy roots.** A project item in a configured policy root still shows Link; the dialog then says it cannot be changed and its rows do nothing. The list does not say which items live in a root.
- **One fence shape differs from the server.** A prose line that starts with a three-backtick code span (`` ```ax sync``` text ``) is text here, so links below it are shown and counted; the server's `parse_links` reads that line as a fence and will not follow those links at preflight.
- **In tables**, `[[name|label]]` works; a bar inside inline code still splits the cell, as before.
- **No version check.** A link is a read and a write of the whole text. An edit made elsewhere between the two (another tab, an agent, the Edit drawer) is overwritten, as with the existing Edit drawer.
- **A save that never answers** produces no toast; the next link starts after 30 seconds at most.

## Failures along the way

- The browser story first stopped at an earlier step because `target-dev/headless/debug/ax` was a day old; it was rebuilt.
- My first browser scenario created a rule without a trigger, which the server refuses; the scenario now sets one. The editor shows only "Error: validation_failed" for that, without the field; that is existing behavior and was left alone.
- I stopped a slow mutation run midway and it left one mutated line in `linkModel.ts`. The unit tests failed at once, the line was restored, and the next full mutation run confirmed every original line is present exactly once.
- Not caused by this change: the browser step `focus lap: a light laps the border of every text box on every page` fails with and without the links scenario (it expects `rgb(185, 255, 106)` in a gradient the browser now reports in `color(srgb …)`). The gauntlet leaves that one step out so the rest of the serial story runs.

## After the first run on the owner's own admin

- With the owner's real rules the Link dialog opened partly off screen: one-line descriptions that do not fit widened the column the dialog is centered in (measured 2685 px in a 1024 px window). The sandbox rules had short descriptions, so the story did not show it.
- RED: the links scenario now gives rule A a long description and checks, in a 600 px window, that the dialog stays on screen. Against the unfixed build it failed (right edge at 978 px).
- Fix: `contain: inline-size` on `.link-pick-list` in `shell.css`.
- GREEN: browser story 18 passed (the story has gained steps from other work since the 16 above). The other gauntlet layers were not rerun for this one CSS line.
- Checked by hand on the owner's admin before the fix: `[[wcag-contrast]]` in `outline-badges` is a link and opens that rule; the Link button and its list are there. No link was made in the owner's rules.

## Not done here

- The owner's own ax-admin on port 58784 still runs the previous build.
- Nothing was committed.
