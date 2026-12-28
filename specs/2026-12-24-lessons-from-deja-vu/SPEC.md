# What ax takes from deja-vu

Status: **APPROVED** by the owner on 2026-12-24 ("akkoord, begin met fase 0"). Written that day on the owner's request ("kan je … een plan opstellen om ax beter te maken?"). Phase 0 is built, except its set from the owner's own history; EVIDENCE.md has the figures and what is open. Phase 1 is built for the seven agents it names, from the published layout of their stores and not yet run on a real one; Windsurf waits for decision 2. Phases 2 to 5 are built; each has an evidence note beside this spec that says what is shown and what is not. The five open decisions at the end were not decided by the approval; their proposals hold until the owner decides.

Spec approval: obtained (owner: "akkoord, begin met fase 0").

Phase 2 is built for Claude Code, Cursor and Copilot CLI and not yet run in a real chat; Codex is left out. `EVIDENCE-phase-2.md` has what is there and what is not shown.

The request (owner, 2026-12-24): compare `vshulcz/deja-vu` with ax, run the LongMemEval and LoCoMo benchmarks for ax, and draw up a plan from what deja-vu has and ax does not.

Phase 4 is built as an opt-in catalog. The lean list is 13,967 characters against the aim of 12,000, and its replay figure (graph calls per turn) is not measured. `EVIDENCE-phase-4.md` has the figures, the decisions taken and what is not shown.

Phase 5 is built and nothing of it is published: a package for Claude Code, Codex and Gemini CLI, a winget manifest with its workflow, and a GitHub Action. Building the action showed that the quality gate passed a change without running the test that covers it; that is fixed in the same pull request. The phase's measure, installs per channel, has no figure. `EVIDENCE-phase-5.md` has the checks, the decisions taken and what the owner has to do.

Goal: ax keeps what it has that deja-vu lacks (the code graph, policy, specs, orchestration, AX Admin) and closes the five gaps where deja-vu is ahead on the one thing both do: giving an agent what earlier sessions already worked out.

This spec follows `specs/2026-12-21-session-aware-preflight`, `specs/2026-12-22-feature-handoff` and `specs/2026-12-23-long-memory`. Where a phase below needs something those specs build, it says so and adds nothing beside it.

## Current state

deja-vu was read at `ffc23fe` (v0.26.3, MIT), ax at `bc97fc1`. Nothing of deja-vu was run; its figures are its own. The ax figures were measured on 2026-12-24.

- deja-vu is an index over the session files coding agents already write. It reads 55 agents, builds no code graph, and serves the result through a CLI, hooks and one MCP tool.
- **Coverage.** ax imports chats from seven stores: Claude Code, Codex, Cursor CLI, Cursor IDE, Copilot CLI, VS Code Copilot Chat and Gemini CLI (`Vendor` in `crates/ax-usage/src/chat_sources/mod.rs`). `ax install` also connects opencode, Hermes, Antigravity, Kiro, Windsurf, Zed, Continue and JetBrains, and imports none of their chats. `specs/2026-12-23-long-memory` counted the result: 134 of the 166 registry sessions of November have no kept turn.
- **What a turn did.** The import reads only what was said; tool calls, tool output and thinking are refused by design (`site/src/content/docs/guides/import-chats.md`). deja-vu also indexes each shell command with its exit status and each span an edit replaced. From those it answers four questions ax cannot: which command fixed this error before, how is this tool run here, which session wrote this line, and what did the file hold before an agent overwrote uncommitted work.
- **After a compaction.** ax's `context-hook` writes one time to `.ax/ctx-resets.json`, so the next preflight sends rule bodies again (`crates/ax-usage/src/context_reset.rs`). It gives back nothing about the task. deja-vu captures the goal, open items, standing instructions and verification commands before the compaction and returns them once, in at most 4 KiB, with a verdict on whether the repository changed since.
- **Catalog.** deja-vu advertises one MCP tool with a `mode` argument and gives 477 tokens for it. ax advertises 41 tools by default in 24,937 characters, about 6,200 tokens by the test's estimate of four characters per token (`crates/ax-mcp/tests/catalog_payload_size.rs`, run on 2026-12-24). That is 13 characters under the test's ceiling of 24,950, which was raised twice in December. In August the same test gave 22 tools and about 1,832 tokens. The full catalog is 89 tools and 76,594 characters.
- **Benchmarks.** `scripts/memory-bench.sh` with the real datasets gives recall@5 0.9435 on LongMemEval-S (plain BM25 0.9081) and 0.5230 on LoCoMo at turn level (plain BM25 0.4407); the result is `benchmarks/memory/results/bc97fc11a888877047eb101313d36ac82331af90.json`. Four things limit what these figures say:
  - the scorer is `text_stack`, an in-memory copy of the text ranking whose constants were tuned on these two sets; it does not run `ax recall`;
  - the script builds in debug and had not finished LongMemEval-S after 15 minutes; the same test in release takes 3.5 minutes;
  - the result holds recall@k and nDCG, and other tools publish hit@k, so the figures do not compare. Counted per question with the same scorer, ax has hit@5 98.0% on LongMemEval-S, where deja-vu publishes 97.2% and plain BM25 reaches 97.0%: this set no longer tells tools apart;
  - LoCoMo categories 1 and 3 (questions that need several turns) are at 21.4% and 22.6% recall@5.
