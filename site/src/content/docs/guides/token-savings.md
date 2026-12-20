---
title: Token Savings
description: How ax cuts agent token usage with graph queries, plus a complete playbook for reducing LLM costs by 60-99% in production.
---

ax measures how much context its graph queries save compared to blind file reads. `ax savings` reports it over time. In [ax-admin](/guides/remote-admin/), the **Usage** page shows cost, tool economics, budget, and advice.

![ax savings](/screenshots/cli-run-savings.png)

A single agent session can consume 50K-100K tokens. Most of that cost comes from reading entire files when the agent only needs a few symbols. ax replaces those broad reads with targeted graph queries and logs exactly how much context each call avoided.

![A session opened from the call log](/screenshots/ax-admin-page-activity-logs-open.png)

This guide covers two things: how ax measures savings, and a broader optimization playbook drawn from production research across Anthropic, OpenAI, and the open-source community.

![Savings split by kind](/screenshots/ax-admin-detail-usage-breakdown.png)

## Quick start

```bash
ax savings                          # month-to-date summary
ax savings --period week --json     # weekly breakdown as JSON
ax savings import --all             # import Cursor, Claude Code and Copilot CLI session logs
```

---

![Tokens over time, saved tokens split by tool](/screenshots/ax-admin-detail-usage-chart-split.png)

## How ax saves tokens

Each MCP graph call (`ax_explore`, `ax_callers`, `ax_impact`, etc.) returns only the symbols and relationships the agent needs. ax logs how much context it returned versus how many tokens a full-file Read without ax would have cost.

![The Call log](/screenshots/ax-admin-page-activity-logs.png)

Calls an ax part makes itself never count: every call from ax-admin and the upkeep tools (`ax_sync`, `ax_index`, `ax_offline`, `ax_policy_index`, `ax_lsp`, `ax_cache_status`) are logged with 0 tokens sent and no savings, and the Call log tags them **internal**.

![The figures: calls, with a score, relevance, noise, missing and always-apply policy](/screenshots/ax-admin-detail-preflight-stats.png)

### Formula

```text
saved(call) = max( counterfactual_tokens - response_tokens, 0 )
```

| Symbol | Meaning |
|---|---|
| **counterfactual_tokens** | BPE token count of the full files the graph response referenced |
| **response_tokens** | BPE token count of the actual MCP response text |

Policy tools (`ax_preflight`, `ax_guard`) are logged but excluded from savings totals — they are not Read substitutes.

![The form of ax_search](/screenshots/ax-admin-page-tools-form.png)

The same log records CLI commands that have an MCP twin. `ax explore`, `ax query`, `ax node`, `ax context`, `ax callers`, `ax callees`, `ax impact`, `ax path`, and `ax affected` write one row before the process exits (`transport = cli`). Savings use the same graph-tool allowlist, so `ax explore` can save tokens and `ax preflight` is stored but not counted. Commands with no twin (`ax install`, `ax daemon`) write nothing. The totals of `ax savings` include both transports.

![ax explore --help](/screenshots/cli-help-explore.png)

### Lean responses by default

Beyond replacing file reads, ax keeps its **own** responses lean so the returned context is small to begin with:

![Plan limits from Claude and GitHub Copilot](/screenshots/ax-admin-detail-usage-plan-limits.png)

- **No double payloads.** Each MCP reply carries the answer once in `content.text`; the `structuredContent` block is projected down to metadata that is not already in the text (compact `entries` for `ax_explore`, counts + actionable fields for `ax_preflight`, and so on). Set `AX_MCP_FULL=1` to opt back into full structured payloads.
- **Markdown, not JSON dumps.** `ax_context` and the data tools (`ax_search`, `ax_node`, `ax_callers`, `ax_callees`, `ax_impact`) return compact markdown / one-line-per-symbol text instead of pretty-printed object graphs.
- **Strict source budgets.** `ax_explore` snippets default to 40 lines / 2000 chars each; `ax_context` to 6 blocks of 1200 chars. All four are tunable via env (see below), and explicit tool params still win per call.

