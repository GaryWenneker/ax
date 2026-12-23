---
title: Project intelligence
description: What ax keeps about your work on a project, per person in .ax/ - turn summaries, topic notes, versioned artifacts and proposed memories - and how agents read and write it.
---

Project intelligence is what ax knows about the work done on a project: what was asked, what came out, which documents were written, and what is worth remembering. A new agent turn about a topic starts with that context, so the agent does not re-derive what an earlier turn already found.

![Earlier work for a prompt](/screenshots/ax-admin-detail-intel-earlier-work.png)

Everything lives in the project's `.ax/` folder. It is per person and never goes into git: `.ax/.gitignore` keeps it out, and each folder ax writes adds its own `.gitignore` as well.

![AX Admin: Project intelligence with topics, proposed memories and kept turns](/screenshots/ax-admin-page-memory-intel.png)

## Where it is stored

| Folder | What it holds | Written by |
|---|---|---|
| `.ax/memory/` | [Project memory](/guides/project-memory/): `MEMORY.md` (the index) and one Markdown note per topic | the agent (`ax_project_memory`), you (`ax notes`, AX Admin) |
| `.ax/artifacts/<slug>/` | One versioned document: `v1.md`, `v2.md`, ... and `meta.json` (title, kind, topic, session, created, updated, versions with their note) | the agent (`ax_artifact`), you (`ax artifact`, AX Admin) |
| `.ax/intel/turns.jsonl` | One line per finished turn: request, outcome, changed files, commits, session, a summary, and who sent the request when it was not you | ax itself, when a turn finishes |
| `.ax/intel/summaries.jsonl` | The local answer model's 1-3 sentence summary of a turn | ax, in the background |
| `.ax/intel/promoted.jsonl` | What ax added to the topic notes by itself, one line per source, so it is added once | ax itself, when a turn finishes |
| `.ax/intel/proposals.jsonl` | Memories proposed after a turn, with their status (pending, accepted, merged, dismissed) | the answer model or the agent (`ax_intel action=propose`) |
| the memory vault (`.ax/ax.db`) | Decisions, fixes, lessons and conventions with a trigger name | the agent (`ax_remember`), or accepting a proposal |

All files are append-only JSON lines or plain Markdown. A newer line for the same id replaces the older one. Text that looks like a credential is stored as `[redacted]`.

![ax history today --all lists per day the chats of every folder with their requests and answers, and the commits](/screenshots/cli-history-period.png)

## How ax writes it

**Every finished turn.** When a turn finishes (an [IDE hook](/guides/agent-hooks/), `ax turn finish`, or the next preflight closing it), ax writes a line to `.ax/intel/turns.jsonl` with a summary it builds without a model:

![ax turn finish --help](/screenshots/cli-help-turn-finish.png)

```text
Asked: Fix the ledger total that was off by one cent. Result: The ledger total is right again: rounding happens once, in Money::from_cents. Changed 2 file(s): src/money.rs, src/ledger.rs. Commits: 3f2a9c1e Round money once, at the edge.
```

- **A turn is one turn of one chat.** An IDE hook numbers the turns of each chat from 1, so ax tells a turn apart by its session and its id together. The first turn of every chat is its own turn, in the list of turns, in Earlier work and for the answer model's summary.
- **How much is kept.** A request up to 4000 characters, an outcome up to 1200.
- **Who asked.** When the request did not come from you, the line says who sent it in `speaker` (the table below). A turn with a `speaker` never adds a directive to the topic notes: "from now on…" in a message another agent sent is that agent's plan, not your convention.

| `speaker` | The request was |
|---|---|
| (absent) | your own words, also when a coordinator relayed them |
| `Task update` | a background task reporting that it finished |
| `Agent report` | another agent's message |
| `Coordinator` | a coordinator session's own note, with no words of yours in it |
| `Wake` | a wake message with no human message in it |

**With the local answer model.** When an [answer model](/guides/semantic-search/) is active, ax starts `ax intel summarize` in the background after the turn. It never makes the turn wait. The model writes a better 1-3 sentence summary and proposes at most two memories. Set `AX_INTEL_MODEL_SUMMARY=0` to switch this off.

![ax intel summarize --help](/screenshots/cli-help-intel-summarize.png)