- **Reach.** deja-vu installs through Homebrew, npm, Scoop, winget and the plugin stores of Claude Code, Codex and Gemini CLI. ax has Homebrew, Chocolatey and its own install scripts.

## Principles

1. ax takes an idea, not code, and only where it serves the graph, policy or memory ax already has. A feature that only makes sense without a graph stays out.
2. What ax reads from another agent's store stays opt-in per kind. Reading tool calls is a wider reach than reading what was said, so it is off until the owner turns it on.
3. Every phase is measured on real session starts, by the rule `measure-on-real-sessions`, and reports its figure before and after.
4. A benchmark figure names its scorer and says whether the set was used for tuning.

## Phases

Each phase is its own pull request. The order is the proposed order of building.

| Phase | Delivers | Measured by |
|---|---|---|
| 0. Honest benchmarks | The benchmark runs `ax recall`, reports hit@k beside recall@k, and separates tuned from held-out figures | Figures per scorer, in EVIDENCE.md |
| 1. Chats of every connected agent | An importer for each agent `ax install` connects and the import does not read | Registry sessions with no kept turn (November: 134 of 166) |
| 2. The task survives a compaction | After a compaction the next preflight returns the task, what is open and what was decided | Prompts after a compaction that restate the task |
| 3. What a turn did | Commands with their exit status, then replaced edit spans, kept per turn, opt-in | Turns whose handoff names a check that passed |
| 4. A smaller catalog | A lean catalog that keeps the graph read surface and reaches every other tool through one dispatcher | `tools/list` characters; graph calls per turn on the replay |
| 5. Reach | ax in the plugin stores of Claude Code, Codex and Gemini CLI, and on winget | Installs per channel |

### Phase 0. Honest benchmarks

This phase comes first because every later phase is judged with it.

- `scripts/memory-bench.sh` builds with `--release`.
- The result file adds hit@1, hit@5, hit@10 and MRR per question type, so a figure can be set beside another tool's. The count exists as a throwaway test from 2026-12-24 and moves into `ax_memory::bench`.
- A second scorer, `recall`, writes each case into a temporary vault and ranks with `store::recall`: FTS weights, fusion and the vector leg. It runs on LoCoMo (1,982 questions, 2.8 MB) and on a fixed tenth of LongMemEval-S.
- The constants of `text_stack` are tuned on half of each set, chosen by a fixed seed, and the result reports the other half as `held_out`.
- LoCoMo categories 1 and 3 get their own row. They are where ranking can still gain; a change to the ranking is judged there and on the held-out half.
- A set from the owner's own history: questions about work of a past month whose answer is a known session, drawn the way `specs/2026-12-23-long-memory` drew its 24 subjects. deja-vu calls its version "day zero" and scores 36 of 100 on it; this is the set that tells tools apart.

### Phase 1. Chats of every connected agent

An agent ax is installed in and cannot read is a hole in History and in every handoff. The importers go in the order of how many sessions the owner's machines hold, counted first with `ax history coverage`.

- opencode: one SQLite database, opened read-only as the Cursor store is.
- Antigravity and Kiro: JSONL transcripts.
- Continue: one JSON document per session.
- Zed: a SQLite store with zstd-compressed threads.
- Hermes: a SQLite `state.db` per profile.
- JetBrains: chats in each IDE's `workspace/*.xml`.
- Windsurf keeps each conversation as a sealed protobuf. Reading it means unsealing another program's store, so it waits for decision 2.

Every importer follows the rules of `crates/ax-usage/src/chat_sources/safety.rs`: credential files refused by name, databases read-only and immutable, text redacted. deja-vu's `docs/ARCHITECTURE.md` lists where each store lies; the parsers are written for ax, not ported.