See the [MCP server reference](/reference/mcp-server/#lean-responses-token-savings) for the per-tool projection table and [Smart Output](/guides/smart-output/) for project-bound expansion and budgets. Full mandatory rules can increase the first preflight compared with older shortened rule bodies; repeat-turn savings and task correctness must be measured separately.

![The Add a limit modal](/screenshots/ax-admin-page-agent-budgets-new.png)

### Policy sent once per session

`ax_preflight` remembers, per MCP connection, which rule and skill bodies it already sent. On later calls it lists unchanged ones by id instead of resending them; a changed body is sent again. The record resets on a new MCP `initialize`, a new Cursor chat, or after `AX_POLICY_SESSION_TTL_SECS` (default 1800) without a call. If the bodies are no longer in your context, call `ax_rules` or `ax_skill` by name.

![ax savings tag-session --help](/screenshots/cli-help-savings-tag-session.png)

- **IDE-loaded policy is skipped.** When the MCP client is Cursor and `.cursor/rules/<id>.mdc` or `.cursor/skills/<name>/SKILL.md` (project or home) has `alwaysApply: true` with the same body, preflight lists it instead of sending it, because Cursor already puts it in the chat.
- **Large always-apply skills are summarized.** Past `AX_POLICY_SKILL_INLINE_TOKENS` (default 1500), preflight sends the description, the section headings, and an `ax_skill` pointer. Load the full body with `ax_skill` before work that skill governs.
- **Rules scoped to other files are listed, not sent.** An always-apply rule with `globs` that match none of the files passed to preflight is named in one line; its body arrives once you touch a matching file. Triggers match whole words, so a trigger like `c` no longer matches every prompt.
- **Index snapshot once.** The `<ax_index>` block is sent again only when it changes. Preflight replies carry no token-budget banner.
- **Session-scoped cache catalog.** The catalog lists only expandable entries from the current Cursor chat. Other MCP clients never see Cursor chat entries.
- **Repeat skill loads.** A second `ax_skill` for an unchanged skill in the same session returns a one-line notice.
- **Large always-apply rules are compacted.** Past `AX_POLICY_RULE_INLINE_TOKENS` (default 250), preflight sends the `ABSOLUTE` line and the directive sections (Rules, Required, Forbidden, Hard rules, Scope, Thresholds, Correct shape) and drops rationale and examples. A rule with none of those sections keeps its first three lines. `ax_rules` returns the full body.
- **Memories as titles.** Preflight lists matched memories by id and title, plus recent memory titles up to `AX_PREFLIGHT_MEMORY_TITLE_TOKENS` (default 200), sent once per session unless they change. `ax_recall` returns a body.
- `ax policy match --json` prints each body once, inside `inject`. Add `--full` for the old shape that repeats bodies in `rules[]` and `skills[]`.

### Savings gauntlet

`scripts/bench-agent-efficiency/run-savings-gauntlet.sh` runs ten tasks (easy to a 5-turn session) twice: once with plain file reads and once through the ax MCP server, and counts the tokens an agent would receive (o200k). It covers the graph, rules, skills, memory, and sessions. The run fails when a task misses its answer anchors, any task or feature nets below zero, the negative control saves more than 5%, or a frozen baseline changed. Each run writes `out/summary.md` with a per-task and per-feature table and the previous run's net. Ask an agent to "rerun the savings gauntlet" to use the `savings-gauntlet` skill.

![The Agent output section](/screenshots/ax-admin-page-system-settings-section-agent-output.png)

### Context cache

Oversized ax MCP replies, Claude prompts, and Cursor `beforeSubmitPrompt` prompts are indexed in the project's `.ax/history.db` (in `~/.ax/usage.db` for a folder without `.ax`). The body is stored only when it reaches the token threshold. `ax_preflight` lists entries from the current session only (no bodies), each entry once per MCP session, and one ledger line: row count, tokens stored, and tokens that stayed inline. Recover a stored body with `ax_expand`. `ax_stash` is the manual path for a slice the hooks did not see. On stop, oversized tool results already written to the Cursor or Claude transcript are stored when that text is not already cached. Nothing here is written to the memory vault, and nothing is summarized by a second model.

![Cost per model](/screenshots/ax-admin-detail-usage-cost.png)

Replies at or above 3,000 tokens (override with `AX_CONTEXT_CACHE_TOKENS`; `0` or `AX_CONTEXT_CACHE=off` disables the cache, the index, and the ledger) are replaced with a stub. Graph reads such as `ax_explore` and `ax_node` stay inline up to `AX_GRAPH_INLINE_TOKENS` (default 12,000), and past that they keep their head inline with an `ax_expand` footer. The savings log records the stub size as the response and adds the removed tokens to `tokens_saved_est` for graph tools. Policy tools `ax_preflight`, `ax_guard`, `ax_rules`, `ax_skill`, and `ax_cache_status` are never stubbed. Install the Cursor prompt hook with `ax savings hook install`.

![ax savings hook --help](/screenshots/cli-help-savings-hook.png)

`ax_cache_status` reports both stores at any time: the context-cache counts above, and the in-process file-token cache (how many files are cached, and hit, miss, and eviction counts). The reply has no bodies and no paths. The same two lines are appended to the MCP verbose log. File-token counts live in the MCP process, so the tool is the way to read them.

![ax cache status](/screenshots/cli-run-cache-status.png)

### Conversation cache

Within one agent conversation, a repeated read-only graph call (`ax_explore`, `ax_search`, `ax_node`, `ax_callers`, `ax_callees`, `ax_impact`, `ax_path`, `ax_affected`, `ax_context`, with the same arguments) returns a short `[ax cache hit]` reference instead of the full answer again. `ax_expand` with its id returns the original byte-for-byte. Each lookup rechecks the content hash of every cited file on disk and a fingerprint of the whole index, so an edit or any re-index turns it into a miss. Replies of 200 tokens or less are not cached. The savings log records the reference as the response and the avoided tokens in `tokens_saved_est`. Pass `fresh: true` to rerun, and set `AX_CONTEXT_CACHE=off` to disable it. See the [MCP server reference](/reference/mcp-server/#conversation-cache).

![An answer in Explore](/screenshots/ax-admin-page-code-explore.png)

The same conversation can also keep a working snapshot. `ax_session` stores the objective, facts, files, symbols, decisions, and open questions the agent has established, and preflight shows that block (at most 800 tokens) on later turns inside `<ax_section name="session">`, or a single `unchanged` line when the agent passes the hash it already has as `known_context`. That is the part a reply cache cannot do: a later question is answered from the notes instead of running the graph again. The agent writes the notes, including the shorter `compact` form, and preflight nudges for it after 5 quiet turns. `fork` copies the notes to a new session. `handoff` starts a new session from the note you send and leaves the old notes readable. The graph cache is not copied. `ax_durable` keeps the transcript beside those notes: compaction hides older entries from the working read, and search still finds them. A changed index marks them stale. Both caches follow the `session` id that preflight prints in `<ax_chat>`. `AX_CONTEXT_CACHE=off` disables this too. See [Working context](/reference/mcp-server/#working-context).

![Preflight quality from ax_logs](/screenshots/cli-logs-quality.png)

Provider prompt caching (for example OpenAI's cached input tokens) is a different layer. It bills a repeated request prefix at a lower rate and answers faster, but those tokens still fill the context window, and in Cursor or Claude Code the IDE builds the request, not ax. The ax caches keep the window small; provider caching makes what remains cheaper.

![Explore answering where totals are rounded](/screenshots/ax-admin-page-code-explore-another.png)

### What is measured vs estimated

| Metric | Source |
|---|---|
| Graph response tokens | **Measured** — o200k BPE over MCP response |
| Counterfactual (readable file) | **Measured** — BPE over whole file or line range |
| Counterfactual (unreadable file) | Heuristic — line span x 9, inline content, or 3500-token average |
| Tokens saved | Per-call `max(0, counterfactual - response)`, summed |

### Counterfactual mode

Set `AX_SAVINGS_CF_MODE` to choose the Read baseline per file:

![ax savings import --help](/screenshots/cli-help-savings-import.png)

| Mode | Baseline |
|---|---|
| `full` (default) | Whole file BPE — matches Cursor Read without offset |
| `range` | Symbol line span BPE when start+end are known |
| `max` | Per file: max(whole file, line span) |

### By model and by session

`ax savings` prints the totals for the period and a table by tool. After an import it adds a **By model** table and a sample of imported agent sessions. `--json` gives the per-tool and daily breakdown. New MCP graph calls also store short local previews in `~/.ax/usage.db`.

![ax savings --help](/screenshots/cli-help-savings.png)

**By model** rolls up imported Cursor / Claude Code sessions: input tokens, graph savings during each session window, and USD at each model's rate. Rates resolve in order: `~/.ax/pricing.toml` overrides → latest daily OpenRouter snapshot in `~/.ax/usage.db` → built-in defaults. Run `ax savings import --all` first — MCP-only periods without imported transcripts have no model breakdown. Each MCP call counts toward at most one session: when session windows overlap, the call goes to the open session in the call's project, else to the session that started last. So the per-session and per-model savings never add up to more than the period total.

![ax pricing](/screenshots/cli-run-pricing.png)

**Agent vs model name:** The agent is the log source (`cursor` = Cursor Composer chats, `claude` = Claude Code CLI). The model is normally the provider API id from the transcript (e.g. `claude-opus-4-8`). Cursor Composer transcripts usually omit model metadata — install the **sessionStart hook** (below) so ax records labels like `composer-2.5-fast` when each chat starts.

![ax agent economics --help](/screenshots/cli-help-agent-economics.png)

### Cursor model tagging

Cursor knows your picker model (`Composer 2.5 Fast`, etc.) but does not write it into `agent-transcripts/*.jsonl`. ax can capture it via a Cursor **sessionStart** hook:

![The Budget card on a subscription](/screenshots/ax-admin-detail-usage-budget-plan.png)

```bash
ax savings hook install
```

This copies an executable hook script into `~/.cursor/hooks/` and merges `sessionStart` and `beforeSubmitPrompt` entries into `~/.cursor/hooks.json`, keeping your other hooks. If `hooks.json` is not plain JSON (comments, a trailing comma), ax leaves it untouched and prints a message naming the file; fix the file or add the ax entries by hand. The ax repo also ships project hooks under `.cursor/hooks/` for local development.

![ax budget plan](/screenshots/cli-run-budget-plan.png)

Each new Composer chat runs the hook → `ax session-hook` (hidden) → `~/.ax/usage.db`. Then `ax savings import --all` merges transcript tool counts (read / grep / ax) without overwriting the tagged model.

![ax tool --list: every tool from a terminal](/screenshots/cli-tool-list.png)

Manual tag (debug):

![The output of ax init, step by step](/screenshots/ax-admin-init-output.png)

```bash
ax savings tag-session --session-id <uuid> --model composer-2.5-fast
```

**Limitation:** Input tokens come from Cursor's **context meter** (`promptTokenBreakdown.totalUsedTokens` in `state.vscdb`) — the same number shown in the Composer UI. It is a session snapshot, not a per-request sum, and may undercount versus the Cursor dashboard. Output tokens and exact billed USD are still unavailable locally; session cost in ax is estimated from input tokens × the resolved model rate (synced snapshot or `pricing.toml`).

![ax pricing --help](/screenshots/cli-help-pricing.png)

### Daily price sync

ax stores a daily snapshot of model $/MTok rates in `~/.ax/usage.db` from [OpenRouter](https://openrouter.ai/models) (public API, no key).

![The formulas](/screenshots/ax-admin-detail-usage-formulas.png)

The MCP server syncs **once per calendar day** on startup. Force a refresh anytime:

![The Budgets page](/screenshots/ax-admin-page-agent-budgets.png)

```bash
ax pricing sync
ax pricing status
ax pricing list
ax pricing history claude-sonnet --days 30
```

`ax pricing list` prints the latest OpenRouter catalog, and `ax pricing history <model> --days N` the daily series of one model (after two or more daily syncs). ax-admin has no price page. A past day's savings are priced at that day's rate when a snapshot exists.

![The Tools page](/screenshots/ax-admin-page-tools.png)

Resolution order for USD estimates:

![A tool call in ax logs](/screenshots/cli-logs-tool.png)

1. Exact / longest-substring match in `~/.ax/pricing.toml` (user override)
2. Latest OpenRouter snapshot in `~/.ax/usage.db`
3. Built-in defaults

ax reads `~/.ax/pricing.toml` once, when the process starts. After you edit it, restart a long-running `ax web` or MCP server for the new rates to apply; a one-shot CLI command reads the file each time it runs.

![ax web --help](/screenshots/cli-help-web.png)

In the snapshot an exact model id wins (with or without the `provider/` prefix). Otherwise the longest catalog id contained in the requested id wins, and only then the shortest catalog id that contains the requested id. So `gpt-4o` is priced as `openai/gpt-4o`, not `openai/gpt-4o-mini`.

![ax budget simulate --help](/screenshots/cli-help-budget-simulate.png)

### Cursor state.vscdb (automatic on import)

For GitHub Copilot CLI sessions (`~/.copilot/session-state/<id>/events.jsonl`) `ax savings import --all` counts the tool calls too, from each `tool.execution_start` event: `view` and `read` (and a shell `cat`, `Get-Content`, `head` or `tail`) as reads; `grep`, `glob` and a shell search (`rg`, `grep`, `git grep`, `Select-String`, `findstr`) as searches; an ax MCP tool (`ax_*`, `ax-ax_*`) or an `ax explore`, `ax node`, `ax search`, `ax query`, `ax callers`, `ax callees`, `ax impact`, `ax context` or `ax path` command line as graph calls. A session that is still open is kept for its counts; its tokens follow when it shuts down. The first import with this counting reads every Copilot session once more, also an unchanged one, so sessions imported before get their counts; a marker in `~/.ax/usage.db` (`savings_import_marker`) keeps it to once.

![ax impact --help: one of the next commands to try](/screenshots/cli-help-impact.png)

When you run `ax savings import --cursor` or `--all`, ax also reads:

![ax costs](/screenshots/cli-run-costs.png)

`%APPDATA%/Cursor/User/globalStorage/state.vscdb` (macOS/Linux paths documented in [Token Use](https://tokenuse.app/docs/development/tools/cursor/))

![ax budget plan --help](/screenshots/cli-help-budget-plan.png)

For each `composerData:{session_id}` row it merges:

![ax budget reset --help](/screenshots/cli-help-budget-reset.png)

| Field | Source |
|-------|--------|
| Model | `modelConfig.modelName` + params (e.g. `composer-2.5-fast`) |
| Input tokens | `promptTokenBreakdown.totalUsedTokens` or `contextTokensUsed` |
| Timestamps | First/last bubble `createdAt` in the conversation |

Transcript tool counts (read / grep / ax) are merged without overwriting model or tokens. Override the database path with `AX_CURSOR_STATE_VSCDB` if needed.

![ax tool --help](/screenshots/cli-help-tool.png)

---

![ax cache stash --help](/screenshots/cli-help-cache-stash.png)

## Token optimization playbook

The strategies below are ranked by effort-to-savings ratio. Most are independent — combine them for compound savings.

![ax cache status --help](/screenshots/cli-help-cache-status.png)

:::tip
**Combined pipeline:** prompt caching (90%) + model routing (60-95%) + batch API (50%) + context pruning = **95-99% cost reduction** versus a naive approach.
:::

### 1. Provider prompt caching

**Savings: 90% on input tokens** | Effort: low

![The Stats page](/screenshots/ax-admin-page-activity-stats.png)

Anthropic and OpenAI both offer prompt caching. Tokens that repeat across requests (system prompts, tool definitions, large documents) are served from cache at a 90% discount.

![ax cache expand --help](/screenshots/cli-help-cache-expand.png)

- Structure requests so stable content (system prompt, tool schemas) is the **first** block.
- Variable content (user input, conversation tail) goes **last**.
- Avoid timestamps, random seeds, or shuffled examples in the cached prefix — they break cache hits.
- For bulk operations (scoring 50 items against the same prompt): 1x full price + 49x at 10% = **88% total savings**.

### 2. Model routing

**Savings: 60-95%** | Effort: medium

![ax policy stats](/screenshots/cli-run-policy-stats.png)

80% of typical LLM calls do not need the most expensive model. Route simple tasks (classification, validation, formatting) to a cheap model and reserve the flagship for complex reasoning.

![ax budget set --help](/screenshots/cli-help-budget-set.png)

| Task | Model tier | Example |
|---|---|---|
| Input validation, classification | Budget | Haiku 4.5, GPT-5.4-nano |
| Standard code generation | Mid-tier | Sonnet 5, GPT-5.4 |
| Architecture, complex reasoning | Flagship | Opus 4.8, GPT-5.5 |

Frameworks: [RouteLLM](https://github.com/lm-sys/RouteLLM), [LiteLLM](https://github.com/BerriAI/litellm), [Bifrost](https://github.com/maximhq/bifrost).

![Emoji rule violations from ax_logs](/screenshots/cli-logs-emoji.png)

### 3. Context hygiene

**Savings: 40-70%** | Effort: low

![ax policy stats --help](/screenshots/cli-help-policy-stats.png)

In multi-turn conversations, stale history compounds on every subsequent turn. This is the single biggest hidden cost in agent architectures.

![ax cache --help](/screenshots/cli-help-cache.png)

- **Summarize** older conversation turns into a compact paragraph after every 5-10 exchanges.
- **Prune** failed attempts, debug output, and retries from context — they add cost and degrade quality.
- **Split phases**: do discovery in one session, implementation in a fresh one. Resetting context between phases is free and immediately reduces every subsequent turn.
- Use Anthropic's [Compaction API](https://docs.anthropic.com/en/docs/build-with-claude/prompt-caching) for automatic server-side compression.

### 4. Token-efficient output formats

**Savings: ~50% on output tokens** | Effort: low

![ax costs --help](/screenshots/cli-help-costs.png)

Output tokens are 3-5x more expensive than input tokens. The format you request directly affects cost.

![Index summary and language distribution](/screenshots/cc-stats-dark.png)

- **JSON** is token-heavy (repeated keys, braces, quotes). For internal pipelines, use **YAML** or **TSV** instead — roughly half the tokens for the same data.
- Set realistic `max_tokens` limits. Ask for diffs instead of full file rewrites.
- Use structured output / tool-use mode to eliminate retry loops from malformed responses.

### 5. Tool and MCP schema pruning

**Savings: 85% overhead reduction** | Effort: low

![ax budget --help](/screenshots/cli-help-budget.png)

Tool definitions are included in every API request. Real-world setups have measured **55K-134K tokens** of tool-definition overhead before any work starts.

![ax explore in a terminal](/screenshots/cli-explore.png)

- Disable unused MCP servers — each server's tools load on every request whether used or not.
- Use **on-demand tool loading** (tool-search pattern): reduced one setup from 134K to 8.7K tokens.
- Prefer direct CLI tools over MCP wrappers when a simple command does the job.
- ax uses **progressive disclosure** via skills — full instructions load only when triggered, not on every turn.

### 6. Prompt compression

**Savings: 5-20x** | Effort: medium

![ax history today --all lists per day the chats of every folder with their requests and answers, and the commits](/screenshots/cli-history-period.png)

Compress prompts algorithmically before sending them to the LLM.

![Add connection: the address and the credentials, checked before anything is saved](/screenshots/ax-admin-detail-add-connection.png)

| Tool | Approach | Savings |
|---|---|---|
| [LLMLingua](https://github.com/microsoft/LLMLingua) | Coarse-to-fine iterative compression | Up to 20x |
| [Headroom](https://github.com/headroomlabs-ai/headroom) | Compress tool outputs, logs, RAG chunks | 60-95% |
| [RTK](https://github.com/rtk-ai/rtk) | Rust CLI proxy for dev-command output | 60-90% |

Lossless compression principles: strip prose transitions and hedging; preserve numbers, entities, and constraints; transform verbose text into dense bullets; split into 3-5K token self-contained sections.

![The skill deploy side by side, with a bar per hunk](/screenshots/ax-admin-conflict-split.png)

### 7. RAG chunk optimization

**Savings: 70-80%** | Effort: medium

![ax mcp remote init without flags writes .ax/remote-mcp.json and prints the key once and the serve command](/screenshots/cli-remote-init-defaults.png)

When using Retrieval-Augmented Generation, send only the top 3-5 most relevant text chunks — not entire documents.

![ax bridge send --session: the accepted task becomes a durable task](/screenshots/cli-bridge-session.png)

- Optimize chunking strategy (semantic boundaries, not fixed-length splits).
- Use a reranker to filter before injection: [OpenProvence](https://github.com/hotchpotch/open_provence) drops ~99% of off-topic sentences.
- Research shows RAG is [1250x cheaper](https://arxiv.org/abs/2501.01880) than stuffing full documents into context for many query types.

### 8. Batch APIs

**Savings: 50%** | Effort: low

![ax history today --limit 1 shows one request and the line with the cursor of the earlier page](/screenshots/cli-history-pages.png)

All major providers offer 50% discounts for non-time-sensitive requests. Combine with caching for 95% savings.

![A chat with your own requests](/screenshots/ax-admin-detail-history-chat-gary.png)

- [Anthropic Message Batches](https://docs.anthropic.com/en/docs/build-with-claude/batch-processing) — up to 10,000 requests, 24hr turnaround.
- [OpenAI Batch API](https://platform.openai.com/docs/guides/batch) — 50K requests per file.
- Best for: test generation, documentation updates, code review at scale, data labeling.

### 9. Chain of Draft reasoning

**Savings: 92% reasoning tokens** | Effort: low

![Settings > Clients & tokens](/screenshots/ax-admin-page-system-settings-section-clients-tokens.png)

[Chain of Draft](https://arxiv.org/abs/2502.18600) (CoD) matches Chain of Thought accuracy while using only **7.6% of the reasoning tokens**. Instead of verbose step-by-step reasoning, the model drafts each step in ~5 words.

![ax recall finds nothing for a Dutch question until the model is on; then it finds the English memory about the SQLite lock](/screenshots/cli-semantic-recall.png)

Add to your system prompt:

![ax notes lists the project memory notes and previews the preflight block for a prompt](/screenshots/cli-notes.png)

```text
Think step by step, but write each step in 5 words or less.
```

---

![Sessions with their calls, next to the Vault and the Call log](/screenshots/ax-admin-hooks-sessions.png)

## Quick wins

The highest-impact strategies ranked by effort-to-savings ratio:

![ax sessions get with a page of three turns and the line that names the next page](/screenshots/cli-sessions-get-pages.png)

| Strategy | Savings | Effort | Section |
|---|---|---|---|
| Prompt caching | 90% input tokens | Add cache headers | [1. Caching](#1-provider-prompt-caching) |
| Tool/MCP pruning | 70-85% overhead | Disable unused servers | [5. Schema pruning](#5-tool-and-mcp-schema-pruning) |
| Batch API | 50% cost | Queue non-urgent work | [8. Batch APIs](#8-batch-apis) |
| Model routing | 60-95% | Route by complexity | [2. Routing](#2-model-routing) |
| Output format | ~50% output tokens | Use YAML over JSON | [4. Output formats](#4-token-efficient-output-formats) |
| Chain of Draft | 92% reasoning tokens | One-line prompt change | [9. CoD](#9-chain-of-draft-reasoning) |
| Context hygiene | 40-70% | Summarize + prune | [3. Context hygiene](#3-context-hygiene) |
| Prompt compression | 5-20x | Use LLMLingua | [6. Compression](#6-prompt-compression) |

---

![Users & roles: what a connection may do is decided by the server](/screenshots/ax-admin-page-system-settings-section-users-roles.png)

## Model pricing snapshot (July 2026)

For **live** rates, use `ax pricing list` — snapshots update daily from OpenRouter. The table below is a static reference only:

![A table in a chat answer](/screenshots/ax-admin-detail-history-chat-table.png)

| Model | Input /MTok | Output /MTok | Cache discount | Context |
|---|---|---|---|---|
| Claude Opus 4.8 | $5.00 | $25.00 | 90% | 1M |
| Claude Sonnet 5 | $2.00 | $10.00 | 90% | 1M |
| Claude Haiku 4.5 | — | — | 90% | — |
| GPT-5.5 | $5.00 | $30.00 | 90% | 1M |
| GPT-5.4 | $2.50 | $15.00 | 90% | — |
| DeepSeek V4 Flash | $0.14 | $0.28 | 98% | — |
| Gemini 3.5 Flash | $1.50 | $9.00 | 90% | 1M |

:::tip
At Opus 4.8 pricing, an agent session burning 100K tokens costs **$0.50 input + $2.50 output**. With prompt caching + model routing, the same session drops to **~$0.10 total**.
:::

---

![New memory modal — centered modal with blurred backdrop, title, kind selector, body field, and save action](/screenshots/cc-modal-composer-dark.png)

## Reports: CLI and ax-admin

![ax-admin: the Usage page with savings, budget, tokens and cost](/screenshots/ax-admin-page-activity-usage.png)

Every figure on this page comes from a CLI command:

![Settings > Command Center sign-ins](/screenshots/ax-admin-page-system-settings-section-command-center-sign-ins.png)

| Command | What it reports |
|---|---|
| `ax savings` | Tokens saved for a period (`--period`, `--from`, `--to`), by tool, by model, and imported sessions; `--json` adds the daily breakdown |
| `ax costs` | Spend quoted from the price catalog for imported agent turns: `today`, `month`, `session`, `model`, `project` |
| `ax costs limits` | Plan limits according to Claude over time (`--range 7d`, `30d`, `90d`, `all`), recorded by `ax statusline`; see [Plan limits](#plan-limits-according-to-claude) |
| `ax pricing` | Daily model rates: `sync`, `status`, `list`, `history <model>` |
| `ax budget` | Monthly budget: `plan`, `simulate`, `set`. See [Agent budget](/guides/budget/) |
| `ax agent economics`, `ax agent optimize` | Estimated tokens, cost, and avoidable context for a recorded Pi session. See [Pi integration](/guides/pi/) |
| `ax mcp audit` | MCP quality score and tokens at risk. See [MCP Logging & Quality](/guides/mcp-quality/) |

In [ax-admin](/guides/remote-admin/), the **Usage** page shows cost, tool economics, budget, and advice. It reads the `ax_cost`, `ax_tool_economics`, `ax_budget`, and `ax_optimization_advice` MCP tools and appears only when the connection has the admin grant. It reads the agent transcripts by itself and lists the folders it looked in, and it shows what the project saved this month in tokens and in money. The **Logging** page lists the MCP calls handled for the project.

![The call log with the calls the agent hooks recorded](/screenshots/ax-admin-hooks-call-log.png)

## Plan limits according to Claude

The cost on the Usage page is what the calls would cost at API list prices, counted from the transcripts on this machine. On a Claude subscription what runs out is the plan's limit, and only Claude knows that. Claude Code reports it to its **status line command** after each response, and ax records it there:

![Settings > Status: the version of ax and the interface](/screenshots/ax-admin-page-system-settings-section-status.png)

```bash
ax statusline install       # set Claude Code's statusLine to `ax statusline`
ax costs limits --range 30d # the readings over time, and the same week in ax's tokens
```

`ax install`, `ax init` and `ax upgrade` set it for you in `~/.claude/settings.json`. A status line you already had is never overwritten: ax keeps it in `~/.ax/statusline.json`, runs it first with the same input and prints its output above its own line. `ax statusline uninstall` puts your command back and keeps the status line off on later installs and upgrades; `--no-statusline` on `ax install` / `ax init`, or `AX_NO_STATUSLINE=1`, does the same before anything is written. `ax doctor` reports what the status line runs.

![ax init --help](/screenshots/cli-help-init.png)

The status line shows the model, the context used and each limit window Claude Code sent, for example:

![ax model status](/screenshots/cli-run-model-status.png)

```text
Opus 4.7 · ctx 20% · week 78% (resets Wed 15:00)
```

**What Claude Code sends.** Claude Code 2.1.278 was checked with a real response: the input holds `rate_limits.seven_day` with `used_percentage` (78) and `resets_at` (Unix seconds), and no `five_hour` window. Other versions and plans may send more windows (`five_hour`, a per-model week such as Fable); ax records every window under `rate_limits` that has a `used_percentage`, under its own name, and shows only what was sent. An API-key account has no `rate_limits`, and nothing is recorded.

![Plan limits according to Claude](/screenshots/ax-admin-hooks-plan-limits.png)

**What is stored.** One row per window in the `claude_plan_limit` table of `~/.ax/usage.db`: when, the window, the percentage, when it resets, the session id, the model and the Claude Code version. A row is written when a value changes, and at least once an hour; the other runs read only a small state file (`~/.ax/statusline-state.json`), so the command takes a few milliseconds.

![A file open](/screenshots/ax-admin-page-code-files-file.png)

**On the Usage page** three cards use it (`ax_cost` with `action: "limits"`):

![Settings > Local models](/screenshots/ax-admin-page-system-settings-section-local-models.png)

- **Plan limits (according to Claude)**: each window with its percentage, when it resets and a sparkline over 7, 30 or 90 days, with a dashed line at every reset.
- **Claude vs ax** (according to Claude next to according to ax): Claude's week percentage next to the tokens ax saw in the same week, with and without cache reads, and why they differ: Claude reports a share of a limit, not tokens; cache reads are most of ax's total; cloud and remote sessions use the limit but leave no transcript on this machine (the card counts the sessions that reported to the status line without one); and list prices are not what a subscription costs.
- **Top threads**: Claude Code sessions by share of the tokens in that week (subagents count toward their session), titled with Claude Code's own title from the transcript, else the session's first request without its envelope. The tokens ax cannot see are not computed: Claude gives a percentage, not a token total.

![ax-admin Usage: plan limits according to Claude, the same week in ax's tokens, and the top threads](/screenshots/ax-admin-detail-usage-limits.png)

The full ax, which is no longer released, also has Savings and Prices pages in its Command Center, with a savings timeline, an activity heatmap, a token path graph, and price charts; see [Command Center](/guides/command-center/).

![Ax Command Center policy review interface](/screenshots/cc-policy-review-dark.png)

### Agent log import

Import local session logs to correlate tool-call patterns with savings:

![ax policy import --from-host copilot --dry-run: a Copilot agent found in .github/agents](/screenshots/cli-policy-import-host.png)

| Agent | Log path |
|---|---|
| Claude Code | `~/.claude/projects/*/*.jsonl` |
| Cursor | `~/.cursor/projects/*/agent-transcripts/*.jsonl` |

```bash
ax savings import --all             # auto-detect and import all agent logs
ax savings import --cursor          # Cursor only
ax savings import --claude          # Claude Code only
```

Claude Code transcripts include the subagents' own transcripts (`{chat}/subagents/agent-{id}.jsonl`), stored as session `{chat}/agent-{id}`. A subagent's API responses are in no chat transcript (their message ids do not repeat there), so leaving them out, as versions before v2026.12 did, undercounted Claude Code's model calls by about a third.

![A question about calls](/screenshots/ax-admin-detail-ask-ax-calls.png)

Each transcript's usage is stored under its project. The agent's project folder name (for example `-Users-me-app` or `users-me-app`) is mapped back to the one project path ax has logged calls for with that folder name; without a single match the folder name is kept. Only rows stored under a project path are included in that project's history export. One API response counts once, even when the transcript repeats its usage on every content-block line.

![Preflight quality: the trend per agent and every preflight call of the period](/screenshots/ax-admin-preflight-quality.png)

A transcript whose modification time is not newer than at its last import is skipped without being read, so running the import again only processes new or changed sessions. To re-import an unchanged file, touch it first. A skipped transcript still moves to its project path when ax has learned that path since the last import, so a session first stored under its folder name ends up under the right project. A file whose modification time cannot be read is always imported. A session with output or cache tokens but no per-turn usage events, such as one imported by a version before v10.0.0, is read once more without a touch, so its per-turn usage and costs are backfilled. Input tokens alone do not trigger this: Cursor stores them in `state.vscdb` for sessions whose transcripts have no usage lines, and those transcripts are still read only once. The session and its per-turn usage are written together: when that write fails, nothing is stored and the next import tries the file again.

![Adopting a global rule whose id the project already has asks first](/screenshots/ax-admin-shared-routes-replace.png)

---

![A re-run keeps the skills, rules and policy that are there](/screenshots/ax-admin-init-keep.png)

## Environment variables

| Variable | Default | Purpose |
|---|---|---|
| `AX_SAVINGS_CF_MODE` | `full` | Counterfactual baseline: `full`, `range`, or `max` |
| `AX_SAVINGS_CHARS_PER_TOKEN` | 4 | Fallback chars/token when BPE unavailable |
| `AX_SAVINGS_TOKENS_PER_LINE` | 9 | Tokens per line for unreadable files |
| `AX_SAVINGS_AVG_FILE_TOKENS` | 3500 | Fallback when no line count or path-only ref |
| `AX_MCP_FULL` | unset | `1`/`true`/`yes` restores full `structuredContent` on every MCP tool |
| `AX_MCP_STRUCTURED` | unset | `off` sends text-only replies (no `structuredContent`) to every client; `lean` sends the lean payload to every client. Unset: a client whose `initialize` name contains `claude` gets text-only replies, every other client the lean payload. `AX_MCP_FULL` wins over both |
| `AX_MCP_VERBOSE` | unset | Legacy compatibility flag; MCP and CLI (from 8.4.4) always write inbound/outbound/internal traces to the project verbose log and optionally stderr (Cursor Output). See [MCP Logging & Quality](/guides/mcp-quality/). |
| `AX_EXPLORE_MAX_LINES` | 40 | Max source lines per `ax_explore` snippet |
| `AX_EXPLORE_MAX_SOURCE_CHARS` | 2000 | Max source characters per `ax_explore` snippet |
| `AX_EXPLORE_MAX_NEIGHBORS` | 15 | Callers or callees listed per entry in `ax_explore` / `ax_node` text (direct edges first; the heading keeps the full count) |
| `AX_CONTEXT_MAX_BLOCKS` | 6 | Max code blocks in an `ax_context` response |
| `AX_CONTEXT_MAX_BLOCK_CHARS` | 1200 | Max characters per `ax_context` code block |
| `AX_POLICY_SESSION_TTL_SECS` | 1800 | Seconds without a preflight before its delivered-policy record resets |
| `AX_POLICY_RULE_INLINE_TOKENS` | 250 | Always-apply rules larger than this are sent as their directive sections in preflight |
| `AX_PREFLIGHT_MEMORY_TITLE_TOKENS` | 200 | Token budget for the recent-memory title list in preflight |
| `AX_POLICY_SKILL_INLINE_TOKENS` | 1500 | Always-apply skills larger than this are summarized in preflight |

Data is stored in `~/.ax/usage.db` (local only — no query strings or response bodies are persisted).

![A model to download](/screenshots/ax-admin-detail-local-models.png)

---

![A folder that was never initialized: Not initialized, with Initialize instead of Start](/screenshots/ax-admin-init-not-initialized.png)

## Resources

- [Awesome LLM Token Optimization](https://github.com/pleasedodisturb/awesome-llm-token-optimization) — curated strategies, tools, papers, and pricing data
- [TokenOptimize.dev — LLM Token Optimization Strategies](https://www.tokenoptimize.dev/guides/llm-token-optimization-strategies) — deep technical guide covering context engineering, caching architecture, and measurement
- [Anthropic Prompt Caching](https://docs.anthropic.com/en/docs/build-with-claude/prompt-caching) — official docs on cache breakpoints and pricing
- [Chain of Draft (arXiv)](https://arxiv.org/abs/2502.18600) — 7.6% of CoT tokens at matched accuracy
- [Lost in the Middle (arXiv)](https://arxiv.org/abs/2307.03172) — why more context can produce worse results
- [Tokenomics of LLM Agents (arXiv)](https://arxiv.org/abs/2601.14470) — code review consumes 59% of tokens in agentic SE
- [LLMLingua](https://github.com/microsoft/LLMLingua) — up to 20x prompt compression
- [8 Strategies to Cut API Spend 80%](https://techsy.io/en/blog/reduce-llm-api-costs-guide) — practical guide on hidden agent cost drivers

## Related

- [MCP server reference](/reference/mcp-server/) — graph tools that generate savings
- [`ax savings` CLI](/reference/cli/#ax-savings) — command reference
- [Agent budget](/guides/budget/) — spend against a monthly budget
- [ax-admin](/guides/remote-admin/) — Usage and Logging pages
- [Agent hooks](/guides/agent-hooks/) — the stop hook's transcript cache, the Cursor session-model hook and the status line