**Duplicates are merged.** A proposal that repeats a pending one (same trigger, same title, or text that is at least 80% the same) is not added again. Accepting a proposal that repeats a vault memory merges it: the existing memory gets the new trigger name and the proposal is marked `merged`. `ax intel dedupe` lists duplicate vault memories; `--apply` keeps the newest of each group, switches the others off and links them to it (`supersedes`).

![ax intel --help](/screenshots/cli-help-intel.png)

**Topic notes, filled by ax.** After every turn, for every agent (Claude Code, GitHub Copilot, Cursor, Codex, the local model and the CLI all end a turn through ax), ax adds the durable lines of that turn to the topic notes in `.ax/memory/`. Nobody has to ask for it:

![ax notes lists the project memory notes and previews the preflight block for a prompt](/screenshots/cli-notes.png)

| Source | Example line | Source tag |
|---|---|---|
| A directive the user stated ("from now on…", "you must…", "voortaan…", `@rule`) | `From now on always store money as integer cents.` | `session <id> turn <id>` |
| An approved spec | `Approved spec: Billing in integer cents.` | `spec <id> r<revision>` |
| An approved rule captured from a directive | `Never commit generated protobuf files to git.` | `rule <id>` |
| A vault decision or convention with a trigger name | `Deploys run only from the main branch.` | `memory <id> trigger <name>` |

Each line goes to the note whose topic or description fits it best, else to `conventions`, `specs` or `decisions`, and ends with its source:

![ax history today --limit 1 shows one request and the line with the cursor of the earlier page](/screenshots/cli-history-pages.png)

```text
- 2026-12-12: From now on always store money as integer cents. (source: session 3f1c… turn trn_e74d8cf9)
```

ax never invents a line. A line without a source is refused, and so is a line from a draft (a spec revision or rule that is not approved), a line that looks like it holds a secret, and a line that repeats one already in the note (from any agent). Chit-chat states no directive and adds nothing. A note ax fills is capped at 8,000 characters: the oldest lines ax wrote go first, lines you wrote stay. `MEMORY.md` is rewritten with every change. A line you delete does not come back: `.ax/intel/promoted.jsonl` remembers what was added. `AX_INTEL_PROMOTE=0` switches it off; `ax intel promote` runs the same step by hand.

![ax intel scan-sessions --help](/screenshots/cli-help-intel-scan-sessions.png)

## How the agent writes it: the capture skill

ax seeds a `capture` skill into every project and IDE (and the startup skill and IDE rules point to it). At the end of a turn it tells the agent to store what matters, in the right place:

![A turn recorded by the agent hooks](/screenshots/cli-chat-turn.png)

| What came out of the turn | Where it goes |
|---|---|
| A decision, a tricky fix, a lesson or a convention | `ax_remember` with a trigger name |
| Lasting knowledge about a topic, or a preference of the user | the topic's project note: `ax_project_memory action=set` |
| A phase result: did X, result Y, next Z | one dated line: `ax_project_memory action=append` |
| A plan, report or overview someone will read again | `ax_artifact action=create`, later `update` for a new version |

It also says what not to store: trivia, anything already in the code or git history, and never a secret, key or password.

![Code in a chat](/screenshots/ax-admin-detail-history-chat-code.png)

## How the agent reads it: Earlier work

Every `ax_preflight` and every prompt hook looks for earlier work on the prompt: the kept turns that are about it, and the project note or artifact topic it names. When it finds some, it adds a section within a budget of 2400 characters:

![A note open](/screenshots/ax-admin-detail-project-memory-note.png)

```text
<ax_section name="earlier_work">
Earlier work on ledger:
Turns (newest first):
- 2026-12-12 session "Fix the ledger total" (axs_6f0569a1): Asked: Fix the ledger total that was off by one cent. Result: The ledger total is right again: rounding happens once, in Money::from_cents.
Decisions:
- decision Round money once, at the edge (e9cd7025-...)
Note: ledger (ax_project_memory action=get topic=ledger); latest: - 2026-12-11: search orders by amount, then date
Artifacts:
- plan "Ledger rounding plan" v2 (ledger-rounding-plan, updated 2026-12-12): ax_artifact action=get slug=ledger-rounding-plan
</ax_section>
```

