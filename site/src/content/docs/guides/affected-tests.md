---
title: Affected Tests in CI
description: Run only the tests a change actually touches.
---

`ax affected` traces import dependencies transitively to find which test files are affected by a set of changed source files — so CI can run only the relevant tests.

![ax affected](/screenshots/cli-run-affected.png)

For symbol-level test-function impact (via `Covers` edges in the graph), use `ax test-impact --base main`. See [`ax test-impact`](/reference/cli/#ax-test-impact).

![ax test-impact](/screenshots/cli-run-test-impact.png)

For a full quality gate without a dashboard (index → TIA → run impacted tests via cargo/pytest/jest/vitest/go → policy), use:

![ax callers: who calls a function, without a grep sweep](/screenshots/cli-callers.png)

```bash
ax ship --ci
```

```bash
ax affected src/utils.ts src/api.ts          # pass files as arguments
git diff --name-only | ax affected --stdin    # pipe from git diff
ax affected src/auth.ts --filter "e2e/*"      # custom test-file pattern
ax affected --base main --stdin               # compare against base branch
```

## Options

| Option | Description | Default |
|---|---|---|
| `--stdin` | Read the file list from stdin | `false` |
| `--base <branch>` | Git base ref for diff-based file list | — |
| `-d, --depth <n>` | Max dependency traversal depth | `5` |
| `-f, --filter <glob>` | Custom glob to identify test files | auto-detect |
| `-j, --json` | Output as JSON | `false` |
| `-q, --quiet` | Output file paths only | `false` |

Without `--filter`, a file counts as a test when it sits under a `test/`, `tests/` or `__tests__/` directory, when its name matches `*_test.*`, `*.test.*` or `*.spec.*`, or when it is a Python `test_*.py` file. The indexer uses the same rule to mark test functions. A changed file that is itself a test file is reported as affected, so editing only a test still runs it.

![ax test-impact --help](/screenshots/cli-help-test-impact.png)

## GitHub Action

On GitHub, one step does it all. The action installs ax, indexes the checkout, runs `ax ship --ci` against the base branch of the pull request, and takes what it added to the checkout away again. The step fails when the gate fails.

![The gate step in the log of a job](/screenshots/cli-action-gate.png)

```yaml
name: ax-gate
on:
  pull_request:
permissions:
  contents: read
jobs:
  gate:
    runs-on: ubuntu-latest
    steps:
      - uses: actions/checkout@v4
      - id: gate
        uses: GaryWenneker/ax@main
        with:
          affected-command: npx vitest run
```

The gate runs the tests it can tie to a changed function, so set up the toolchain and the dependencies of your tests before the step. `affected-command` is optional: it gets the test files that reach a changed file through their imports as arguments, and the step fails when that command fails. The job summary shows each step of the gate.

![The job summary the step writes](/screenshots/cli-action-summary.png)

| Input | What it sets | Default |
|---|---|---|
| `base` | Branch or commit to compare with | the base branch of the pull request, else the default branch |
| `path` | Folder of the checkout to gate; it has to be the root of a repository | `.` |
| `affected-command` | A command that gets the affected test files as arguments | the files are listed, not run |
| `version` | The ax release to install | the latest release |
| `verify` | Signature check of the release by the installer: `auto`, `require` or `off` | `auto` |
| `cleanup` | Remove what ax added to the checkout when the step ends | `true` |
| `ax-bin` | Path of an ax program to use instead of installing a release | — |
| `github-token` | Token for finding the release and checking its signature | the token of the job |

| Output | What it holds |
|---|---|
| `passed` | `true` or `false`: the result of the gate |
| `report` | Path of the gate's JSON report on the runner |
| `affected-tests` | The affected test files, one per line |
| `affected-count` | How many there are |
| `affected-passed` | `true` or `false` when `affected-command` ran, else empty |
| `base` | The ref the checked-out commit was compared with |
| `ax-version` | The version of ax that ran |

The step runs on Linux and macOS runners. It installs the latest release of ax and needs one newer than 2026.13.14: an older release selects no tests in a project that is one repository, and the step refuses it. It fetches the base branch and the history it shares with the checked-out commit itself, so the default `actions/checkout` is enough. Pin `@main` to a release tag or a commit when the action must not change under you.

![The outputs of the step](/screenshots/cli-action-outputs.png)

## CI / hook example

Prefer `ax ship --ci` when you want the full gate. Workflow snippets:

![ax ship --help](/screenshots/cli-help-ship.png)

- [GitHub Actions](https://github.com/GaryWenneker/ax/blob/main/docs/examples/github-actions-ship.yml)
- [GitLab CI](https://github.com/GaryWenneker/ax/blob/main/docs/examples/gitlab-ci-ship.yml)
- [Azure Pipelines](https://github.com/GaryWenneker/ax/blob/main/docs/examples/azure-pipelines-ship.yml)

Or run only affected test files:

![ax path](/screenshots/cli-run-path.png)

```bash
#!/usr/bin/env bash
AFFECTED=$(git diff --name-only HEAD | ax affected --stdin --quiet)
if [ -n "$AFFECTED" ]; then
  npx vitest run $AFFECTED
fi
```
