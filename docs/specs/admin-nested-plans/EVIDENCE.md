# EVIDENCE: plans nested under their spec in the Specs & plans list (ax-admin)

Spec: `docs/specs/admin-nested-plans/SPEC.md`, approved by Gary Wenneker on 2026-11-28 ("yes").
Tier 2. Run on 2026-11-28, macOS, node v26.13.1, ax 10.1.2.

## Source state

Base commit `5c5aadf47de1ec399dce36b779dbd5add450e868` on `fix/review-wave0-shared-helpers`, with an
uncommitted working tree (this work and earlier work by others). Nothing was committed. The files of
this change, as hashed by the gauntlet:

```
816e859c2b58c5f0a2ff3392181d664b54895f8dad51aa3730a3b1765a944501  crates/ax-admin/web-ui/src/specModel.ts
ba9920253aa4e7c6f386d5bb21dc8cb2444093963825240b781e535d48cc91c7  crates/ax-admin/web-ui/src/specModel.test.ts
d253c5cd464b03466991529ee919b429a4a13eb85e8ed929e5bce5aa6d09edc6  crates/ax-admin/web-ui/src/pages/specs.tsx
4eac0c6f870b7f2411bdc342850013caeabc892202d11a62cb73ddc99d161882  crates/ax-admin/web-ui/src/styles/shell.css
3e208c2a4e4f5fe285d8c1ef240d25847566e49c5167853ddd2d9075c14893bc  crates/ax-admin/web-ui/e2e/admin.spec.ts
0d3330273b70b4a9e0781fff448f0226abb6ff5904e6dd007bc6515581f27e54  tools/ax-admin-e2e.sh
5ecb98e086feaaf71582da816bb16c6687965eea408652163f6b80f05066f844  site/src/content/docs/guides/remote-admin.md
```

## How to rerun

```bash
tools/gauntlet-admin-nested-plans.sh target-dev/release/ax --mutation
```

Without `--mutation` it runs every layer and the 18 model mutants (about 3 minutes). With it, also the
14 page mutants (about 15 more minutes). Run it on a quiet machine: see "What failed along the way".

## Results

Two runs on the same sources (the hashes above): the gauntlet for every layer and the model mutants,
and `python3 tools/admin_nested_plans_mutants.py target-dev/release/ax target-dev/debug/ax-admin` for
the page mutants. They are separate because the gauntlet's own mutant layer stopped on a mutant that
did not compile (below); only the mutant script changed in between.

| Layer | Command (inside the gauntlet) | Result |
|---|---|---|
| Unit tests | `npm test` in `crates/ax-admin/web-ui` | 214 tests, 214 pass, 0 fail (10 in `specModel.test.ts`, 6 of them new) |
| Suite health | `specModel.test.ts` with `--test-randomize`, seeds 1, 2, 3 | 10 pass, 0 fail, three times |
| Types | `npx tsc`; `npx tsc -p tsconfig.tools.json` | application: 0 errors. Tools config: 2 errors, both in `exclusionsModel.test.ts`, which had them before; a negative control shows the filter lets another file's error through |
| Awaited assertions | grep gate on `e2e/*.spec.ts` | none floating; control found one in a sample |
| M4 theme tokens | grep gate on the new CSS block | no hardcoded color in 12 rules; control found one in a sample. This gate checks color literals only, not the badge shape; the shape is asserted in the browser story |
| M5 encoding | BOM and `iconv` check | 10 files UTF-8 without BOM |
| Production build | `cargo build -p ax-admin` (runs `tsc` and `vite build`, embeds the UI) | exit 0 |
| Real execution | browser story against a real headless ax and a real ax-admin, port 7099 | 18 passed, 0 failed (the "focus lap" step left out, see below) |
| Mutation, model | 18 hand-written mutants against the unit tests | 18 of 18 killed |
| Mutation, page | 14 hand-written mutants, each with a rebuild and the browser story | 14 of 14 killed |

## Scenarios to tests