- **Rare words count.** A word weighs by how few kept turns use it. One rare word ("bridge") finds its turns; everyday words ("release", "merge", "klaar") find nothing on their own, however many of them match.
- **Everyday words, recent work.** A prompt of everyday words only gets at most two turns of the last three days that have all of them in what was asked or in how the answer opens.
- **Left out: test runs.** A one-turn chat whose request other chats asked too, and that changed and committed nothing, repeats a question to measure the answer. Its turn is never shown.
- **Left out: what the chat still has.** The three newest turns of the chat that asks are in its context already.
- **A notification is shown by what it found.** A turn whose request only reports that something finished (`Task update`, `Agent report`) is found by its answer and shown as `Result: …`.
- **A reply names nothing.** "Ja", "ga door" or "yes, build it" has no words of its own, so no earlier work is searched for it. Rules and skills are matched on the question the chat's last answer closed with; a long answer is kept with its start and its end for that.
- **The same request sent again** by two sessions counts once: its best turn.

Each turn names its session by name and id, so the agent (or you in AX Admin) can open that chat. Later turns of the same session do not get the block again while it is unchanged: they get one line saying it is already in the context. A changed block (a new turn, artifact or decision) is shown in full again.

![ax sessions get with a page of three turns and the line that names the next page](/screenshots/cli-sessions-get-pages.png)

Cost: reading the topic, the turns and the artifacts takes about 0.5 ms on a small project. ax reads only the last 1 MB of `turns.jsonl`. With 5000 kept turns of 1.1 KB each, that was the newest 949 turns, and the section took 6-8 ms in a release build and 56-80 ms in a debug build.

![A topic open](/screenshots/ax-admin-page-memory-intel-open.png)


## How a new chat starts: where work was left

A new chat knows nothing of the project's last sessions, and its first prompt is often too short to find them. So the first `ax_preflight` of a chat gets one more section, whatever the prompt says. An agent whose host runs ax's prompt hook (Claude Code) gets it with its first prompt, without calling preflight:

![ax intel resume --help](/screenshots/cli-help-intel-resume.png)

```text
<ax_section name="where_you_left_off">
Where work in this project was left (you are on branch feat/public-address; sessions on it or on the files changed now first):
- 2026-12-20 session "Public address" (axs_6f0569a1), 4 turn(s), this branch
  Stopped at (turn 5, no outcome kept): "Now add the pictures to the docs page"
  Before that it ended (turn 4): The address works behind an access key. Not checked: the sign-in page on a phone. The docs still need pictures.
  The person asked last: "Put the admin behind an access key"; before that "Open the admin at a public address"
  Commits: 6f1e2d3c Admin: sign in with an access key at the public address
  Changed 3 file(s): crates/ax-admin/src/public.rs, crates/ax-admin/src/server.rs, crates/ax-admin/tests/public_address.rs
- 2026-12-19 session "Fix the ledger total" (axs_22c1b7e0), 2 turn(s), 1 of the files changed now, on branch fix/ledger
  Ended (turn 2): The ledger total is right again. Tests pass.
  The person asked last: "The total is off by a cent"
The last turns of one session in full: ax_intel action=resume sessionId=<id> (CLI: ax intel resume --session-id <id>).
Project notes kept (read one with ax_project_memory action=get topic=<name>):
- ledger: How money is rounded and summed
- release-flow: How ax is released
</ax_section>
```

