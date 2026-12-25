# Evidence: Phase 5, reach

Built on 2026-12-24 and 2026-12-25 in a cloud sandbox. This note says what the spec asked, what is there, what was measured and what is not shown.

The owner's last word before this phase was "jij neemt mijn beslissingen." (you take my decisions), 2026-12-24, in answer to the open decisions of Phase 3. The assistant went on with the last phase of the approved spec on that word (decision 5, the order of the phases, as proposed). The section "Decisions taken for the owner" lists what was decided. Each is the owner's to reverse.

Nothing is published. No package was sent to a store, the action is not listed in the GitHub Marketplace, and no release was cut. Each of those is the owner's step; the last section lists them.

## What the spec asked and what is there

| The spec | What is there |
|---|---|
| A plugin manifest for Claude Code's plugin store, which installs the released binary and runs `ax install` for that agent. | `packaging/claude-code-plugin/` (manifest, icon, one skill, README), listed by `.claude-plugin/marketplace.json` as marketplace `getax`. `claude plugin marketplace add GaryWenneker/ax --sparse .claude-plugin packaging/claude-code-plugin`, `claude plugin install ax@getax`, then `/ax:setup`. |
| A Codex plugin, the same. | `packaging/codex-plugin/`, listed by `.agents/plugins/marketplace.json`. `codex plugin marketplace add GaryWenneker/ax --sparse .agents/plugins --sparse packaging/codex-plugin`, then `codex plugin add ax@getax`. |
| A Gemini CLI extension, the same. | `gemini-extension.json` and `commands/ax/setup.toml` in the root of the repository, where Gemini CLI reads them, with `packaging/gemini-extension/CONTEXT.md`. `gemini extensions install https://github.com/GaryWenneker/ax`, then `/ax:setup`. |
| A winget package beside Chocolatey. | The manifest of `GaryWenneker.ax` as templates in `packaging/winget/`, `scripts/winget_prepare.py`, and `.github/workflows/winget.yml`, which the Release workflow calls after it publishes. |
| A GitHub Action that runs `ax ship --ci` and the affected tests. | `action.yml` in the root (`uses: GaryWenneker/ax@main`) and the script it runs, `packaging/github-action/gate.sh`. |
| The measure: installs per channel. | No figure: no channel is published. See "Measured". |

## Found on the way: the gate passed without running a test

Building the action meant running `ax ship --ci` on a pull request in a fresh checkout. On a project that is one git repository it passed a change that breaks a function a test covers, and ran no test. Five defects, each fixed with a test:

| Defect | What it did | The fix |
|---|---|---|
| The gate wrote every changed path with the name of the checkout's folder in front: `calc/src/price.rs`. The index stores `src/price.rs`. | No code matched, no test was selected, the gate passed. | The path is written as the index stores it (`crates/ax-ship/src/git_root.rs`). |
| For a repository more than one folder below the workspace (`git_roots = ["services/calc"]`) it wrote `calc/src/price.rs`; the index stores `services/calc/src/price.rs`. | The same. | The repository's whole folder path goes in front. |
| Rust tests ran as `cargo test -- --exact <name>` with the bare name of the test. A test in a module has a path (`price_test::tax_is_a_fifth`). | cargo ran 0 tests and exited 0. | The names are filters (`crates/ax-ship/src/runners.rs`). A filter may run a few more tests, never none. |
| The test runner inherited stdout. | Its report stood in front of the JSON of `ax ship --ci`. | The runner reports on stderr. |
| A failing gate ended the process itself. With stdout in a pipe or a file, ax copies it through a pipe of its own. | The process was often gone before the report was copied: a failing gate printed nothing. | The gate returns and sets the exit status (`crates/ax-cli/src/commands/ship.rs`), as `ax policy guard` does. |

One pull request that changes `with_tax` so that its test `tax_is_a_fifth` fails, gated by the published release and by this branch:

