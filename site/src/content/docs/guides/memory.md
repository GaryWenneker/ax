---
title: Memory
description: Brain-style memory for ax — working notes, named long-term decisions, and a permanent archive bound to the code graph.
---

ax keeps a brain-style memory in the same local SQLite database as the code graph.

![ax recall finds nothing for a Dutch question until the model is on; then it finds the English memory about the SQLite lock](/screenshots/cli-semantic-recall.png)

Current vault behavior (schema 44+): FTS ranks over normalized `search_text` with BM25F field weights; recall can expand with a bilingual lexicon and PMI associations and returns a `why` signal per hit. PMI learns only from the newest 2,000 active long-term memories (decisions, notes, conventions; not turns, docs, or archive rows), so the same vault always expands a query the same way. Memories auto-anchor to graph node versions. A node gets a new version when its source text changes, even with the same signature, and anchors on an older version are flagged stale. Sync captures file changes and graph history: one file-change memory per new content of a file, kept in the recent tier and moved to the archive by the same retention as turns. Full backups are zstd-compressed JSONL under `.ax/backups/memory/`. Prospective `--when` tags fire on guard. A name fetches the exact memory. The raw episode stays. Recall is bound to the live graph. MCP and the CLI call one function, so neither surface is a subset.

![ax notes lists the project memory notes and previews the preflight block for a prompt](/screenshots/cli-notes.png)

## What ax remembers

![ax-admin: the Vault with kept memories and an open memory](/screenshots/ax-admin-page-memory-vault.png)

There are five tiers. Forgetting moves a memory down. It does not erase it.

![A question to the notes](/screenshots/ax-admin-detail-project-memory-ask.png)

For notes every turn should see, such as how the project is released, use [project memory](/guides/project-memory/): Markdown notes in `.ax/memory/`, kept outside git for you and shown in every preflight. What the whole team must follow belongs in a rule or skill.

![The Project memory page](/screenshots/ax-admin-page-memory-notes.png)

**Working notes** are this chat only. `ax session` and `ax_session` hold the objective, the facts, and the open questions. They do not enter the vault.

![ax session --help](/screenshots/cli-help-session.png)

**Recent turns** are the last 90 days of agent work. Preflight can show related turn history. A turn is not a durable decision.

![Import agent chats](/screenshots/ax-admin-detail-history-import-agents.png)

**Long-term memory** is a decision, a bug fix, an architecture note, a convention, or a note. Store it with a trigger name. Preflight injects at most three titles, and that block stops at 6000 characters. If the prompt contains a registered name, that memory comes first. An unknown name returns nothing. Free text is only the fallback, for a paraphrase. Automatic cues come from the title, tags, file name, and symbols. They skip change verbs, node kinds, and primitive type names, and a word already used by 32 memories is not added again. A graph change cues only the symbol that changed. An explicit trigger is kept either way, and it still ranks ahead of a title cue. Editing a memory keeps its triggers and rebuilds its search text, instruction flag, and file anchors from the new text. Among title cues, a rarer word ranks ahead of a common one. Schema 30 drops the old automatic cues that match those rules. The indexer and the pending file list both skip paths named by `.gitignore`. A code change under `target`, `target-dev`, `node_modules`, or `dist` is kept and marked noise: search skips it, and a fetch by id still returns it. A path such as `target-design` stays a normal memory.

![ax sessions get with a page of three turns and the line that names the next page](/screenshots/cli-sessions-get-pages.png)

**The archive** is permanent. These rows are never injected:

![Sessions with their calls, next to the Vault and the Call log](/screenshots/ax-admin-hooks-sessions.png)

- a turn older than 90 days, demoted with the same id, embedding, and cues
- a git commit captured from history
- a folder document synced into the vault
- a graph diff written on sync: a symbol added, removed, or signature-changed, plus its file
- selected activity for memory, policy, ship, and sync. High-volume token traces are skipped

Fetch an archive row by name, by id, or with `depth=archive`. That search uses full text plus a local vector index, then takes one hop over a memory link, a shared file, or a shared symbol cue. A row with none of those stays out.

![A topic open](/screenshots/ax-admin-page-memory-intel-open.png)

**The code graph** stays the map. A memory stores file paths and symbol names. It does not copy the graph. When a file is open, a long-term memory scores higher if that file, or a symbol defined in it, is on the memory.

![A note open](/screenshots/ax-admin-detail-project-memory-note.png)

A JSONL file written at demotion is a crash copy. Search uses the database.

![ax durable search --help](/screenshots/cli-help-durable-search.png)

A turn or a commit that contains “because” or “decided” is not stored as a decision. A decision is stored when you confirm it. An older consolidation candidate stays out of preflight until you confirm it. Confirming it restores the row.

![ax recall finds the turn of a long request by a word from its middle](/screenshots/cli-recall-long-request.png)

A note from the Blossom project is stored and is not injected. That covers a source or tag named `blossom` or `foreign`, and a file path with a `blossom` segment. The next database open also marks an existing active note whose title or body names Blossom. A new note that only mentions Blossom in the body stays injectable. Fetch the stored row by id.

![Chats ax keeps per project](/screenshots/cli-history-conversations.png)

Embeddings stay on this machine. Every build stores one local hash model, `hash-v1`, on `memories.embedding`. There is no second memory model and no download. Neural Intelligence is required. It stays on when `ax.json` omits it or sets `neural.enabled` to false. It does not replace `hash-v1` and it does not download a model. Keyword search still finds a row written by an older model. That row is rewritten onto `hash-v1` only when a re-embed pass runs. Opening the database does not run that pass.

![Neural intelligence](/screenshots/ax-admin-page-system-settings-section-neural-intelligence.png)

### How to use it

1. Keep facts for this chat in `ax session` (MCP: `ax_session`). They do not go into the vault.
2. Store a durable decision, fix, or convention with `ax remember --trigger NAME` (MCP: `triggers`). The name can be repeated. The reply includes `suggested_triggers`: title words, file anchors, and words from the text. Those names are not stored until you pass them as triggers.
3. Before re-deriving it, fetch that name with `ax recall --cue NAME` (MCP: `cue`). If you name the trigger, that fetch comes before explore. Free-text recall is the fallback.
4. For an old graph change, a log, or a past turn, use `ax recall --depth archive` and `ax history --depth archive` (MCP: `depth=archive` on both). Preflight will not contain those hits. To search zstd/JSONL memory snapshots under `.ax/backups/memory/` (including a purged row that still exists in a snapshot), use `ax recall --depth backup` (MCP: `depth=backup`). That path is recall-only and is never injected. `ax recall --id ID` returns the full body and its cues.
5. Confirm a candidate with `ax remember --confirm ID` (MCP: `action=confirm` and `id`). The old episode stays.