- **Which sessions.** At most three, of the last 14 days, other than the chat itself. A session that worked on the branch that is checked out, or changed a file that is changed now, comes first; then the newest.
- **How a session ended.** Its newest outcome, on one line: up to 2,000 characters for the first session and 420 for a later one. What is still open or not checked is usually said after the first sentence, so the section does not stop there. A longer outcome is shown with its start and its end and ` […] ` where the middle was left out: an outcome opens with where things stand and closes with what is still open.
- **Where a session stopped.** A request that got no outcome is named first (`Stopped at`): the newest kept turn when it has no outcome, or a turn an IDE hook saw start and never saw end (the prompt it wrote to `.ax/turns`). A message from another agent or a background task says who sent it.
- **What the person asked.** The last one or two requests in the person's own words. The name of a session is only its first prompt. A finished background task and a message from another agent are not the person's request.
- **What it changed.** The branches it worked on when they are not the one checked out, its newest commits and files with how many there are in all.
- **Room.** The section is at most 4,000 characters. Room goes by need: the first session counts for four parts, a later one for two, and a session that needs less than its part leaves the rest to the others. Where a session stopped, how it ended and what the person asked come first; a long outcome is shortened before what the person asked is left out. What is left goes to the commits, then the files. The notes index keeps 800 characters of its own, so long sessions do not push it out.
- **One session in full.** `ax intel resume --session-id <id>` (MCP: `ax_intel action=resume sessionId=<id>`) gives the last six kept turns of that session, oldest first, each with what was asked, the outcome, its commits and files: the newest outcome whole, older ones shorter. `--limit` takes up to 20 turns; the start of an id is enough when one session starts so. It reads every kept turn, not only the last 1 MB.
- **The whole outcome.** The turns file keeps an outcome up to 4,000 characters (it was 1,200). The memory of the turn in the vault keeps up to 20,000, also for turns from before this change, so the section and `--session-id` read the outcome there when the vault holds more. It is taken only when it starts like the outcome the turns file kept: two chats can both have a turn 3.
- **A chat that asks to go on.** When the first prompt of a new chat only says to go on ("ga verder", "continue", "hervat", a bare "ja"), the first session also gets the turns before its last one, oldest first, each with what was asked and its outcome: at most three turns and 2,000 characters more. The chat then needs no second call to see how the session got where it stopped.
- **The branch of a turn.** Every kept turn names the git branch it worked on (`branch`). An IDE hook reads it in the folder its agent ran in, so a worktree counts as its own branch. Turns kept before this have none.
- **Not work to pick up.** A test run (see Earlier work), and a chat of one turn that left no outcome. A longer session whose turns kept no outcome (its hook passed no reply) takes no place among the three: at most two of them are named after the others, one line each, with the request they stopped at and what the person asked last, in at most 600 characters on top of the section.
- **A turn ended twice.** When a hook ends the same turn a second time without the reply, the outcome the first time kept stays.
- **The notes index.** Every topic of the project's notes with its one line, at most twelve, so the agent sees what is kept and opens the note it needs.
- **Once per chat.** Later turns of the chat do not get the section again, and a preflight within two minutes of the hook that sent it leaves it out. `ax intel resume` (MCP: `ax_intel action=resume`) gives it at any time, for the branch checked out or `--branch <name>`, up to ten sessions.
- **Which topic.** A prompt of at most twelve words that fits two or more topics equally gets a `which_topic` section that names them, so the agent asks instead of guessing one.

## What a feature took

`ax intel features` counts the kept turns per feature: how many turns it took, how many of them the person asked for in their own words, in how many sessions, with how many commits and files, and over which days.

![ax intel features --help](/screenshots/cli-help-intel-features.png)

```text
9 of 14 kept turn(s) belong to a feature: 6 name their branch, 3 got it from a commit a pull request merged. 1 more made a commit that no merge commit brought in.
- feat/ledger (pull request 7): 6 turn(s), 3 asked by the person, 2 session(s), 4 commit(s), 5 file(s), 2026-12-19 to 2026-12-21; 3 turn(s) placed by their commits
- fix/legend: 3 turn(s), 1 asked by the person, 1 session(s), 1 commit(s), 2 file(s), 2026-12-22
```

- **A feature is a branch.** A turn belongs to the branch it names (see "The branch of a turn" above). The pull request is the one that merged that branch with a merge commit, read from the default branch's history of the last 120 days.
- **Turns from before turns named their branch** are placed by their commits: a turn that made a commit a pull request merged belongs to that pull request's branch. The list says how many turns of a feature were placed so. A turn that named no branch and made no commit is not placed: nothing in it says what it worked on.
- **A squashed pull request** leaves no merge commit, so its commits cannot be traced to a branch. The first line counts the turns that made such a commit.
- **Asked by the person** leaves out a finished background task and a message from another agent.
- **Nothing is kept for it.** The list is counted when it is asked for, from the turns file and two calls of git.
- An agent without the ax tools names its branch in an offline event (`payload.branch` of `turn.completed`); the branch that is checked out where ax runs is never taken for it.

## Artifacts

