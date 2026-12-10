# Agent run in a named workspace

Status: draft

## Why

A delivery can be read back and rebuilt (`ax delivery`). To do the same task again, an agent has to
start from the delivery's base commit in a folder of its own, away from the project's working tree
and from the folder of the first run. `ax agent run` only ran in the project folder or in a run
worktree at the project's head that ax removes afterwards.

## What

`ax agent run <id> --workspace DIR [--base COMMIT] [--context latest|none]`.

- `DIR` becomes a Git worktree of the project at `COMMIT` (the project's head without `--base`).
  It is the caller's: the run never removes it and `prune` does not touch it.
- `DIR` must be new or empty, `COMMIT` must resolve to a commit of this repository, the path is
  made absolute, and the project must be a Git repository. Otherwise the run ends `failed` with
  `blocked: <reason>` and nothing is written to `DIR`.
- `--context latest` (default) gives the run the ax context built today. `--context none` gives it
  the prompt alone.
- The options apply to a run executed in this process; with `--no-wait` they are refused.
- Every other rule of a run stays: the module gate, the role check, budgets, restrictions the
  runtime cannot enforce, the audit trail.

## Not in this draft

- `--context original`: the policy and memory as they were when a past turn ran. ax records no
  snapshot of the context a turn was given, so it cannot be rebuilt. `ax run replay --mode
  original` covers this for a run of the orchestrator, which does store its snapshot.
- Linking the run to a session of the delivery it repeats.
- The same options over remote MCP (`runStart`).

## Cost

A run starts the agent's runtime. It is billed by that runtime per run. A caller that repeats
deliveries in a loop pays for each one; ax starts nothing by itself.