| | Release 2026.13.14 | This branch |
|---|---|---|
| Changed file in the report | `calc/src/price.rs` | `src/price.rs` |
| Impacted tests | 0 | 1 |
| Tests step | passed: "Skipped — no impacted tests" | failed: "1 test(s) failed" |
| Gate | passed, exit 0 | failed, exit 1 |

The lost report, on the same pull request with stdout in a file:

| | Before the fix | After |
|---|---|---|
| `ax ship --ci` run directly | 5 of 12 runs printed 0 bytes | 20 of 20 printed the report (1,709 bytes) |
| Through the action's script, six at a time | 12 of 18 runs had no report | 18 of 18 had it |

Two other commands end the process themselves (`read-guard` and `upgrade`). Neither has an MCP twin, so their output does not go through that pipe.

The line that puts the folder name in front of every changed path is in the first version of `git_root.rs` (2026-07-12). Only release 2026.13.14 was run; which older releases behave the same, and which projects were gated by them, was not examined.

## The action

`uses: GaryWenneker/ax@main` is one step. It:

1. installs ax into the step's own folder with the repository's `install-slim.sh` (the release's checksum is checked, and its signature when the runner can), or takes the program the input `ax-bin` names;
2. fetches the base branch and the history it shares with the checked-out commit, so the default `actions/checkout` is enough;
3. runs `ax init`, or a full index when the project already has one, and tells the gate which base to compare with;
4. runs `ax ship --ci`, which runs the tests it can tie to a changed function;
5. runs `ax affected` and, with the input `affected-command`, hands the affected test files to the project's own runner;
6. writes the gate's steps to the job summary and seven outputs (`passed`, `report`, `affected-tests`, `affected-count`, `affected-passed`, `base`, `ax-version`);
7. takes away what `ax init` added to the checkout and restores the tracked files it changed.

The step fails when the gate fails or the `affected-command` fails. It stops with a message of its own, and exit code 2, when:

- the gate compared nothing: its report has to name the commit the step asked for. Without a base ref the gate skips the comparison and passes; that is documented behaviour of `ax ship`, and no gate for a pull request.
- the installed release is 2026.13.14 or older, or its report shows the first defect above, whatever version it names;
- the base is not in the checkout and cannot be fetched, the folder is inside a repository instead of its root, the runner is Windows, or the installed program does not run.

The action's token goes to the installer and to nothing else. The gate runs the project's tests, which is code of the pull request.

What a job downloads for an action is the repository's archive at that ref. The website's pictures are left out of it with `export-ignore`, which brings a locally made archive of the tree from 136,714,437 bytes to 36,556,570.

## The agent packages

Each package holds no program, no MCP server entry and no hook: `ax install` writes those for its agent, and a second copy in the package would drift from it. A package carries one setup text. It looks for ax, installs the release with the official installer when ax is missing, runs `ax install --yes --target <agent>`, and offers to index the current project. It tells the user what each changing step does and goes on when they agree.

`scripts/set-version.py` stamps the three manifests with every release, and `scripts/test_agent_plugins.py` holds them to the version of ax.

Gemini CLI installs a GitHub repository from its latest release. The manifest is in no release yet, so `gemini extensions install` works from the first release whose tag holds it. Gemini CLI loads the context file a manifest names; this one names a short file of its own, so the `GEMINI.md` of this repository is not loaded into a user's sessions.

### What an install from GitHub downloads

Measured after the push, at the branch, each agent's own tool in a throwaway home. The times include starting the tool.

| Agent | Command | On disk | Time |
|---|---|---|---|
| Claude Code 2.1.358 | `claude plugin marketplace add` of the repository | 329 MB: a clone of the whole repository, without history | 10.8 s |
| | the same with `--sparse .claude-plugin packaging/claude-code-plugin` | 1.9 MB, 32 files | 1.3 s |
| Codex 0.180.0 | `codex plugin marketplace add` of the repository | 636 MB: a clone with all history | 3 min 3 s |
| | the same with `--sparse .agents/plugins --sparse packaging/codex-plugin` | 8.9 MB, 32 files | 9.5 s |
| Gemini CLI 0.74.1 | `gemini extensions install` with `--ref` | 329 MB: a clone of the whole repository, without history | 20.7 s |

The first measurement was of the commands the docs gave at that moment, which cloned the whole repository. The docs now give the `--sparse` commands, and `scripts/test_agent_plugins.py` holds every page to them and checks that the folders they name hold the marketplace file and its plugin. After the sparse add, `claude plugin install ax@getax` and `codex plugin add ax@getax` each installed the plugin with its setup skill.

Gemini CLI has no such option. With `--ref` it clones. Without one it takes the latest release: its code picks a release asset only when a name starts with the platform, which none of the 40 assets of v2026.13.14 does, so it takes the source archive. Run against that release it downloaded and stopped at `Configuration file not found`, because the release has no manifest. An install from a release that holds one is not shown. The extension installed from the branch was enabled, and `gemini extensions list` names one context file, `packaging/gemini-extension/CONTEXT.md`. GitHub's own source archive of the branch is 36.6 MB, against 136.6 MB for `main`: it honours the `export-ignore` line and holds none of the 797 pictures.

## winget

The manifest is one package, `GaryWenneker.ax`: the release zip for x64 and arm64 with `ax.exe` as a portable program. The Windows zip stores its entry as `ax-slim-win32-x64\ax.exe`, with a backslash; the manifest names it that way.

The workflow stamps the manifest for a published release, runs `winget validate`, installs the package on a Windows runner, runs `ax version`, uninstalls it, and only then sends it to `microsoft/winget-pkgs` with `wingetcreate`. Without the secret `WINGET_TOKEN` it skips the last step with a warning, so a release is not held up.

The manifest declares schema 1.10.0, the newest one the winget of GitHub's Windows runners (1.11.510) knows. It uses no later field.

The install line is not on the website or in the README: `winget install GaryWenneker.ax` fails until Microsoft has accepted a first manifest.

## Measured

| What | Figure |
|---|---|
| Installs per channel (the spec's measure) | None. Before: no such channel existed. After: none is published. |
| The gate on a pull request that breaks a covered function | Release 2026.13.14 passes it and runs no test; this branch fails it. Table above. |
| A failing gate that prints its report | 7 of 12 before, 20 of 20 after. Table above. |
| The archive a job downloads for the action | GitHub's own archive: 136,596,241 bytes for `main`, 36,557,028 bytes for the branch. Made locally with `git archive`: 136.7 MB before, 36.6 MB after. |
| What adding a package from GitHub downloads | Claude Code 329 MB, with the documented `--sparse` 1.9 MB. Codex 636 MB, with `--sparse` 8.9 MB. Gemini CLI at a branch 329 MB. Table above. |

Every channel downloads the same release assets: the installer the agent packages and the action run, and the winget manifest, all point at the zip or tarball of the GitHub release. The download count of a release asset is therefore the sum of all channels and cannot tell them apart. A figure per channel has to come from each store.

The spec's principle that a phase is measured on real session starts has no figure here. This phase changes how ax is installed; no session start differs.

## Decisions taken for the owner

| Question | Decision | Why |
|---|---|---|
| Decision 5: the order of the phases. | As proposed: Phase 5 last. | The proposal held. |
| Does the assistant publish anything? | No. | A store submission, a Marketplace listing and a release go out under the owner's name. |
| Fix the gate here, or report it? | Fixed, in commits of their own. | The action would have passed every pull request without running a test. |
| What does the action do with a release that has the defect? | It refuses it. | A gate that passes without running tests is worse than none. Until the next release the action therefore stops with that message. |
| "Runs `ax ship --ci` and the affected tests": which tests? | The gate runs the tests it ties to a changed function. `affected-command` runs the affected test files with the project's own runner; without it they are an output. | `ax affected` names files; only the project knows how to run them. |
| A `--base` option for `ax ship`? | Not added. The action writes the base into the project's ship settings for the run and takes it out again. | The setting exists. A new option needs its MCP twin and its docs. |
| Windows runners? | Refused with a message. | It needs the PowerShell installer and a second script. |
| Where do the packages live? | In this repository. | One release stamps them. The cost: without `--sparse`, adding the marketplace clones the repository, so the docs give the sparse commands. A small repository of its own is the alternative. |
| Do the packages carry hooks or an MCP entry? | No. | `ax install` writes them; two copies would differ. |
| The Gemini extension in the root of the repository? | Yes. | Gemini CLI reads the root of what it installs. |
| One winget package or two? | One, headless ax. | The spec asks for one. AX Admin can follow the same way once the first is accepted. |
| winget on the website now? | No. | The line would fail for a reader today. |
| Do the new workflows run on pull requests? | Yes, for changes to their own files, and they send nothing. | Otherwise their first run is a release. |
| Leave the website's pictures out of GitHub's archives? | Yes. | 100 MB in every download of the action. A clone is not affected. |
| The reference in the docs. | `GaryWenneker/ax@main`. | No release tag holds `action.yml` yet. |
| Tell the channels apart with an identifier in the download? | No. | It would be telemetry. |
| Which schema does the winget manifest declare? | 1.10.0, not the newest. | The runner's `winget validate` warns on a later one and ends with a non-zero status. The manifest needs nothing newer. |
| The secret scanner's finding on a test line. | The line is reworded in the commit that added it, and the branch pushed again with rewritten commits. | A later commit leaves the line in the pull request's history, and the check red. No secret is involved, and nobody else had pushed to the branch. |

## Checks that were run

- `cargo fmt --all --check` and `cargo clippy -p ax-ship -p ax-cli --all-targets --locked -- -D warnings`: clean.
- `ax-ship`: 34 tests pass. Six are new for the changed paths and one for the cargo filter.
- `crates/ax-cli/tests/ship_gate.rs`: four end-to-end tests run the real `ax init` and `ax ship --ci` on a small crate, as one repository and as a repository two folders deep.
- `crates/ax-cli/tests/github_action.rs`: twelve tests run the action's script as a runner does, on a shallow, detached checkout of a pull request.
- The other test programs that exercise the gate pass: `hooks_without_ax` (3) and `git_hook_safety` (3) of `ax-cli`, and `leaks` (1) of `ax-mcp`.
- The token test was seen failing with the protection removed, and passing with it back.
- The action's install path, once, against the published release: the installer downloaded 2026.13.14 for linux-x64 into the step's folder and checked its checksum; the step then refused the release, as it should. With that check bypassed, the second check refused it from its report.
- All 38 test files in `scripts/` pass, among them the new `test_agent_plugins.py` (18 tests) and `test_winget_prepare.py` (9), and the workflow contract test.
- The site's test suite: 165 tests, 163 pass, 2 skipped, none fail. The five new terminal pictures were made with the capture script and each was looked at.
- Each package with its agent's own tool, in a throwaway home, on the committed files: `claude plugin validate --strict --profile directory` (Claude Code 2.1.358) passes for the plugin and the marketplace file; `gemini extensions validate` (0.74.1) passes; `codex plugin marketplace add` and `codex plugin add ax@getax` (0.180.0) install the plugin.
- The stamped winget manifest of v2026.13.14 validates against Microsoft's 1.10.0 schemas, and the header of each file equals the `$id` of its schema, which is what the runner's client compares.
- Each package from GitHub at the pushed branch, with its agent's own tool in a throwaway home: the marketplace was added and the plugin installed for Claude Code and Codex, and the extension was installed and enabled for Gemini CLI.
- `scripts/set-version.py` stamped a version on the three manifests and back.

Not run here: the whole test suites of `ax-cli`, `ax-mcp` and the workspace, and the site build. The CI workflow runs the suites on Linux, Windows and macOS, and it starts only by hand: a pull request does not start it.

## The first run on GitHub's runners

The pull request's own checks ran once before this section was written.

| Check | What it showed | What followed |
|---|---|---|
| `gate-action` on Linux (Ubuntu 26.04) and macOS (arm64) | Passed. The action installed release 2026.13.14 into the step's folder, the installer checked the GitHub attestation of the release with the job's token, and the step refused the release with its message. That is the expected end until a newer release exists. | Nothing. |
| `winget`, job `manifest`, on Windows | Failed. The stamping ran. The runner's `winget validate` (1.11.510) answered "succeeded with warnings" and a non-zero status: the manifest declared schema 1.28.0, and that client knows schemas up to 1.10.0 and compares the header of a file with the schema it loads for it. | The manifest declares 1.10.0. The install test had not run yet. |
| CodeQL | Two alerts on `gate-action.yml`: it checked out a commit that a caller names and ran that checkout's script and action. | The input is gone. The workflow checks out the commit its run was started for. |
| GitGuardian | One finding, "Authentication Tuple", on a line of `scripts/test_agent_plugins.py` that compared the Codex field `authentication` with its two allowed values, `ON_INSTALL` and `ON_USE`. No secret is involved. | The line is reworded in the commit that added it. The incident stays in the GitGuardian dashboard for the owner to close as a false positive. |

CI did not run, because it starts only by hand. The steps added to it, which run the action (`uses: ./`) with the ax the branch builds, and the gate's tests on Windows and macOS run when CI is started for the branch. The pull request has the results of the runs after these fixes.

## Not built or not shown

- A gate that passes through the action's own install. Until a release holds the gate fixes, `gate-action` can only show the install and the refusal.
- The action through `uses: ./` with the ax the branch builds, and the gate's end-to-end tests on Windows and macOS, until CI has been started for the branch.
- A `winget validate` without warnings and the install test, until the pull request's checks have run again.
- The review of any store, and the safety scan and policy review of Claude Code's plugin directory.
- A project in a folder of a larger repository: `ax ship --ci` stops there with a message, and the action refuses it. A repository outside the workspace keeps its folder name as prefix; the index does not hold its files.
- A `--base` option, a Windows runner for the action, AX Admin on winget, a per-platform release asset for the Gemini extension (it would cut that download to a few kilobytes).

## Found on the way and not fixed here

- An incremental `ax sync` loses the call edges into the file it re-indexes. `ax callers with_tax` names the test after a full index, and nothing after a comment is appended to `src/price.rs` and `ax sync` runs; `ax index --force` brings it back. After such a sync the gate finds no impacted test. The action indexes in full and is not hit.
- `docs/examples/gitlab-ci-ship.yml` and `docs/examples/azure-pipelines-ship.yml` run `ax sync` and `ax ship --ci` on a checkout that has no index. With the published release both stop at `project not initialized - run ax init`.
- The test runners of the gate set no working folder. Read from the code, not run: in a workspace whose repositories lie in folders, a cargo crate without a manifest in the workspace folder cannot be tested that way.

## What the owner has to do

1. Cut the next release from a commit that holds this phase. From that release the action installs a gate that runs tests, and `gemini extensions install` finds the manifest. A release cut before this is merged has the defect: raise `LAST_RELEASE_WITHOUT_THE_FIX` in `packaging/github-action/gate.sh` to it.
2. winget: save a classic personal access token with the `public_repo` scope as the repository secret `WINGET_TOKEN`. The first release after that opens a pull request on `microsoft/winget-pkgs` from the token's account; Microsoft's CLA is signed on that pull request, and its moderators review it.
3. GitHub Marketplace: draft a release with "Publish this Action to the GitHub Marketplace" ticked. It asks for two-factor authentication and the Marketplace Developer Agreement, and shows whether the name "ax quality gate" is free.
4. Claude Code and Codex: both install from the repository as it is. A listing in either directory is a submission of the owner's.
5. Gemini CLI: the topic `gemini-cli-extension` on the repository lists the extension in its gallery.