An artifact is a document that outlives the turn: a plan, report, overview, spec, review, notes or a plain document. Every change is a new version; nothing is overwritten.

![ax track history: every event of a pull request, newest first](/screenshots/cli-track-history.png)

```bash
ax artifact create --title "Ledger rounding plan" --kind plan --topic ledger < plan.md
ax artifact update ledger-rounding-plan --note "half to even and a property test" < plan-v2.md
ax artifact diff ledger-rounding-plan --from 1 --to 2
ax artifact restore ledger-rounding-plan 1
ax artifact list
ax artifact search rounding
```

The MCP tool `ax_artifact` has the same actions: `list`, `search`, `get`, `attachment`, `create`, `update`, `diff`, `restore` and `delete`.

![ax artifact list](/screenshots/cli-run-artifact-list.png)

### Attachments

A version can carry files next to its text: screenshots, an HTML page, a data file. ax copies each file into the artifact (`blobs/<sha256>`, stored once however many versions name it), so the original may go. A version lists its attachments with name, size, type and hash; attaching, replacing (the same name) or removing one is a new version that keeps the text, and `restore` brings back the attachments of the old version too.

![An artifact open](/screenshots/ax-admin-page-memory-artifacts-open.png)

```bash
ax artifact create --title "Footer visual proof" --kind report --body "# Footer" --attach shots/home.png
ax artifact update footer-visual-proof --attach shots/home.png --note "after the fix"
ax artifact attachment footer-visual-proof home.png --version 1 --out /tmp/home-v1.png
```

An attachment is at most 25 MiB; a version holds at most 200 MiB in at most 200 attachments. Over MCP, `attachments` is `[{path}]` or `[{name, dataBase64}]` (a remote server accepts only the bytes, never a path on the server), and `attachment` with `base64: true` returns one inline up to 5 MB. `delete` removes what ax wrote (`meta.json`, the versions and `blobs/`) and keeps anything else in the folder, such as an `assets/` folder made by hand; the answer names what it kept.

![AX Admin: an artifact open in a blade with its version picker](/screenshots/ax-admin-detail-artifact.png)

In AX Admin, **Persistent Memory → Artifacts** lists them (search and filter by kind). A row opens the artifact in a blade: pick a version (its attachments are listed with type and size), see the coloured changes between two versions, restore an old one, edit it into a new version, copy a link to this view or export the version as a `.md` file. There is no public hosting: a link opens AX Admin.

![AX Admin: the coloured changes between two versions](/screenshots/ax-admin-detail-artifact-diff.png)

## Proposed memories and topics in AX Admin

**Persistent Memory → Project intelligence** shows per topic what ax knows. A topic opens in a blade with its note (editable), the memories that name it, its artifacts and its recent turns. Proposed memories can be accepted, edited or dismissed. **What an agent gets** shows the Earlier work section a preflight would add for a prompt you type.

![AX Admin: one topic with its note, memories, artifacts and turns](/screenshots/ax-admin-detail-intel-topic.png)

## Facts from the agents' session folders

Besides their turns, agents keep what they learned in files of their own. ax reads those (never changes them) and proposes the durable facts in them as memories:

![Import agent chats](/screenshots/ax-admin-detail-history-import-agents.png)