| Scenario | Test |
|---|---|
| N1 plans are rows under their spec | unit "N1: plans are rows directly after their spec"; browser step "nested plans" (order, `2 plans` badge, no chevron on a spec without plans) |
| N2 collapse and expand, remembered | unit "N2: a collapsed spec keeps its row"; browser step (chevron, reload) |
| N3 open a plan | unit "N3, N6, N9: a page item names a spec, or a spec and one of its plans"; browser step (selection, title, Plan badge, latest text, no Edit, no Approve, address) |
| N4 plan history | browser step (two revisions newest first, Read on v1, the not-the-latest note) |
| N5 back to the spec | browser step (header link; Edit is there on the spec, so its absence on the plan is not vacuous) |
| N6 deep link | unit "N6: the spec whose plan is open is expanded"; browser step (collapsed spec, plan address, reload) |
| N7 filter finds a plan | unit "N7: the filter matches plans"; browser step |
| N8 keyboard | browser step (ArrowLeft, ArrowRight, Enter) |
| N9 unknown plan | unit (eight items that name nothing); browser step (nothing selected, empty state) |
| State filter | unit "the state filter works on the spec and takes its plans along" |

RED was observed for each: the six unit tests failed on stubs that throw (a weaker RED than an
assertion; the 18 model mutants cover that gap), and the browser step failed at N1 against the admin
build from before the change, with the seeded specs present.

## Must not

| # | Evidence |
|---|---|
| M1 no Rust, `ax_specs`, CLI or Command Center change | No file under `crates/*/src/*.rs`, `crates/ax-web` or `crates/ax-cli` was edited for this work. `git diff --stat` cannot show this alone, because the tree already held other uncommitted changes there; **unverified by a tool**, stated from the edit history of this session |
| M2 spec behavior stays | Spec read view and history were moved into two shared components (`ReadRevision`, `Timeline`) without changing their markup. Covered only by the browser step where it opens a spec and sees Edit; the existing story has no step for spec Read, Since approval, Approve or Import, so those are **not covered by a test** |
| M3 tests not weakened | Only additions to `specModel.test.ts` and `admin.spec.ts`; one import line in the unit test file was extended |
| M4 badge style | Browser step: the `2 plans` and status badges each have one `.badge-icon` and computed `border-radius: 0px` |
| M5 English, no dependency, UTF-8 | UI text is English. `package.json` and the lockfile differ from HEAD, but from work before this change; this work did not edit them |
| M6 no commit, push or deploy | None made |

## Amendments after approval (not yet seen by the owner)

Recorded at the bottom of the SPEC as A1 to A3:

- **A1** a spec that the filter holds open has its chevron switched off (review finding R1-1).
- **A2** collapsing a spec while one of its plans is open opens the spec itself.
- **A3** the gauntlet leaves the "focus lap" step out of the gate and reports it separately.

## Review rounds

| Round | Skills (status) | Findings | Fixed |
|---|---|---|---|
| 1 | `old-coder` usable; `react-review` empty; `typescript-review` empty (both returned metadata without a body over MCP), so the generic checklist was used | 2 (1 minor behavioral, 1 minor style) | R1-1 the chevron of a spec held open by the filter looked clickable and did nothing: RED unit assertion, then `locked` on the row and `aria-disabled` on the button. R1-2 `selection.spec?.id ?? ''` in a callback: the open spec and plan are named once |
| 2 | same | 0 | none |

The review was done by the author of the change, against a generic checklist. No independent reviewer
and no stack review skill took part.

## What failed along the way

- **"focus lap: a light laps the border of every text box"** fails at its F6 check (`rgb(185, 255, 106)`
  expected in the gradient, the browser reports `color(srgb ...)`). It fails the same way in a run without
  the nested plans step. This change does not touch that code. Not fixed here.
- **"A6, E9"** (Connections dialog) failed in four runs, on a focus or status check, while other builds
  kept the machine at a load average of 40 to 67. On a quiet machine the full story passed in four runs
  out of four. Treated as load-related; not investigated further. The page mutant runner reruns a story
  whose earlier step failed, three times at most.
- **My own browser step** failed once in six runs: it pressed ArrowLeft before the click before it had
  opened the plan. It now waits for the plan to be open. Six runs out of six passed after that.
- **One page mutant did not compile** (`if (false)` broke type narrowing), which stopped the gauntlet's
  mutant layer after 7 kills. The mutant was rewritten to compile and is killed.
- The click on the switched-off chevron is forced in the test, because the test tool does not click an
  `aria-disabled` control; a person can.

## Known limits

- No coverage tool and no property tests: the admin UI has neither, and adding one is a dependency. The
  mutants stand in.
- A plan cannot be edited or approved in the admin (D5).
- If the open document is filtered out of the list, no row is in the Tab order until the filter changes.
  The list behaved like this before for specs; not changed here.
- The owner's ax-admin on port 58784 still runs the build from before this change.
