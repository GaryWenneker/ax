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
