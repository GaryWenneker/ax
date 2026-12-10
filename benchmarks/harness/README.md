# ax-bench

Runs a coding agent **with ax** on two public benchmarks, next to the same
agent without ax:

| Benchmark | Framework | Adapter module |
|---|---|---|
| [Terminal-Bench 2.1](https://github.com/harbor-framework/terminal-bench-2-1) | [Harbor](https://github.com/harbor-framework/harbor) | `ax_bench.harbor_agents` |
| [DeepSWE v1.1](https://github.com/datacurve-ai/deep-swe) | [Pier](https://github.com/datacurve-ai/pier) (a Harbor fork) | `ax_bench.pier_agents` |

ax is a context layer, not an agent loop: it has no loop that edits files and
runs commands on its own. So ax takes part as *host agent + ax*. Each adapter
is the framework's stock agent with ax added, and the comparison that says
something about ax is the pair "stock agent" against "stock agent + ax" on the
same model, agent version and settings.

| Class | Host agent | How ax reaches the agent |
|---|---|---|
| `ClaudeCodeAx` | Claude Code | ax MCP server, ax's Claude Code hooks, `.claude/` instruction files |
| `CodexAx` | Codex CLI | ax MCP server |
| `MiniSweAgentAx` | mini-swe-agent (shell only) | `ax` CLI on PATH and a short preamble before the task text |

`CodexAx` is covered by the unit tests only as far as its name; `ClaudeCodeAx`
and `MiniSweAgentAx` are tested against both frameworks with a recording
sandbox. No class has run a real benchmark task yet (see "State").

## What the adapter does in a trial

1. **Install phase** (outside the agent's time budget, like the agent's own
   install): the stock agent, then the pinned headless ax through ax's own
   `install-slim.sh` from the release tag, with its SHA256SUMS check. A failed
   ax install fails the trial setup, so no trial runs without ax unnoticed.
2. **Start of the run** (inside the agent's time budget): `ax init
   --non-interactive --clean` in the task's working directory. The files ax
   writes are put in `.git/info/exclude`, tracked files ax appended to are
   marked skip-worktree, and ax's git hooks are removed, so the task's own
   `git status`, `git add -A` and commits never contain anything from ax.
   Telemetry is switched off. This step cannot fail the trial; its output is
   in `<agent logs>/ax-setup.log`, ending in `ax-bench: index=ok|failed git=0|1`.
3. **Run**: the stock agent's own `run`. With MCP the task text is passed on
   unchanged. ax needs no network while the agent works, so tasks with
   `allow_internet = false` and Pier's per-agent allowlist work as they are.

Agent kwargs: `ax_version=2026.4.0` (default; any released version),
`ax_mode=mcp|cli`, `ax_hooks=true|false` (Claude Code only).

## Install

```bash
uv tool install harbor --with-editable .        # Terminal-Bench 2.1
uv tool install datacurve-pier --with-editable . # DeepSWE v1.1
```

Both need Docker for local runs. The module only has to be importable by the
`harbor` / `pier` process.

## Terminal-Bench 2.1

One task, to see that it works (costs a few model calls):

```bash
export ANTHROPIC_API_KEY=...
harbor run -d terminal-bench/terminal-bench-2-1 -l 1 \
  -a ax_bench.harbor_agents:ClaudeCodeAx -m anthropic/claude-opus-5-5
```

A full measurement is two runs with identical settings:

```bash
harbor run -d terminal-bench/terminal-bench-2-1 -k 5 -n 4 \
  -a claude-code -m anthropic/claude-opus-5-5                           # baseline
harbor run -d terminal-bench/terminal-bench-2-1 -k 5 -n 4 \
  -a ax_bench.harbor_agents:ClaudeCodeAx -m anthropic/claude-opus-5-5   # with ax
```

Leaderboard rules (`leaderboard/SUBMIT.md` in the benchmark repository, read
2026-12-10): the pinned dataset unmodified, at least 5 trials for every task,
no timeout or resource overrides, jobs uploaded publicly to the Harbor hub
(`--upload --public`), an ATIF trajectory for every rewarded trial, and
display name, organisation and links for agent and model. **Community
submissions are closed at the moment; only runs by the maintainers are
added.** A run made with this adapter follows those rules (the trajectory is
the stock agent's), so it can be submitted when submissions reopen, or shown
to the maintainers.

## DeepSWE v1.1

```bash
git clone https://github.com/datacurve-ai/deep-swe
export ANTHROPIC_API_KEY=...

# one task
pier run -p deep-swe/tasks -l 1 --sample-seed 0 \
  --agent-import-path ax_bench.pier_agents:MiniSweAgentAx -m anthropic/claude-opus-5-5

# full measurement: baseline and with ax
pier run -p deep-swe/tasks --agent mini-swe-agent -m anthropic/claude-opus-5-5
pier run -p deep-swe/tasks \
  --agent-import-path ax_bench.pier_agents:MiniSweAgentAx -m anthropic/claude-opus-5-5
```

v1.1 grades in a separate verifier environment and needs Pier newer than
0.3.0. The public leaderboard lists models, all run by the benchmark's makers
with mini-swe-agent on Modal; it has no column for a harness and no published
way to submit one. `MiniSweAgentAx` is that reference harness plus ax, so its
score is directly comparable with the published score of the same model.
`ClaudeCodeAx` against Pier's `claude-code` is the second useful pair.

## State

- Unit tests: `scripts/test.sh` runs them against Harbor 0.28.0 and Pier 0.3.1,
  each in its own virtualenv. `AX_BENCH_TEST_BIN=<dir with ax>` also runs the
  prepare step with a real ax binary (done with ax 2026.4.0 on linux-x64).
- `ClaudeCodeAx` has run one real task on each benchmark (2026-12-10, ax
  2026.4.0, Claude Opus 5.5, arm64 Mac with emulated amd64 containers):
  Terminal-Bench 2.1 `write-compressor` and DeepSWE v1.1
  `abs-module-cache-flags`, each next to the stock agent. Install, index, MCP
  registration and trajectory worked; on DeepSWE the patch of the ax run
  touched the same files as the baseline and nothing written by ax. One trial
  per arm says nothing about scores.
- `MiniSweAgentAx` and `CodexAx` have not run a real task.

## Known limits

- **Use an x64 Linux host or a cloud sandbox for real measurements.** The
  task images are amd64. Under emulation on an arm64 Mac the Terminal-Bench
  verifier and mini-swe-agent crashed with segmentation faults, so rewards
  from such a machine are not usable.
- **The ax install counts toward the framework's agent-setup limit.** Under
  emulation the stock Claude Code install took 315 s and ax another 126 s,
  past Harbor's 360 s. The trial above needed
  `--agent-setup-timeout-multiplier 2`, which a leaderboard run may not use.
  On x64 the install is a single download.
- **A working directory that is not a git repository gets ax's files in plain
  sight** (`.ax/`, `.claude/`, `AGENTS.md`, `.mcp.json` and others). Most
  Terminal-Bench tasks are like that. A verifier that inspects the directory
  listing could be affected.
- In the two trials the agent called ax only for `ax_preflight` and
  `ax_status`; it did not use the graph tools. Whether and when an agent
  reaches for them is part of what a full measurement would show.