### Phase 2. The task survives a compaction

`specs/2026-12-22-feature-handoff` keeps one handoff record per feature. This phase gives that record to the chat that lost its context, and adds nothing beside it.

- On `PreCompact`, `context-hook` also notes the session and its feature.
- The first preflight or prompt hook after the reset returns a `<ax_recovery>` block: the request the session is on, what is open, the decisions and the owner's standing instructions of this session, from the kept turns and the `ax_session` notes. It is sent once and holds at most 4,000 characters.
- The block says whether `HEAD` moved since the capture. An assistant's conclusion is marked as reported, not verified.
- Codex, Cursor and Copilot get the same block where their hooks report a compaction.

### Phase 3. What a turn did

This phase needs decision 1. It is off by default: `history.actions` is `off`, `commands` or `edits`.

- `commands`: the importer and the stop hook keep shell commands from an allowlist of build, test and version-control tools, each on one line, with the exit status. The Claude Code stop hook already reads the transcript tail for tool results, so the reading is not new there.
  - A handoff names the checks that passed and failed, from the exit status and not from what the agent said. This is the "how it ended" of the feature handoff, verified.
  - `ax how <tool>` lists how a tool was run in this project. `ax fix <error text>` lists the command that succeeded after the same failure. Neither proposes a destructive command.
- `edits`: the path and the bytes an edit replaced are kept for 30 days.
  - `ax restore <path>` shows what an agent overwrote before a commit. It prints; it never writes the file.
  - A symbol knows the turns that changed it. deja-vu attributes a line; ax joins the span to the graph, so `ax_node` can name the sessions, decisions and corrections behind a function.

### Phase 4. A smaller catalog

The audit of 2026-08-19 found that hiding graph tools pushed agents into filesystem sweeps, so the graph read surface stays advertised.

- `AX_MCP_TOOLS=lean` advertises the turn contract, the graph read surface, memory and one tool `ax_tool` that takes a name and arguments and returns a tool's schema on request, as `ax tool <name> --schema` does in the CLI.
- The eight `ax_neural_*` tools, `ax_tool_economics`, `ax_optimization_advice`, `ax_cache_status` and `ax_cost` leave the default catalog and stay callable. Together they are 4,051 characters, 16% of the catalog.
- The eight longest descriptions (`ax_history`, `ax_preflight`, `ax_remember`, `ax_session`, `ax_artifact`, `ax_guard`, `ax_recall`, `ax_durable`) are 11,567 characters, 46% of the catalog. Each keeps its required arguments in the schema and moves the rest to the text `ax_tool` returns for it.
- The aim for the lean catalog is 12,000 characters, half of today's.
- Lean becomes the default only when graph calls per turn on the replay do not fall (decision 3).

### Phase 5. Reach

- A plugin manifest for Claude Code's plugin store, a Codex plugin and a Gemini CLI extension, each of which installs the released binary and runs `ax install` for that agent.
- A winget package beside Chocolatey.
- A GitHub Action that runs `ax ship --ci` and the affected tests.

## What ax does not take

- **The long tail of 55 agents.** ax reads the agents it connects. An importer for an agent ax cannot install in gives History without a way to act on it.
- **A terminal search interface.** AX Admin and `ax history` cover it.
- **Sync over SSH.** Replication, the offline spool and the bridge's export already move memory between machines.
- **One tool for everything.** A single tool with a mode hides the graph tools the policy tells agents to prefer; phase 4 takes the idea only for the tools outside the graph surface.
- **Reading SQLite through an external `sqlite3` program.** ax opens stores itself, read-only.

## Open decisions

Each has a proposal that holds until the owner decides.

Decided 2026-12-24: asked for these, the owner answered "jij neemt mijn beslissingen." (you take my decisions). The assistant took each proposal below as the decision. Each stays the owner's to reverse.

1. May ax keep commands and edit spans from an agent's transcript? Proposal: yes, opt-in per project, off by default, commands before edits.
2. May ax unseal Windsurf's conversation store? Proposal: no, until Windsurf writes a readable transcript.
3. Does the lean catalog become the default? Proposal: opt-in first; default only after the replay shows no fall in graph calls.
4. Team memory over a git repository, as deja-vu has it, beside policy sharing? Proposal: not in this spec; `ax remember --scope team` can reuse the policy share's git route later.
5. The order of the phases. Proposal: as listed; phases 1 and 2 give the owner the most per week of work.