In [ax-admin](/guides/remote-admin/), the **Memory** page searches memories and history with the same tools (`ax_recall`, `ax_history`). **Add memory** appears there when the connection has write access. See [ax-admin](#ax-admin) below.

![The Project intelligence page](/screenshots/ax-admin-page-memory-intel.png)

## Tiers

![ax-admin: the Sessions page with one agent session open](/screenshots/ax-admin-page-memory-sessions.png)

```mermaid
flowchart TD
  prompt[Agent prompt] --> cues[Exact cue lookup]
  cues --> hot[T0 working notes and T2 semantic vault]
  hot --> inject[Preflight inject cap]
  cues --> miss[Miss or explicit deep recall]
  miss --> ann[T3 engram archive plus FTS]
  ann --> spread[One hop over links, files, and symbols]
  spread --> body[Load body by id]
  sync[Session remember git turns graph diffs logs] --> engrams[Append-only T3 engrams]
  replay[Idle consolidation] --> vault[T2 memories linked to engram ids]
  engrams --> replay
```

| Tier | What it holds | Injected |
|---|---|---|
| T0 | Working notes for this chat (`ax_session` / `ax session`) | Yes, as the session snapshot |
| T1 | Recent turns | Only related turn history, not the memory block |
| T2 | Decisions, fixes, architecture, conventions, notes | At most 3 titles, 6000 characters. A cue hit comes first |
| T3 | Demoted turns, git captures, graph diffs, selected activity, folder docs | Never. Fetch by cue, id, or `depth=archive` |
| T4 | The live code graph | Queried, not copied into a memory |

## Write path and read path

```mermaid
flowchart LR
  subgraph write [Write]
    session[ax session]
    remember[ax remember with trigger]
    git[git capture]
    turns[turn end]
    graph[graph diff on sync]
    logs[selected activity]
  end
  db[(ax.db)]
  session --> db
  remember --> db
  git --> db
  turns --> db
  graph --> db
  logs --> db
  db --> cue[Cue lookup]
  cue --> preflight[Capped preflight]
  cue --> archive[Archive recall]
```

## MCP and CLI

![ax remember with a trigger name, then ax recall with that name as cue](/screenshots/cli-memory.png)

```mermaid
flowchart LR
  mcp[ax_remember ax_recall ax_history ax_session ax_preflight]
  cli[ax remember ax recall ax history ax session ax preflight]
  mcp --> memory[ax-memory]
  cli --> memory
  memory --> db[(ax.db)]
```

`triggers` and `--trigger` store a name. `cue` and `--cue` fetch it. `depth=archive` and `--depth archive` search the archive. `depth=backup` and `--depth backup` search memory snapshots under `.ax/backups/memory/`. `action=confirm` and `--confirm` enable a candidate. The JSON keys match.

![The preview for a prompt](/screenshots/ax-admin-detail-project-memory-preview.png)

## Demotion

```mermaid
flowchart LR
  hot[Hot turn younger than 90 days]
  archive[T3 archive same id embedding and cues]
  backup[JSONL crash copy]
  hot --> archive
  hot --> backup
  archive --> fetch[Fetch by cue or by id]
```

A turn older than 90 days leaves the hot set. It is not deleted. Preflight does not inject it. `ax_recall` / `ax recall --id` and `--cue` still return it.

![ax recall --help: one of the reasoning queries](/screenshots/cli-help-recall.png)

ax also keeps decisions, bug fixes, architecture notes, and conventions that agents should not re-discover from scratch. Memories live in `.ax/ax.db`, work fully offline, and the current tier is what preflight may inject.

![ax notes preflight --help](/screenshots/cli-help-notes-preflight.png)

The full ax, which is no longer released, also serves memories, rules, and skills as a WebDAV drive that Obsidian can open; see [Obsidian Vault](/guides/obsidian-vault/). Headless ax has no such drive.

![Settings > Vault folders](/screenshots/ax-admin-page-system-settings-section-vault-folders.png)

## Why Memory matters

Without memory, every agent session starts from zero. An agent might re-derive a decision you already made, propose a pattern you already rejected, or miss context about why code was written a certain way. The memory vault closes that gap: it captures the **why** behind changes and replays it automatically when relevant.

![Ax Command Center Memory Vault interface](/screenshots/cc-memory-vault-dark.png)

## How it works — overview

```
INGEST (write path)                              RECALL (read path)
                                                  
git post-commit ──► ax capture-git ──┐            ax_preflight (every turn)
git post-merge  ──► ax capture-git ──┤              │
agent turn end  ──► ax turn-hook ────┤              │
CLI: ax remember ────────────────────┤              ▼
MCP: ax_remember ────────────────────┤  embed()   recall_for_prompt(prompt, 3)
ax-admin: Add memory ────────────────┼──────►       │
                                     │            ┌─┴─────────────────────┐
                                  ax.db           │ FTS5 BM25 leg         │
                                  memories +      │ Vector cosine leg     │
                                  memories_fts    │ Reciprocal Rank       │
                                  + embedding     │ Fusion + decay(90d)   │
                                                  └───────────────────────┘
                                                    │
                                                    ▼
                                                  <ax_memories> block
                                                  injected into agent context
```

### Ingest paths

1. **Automatic — git commits.** Post-commit and post-merge hooks run `ax capture-git` after every commit. Non-trivial commit messages become `kind: git` archive memories linked to the files they touched. Below the message the memory holds the full commit id and its date, the agent turn that made the commit when the hooks recorded one (`Turn: turn-…`), and the changed files with their added and deleted lines (the first 20). A commit memory that an older build wrote with the message only gets these details on the next capture, unless you edited it. `ax recall <commit id> --depth archive` finds the commit memory, and `ax recall <commit id>` the turn that made it. Preflight does not inject them. A commit that states a decision becomes a candidate until a second source or `--confirm` enables it. Trivial subjects (merges, bumps, WIPs, typos, formatting, anything under 12 characters) are skipped. IDs are derived from the commit hash (`git-{hash12}`) so re-running never duplicates.

2. **Automatic — agent turns.** In Cursor and Claude Code, every agent turn becomes a local `kind: turn` memory with the prompt, the agent's final reply (the outcome), and the files and commit subjects when it changed any. The request and the answer are also written to the session's conversation (`ax durable read`). Preflight gives related past turns back to the agent, and `ax_history` answers "when did I change X". See [Per-turn memories](#per-turn-memories).

3. **Manual — you or your agent.** Run `ax remember` from the CLI, let agents store knowledge by calling `ax_remember` via MCP, or use **Add memory** on the ax-admin Memory page (it calls `ax_remember` and needs write access). All three paths run duplicate detection after saving.

4. **Injected — every agent turn.** When an agent calls `ax_preflight` (mandatory at the start of every turn per ax policy), the user's prompt is matched against long-term memories. The top 3 titles are injected, and the block stops at 6000 characters. Archive rows stay out. An open file raises a long-term memory whose cue is a symbol in that file. `depth=archive` then takes one hop over a memory link, a shared file, or a shared symbol cue. A changed embedding model is rewritten in the background on sync.

## Memory kinds

| Kind | Use for |
|---|---|
| `decision` | Why the team chose X over Y |
| `bug_fix` | Root cause + fix of a non-obvious bug |
| `architecture` | Structural knowledge (boundaries, data flow) |
| `convention` | Team rules that are not lintable |
| `note` | Everything else (default) |
| `git` | Auto-captured from commit history |
| `turn` | Auto-captured per agent turn. Hot for 90 days, then demoted to the archive. A JSONL crash copy is written first. The row stays fetchable |

## The recall algorithm

Recall uses **hybrid search**: a text ranking that decides the order, a vector leg that adds what the words missed, and a weight for time decay:

![The changes between two versions](/screenshots/ax-admin-detail-artifact-diff.png)

### Step 1 — FTS5 full-text search (lexical leg)

The query is tokenized, stop words are removed (English and Dutch), and each remaining token (minimum 3 characters) is quoted and joined with `OR`, together with its stem, so "paintings" also finds a memory that says "painted". A compound such as `backup-only-token` stays one phrase. This runs against a [FTS5](https://www.sqlite.org/fts5.html) virtual table that auto-syncs via triggers on every INSERT, UPDATE, and DELETE, and gives up to 100 candidates. ax then ranks those candidates itself: a BM25 score over the stemmed words and one over the words as typed, mixed, where a word counts for more the fewer candidates hold it, and a candidate that shares rare words with the best one moves up. When every word of the query is in more than half of the candidates, the FTS5 order stands. A candidate is read whole while the candidates together stay under 1 MB; above that each gets an equal share.

![Results from another period](/screenshots/ax-admin-detail-history-chat-other-period.png)

### Step 2 — Vector similarity (semantic leg)

The query is embedded locally into a fixed 256-dimensional vector by feature hashing (FNV-1a tokens and character trigrams). There is no model download. Stored embeddings are compared via cosine similarity. Matches below 0.1 similarity are discarded. A memory only this leg found is listed below the text matches (text 1.0 / vector 0.5 / graph 0.2 when an open file is on the memory). Hot rows stay an exact scan. Archive rows use sqlite-vec KNN. Keyword search, and a hot vector that parses as 256 floats, are not hidden by the stored model name. The archive index stores the active model, `hash-v1`. A row left on an older model stays out of that index until it is rewritten.

![An artifact open](/screenshots/ax-admin-page-memory-artifacts-open.png)

### Step 3 — Reciprocal Rank Fusion (RRF)

A rank becomes a score as in [Reciprocal Rank Fusion](https://plg.uwaterloo.ca/~gvcormac/cormacksigir09-rrf.pdf) with k=60. A memory the text ranking found takes its score from that rank alone; the vector rank counts only for a memory the text leg did not find:

![A question about a period with nothing in it](/screenshots/ax-admin-detail-history-period-fallback.png)

```
score(memory) = 1.0 / (k + rank_text + 1)      when the text leg found it
score(memory) = 0.5 / (k + rank_vector + 1)    otherwise
```

The two ranks were summed before, and a memory the hash happened to place first could then stand above the best text match. A memory that only the vector leg found still surfaces, below the first 60 text matches. After ranking, a hit whose text score is under 0.7 of the best hit is left out, and a query that barely overlaps the vault returns nothing.

![ax memory list](/screenshots/cli-run-memory-list.png)

### Step 4 — Confidence decay

The fused score is multiplied by the memory's **effective confidence**, which decays over time:

![ax memory forget --help](/screenshots/cli-help-memory-forget.png)

```
effective = confidence * 0.5 ^ (age_days / 90)
```

Confidence starts at 1.0 when a memory is created or updated. It halves every 90 days. This means:
- A 1-day-old memory retains ~99% of its confidence
- A 90-day-old memory retains ~50%
- A 180-day-old memory retains ~25%

![ax track history: every event of a pull request, newest first](/screenshots/cli-track-history.png)

Updating or re-saving a memory resets its confidence to 1.0. This prevents stale, outdated knowledge from dominating agent context while keeping fresh memories highly ranked.

![ax agent history --help](/screenshots/cli-help-agent-history.png)

### Step 5 — Use

ax counts every time a search, a recall or the pre-flight returns a memory (the table `ax_history_use` in the project's `.ax/history.db`). The score is then multiplied by a use weight:

![The retrieval behind an answer](/screenshots/ax-admin-detail-history-retrieval.png)

```
weight = (0.6 + 0.4 * 0.5 ^ (idle_days / 90)) * (1 + min(0.15, 0.05 * ln(1 + uses)))
```

`idle_days` counts from the last time the memory was returned, or from when it was made if it never was. A memory consulted yesterday keeps its full score however old it is; one nobody consulted for 90 days keeps 80%, and never less than 60%. Frequent use adds at most 15%. A strong match still beats a weak one: the weight only reorders memories that match about equally well. Use also never outweighs the words: a memory that holds more of the query's words moves above its neighbour when only the use weight put it lower. Recall by exact `id` or `cue` is not reweighed. A listing without a query (a session, a turn, a file) is not weighted and keeps its own order. Of two turns that match a query about equally (scores within 2%), the later one comes first, so a correction stands before the statement it corrects.

![ax bridge send --session: the accepted task becomes a durable task](/screenshots/cli-bridge-session.png)

### Clean up what nobody uses

Nothing is ever removed because it was not used. `ax_memory_manage` with `action: "cleanup"` lists the kept memories that no search, recall or pre-flight returned for `idleDays` (default 180), longest first, with how often each was used. It is a suggestion only. In ax-admin, **Memory → Vault** shows the same list in a **Clean up** card (90, 180 or 365 days); **Forget** on one row asks first and then removes that one memory. Forgetting a memory also forgets its use.

![ax-admin, Memory, Vault: the Clean up card with kept memories nobody consulted for a year, each with Forget](/screenshots/ax-admin-detail-memory-cleanup.png)

## Automatic injection via `ax_preflight`

This is the mechanism that makes memories useful without agent action:

![Earlier work for a prompt](/screenshots/ax-admin-detail-intel-earlier-work.png)

1. Every agent turn starts with `ax_preflight(prompt, files)` (mandatory per ax policy).
2. Preflight looks up a registered name first, then runs hybrid recall, and keeps at most 3 injectable memories. Archive rows, candidates, and rows that do not match the prompt are left out.
3. The memories block is at most 300 tokens by default (`context.memoryTokens` in `ax.json`). It stays even when required policy is already over the token budget. When nothing matches, that slice costs nothing.
4. Remaining matches are formatted as an `<ax_memories>` XML block (max 6,000 characters).
5. The block is appended to the inject string alongside policy rules.
6. Items that a delivered rule, skill, or memory links to with `[[...]]` are added too: one hop, at most five per turn (see [Linking rules, skills and memories](/guides/policy-engine/#linking-rules-skills-and-memories)). A linked memory joins the `<ax_memories>` block.

The agent receives titles and ids, not the full bodies. A body is a later `ax_recall` / `ax recall --id`. The block looks like this:

![A chat picked up again from its project](/screenshots/cli-session-resume.png)

```xml
<ax_memories note="Project memories matched for this prompt. Titles only; call ax_recall with the id or title for a body.">
- mem_8f2a [decision] We use tiktoken o200k_base for token counts
- mem_11c4 [bug_fix] Sonar proxy strips Content-Encoding after decompression
</ax_memories>
```

The agent treats these as established context — it never has to ask "have we decided this before?" because the answer arrives automatically.

![The ledger topic](/screenshots/ax-admin-detail-intel-topic.png)

### A chat without a project

A chat that has no project (the VS Code Agents window, an empty window, a terminal in the home folder) still gets a preflight. It holds your company and personal rules and skills and, when you set a default project for such chats (`ax history default-project <folder>`), that project's memories in the same `<ax_memories>` block. It opens with `<ax_no_project>`, so the agent knows that project rules, the code graph and project memory are not there. Without a default project it has no memories and says how to set one.

![ax history --help](/screenshots/cli-help-history.png)

### Memories kept by another tool

A memory an agent stored with GitHub Copilot's own memory tool (`store_memory`) stays in VS Code. `ax intel import-host --from vscode-copilot` turns those files into proposals in ax, without changing them; the optional machine rule `ax-only-memory` (switched on by `ax init --with policy` when Copilot is used here) keeps new memories in ax. See [GitHub Copilot](/guides/agent-hooks/#copilots-own-memory).

![ax init --help](/screenshots/cli-help-init.png)

## Explicit recall via `ax_recall`

Besides automatic injection, agents can explicitly search memories when they need deeper history:

![ax track history --types review_request_sent](/screenshots/cli-track-history-types.png)

- **By name.** `ax_recall` with `cue`, or `ax recall --cue NAME`. Exact match, every tier, including a demoted turn. An unknown cue is empty.
- **By id.** `ax_recall` with `id`, or `ax recall --id ID`. Returns that row and its cues.
- **Free text.** `ax_recall` with `query` and `depth` (`hot`, `archive`, or `backup`), or `ax recall QUERY --depth hot|archive|backup`. Hot skips the archive. Archive is only the archive, then one hop. Backup scans `.ax/backups/memory/` snapshots (`.zst` / `.jsonl`) and is not injected. Default depth is hot. `limit` defaults to 5. A turn is found by its original request, and each match names the session and turn it was written in (`sessionId`, `turnId`, and a **Written in** list in the text).
- **One turn.** `ax recall --session SESSION --turn TURN` (MCP: `fromSession`, `turn`) lists the memories of that turn without a query. Here `--session` names the chat that is read: the call is not counted on that session and does not become the current CLI session.
- **Count.** `ax_recall` with `countText` answers how many stored memories hold that exact text in their title or body. It is a count, not a ranked search, and `limit` does not apply.
- **History.** `ax_history` and `ax history --depth archive` list old turns, graph changes, and selected logs.
- **ax-admin.** The Memory page searches memories and history through `ax_recall` and `ax_history`.

![ax tool recall with countText answers a count; a session id that was never issued is refused](/screenshots/cli-memory-count.png)

Use explicit recall when you want to check "have we solved this before?" with more results than preflight delivers.

![The rounding plan open](/screenshots/ax-admin-detail-artifact.png)

## Contradiction detection

When a new memory is stored (via any path), ax runs `find_similar` with a cosine threshold of 0.80 against all existing memories. If near-duplicates are found:

![ax memory list --help](/screenshots/cli-help-memory-list.png)

- **MCP:** The response includes `similar[]` with the matching memories and a note asking the agent to check for contradictions.
- **CLI:** Prints "Similar existing memories (possible duplicate/contradiction)" with similarity percentages.

A near-duplicate is not deleted. Consolidation does not turn a turn or a commit into a decision because the body contains "because", "decided", or "decision", and it does not write a `supersedes` link from a similar memory. A decision is stored when a person confirms it. Schema 31 marks an old consolidation candidate rejected. Confirm restores that row and any similarity link that was revoked with it.

![ax turn status](/screenshots/cli-run-turn-status.png)

## The embedding model

The embedding model is entirely local — no API calls, no model files to download, fully deterministic across platforms:

![ax sessions repair --dry-run](/screenshots/cli-sessions-repair-dry-run.png)

- **Feature hashing:** Each word token is hashed (FNV-1a) into one of 256 dimensions with weight 2.0. Character trigrams (3-char sliding windows) are hashed with weight 1.0 for typo and morphology tolerance.
- **Sign randomization:** A second hash bit determines the sign of each feature, reducing collision bias.
- **L2 normalization:** The final vector is normalized to unit length, so cosine similarity equals the dot product.

Feature-hash embeddings give deterministic, typo-tolerant similarity that fuses well with FTS5. The stored model name is `hash-v1`. `ax neural status` (MCP: `ax_neural_status`) shows the Neural status: feedback rows, the measured token delta, rank latency per preflight, last evaluated precision, and promoted models. A number that was not measured reads as unavailable. Neural is required and stays on. `ax neural` and the `ax_neural_*` MCP tools return the same JSON. See [CLI](/reference/cli/#ax-neural) and [MCP](/reference/mcp-server/).

![ax neural status](/screenshots/cli-run-neural-status.png)

## Storage schema

Everything is stored locally in `.ax/ax.db` (SQLite):

![ax artifact list](/screenshots/cli-run-artifact-list.png)

| Table | Purpose |
|---|---|
| `memories` | id, kind, title, body, tags, files, confidence, source, timestamps, embedding, `tier` (`t0`–`t3`), `embedding_model`, `status` (`active` or `candidate`) |
| `memories_fts` | FTS5 index of id, title, body, and tags, kept in sync by triggers |
| `memory_cues` | Normalized cue, memory id, weight, and source (`title`, `tag`, `trigger`, `symbol`, `file`) |
| `memory_links` | `source` and `supersedes` links between a candidate and the episode it came from |
| `memory_vec` | sqlite-vec index used only for archive search |

Triggers keep the FTS5 index in sync automatically on INSERT, UPDATE, and DELETE — no manual reindexing needed. Deleting a memory also removes its cues, links, anchors, access log, and archive vector in one transaction.

![ax notes delete --help](/screenshots/cli-help-notes-delete.png)

### Source field values

| Source | Created by |
|---|---|
| `manual` | CLI `ax remember` |
| `mcp` | Agent calling `ax_remember` via MCP |
| `git` | `ax capture-git` (hooks or manual) |
| `turn-hook` | `ax turn-hook` (Cursor / Claude Code agent turn hooks) |
| `offline` | An offline event from `.ax/offline/`, imported by preflight (see below) |

## Offline events

When neither the ax MCP tools nor the `ax` command work, an agent writes its
decisions, lessons, test results and errors as JSON files in
`.ax/offline/pending/` (the format is in `.ax/offline/protocol.md`). Every
`ax_preflight` and `ax preflight` imports up to 25 of them in about 50 ms (`preflight_max_events`,
`preflight_budget_ms`)
and reports the counts under `offline` in its reply:

![ax preflight](/screenshots/cli-run-preflight.png)

- Each event becomes one memory with source `offline` and tag `offline`. The
  memory id is the event id, and the import records the event in the
  `offline_applied` table in the same transaction, so an event delivered
  twice is stored once.
- A `memory.updated` event with `expected_updated_at` is applied only when the
  memory still has that revision. A `memory.deleted` event is never applied
  by itself: it waits in `.ax/offline/conflicts/` for review.
- Events that are not valid wait in `.ax/offline/rejected/`, conflicts in
  `.ax/offline/conflicts/`, each with a receipt in `.ax/offline/receipts/`.
  Nothing is deleted.
- Session and turn events become a normal ax session with its turns. An
  agent that starts a chat offline names it `offline:<something>`; ax maps
  that name once to a real session id (`axs_…`) and keeps the mapping, so
  later events of the same chat land in the same session. Turn, spec and
  plan ids work the same way.
- Spec and plan events become drafts in the spec registry, with the same
  revision check as `ax spec-revise`. Plan progress and checkpoints become
  memories tagged `plan-progress` or `checkpoint`. Working-context events
  add their notes to the session's working context.

Preflight also writes `.ax/offline/context/latest.json` at most every five
minutes: what ax knew (recent sessions, working contexts, specs and plans,
recent decisions, rule names) and until when that is valid (24 hours). An
agent that cannot reach ax reads it, then the events still in `pending/`.
Rule bodies and secrets are never in it.

![ax intel scan-sessions --help](/screenshots/cli-help-intel-scan-sessions.png)

`ax_remember` `operationId` and `ax remember --operation-id` make a write
idempotent: the same id stores one memory, and an offline copy of the same
operation is recognised as already imported.

![ax remember --help](/screenshots/cli-help-remember.png)

### Recovering and configuring offline events

The [offline memory guide](/guides/offline-memory/) covers fallback,
integration, troubleshooting, migration and compatibility.
`ax offline status` and `ax offline doctor` show what waits and what is wrong;
`ax offline conflicts` lists what needs a person, and `ax offline resolve`
decides it (see the [CLI reference](/reference/cli/#ax-offline)). A
`memory.deleted` event is applied only after `ax offline resolve ID --apply --yes`.

![ax offline resolve --help](/screenshots/cli-help-offline-resolve.png)

Besides preflight, a local MCP server imports waiting events once after it
opens the project (an agent that reconnects starts a new server) and then
every 30 seconds while it runs. `ax offline sync` imports on demand, and
`ax offline sync --remote URL` uploads the events to a remote ax, which cannot
read your files itself. With it, the client also reports its own counts
(pending, conflicts, rejected, oldest pending) under an id derived from its
spool; the server keeps the last report per client, shown by
`ax offline clients` and the ax-admin page. Such a number is always shown as
last known, with its age, and a client that never reported is unknown, never
zero.

![ax offline sync --help](/screenshots/cli-help-offline-sync.png)

Every import that reaches a spool leaves its metrics in
`.ax/offline/sync-state.json`: when it ran, how long it took, its outcome and
trigger, the last success and how many failed in a row. A check that finds nothing
waiting writes nothing, so an idle preflight stays under a millisecond. A failure is logged
the first time, when its message changes, and after 2, 4, 8 and more repeats,
so a stuck store does not flood the log; the first success after failures is
logged once. The **Offline & recovery** page of
[ax-admin](/guides/remote-admin/#pages) shows all of it, with filters per
session, turn, spec, plan and step, and edits the settings below.

![ax savings tag-session --help](/screenshots/cli-help-savings-tag-session.png)

All of it is set under `"offline"` in `ax.json` (or `~/.ax/config.json` for
every project):

![ax notes set --help](/screenshots/cli-help-notes-set.png)

```json
{
  "offline": {
    "enabled": true,
    "auto_sync": true,
    "sync_on_startup": true,
    "sync_on_preflight": true,
    "sync_on_reconnect": true,
    "sync_interval_seconds": 30,
    "preflight_budget_ms": 50,
    "preflight_max_events": 25,
    "max_batch_size": 100,
    "max_event_size_bytes": 1048576,
    "max_storage_mb": 100,
    "archive_synced_events": true,
    "retention_days": 30,
    "export_context_snapshots": true,
    "conflict_policy": "defer"
  }
}
```

The project file wins over the user file, except that `"enabled": false` in
either one switches offline import off, and the smaller of two size limits
applies. Values outside their range are clamped and reported by
`ax offline status`. `conflict_policy` has one value, `defer`: a conflict
always waits for a person.

![ax offline status](/screenshots/cli-run-offline-status.png)

## Git auto-capture

After `ax init`, git hooks are installed that capture memories automatically:

![ax policy history](/screenshots/cli-run-policy-history.png)

| Hook | Command | Behavior |
|---|---|---|
| `post-commit` | `ax capture-git --limit 1 --quiet` | Captures the latest commit |
| `post-merge` | `ax capture-git --limit 20 --quiet` | Captures recent merged commits |

The capture process:
1. Runs `git log --no-merges` with the specified limit
2. Parses each commit's hash, subject, body, timestamp, and touched files (up to 20 per commit)
3. Skips trivial subjects: anything under 12 characters, or starting with "wip", "merge", "bump", "typo", "format", or "lint"
4. Uses `INSERT OR IGNORE` with deterministic IDs (`git-{first 12 chars of hash}`), so re-running is idempotent
5. Git memories start at confidence 0.8 and are stored in the archive. Preflight does not inject them. A commit that states a decision becomes a candidate until you confirm it.

![ax session start --help](/screenshots/cli-help-session-start.png)

You can also run `ax capture-git` manually to backfill history.

![ax capture-git --help](/screenshots/cli-help-capture-git.png)

## Per-turn memories

`ax install` adds agent hooks next to the read-guard, for Cursor (`~/.cursor/hooks.json`) and Claude Code (`~/.claude/settings.json`). Run `ax install` again after upgrading to get the Cursor reply hook.

![ax install --help](/screenshots/cli-help-install.png)

| Moment | Cursor | Claude Code | What runs |
|---|---|---|---|
| Turn start | `beforeSubmitPrompt` | `UserPromptSubmit` | `ax turn-hook start` saves a snapshot in `.ax/turns/`: the prompt (first 4,000 characters, secrets redacted), `HEAD`, and a content hash of every dirty file (a file over 32 MiB is fingerprinted by its size and modification time instead of being read) |
| Agent reply | `afterAgentResponse` | — | `ax turn-hook response` keeps the latest reply in the snapshot, secrets redacted |
| Turn end | `stop` | `Stop` (inside `ax stop-hook`) | `ax turn-hook end` compares the tree with the snapshot and writes one memory. Claude Code's reply comes from `last_assistant_message` |

Rules:

![The import preview](/screenshots/ax-admin-detail-history-import-preview.png)

- **Every turn.** A turn that changed files or made a commit is recorded with them: files whose content changed since the snapshot, new or deleted files, and commits made during the turn count. Files that were already dirty and not touched again do not, and neither do ax's own files under `.ax/` (database, logs, snapshots) except `.ax/policy/` and `.ax/memory/`. A turn that only answered a question is recorded too, with its request and its answer and no files, so `ax recall` and `ax history` find a chat that changed nothing.
- **The whole exchange in the conversation.** At turn start the hook writes the full request to the session's conversation as a `user` entry, and at turn end the answer as an `assistant` entry, secrets redacted. A text over 8,000 bytes is written as several entries in order. `ax durable read --session <id>` gives the exchange back. This needs a project with Git and `.ax/`; a client that only speaks MCP has no hooks, so its conversation holds what the agent itself writes with `ax_durable`.
- **One memory per turn.** The id comes from the conversation and the turn (Cursor's `generation_id`, or a per-conversation counter for Claude Code), so a retried hook never duplicates.
- **With the outcome.** The memory ends with `Outcome:` and the agent's final reply, up to 20,000 characters (longer replies end with `[truncated]`). A turn without a captured reply has no outcome section.
- **Parallel sessions keep their own turn.** Each conversation's snapshot names its own turn, so when two sessions work in the same project, a later session starting does not stop the first one's turn end from recording its outcome, files and commits.
- **Subagents don't end the turn.** Claude Code's `SubagentStop` still runs the policy check, but the turn memory waits for the main agent's `Stop`.
- **Given back while you work.** `ax_preflight` adds an `<ax_turn_history>` block with at most 3 related past turns, newest first: turns that changed a file passed in `files`, or turns that `ax_recall` finds for the prompt *and* that share at least 2 words of 4+ letters with it. Each line has the date, the prompt, the first 800 characters of the outcome, and up to 6 files. The block is at most 1,200 characters.
- **Local.** `turn` memories are still skipped by the `<ax_memories>` block, the memory titles list, and `ax memory export`.
- **Demoted after 90 days, backed up first.** Every turn end that writes moves `turn` and `file_change` memories older than 90 days to the archive. They are first appended to `.ax/backups/turn-memories-YYYY-MM-DD.jsonl`. If that write fails, nothing changes. The archived memory stays fetchable by id and by cue. No other kind is demoted by this job.
- **Change kind per file.** The memory body ends with a `Changes:` section (`A path`, `M path`, `D path`) so each file carries its change kind (added, modified, or deleted). Turns captured before this section existed only have `Files:`, without a change kind.
- **Secrets redacted.** API keys and tokens (`sk-…`, `ghp_…`, `AKIA…`, Slack `xox…`, Stripe, GitLab, npm and Google keys), JWTs, values of secret-named keys (`password=…`, `db_password=…`, `"api_key": "…"`, `client_secret: …`, `token = …`), `Authorization: Bearer …` and `Basic …` values (also inside a quoted header and as `Authorization:Bearer …`), the value of every credential parameter in a query (`?page=1&client_secret=…`), the password in `scheme://user:password@host`, and long hex or base64 runs are stored as `[redacted]`. Git commit titles are redacted the same way as their bodies.
- **Never blocks.** The hooks print nothing and always exit 0; outside a git repository or an ax project they do nothing.

The memory says *what* changed and what the agent reported, not *why*. Save the why with `ax_remember`.

![ax memory import --help](/screenshots/cli-help-memory-import.png)

### File-change memories from sync

When a sync or the file watcher re-indexes a file, ax writes a `file_change` memory titled `changed <path>`. Only paths the index keeps count: build output (`target`, `target-*` when gitignored), `node_modules`, `.git`, dot-folders such as `.claude/worktrees`, `ax.json` excludes, gitignored paths, and folders never get one. A batch of more than 20 changed files writes one summary memory instead, titled `changed N files in <folders>` and tagged `burst`, with the first 100 paths in its body. To remove such memories that older builds wrote, run `ax memory prune-file-changes` (a dry run) and then `ax memory prune-file-changes --apply`. See [CLI](/reference/cli/#ax-memory-prune-file-changes).

![ax memory --help](/screenshots/cli-help-memory.png)

### When did I change X?

`ax_history` (MCP) and `ax history` (CLI) list the turns and git commits that touched a file, a symbol, or a topic, newest first, with date and time, the prompt, the outcome (first 600 characters), the files, and the commits.

![ax notes list](/screenshots/cli-run-notes-list.png)

A turn that recorded no commit of its own shows **Commits after the turn** (`commitsAfter` in JSON): the commits made after it ended that touch one of its files, up to the next turn that changed those files. This covers a commit you or the agent made once the turn was over.

![ax turn checkpoint --help](/screenshots/cli-help-turn-checkpoint.png)

- A **file path** matches exactly or by its end (`review_language.rs` finds `crates/ax-core/src/review_language.rs`). `git log` for that path adds the commits.
- A **symbol name** resolves to the file it is defined in, then works like a path.
- **Anything else** is a topic. See [Questions about a topic](#questions-about-a-topic).
- `since` (`--since`, `YYYY-MM-DD`) drops older entries and `until` (`--until`) newer ones. `id` (`--id`) shows one turn with its full outcome.
- `id` with a **commit hash** (`ax history --id 5cfaca1`) shows that commit in full: author, date, message, every changed file with its status (A added, M modified, D deleted, R renamed) and line counts, and the diff. The diff stops at 60,000 characters; `diffChars` asks for more and `path` for one file's diff. The commit is read with `git show` from the project's repository, or from a folder a recorded chat ran in (`folder`); no other path is read.
- A JSON answer carries the repository's `remote` (the `origin` URL, without a user name or password), so a page can link a commit or pull request to the forge it lives on.
- `conversations` (`--conversations`) searches what was asked and answered in every session of the project, word for word, and names the session of each hit. Use it when you remember the words of a chat but not which chat it was.

When a prompt asks "wanneer heb ik…", "when did I…", "what did I change…" or "wat heb ik vorige week gedaan", preflight adds an `<ax_history_hint>` telling the agent to call `ax_history`.

![ax policy history --help](/screenshots/cli-help-policy-history.png)

<a id="what-did-i-do-last-week"></a>

### What did I do when?

Ask ax what you did in a period, about a topic, in a folder, with an agent or in a commit. `ax history` (CLI), `ax_history` (MCP) and the **History** page in AX Admin answer the same question.

![ax intel topic --help](/screenshots/cli-help-intel-topic.png)

Chats of other agents on this machine (Codex, Cursor, Copilot, Gemini) join this history through **Import chats** on the History page or `ax history import --vendor all`: see [Import agent chats](/guides/import-chats/). Chats you had on claude.ai can join it too: the same **Import chats** panel (or [`ax history import`](/reference/cli/#ax-history-import)) reads the claude.ai data export, shows per project how many turns it would add, and imports them. Conversations about ax that name no project are listed under **Unassigned** in the same panel, to assign to this project or remove. Each project keeps its history in its own `.ax/history.db` ([Where ax keeps your data](/getting-started/configuration/#where-ax-keeps-your-data)).

![ax session add --help](/screenshots/cli-help-session-add.png)

**A period alone** gives an overview: per day, every chat with what was asked and what was answered, and every commit. No search word is needed.

![ax intel overview](/screenshots/cli-run-intel-overview.png)

```bash
ax history "vorige week"
```

**A period with a topic** gives the turns, commits and chats about that topic in that period:

![ax intel turns --help](/screenshots/cli-help-intel-turns.png)

```bash
ax history "release flow" --since "last month"
```

A period can be English or Dutch. Put it in `--since` or `--until`, or inside the question:

![ax session get --help](/screenshots/cli-help-session-get.png)

- a date, `YYYY-MM-DD` (`2026-12-09`);
- `today` / `vandaag`, `yesterday` / `gisteren`, `eergisteren` (the day before yesterday);
- `this week` / `deze week`, `last week` / `vorige week` (Monday to Sunday);
- `this month`, `last month` / `vorige maand`, `this year` / `dit jaar`, `last year` / `vorig jaar`;
- a month: `in oktober`, `October 2025`, `begin november`, `eind november` (the first ten days, the days from the 21st);
- a date in words: `27 november`, `November 27th`, `3 december 2025`; without a year the newest such day;
- a weekday: `last Monday` / `afgelopen maandag`, `last weekend`;
- `last 3 days` / `laatste 3 dagen`, `afgelopen twee weken`, `the last 2 months`: until now;
- `since Monday` / `sinds maandag`, `sinds 1 december`: from there until now;
- `3 days ago` / `3 dagen geleden`: that one day; `two weeks ago` / `twee weken geleden`: that calendar week; `a month ago` / `een maand geleden`: that calendar month; `a year ago`: that year. A count may be a number or a word up to twelve;
- a week: `week 49` (the ISO week, of this year when it has begun), `week 2 2025`, `the week before last`;
- a quarter: `last quarter` / `vorig kwartaal`, `this quarter`, `Q3`, `Q3 2025`, `derde kwartaal`;
- a day of the month said alone: `the 12th` / `de 12e` is that day of this month, or of last month when it is still to come. In a question it is read when the question asks about nothing else;
- inside a question a month, a week, a quarter or a date that names no year is one of the last half year, and a day still to come is no period: "merge het op 24 december" is a plan. In `--since` it is the newest one.

![ax history for the day three days back, asked in Dutch and in English](/screenshots/cli-history-days-ago.png)

**Filters** narrow the answer. They combine with a period and a topic:

![ax durable read --help](/screenshots/cli-help-durable-read.png)

| Filter | Gives |
|---|---|
| `--agent copilot` | Only the chats of that agent |
| `--folder ax-validator` | Only the chats and commits of folders whose path holds that text. Inside this project; with `--all` on every project and folder |
| `--commit d3a22b86` | That commit, and the turns that made it |
| `--from-session <id>` | Only that session |
| `--all` | Every project and folder on this machine |

```bash
ax history eergisteren
ax history --agent copilot --since yesterday
ax history --all --folder ax-validator "last 3 days"
ax history --commit d3a22b86
ax history --since 2026-12-01 --until 2026-12-07
```

- The overview covers the chats of every project and folder this machine ran an agent in, so work done in a parent folder or another repository is in it too. Each chat names its folder.
- `--json` (MCP: the default JSON reply) gives the days, chats, turns and commits as data.

![ax history today --all lists per day the chats of every folder with their requests and answers, and the commits](/screenshots/cli-history-period.png)

**What was delivered.** A period question that asks what was delivered ("staat er iets over oplevering van functionaliteiten vandaag?", "what shipped this week?") starts with the period's merges and commits on every branch, grouped by feature: each merge's commits under the feature it names, other commits under the feature their subject names (`History chat: …`). JSON: `delivered`.

![ax track history --help](/screenshots/cli-help-track-history.png)

**A long period comes in pages.** An overview holds at most `--limit` requests (500 by default, 2000 at most): the newest of the period. When the period holds earlier ones, the answer says so instead of leaving them out: the text ends with a line that gives a cursor, and `--json` has `more: true` and `nextCursor`. The same call with `--cursor <cursor>` (MCP: `cursor`) gives the page before it, and the last page has no cursor. Together the pages hold every request exactly once.

![ax intel earlier --help](/screenshots/cli-help-intel-earlier.png)

```bash
ax history "last 30 days" --json
ax history "last 30 days" --json --cursor <nextCursor>
```

![ax history today --limit 1 shows one request and the line with the cursor of the earlier page](/screenshots/cli-history-pages.png)

**Over MCP**, `ax_history` takes the same: `query`, `previous`, `since`, `until`, `agent`, `fromSession`, `folder`, `commit`, `conversations`, `kind`, `allProjects`, `limit`, `cursor`, `depth` and `id`.

![ax notes list --help](/screenshots/cli-help-notes-list.png)

<a id="questions-about-a-topic"></a>

### Questions about a topic

A question about a subject ("geef mij informatie over het animeren van de icons in de sidebar", "what did we decide about pull requests?") is answered from every source over all time, unless the question names a period or you pass `since` / `until`:

![ax notes show --help](/screenshots/cli-help-notes-show.png)

- the requests and answers of every chat;
- agent turns and the Vault;
- rules and skills;
- specs (`docs/specs/<slug>/SPEC.md`, with their approval date);
- project memory and the docs;
- commits on every branch, and the commits that implement a matching spec or rule.

How ax gets there:

![ax artifact diff --help](/screenshots/cli-help-artifact-diff.png)

1. **The question becomes a topic.** Question and filler words are dropped, in Dutch and English: "geef", "mij", "informatie over", "met betrekking tot", "kan je", "tell me about", "what". What is left is the topic ("animeren icons sidebar"). Each topic word also matches its other forms and a few synonyms (icon / icoon, sidebar / nav / navigation, animate / animatie / plays).
2. **A match needs the topic, not one loose word.** A text counts when it holds two of the topic's terms (half of them for a long topic). In a long text they must sit close together, and terms next to each other score higher. A broad word such as "admin" or "page" never counts alone.
3. **Ranking.** What was asked comes first, then the spec or rule, then the commits, then chats, turns, memories and docs. When the search model is on ([Semantic search](/guides/semantic-search/)), the candidates are reranked by meaning with it. When more findings hold every word of the topic than the model ranks (ten), or the topic is one word, their word order stands and the model is not loaded: the answer then has `"reranked": 0` and a `note` that says so. The answer says how it ranked: `retrieval: {"mode": "semantic", "model": "multilingual-e5-small"}`, or `"mode": "lexical"` with a `note` saying why (no model on, or the model took longer than 4 seconds). Every answer backend (the local model, Claude Code, Copilot, Codex, Cursor, or ax alone) words the same findings, so they all get this ranking.
4. **A threshold, never noise.** When nothing passes, the answer says so and names what was searched: `Nothing relevant found about "kubernetes autoscaling". Searched chats and requests, agent turns, Vault, … over all time.` A question that holds no topic at all, such as praise ("heel erg leuk!"), is not searched.

A long message is scored item by item (numbered or bulleted items, else paragraphs); one item is quoted alone, and an item under a line that introduces asks counts as an ask.

![ax session end --help](/screenshots/cli-help-session-end.png)

A follow-up without a topic of its own ("heel erg leuk, maar ik bedoel natuurlijk hoe laat.") is read as a refinement of the chat's previous question: pass that question as `previous`.

![ax artifact show --help](/screenshots/cli-help-artifact-show.png)

<a id="questions-about-ax-itself"></a>

### Questions about ax itself

Questions about the program are answered from ax's own state, never from a search of the history: the build ("hoe laat is deze laatste versie gebouwd?"), the index ("wanneer was de laatste index?"), the models, the answer backend, the server, the cache and token usage. `ax_history` answers them with `system` set to `build`, `index`, `models`, `backend`, `server`, `cache` or `usage`.

![ax artifact search --help](/screenshots/cli-help-artifact-search.png)

Every ax program carries the commit it was built from and when it was built:

![ax artifact list --help](/screenshots/cli-help-artifact-list.png)

```bash
ax version
# ax 2026.11.0
# commit 5f2c1a9e0, built 2026-12-12 15:40 (UTC+01:00)
```

`ax_status` has it as `build` and in its text (`Program: …`), together with the last index time in local time. The MCP `serverInfo` carries `commit` and `builtAt`, and AX Admin's `/api/remote/info` shows both programs: `serverBuild` (the ax server it is connected to) and `adminBuild` (AX Admin itself).

![ax turn status --help](/screenshots/cli-help-turn-status.png)

**Rerun the retrieval check.** Every question that got a bad answer is kept in `crates/ax-usage/tests/fixtures/history_questions.json` with what a good answer holds. The check reads a project's databases read-only and prints the top three findings before and after, the hit rate and the latency:

![ax artifact update --help](/screenshots/cli-help-artifact-update.png)

```bash
AX_EVAL_ROOT=~/io/ax cargo test -p ax-usage --test history_eval -- --ignored --nocapture
```

**Memories in a period.** `ax recall` and `ax_recall` take `--since` and `--until` (MCP: `since`, `until`) as dates or as periods in words too:

![ax session update --help](/screenshots/cli-help-session-update.png)

```bash
ax recall "lock" --since "vorige week"
```

To find memories by meaning instead of by their words, see [Semantic search](/guides/semantic-search/).

![ax memory get --help](/screenshots/cli-help-memory-get.png)

#### History in AX Admin

**Persistent Memory → History** (`/memory/history`) shows the same in the browser, with one search box at the top:

![The Artifacts page](/screenshots/ax-admin-page-memory-artifacts.png)

- Ask in your own words, in English or Dutch: "what did I do yesterday?", "why was the ledger total wrong?", a topic, a file, a symbol or a commit.
- The box searches all history of the open project at once: agent turns, commits, its chats, and the memories (decisions, fixes, lessons). Memories are found by their words and, with [semantic search](/guides/semantic-search/) on, by meaning; such a hit says **found by meaning**.
- A period in the question ("gisteren", "vorige week", "last 3 days") is understood and shows those days.
- The period buttons narrow the search: **All time** (the default), **Today**, **Yesterday**, **This week**, **Last week**, **Last 30 days**, **This month**, **Last month** and **Dates** for a range of your own.
- With an empty box, the page shows every chat and commit on a timeline, newest first; older weeks load while you scroll.
- **Filters** opens fields for agent, folder or project, commit and session.

The timeline has one section per day. Its header stays at the top while you scroll the day and counts its chats, requests and commits. Down the left runs a rail with the time of each row:

![ax turn event --help](/screenshots/cli-help-turn-event.png)

- A **chat** (speech bubble, accent colour) shows its title, the agent, the folder it ran in and its number of requests.
- A **commit** (commit icon, blue) shows its short hash, its subject and its repository. The hash opens the commit on its forge in a new tab, and a pull request, issue or work item in the subject, such as `(#42)`, `Merge pull request #43` or `AB#123`, opens there too.
- Three or more commits in a row, with no chat between them, fold into one **burst**: the number of commits, their time span and repositories. Open it for the list.

![AX Admin History: one search box over all history, and the timeline of a day](/screenshots/ax-admin-page-memory-history.png)

**Commits link to their forge.** Wherever AX Admin shows a commit (the timeline and a day, the commits that followed a chat, the sources of an answer, the files changed in a period, a commit in the Vault), its short hash links to that commit on the repository's own site. ax reads the address from the repository's git remote (`origin`, else the first one), in https or ssh form, without any user name or password: GitHub and GitHub Enterprise (`/commit/<sha>`), GitLab, also self-hosted (`/-/commit/<sha>`), Azure DevOps on dev.azure.com and visualstudio.com (`/commit/<sha>`) and Bitbucket (`/commits/<sha>`). References in a subject open the pull request (GitHub `/pull/N`, GitLab `/-/merge_requests/N`, Azure DevOps `/pullrequest/N`, Bitbucket `/pull-requests/N`); `AB#123` opens the work item in Azure Boards when the remote is on Azure DevOps. A hash whose repository has no remote stays plain, with a button that copies it.

![AX Admin History: yesterday's commits, each hash a link to GitHub and the pull request in a subject linked too](/screenshots/ax-admin-detail-history-commit-links.png)

Open a chat to see:

![ax intel overview --help](/screenshots/cli-help-intel-overview.png)

- its requests as a small timeline, each with its time and the answer; a request whose text was not recorded takes the first sentence of its answer as its title, with *no request recorded* beside it;
- **Show more** where a request or answer is longer than the row, and **Read the full chat** where the history kept only its first line;
- the files the session touched and the commits that followed in its folder;
- the files the chat changed as a folder tree: changed files highlighted, folders with their counts, and per folder **Show N other files**, which lists the files of that folder the chat did not change, greyed out as *not included*;
- the other memories it stored as a short list; a memory whose title was a client wrapper (a relayed message, a background task) gets a readable title;
- the session by its name with its short id beside it, and **Open session**, **Its memories** and **Its calls**.

![AX Admin History: an open chat with its requests, answers and the commits that followed](/screenshots/ax-admin-detail-history-chat.png)

**Tree | List** above the files switches the folder tree to a flat list: one line per file with its full path, sorted **By path** or **By changes**, the changed files bright and, with **Show the other files of these folders**, the rest greyed out as *not included*. The choice is remembered in this browser, per place: History, the Vault, the Files page, a commit's files, Specs, Rules and Skills (where List is *No grouping*) and every Raw data view each keep their own.

![AX Admin History: the files of a chat in the List view, with full paths and the files not included greyed out](/screenshots/ax-admin-detail-history-chat-list.png)

On top comes the answer, in the language of the question, built from what was found:

![ax memory edit --help](/screenshots/cli-help-memory-edit.png)

- **The topic.** The question's own words are kept and the frame is left out ("kan je mij in een lijstje opsommen wat je met betrekking tot geheugenopslag gedaan hebt" is about *geheugenopslag*). Related words in both languages are added, also for parts of a Dutch compound: *geheugenopslag* searches *memory*, *storage*, *vault*, *remember* and *engram* too. Each word is a search of its own over turns, commits and chats, and the memories are searched with all of them.
- **The evidence.** Only what holds a topic word is kept; near-identical turns, chats and commits fold into one, so the same work is not listed three times.
- **The answer.** A list of what was **done**: one line per piece of work, said as its outcome (a turn's outcome, a commit's subject), never a chat snippet cut off inside a word. A turn and the commits it made are one line. Each line ends in small numbered chips, its **citations**.
- **The sources** under it are numbered cards: a chip scrolls to its card. A card links to where the item lives: a **chat** by its session's name (it opens in a blade with the chat's requests and answers), a **commit** by its short hash (it opens in a blade, below), an **agent turn** (its request and answer in a blade), a **memory** (the Vault), **files** (the Files page), and the **pull requests**, **issues** and **work items** the text names, which open on the forge in a new tab.

A **period in the question** ("gisteren", "vorige week", "in het verleden") wins over the period button, and the answer says so: *Using Yesterday from your question*.

![ax memory export --help](/screenshots/cli-help-memory-export.png)

**How much time?** A question such as "hoeveel tijd is er gisteren besteed?" is worked out from the request times, never guessed: per chat, the time between requests less than 15 minutes apart counts, a request on its own counts 2 minutes, and time when chats ran side by side counts once. The answer shows the total, how it was worked out, the time per agent, and each chat with its time, requests and span, linked to the chat. The answer model does not write this answer.

![ax intel proposals --help](/screenshots/cli-help-intel-proposals.png)

**Which files changed?** A question such as "welke bestanden zijn vandaag aangepast" is answered from the real commits of the period (in the folders your chats ran in), never by the model: the files as a tree, each with its status (**A**dded, **M**odified, **D**eleted, **R**enamed), its added and removed lines, the commits that touched it (a hash opens the commit) and links to the Files page and the forge.

![AX Admin History: the files changed yesterday as a tree with status, lines and commits](/screenshots/ax-admin-detail-history-files.png)

**The model never makes things up.** ax gathers the evidence and computes what can be computed (file lists, counts, time spent, dates, hashes, session names); the model only words it. Every answer it writes is checked against its evidence before you see it, in ax (`ax_answer`) and again in AX Admin: a line that names a file, code name, commit, number or date the evidence does not hold is dropped, and with numbered evidence every bullet must cite a source. When nothing survives, or nothing was found, the answer says *Nothing found for …* or shows ax's own answer.

![ax session handoff --help](/screenshots/cli-help-session-handoff.png)

The **Chats** and **Memories** lists under the answer keep to the period, put the closest matches first, give a relayed or wrapped message its readable title (or leave it out when it has none), and list unconfirmed *Candidate* memories after the confirmed ones. Their sessions are shown by name and open the chat in a blade; their commits open the commit.

![AX Admin History: an answer as a list of what was done, each line citing its numbered sources](/screenshots/ax-admin-detail-history-answer.png)

**A commit** opens like a git UI: its short hash links to the commit on the forge, with the author and date, the message as Markdown, `Co-Authored-By` and other trailers as people, the pull requests, issues and work items it names, and a diffstat bar with the lines added and removed. The changed files form a folder tree with their status letter, `+added` in green and `−removed` in red, or *binary*. A file opens its coloured diff, and its link opens the file as it was in that commit on the forge. A long diff shows **Show more**.

![AX Admin History: a commit in a blade with its files as a tree and a coloured diff](/screenshots/ax-admin-detail-history-commit.png)

The **Vault** shows a commit memory the same way, also one kept by an older build: its message, the files and their line counts are read from the memory, and the status letters, the author and the diffs from the repository when the commit is there.

![AX Admin Vault: a commit memory shown like a git UI](/screenshots/ax-admin-detail-vault-commit.png)

**Wrapped messages read as people wrote them.** Agents often receive a message inside an envelope: a coordinator's `<relay>` with the person's message cited in it, a `<wake>`, a `<task-notification>`, an `<agent-message>`, or the preamble of a conversation that was continued. ax takes the human text out of it everywhere a title or a turn is shown: the person's own message for a relay (else the coordinator's note), the message of a wake, the summary of a task notification, and the first sentence of an agent report. A small chip names the envelope: **Coordinator**, **Wake**, **Task update**, **Agent report** or **Continued**. A session's title is its first real request, cut at a word, never a tag or a bare link. In a chat where every prompt came in a relay, that is the person's first cited message, read from the turn memory, since older records kept only the relay's first line. Sessions, the Vault, History, `ax sessions`, `ax history` and `ax_history` all show this clean text. Older sessions and memories are cleaned when they are read; nothing in the database is changed. New turn memories get the clean title when they are kept.

![ax sessions --help](/screenshots/cli-help-sessions.png)

In **Sessions** each turn shows its clean line with the chip; the stored form appears only when you open the turn, under **Raw**, in colour.

![AX Admin Sessions: clean titles and turns with an envelope chip, never a tag](/screenshots/ax-admin-detail-sessions-clean.png)

In the **Vault** a turn kept from a relay reads like a conversation: the person's message first, quoted with their name and the time; the coordinator's context and note after it, labelled; then the answer as Markdown. The chat is a chip that opens the session. The original envelope is in a closed **Raw** section. History's turn blade and chat panel show a request the same way.

![AX Admin Vault: a turn from a coordinator relay, the person's message quoted first](/screenshots/ax-admin-detail-vault-turn.png)

**Links to the forge** are built from the repository's remote, over https or ssh: GitHub and GitHub Enterprise, GitLab (also self-hosted, with nested groups), Bitbucket Cloud and Bitbucket Server, Gitea and Forgejo (and Codeberg), Azure DevOps (`dev.azure.com`, `*.visualstudio.com` and the ssh `v3` form), and any other https host as a plain repository page. References found in commit messages, turns and branch names: `#42`, `(#42)`, `PR 564`, `pull request #12`, `Merged PR 1234`, `!8` and `MR 8` (GitLab), `AB#1234` and `work item 1234` (Azure Boards), and full pull request, issue and work item URLs. On Azure DevOps a bare `#55` is a work item.

![ax turn finish --help](/screenshots/cli-help-turn-finish.png)

The same references are links in all text AX Admin shows: turns and coordinator notes, Vault memories, History answers, evidence and blades, Sessions, Markdown answers, and under a prompt in the call log. In free text, `PR 564`, `PR #564`, `pull request 564`, `owner/repo#564` and forge URLs link straight away; a bare `#564` links only in `(#564)` or after words such as *fixes*, *closes*, *issue* or *see*, so `#fff`, a `## heading` or *step #2* stay text. The project's remote comes from `ax_status` (`remote`).

![ax notes --help](/screenshots/cli-help-notes.png)

While the answer is on its way, the page shows the CLI's spinner with its changing words. While the answer is on its way, the page shows the CLI's spinner with its changing words:

![AX Admin History: the spinner and its words while a question is answered](/screenshots/ax-admin-detail-history-thinking.png)

With an [answer model](/guides/semantic-search/#answers) on, the answer on top is written by that model instead, from the same numbered evidence: one bullet per piece of work in the past tense, facts about the same work merged, facts off the topic left out, and each bullet ending in the numbers of its sources, which show as the same citation chips. It streams in as Markdown, with code, JSON and XML in coloured blocks (JSON and XML pretty-printed), and links in lists and tables are links. Without an answer model the page writes the summary itself. Animations stop when the system asks for reduced motion. The answer model never replaces your agent; it only words what ax found.

![AX Admin History: the answer model's streamed answer with its reaction on the question](/screenshots/ax-admin-detail-history-model-answer.png)

**A chat with ax.** The answer is the start of a chat, like a chat with Claude, over the panel's full width: your question at the right edge in a soft bubble, ax's answers at the left edge in a card with the small ax mark at the far left, each with its time; the newest at the bottom. Prose keeps a readable line length. The header names the answer backend chosen under Settings ("Answers by Claude CLI", "Answers by ax's local model"), so do the lines shown while it writes, and an answer says which backend wrote it. The search bar above folds away with its chevron, so the chat sits at the top of the page; folded, it is one line with the question and the period, and a click opens it again. The page remembers whether it is folded. A period in the question also selects that period's chip, so the chips, the composer chip and the answer agree; the note "Using … from your question" only shows when you pick another chip afterwards. Tables use the whole column, wrap their cells and keep their header in view. The panel grows with the conversation up to most of the window; then the messages scroll inside it, and the composer stays in view at the bottom of the panel or of the window: a raised card with chips for what the chat is about (the period and filters here), a **+** menu (**New chat**, **Reply to the last answer**, **Copy the chat as Markdown**), the answer model's name (or *No model*) and send, or **Stop** while ax writes. While an answer is written your question stays in view at the top of the thread with the answer growing under it; scroll and the thread stays where you put it, and **Jump to latest** brings you back. Under the thread is the composer: **Enter** sends, **Shift+Enter** starts a new line, and while ax writes a **Stop** button ends the answer. A follow-up keeps its context: the last six turns go to the answer model together with the same numbered evidence as the first answer, so "and the second one?" works, and every answer, also a follow-up, a regenerated one and one sent again, passes the same check against that evidence before it is shown. The chat is kept per page for the browser tab, so it survives a reload; **New chat** starts over. A new question in the search box starts a new chat. Without an answer model the page answers the first question itself, and follow-ups ask you to turn a model on. A question that only names a period ("wat deed je gisteren", "what did I do last week") is always answered by ax itself from that period's chats, requests and commits; the model adds a short summary on top when it has one that passes the check. Under it the period's work is a row of closed disclosures (*14 merged*, *3 pull requests*, *84 commits*, *5 chats*); the rows open only when you click one or ask for them ("toon de commits", "in een tabel", "welke bestanden"). Whenever the model gives no usable answer (an error, no answer in time, or nothing left after the check) ax shows its own answer with a small note, never an empty failure; a period with nothing in it says so with its dates, such as "Nothing found for yesterday (Fri 11 Dec)". A follow-up that names another period ("wat gebeurde er vandaag?") is answered with that period's own overview, and one that names a period and a layout ("toon dat van vandaag in een tabel", "laat de bestanden van vandaag als boom zien") gets that period in that layout; the composer's period chip moves with it, and one that corrects the date ("dat klopt niet, het is zaterdag") gets a direct answer from the clock, in the language you wrote in. A follow-up that asks for the same answer in another layout ("zet het in een tabel", "as a list", "per day", "per project", "only the commits") is laid out by ax itself from the period's data, with each commit hash and pull request linked; one that asks to group the work ("kan je dat groeperen qua functionaliteit?", "group it by feature") is grouped by ax itself, at once and without the model, by area (AX Admin, History and search, Docs and site, Release and deploy, Dependencies and so on, from a commit's scope or "Area:" prefix, the branch a merge names, or its words), the biggest group first and what fits nowhere under *Other*; grouped and in a table ("geef mij gegroepeerd alle activiteiten qua functionaliteit in een tabel") it is one row per area with its commits, chats and a few examples, also when that is the first question; a follow-up about code, rules, calls, status, specs or notes goes to [Ask ax](#ask-ax-anything-about-your-project), which looks it up with ax's own tools.

![The Rules page with Shared with you closed to one line above the project's own rules](/screenshots/ax-admin-shared-routes-closed.png)

- **What ax found, as components.** Under a period's answer ax lists its chats and commits: a chat as a thread row with its agent, folder and time, its last requests under a connector line, and its name as a link to the session; a commit as a row with its hash linked to the forge and its pull requests as chips, merged ones (from a merge commit) grouped as *N merged*. Point at, or tab to, a hash, pull request or session for a card with what ax holds about it: the subject, repository and number, author, date, files and lines, or the agent, folder, requests and time span; a field ax does not have is left out, and **Escape** closes the card. "In een tabel" shows the same rows as a table you sort by a column head, "als lijst" as the list, and "als boom" as a tree per day; the text that is copied stays Markdown.
- **Files and code.** "Welke bestanden heb ik gisteren gewijzigd?", "which files changed today", "laat de bestanden als boom zien" and "wat is er aan ledger.rs veranderd?" are answered from the period's commits: the files in the same tree as a chat's files, with **Tree** and **List**, git's status letters in colour and `+added −removed`; choose a file for a blade with every commit that changed it, newest first, each with its diff and old and new line numbers. "Laat de code van record_payment zien" or "show the source of Ledger::record" shows the symbol's source from the index, in colour with a copy button. None of this is written by a model.
- **Reactions.** Every message can get emoji reactions; ax adds none of its own, except 👀 on your question while a slow answer is looked up, gone when the answer is there. The picker has a search field, a **Recent** row (kept in this browser), the emoji by category with a category bar at the bottom, and the name of the emoji under the pointer; the arrow keys move through it, **Enter** picks, **Escape** closes. Reactions show as chips with a count under the message; click one to add or take away yours.
- **The action bar.** Under every message, shown when you point at it or tab to it: **Add reaction**, **Reply** (puts the message in the composer as a quote), **Copy** (the text, with a *Copied* toast) and **More**: **Copy as Markdown**, **Edit & resend** for your own messages (what came after it goes), **Regenerate** for an answer, and **Delete from this chat**.

![AX Admin History: a chat with ax of two turns, a reaction, the reaction picker and the action bar](/screenshots/ax-admin-detail-history-chat-thread.png)

![AX Admin History: a period's chats and commits as threads and rows, a commit's hover card, and the same data as a tree](/screenshots/ax-admin-detail-history-chat-components.png)

![AX Admin History: a follow-up laid out as a sortable table with linked hashes and pull requests](/screenshots/ax-admin-detail-history-chat-table.png)

**Scopes.** The composer's chips say what the next question is about. The question's own period is a dashed chip; click it to choose another, or remove it. Type **/** in the composer for the scope picker: periods, sources (Chats, Commits, Vault, Specs, Rules, Project memory, Code), agents, folders, sessions, and a file or folder you type as a path. Typing filters it, the arrow keys move, **Enter** adds and **Escape** closes. It opens at once; the agents, folders and sessions of the last 30 days load once, the first time. Each chosen scope is a chip you change with a click or remove with its ×, and it narrows the search: the period, agent, session and folder go to `ax_history`, a file is searched for, and the sources choose what the answer is drawn from (Code, Specs and Rules go to Ask ax). A follow-up about a topic of its own ("kan je mij informatie geven over de animatie van de border?") is searched afresh over all time, not in the chat's period, unless you set a period scope; its answer has no period overview or commit rows under it. A follow-up that points back ("en wat was daarvan het belangrijkste?") stays with what the chat found.

![Sources finds a folder with rules on a synced Google Drive and adds it with one click](/screenshots/ax-admin-shared-routes-found.png)

The chat has one scroll area: a table in an answer grows with its rows and only scrolls sideways when its columns do not fit, so the wheel over it scrolls the chat, and the end of the chat is never hidden behind the composer. The composer shows the focus lap like the other text boxes, with a faint border tint as the keyboard cue and no ring.

![AX Admin History: the scope chips in the composer and the / picker with periods and sources](/screenshots/ax-admin-detail-history-chat-scopes.png)

![AX Admin History: the search bar folded to one line, the work grouped by area in a table, and today's work in a table after a question about yesterday](/screenshots/ax-admin-detail-history-chat-gary.png)

![AX Admin History: a file of the period in a blade with its diff and line numbers](/screenshots/ax-admin-detail-history-chat-files.png)

![AX Admin History: the source of a symbol in the chat, in colour with a copy button](/screenshots/ax-admin-detail-history-chat-code.png)

**Ask ax from anywhere.** With an answer model on, the **Jump to** palette in the header (⌘K) also takes a whole question: **Ask ax: …** comes first when the text reads as a question or matches no page, and last otherwise. Choosing it opens History with that question as the first message of a new chat. Without an answer model the palette only jumps.

![AX Admin Jump to: a question with the Ask ax entry on top](/screenshots/ax-admin-detail-palette-ask.png)

A question, answered from all history and the memories:

![AX Admin History: a question in plain words, with the memories that answer it](/screenshots/ax-admin-detail-history-question.png)

**An agent turn** opens in a blade. Its header has the request as the title (cut at a word, never in the middle of one), then chips for when it was, the agent, and the chat it happened in (a link to the chat by its name), with **Open in the Vault** at the end. Under it come sections, each only when it has something: **Request**, the whole ask; **Answer**, the agent's outcome as Markdown with its bold lead words; **Commits**, each with its hash linked to the forge, its title, the branch it was pushed to when the answer says so, and a card with author, date and size when you point at the hash; and **Files**, each file once as a tree (or a list) with its status letter and lines added and removed. Choose a file to see its diff. ax reads these sections from the turn memory's `Files:`, `Commits:`, `Changes:` and `Outcome:` blocks, so the blocks never show as raw text. A session whose first message starts with a link is named by its words, not by the link.

![AX Admin History: an agent turn in a blade with its request, answer, commit and files](/screenshots/ax-admin-detail-history-turn.png)

**How ax searched.** Under a topic answer a small note says how ax found its sources: *searched by meaning (multilingual-e5-small)* when the search model ranked them, or *searched by words*; point at it for the details. Specs, rules, skills, project notes and docs that ax_history finds join the numbered sources. A question that names no period is asked over all time: the period chip only narrows it when you chose that chip yourself since the last question. A question about ax itself ("hoe laat is deze laatste versie gebouwd", "en wanneer was de laatste index dan gedaan?") is answered from ax's own state as it comes, and a follow-up without a topic of its own ("ik bedoel natuurlijk hoe laat") refines the question before it.

![ax notes append --help](/screenshots/cli-help-notes-append.png)

**Code → Search** finds names in the code. A question typed there ("wat is er eergisteren gedaan?") is recognised, and **Search in History** asks it on the History page:

![AX Admin Search: a question is sent to History](/screenshots/ax-admin-detail-search-question.png)

Over MCP, `ax_history` with `format: "json"` returns the answer's JSON as its text and is always returned whole, with its structured part: a program that asks for data gets all of it in one call, however long the day was. Without `format: "json"` a long answer is kept in the context cache and read on through `ax_expand`.

![ax durable compact --help](/screenshots/cli-help-durable-compact.png)

### Chats: this project, or every folder

Every agent turn is kept in the running ax, also when the folder has no `.ax` and is no git repository. The turn keeps the folder it came from (`source_dir`):

![ax turn --help](/screenshots/cli-help-turn.png)

- In a folder inside an ax project, the turn belongs to that project.
- In a git worktree, the turn belongs to the worktree's main checkout, with the worktree as its folder.
- In any other folder, the turn is kept in the central store under that folder.

`ax history <words>` also searches what was asked and answered in the chats of this project, through a full-text index, and lists the best hit of each chat. What was said in another project or folder stays there: it is not found from this one. `ax history <words> --all` (over MCP: `ax_history` with `allProjects: true`) searches the chats of every folder on this machine and names the folder of each hit. A `--folder` filter narrows the answer and does not widen it: alone it stays inside this project, and with `--all` it picks folders on the whole machine. A period overview (`ax history today`) follows the same rule: this project's chats and commits, every project and folder with `--all`. An ask that is both a turn of this project and a chat line is listed once, as the turn with its id, files and commits. What holds the question word for word comes first.

![ax turn begin --help](/screenshots/cli-help-turn-begin.png)

**Older chats.** `ax history import --vendor all` (or `ax history --import-chats`) reads the chats of every agent on this machine, Claude Code transcripts under `~/.claude/projects/` included, and adds every request and answer to the store, with its folder and time. After that, new chats are added on their own (at most every 5 minutes). The first run reads everything. A chat that ax already recorded is not added twice. See [Import agent chats](/guides/import-chats/).

![ax durable --help](/screenshots/cli-help-durable.png)

### Ask ax anything about your project

The History page, Code search and **Ask ax** in Jump to take more than history questions. ax sorts a question into the kinds it can answer from its own data, in Dutch or English, and several at once:

![ax intel accept --help](/screenshots/cli-help-intel-accept.png)

| Kind | Example | Where the facts come from |
|---|---|---|
| Activity in a period | *Wat heb ik gisteren gedaan?* | `ax_history` |
| Files changed | *Welke bestanden zijn vandaag aangepast?* | `ax_history` (commits of the period) |
| Time spent | *Hoeveel tijd heb ik gisteren besteed?* | worked out from `ax_history` request times |
| A commit, PR, issue or work item | *What did PR #42 change?* | `ax_history` (by hash or reference) |
| Chats and sessions | *Which sessions ran today?* | `ax_sessions` |
| Decisions and memories | *Wat hebben we besloten over de opslag?* | `ax_recall` |
| Project notes | *What do the project notes say about releases?* | `ax_project_memory` |
| Code: where, how, who calls, impact | *Wie roept record_payment aan?* | `ax_search`, `ax_explore`, `ax_callers`, `ax_impact` |
| Rules and skills | *Which rules apply to AX Admin?* | `ax_rules` |
| Tool calls, savings, costs, failures | *Welke tool calls zijn vandaag mislukt?* | `ax_logs`, `ax_tool_economics` |
| Index, models, status | *Is de index bijgewerkt?* | `ax_status` |
| Specs and plans | *Welke specs zijn goedgekeurd?* | `ax_specs` |

The words of the question decide the kind first. Only when none fits does the answer model choose, and then only from the numbered list of read-only tools in the [answer catalogue](/reference/answer-tools/). That catalogue is generated from ax's own tool registry. Every tool is marked a **fact source** (it reads), an **action** (it writes or changes) or **internal**, and a test fails when a new tool is not marked. The model picks tools, never values: ax fills in the arguments and checks them against the tool's schema. Only actions that read are allowed, so an answer can never call a tool that writes.

![ax durable fork --help](/screenshots/cli-help-durable-fork.png)

ax runs the calls. Each line a tool returns becomes a numbered fact; headings, notices and source listings are left out. Counts and time spent are worked out by ax. The model words the answer over the numbered facts, and ax drops every line that names a file, code name, commit, number or date the facts do not hold. Without a model, the facts themselves are the answer. A question ax has no data for gets the list of questions it can answer, never a guess.

![ax turn fail --help](/screenshots/cli-help-turn-fail.png)

Under the answer, **Consulted** shows a chip per source, such as *Code · 1 snippet* or *Rules · 12 rules*, with the tools behind it. A chip opens the exact calls: the tool, its arguments, the same call on the command line (`ax tool <name> --args '…'`, and the dedicated command where there is one) and what it returned. AX Admin's own reads are not written to the call log, so they are shown here.

![AX Admin History: a code question answered from ax's code tools, with the facts and the sources consulted](/screenshots/ax-admin-detail-ask-ax-code.png)

![AX Admin History: a source chip opened, with the exact call, its CLI form and its result](/screenshots/ax-admin-detail-ask-ax-calls.png)

![AX Admin History: a rules and status question, two kinds in one answer](/screenshots/ax-admin-detail-ask-ax-rules.png)

### History in the preflight

- A prompt that asks about a period ("wat heb ik eergisteren gedaan") gets the overview of that period in an `<ax_period_history>` block.
- Other prompts can get `<ax_chat_history>`: up to 3 earlier chats about the same topic, from any folder.
- `<ax_recent_work>` lists the latest requests in this project's other chats from the last two days, so a new chat starts where the others ended.

The last two are optional blocks: they drop out first when the context budget is tight.

![ax artifact --help](/screenshots/cli-help-artifact.png)

```bash
ax history review_language.rs
ax history resolve_review_language --since 2026-09-01
ax history --id turn-1a2b3c4d5e6f7a8b
```

To switch it off for a project, set this in `ax.json`:

![ax durable append --help](/screenshots/cli-help-durable-append.png)

```json
{ "memory": { "perTurn": false } }
```

To record only the turns that changed files or made a commit, and write nothing to the conversation from the hooks, set `chatTurns` to `false`:

![ax session fork --help](/screenshots/cli-help-session-fork.png)

```json
{ "memory": { "chatTurns": false } }
```

![A turn that changed no file, recorded by the hooks: the session's turn and its conversation](/screenshots/cli-chat-turn.png)

`AX_NO_STOP_HOOK=1` switches it off (together with the Claude turn-end policy check) for one environment.

![ax memory reindex --help](/screenshots/cli-help-memory-reindex.png)

### What a turn delivered

A turn memory is a summary. The delivery is the original: when `ax turn finish` closes a turn, ax also writes an immutable manifest and keeps the bytes of the request, the output, the patch and the changed files in the project database. `ax delivery manifest`, `artifact` and `replay` read them back and rebuild the delivered tree in a separate directory, verified against the tree id of the manifest. See [`ax delivery`](/reference/cli/#ax-delivery-manifestartifactreplay).

![ax delivery manifest and ax delivery replay in a terminal](/screenshots/cli-delivery.png)

## Benchmark

`scripts/memory-bench.sh` scores a fixed coding fixture and a plain BM25 baseline, then writes `benchmarks/memory/results/<commit>.json`. The bundled LongMemEval and LoCoMo files are shape samples, not the public datasets. A missing dataset is recorded as skipped. The harness does not open the project vault. When `AX_LONGMEMEVAL_PATH` or `AX_LOCOMO_PATH` points at a real dataset, the set gets two scores. The `text_stack` score is ax's text ranking over the whole set in memory (normalization, stemming, a BM25 mix and a sibling boost), without the candidate search and the floor of `ax recall`; its constants are chosen on half of the set and the result reports the other half as `held_out`. The `recall_scorer` score is `ax recall` itself over a temporary vault, with the candidate search, the text ranking, the vector leg and abstention, on all of LoCoMo and on one LongMemEval-S question in ten, with the share of its results that are evidence (`precision`) and the same two halves. Both stand next to plain BM25 and are given as recall (the share of all evidence found), hit rate (at least one piece of evidence found) and MRR, per question type; `benchmarks/memory/README.md` explains each field. The shape samples use `scorer: bm25`.

![ax session resume --help](/screenshots/cli-help-session-resume.png)

## CLI

```bash
# Store a decision
ax remember "We use tiktoken o200k_base for token counts; chars/4 was 30% off" \
  --kind decision --tag tokenizer --file crates/ax-usage/src/tokenizer.rs

# Search memories
ax recall "why tiktoken"
ax recall "tokenizer" --limit 10 --json

# Check the project database, then repair it
ax db check
ax db repair

# Capture git history
ax capture-git --limit 100
ax capture-git --limit 1 --quiet    # same as the post-commit hook
```

See the [CLI reference](/reference/cli/#memory-vault) for all flags and options.

![ax intel summarize --help](/screenshots/cli-help-intel-summarize.png)

## MCP tools

Agents get two tools from the ax MCP server:

![ax artifact create --help](/screenshots/cli-help-artifact-create.png)

- **`ax_remember`** — store a memory (`body`, optional `title`, `kind`, `tags`, `files`). Source is set to `mcp`. The response includes similar existing memories so the agent can flag contradictions.
- **`ax_recall`** — free-text search returning scored matches and a formatted inject block.

Preflight injection means agents usually don't need to call `ax_recall` explicitly — relevant memories arrive with policy rules at turn start.

![ax intel --help](/screenshots/cli-help-intel.png)

The MCP server's `initialize` response includes guidance for agents:

![ax durable handoff --help](/screenshots/cli-help-durable-handoff.png)

> *Memory vault: when you make a durable decision, fix a tricky bug, or establish a convention, store it with `ax_remember`. Use `ax_recall` to search past decisions before re-deriving them. Relevant memories are auto-injected via `ax_preflight`.*

## ax-admin

[ax-admin](/guides/remote-admin/) is the visual interface for a headless ax. It connects to the remote MCP address of an Ax (`ax mcp remote serve`) and uses the same memory tools as an agent:

![ax mcp remote serve --help: the server a cloud deploy runs](/screenshots/cli-help-mcp-remote-serve.png)

- **Memory page** — search memories and history. It is shown when the server offers `ax_recall`, `ax_history`, and `ax_remember`.
- **Add memory** — stores a memory through `ax_remember`. It appears only when the connection has write access.
- **Tools page** — runs any tool the server offers, including `ax_recall` with `cue`, `id`, or `depth`, from a form built from the tool's input schema.

Everything else on this page is done from the CLI or through MCP: `ax remember --confirm`, `ax remember --purge`, `ax capture-git`, `ax memory export`, and `ax memory import`.

![ax intel dismiss --help](/screenshots/cli-help-intel-dismiss.png)

The full ax, which is no longer released, also has a Memory page in its Command Center, with a detail panel, file diffs, a review inbox, and a "Capture from git" button; see [Command Center](/guides/command-center/).

![ax session compact --help](/screenshots/cli-help-session-compact.png)

## Best practices

- **Store decisions, not facts.** "We use X because Y" is a good memory. "X is a library" is not — the agent can find that in code.
- **Include the why.** A memory saying "use tiktoken" is less useful than "use tiktoken o200k_base because chars/4 was 30% off on real prompts."
- **Link files.** Memories with file paths are more likely to surface when agents work on those files.
- **Clean up contradictions.** When a decision changes, delete or update the old memory. The duplicate warning helps, but periodic review keeps the vault sharp.
- **Let git hooks capture automatically.** After `ax init`, commit messages flow into the vault without manual steps. Write meaningful commit messages and they become agent context for free.
- **Use kinds.** Categorizing memories as `decision`, `bug_fix`, `architecture`, or `convention` helps both humans and recall ranking.

## Related

- [Policy Engine](/guides/policy-engine/) — rules and skills injected alongside memories
- [MCP server reference](/reference/mcp-server/) — `ax_remember` and `ax_recall` tool schemas
- [CLI reference](/reference/cli/#memory-vault) — `ax remember`, `ax recall`, `ax capture-git`

## Folder docs

A `doc` memory is a file imported from a folder on disk: one per `.md`, `.markdown`, or `.txt` file, tagged `folder:<name>`, with source `folder`. `ax_recall` and `ax recall` find them. Like turns, they are left out of preflight's memory titles and the git-shared memory export.

![ax artifact restore --help](/screenshots/cli-help-artifact-restore.png)

Adding a folder and syncing it is done in the Command Center of the full ax, which is no longer released. Headless ax has no command or MCP tool for it. See [Obsidian vault → Folders](/guides/obsidian-vault/#folders).

![ax mcp remote init without flags writes .ax/remote-mcp.json and prints the key once and the serve command](/screenshots/cli-remote-init-defaults.png)

## Project boundaries and linked context

Working notes, durable transcripts and cached expansions belong to the active
canonical project. Reusing a session ID in another project does not transfer
those records. A context reset preserves durable notes while invalidating graph
reuse acknowledgements.

![Adopting a global rule whose id the project already has asks first](/screenshots/ax-admin-shared-routes-replace.png)

Preflight resolves wiki links using a lightweight ID/title catalog, then loads
only selected memory bodies by ID, capped at five linked items. The catalog still
scales with the number of titles; this is not a claim of constant-time lookup.
Use `ax_policy_index({ action: "audit" })` to review memory origins and body hashes
without exposing or altering their bodies. Background dedup is advisory: project
content is not automatically promoted to global policy.

![New memory modal — centered modal with blurred backdrop, title, kind selector, body field, and save action](/screenshots/cc-modal-composer-dark.png)