| Agent | Read from |
|---|---|
| GitHub Copilot CLI | `~/.copilot/session-state/<session>/checkpoints/*.md` (its technical details), `plan.md` and `files/*.md`; the session's folder comes from its `events.jsonl` |
| Claude Code | `~/.claude/projects/<folder>/memory/*.md` (one fact per file; the index `MEMORY.md` is skipped) and `~/.claude/plans/*.md` |
| Cursor | `~/.cursor/plans/*.md` |
| VS Code Copilot Chat | the memory tool's notes per workspace (`workspaceStorage/<id>/GitHub.copilot-chat/memory-tool/memories/*.md`) |
| Gemini CLI | the `Gemini Added Memories` of `~/.gemini/GEMINI.md` |
| Codex | what its memory pipeline took from each thread (`stage1_outputs` in `~/.codex/memories_<n>.sqlite`, one fact per thread; the thread's folder comes from `threads.cwd` in `~/.codex/state_<n>.sqlite`) and the Markdown under `~/.codex/memories/` (machine-wide). The databases are opened read-only; one whose log holds changes is copied first |

From checkpoints and plans only list lines of durable sections (technical details, decisions, conventions, lessons, notes) count, and only lines that read like a lasting fact (`always`, `never`, `must`, `because`, a fix or a root cause). Left out: pull request and ticket status, to-dos and next steps, anything time-bound (`today`, `currently`), lines that read like a secret, and code or path lists.

![Commit lines with pull request links](/screenshots/ax-admin-detail-history-commit-links.png)

A session belongs to the ax project its folder is in; sessions of another project are left for that project, and plans and machine-wide memories that name no folder are counted as without a project. Each fact gets a stable id from the agent, session, file and text, so a later scan recognises it. A fact is not proposed again when it was proposed before (also when it was dismissed), when the vault already holds it, or when a rule or skill in `.agents/` already says it. Unchanged files are not read again.

![A chat picked up again from its project](/screenshots/cli-session-resume.png)

Proposals are never confirmed by themselves: they wait in **Project intelligence** (and `ax intel proposals --origin session-state`), each with the file it came from. ax runs the scan in the background at most every 6 hours, on preflight and on a history read (`AX_STATE_SCAN_HOURS` sets the hours, `0` or `AX_STATE_SCAN_OFF` turns it off).

![ax intel proposals --help](/screenshots/cli-help-intel-proposals.png)

```bash
ax intel scan-sessions --dry-run          # what would be proposed, per agent
ax intel scan-sessions                    # propose them
ax intel scan-sessions --import-turns     # import new chat turns first
ax intel proposals --origin session-state
```

The report lists per agent the sessions and files found, how many belong to this project, to other projects or to none, the candidates, the new proposals, the duplicates skipped (and how many a rule or skill already covers), and the lines left out.

![Chats ax keeps per project](/screenshots/cli-history-conversations.png)

## CLI and MCP

```bash
ax intel                       # topics, counts
ax intel topic ledger          # note, memories, artifacts, turns of one topic
ax intel turns                 # kept turns, newest first
ax intel earlier "why was the ledger total off?"
ax intel resume                # where work was left: the latest sessions, this branch first
ax intel resume --branch main --limit 10
ax intel features              # what each feature took: turns, the person's requests, sessions, commits, days
ax intel proposals             # pending proposals
ax intel scan-sessions         # durable facts from the agents' own session folders, as proposals
ax intel accept <id>           # save one as a memory (or merge it)
ax intel dismiss <id>
ax intel dedupe --apply
ax intel promote               # add durable lines to the topic notes now (ax does this after every turn)
```

The MCP tool `ax_intel` (not in the default tool list: AX Admin, `AX_MCP_TOOLS=all` or the CLI) has the actions `overview`, `topic`, `turns`, `earlier_work`, `resume`, `features`, `proposals`, `scan_sessions`, `propose`, `accept`, `dismiss`, `edit`, `dedupe` and `promote`. On a remote server the write actions of `ax_intel` and `ax_artifact` need memory write access.

![ax tool recall: counts from a terminal](/screenshots/cli-memory-count.png)

## Example

A turn asks "Fix the ledger total that was off by one cent". The agent fixes it and, following the capture skill, ends the turn with:

![A proposed rule](/screenshots/ax-admin-page-shared-capture-proposal.png)

```json
{"tool": "ax_remember", "text": "Round money once, at the edge: amounts stay integer cents and Money::from_cents rounds half to even.", "kind": "decision", "triggers": ["ledger-rounding"], "topic": "ledger"}
{"tool": "ax_project_memory", "action": "append", "topic": "ledger", "body": "2026-12-12: fixed the off-by-one-cent total; next: a property test for sums"}
{"tool": "ax_artifact", "action": "create", "title": "Ledger rounding plan", "kind": "plan", "topic": "ledger", "body": "# Ledger rounding plan\n\n1. Store cents\n2. Round once at the edge\n"}
```

ax keeps the turn with its summary and commit. A week later, in a new chat, the prompt "add a property test for ledger sums" gets the Earlier work section for `ledger`: the turn, the decision, the note's newest line and the plan. The agent reads the plan with `ax_artifact action=get` and updates it to v2 when the test is in.

![Results from another period](/screenshots/ax-admin-detail-history-chat-other-period.png)
