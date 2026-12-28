---
name: capture
description: At the end of a turn, store what matters in the right ax layer (memory with a trigger, project note, dated note line, artifact) and leave out what does not. Use when a turn made a decision, fixed something, learned a lesson, set a convention, heard a user preference or finished a phase.
triggers: ["turn end", "end of turn", "capture", "remember this", "store this", "write it down", "save the plan", "lessons learned", "next time"]
tags: ["workflow", "memory", "project-intelligence"]
priority: 60
seedVersion: 3
---
# Capture what matters

ax keeps every finished turn by itself (request, outcome, files, commits and a short summary in `.ax/intel/`), and the next preflight shows it as **Earlier work on <topic>**. What ax cannot know is *why*: the decision behind a change, the lesson of a fix, the preference the user stated. You store that, at the end of the turn, in the layer where the next agent will look.

Everything below is kept in the project's `.ax/` folder: outside git and per person. Nothing here is shared through a commit.

## Pick the layer

| What happened | Store it as | Call |
|---|---|---|
| A decision, a fix, a lesson, a convention | A memory with a trigger name | `ax_remember` (`kind`, `title`, `body`, `triggers`, optional `topic`) |
| Durable knowledge of a topic, or a user preference | A project note | `ax_project_memory` `action=set` (`topic`, `body`, `description`) |
| A phase outcome: "did X, result Y, next Z" | A dated line in the topic's note | `ax_project_memory` `action=append` (`topic`, `body`) |
| A plan, report, overview or review longer than a few lines | An artifact (versioned) | `ax_artifact` `action=create`, later `action=update` |

CLI: `ax remember --trigger <name>`, `ax notes set|append`, `ax artifact create|update`.

Before you store, check whether it is already there: `ax_recall` with `cue=<trigger>`, `ax_project_memory action=get topic=<topic>`, `ax_artifact action=list topic=<topic>`. Update what exists instead of adding a second copy. ax merges duplicates it finds (same trigger, same title or nearly the same words), but one good entry beats two.

## Examples

A decision, with a trigger the next agent can fetch:

```json
ax_remember({ "kind": "decision", "title": "One batch PR for ax work",
  "body": "No PR per feature: push onto the shared batch branch and open one PR.",
  "triggers": ["ax-batch-pr"], "topic": "release-flow" })
```

A fix and its lesson:

```json
ax_remember({ "kind": "fix", "title": "usage.db locked on Windows: close the pool before rename",
  "body": "SQLite keeps the file open; close the pool, then rename. Seen in ax backup.",
  "triggers": ["usage-db-lock"] })
```

A user preference, kept in the topic note:

```json
ax_project_memory({ "action": "set", "topic": "admin-ui",
  "description": "How AX Admin looks and behaves",
  "body": "- All UI text in English.\n- Edit, create and view in a blade (right slide-over).\n- Lists scroll infinitely." })
```

A phase outcome, as a dated line:

```json
ax_project_memory({ "action": "append", "topic": "history-search",
  "body": "Did one search box over chats and commits; result 40 ms per query; next: Dutch dates." })
```

A plan that will change, as an artifact:

```json
ax_artifact({ "action": "create", "title": "Release plan 2026.12", "kind": "plan",
  "topic": "release-flow", "body": "# Release plan\n\n1. Tag\n2. Build\n3. Publish" })
ax_artifact({ "action": "update", "slug": "release-plan-2026-12",
  "body": "...the whole new text...", "note": "add the site deploy" })
```

ax may also propose memories itself: `ax intel proposals` (or `ax_intel action=proposals`, through `ax_tool` where the client does not list `ax_intel`). Accept a good one with `ax intel accept <id>` (`ax_intel action=accept`), or dismiss it with `ax intel dismiss <id>`; the person can also review them in AX Admin, Project intelligence.

## What ax adds by itself

After every turn, for every agent (the IDE hook, `ax turn finish` or the next preflight ends it), ax promotes durable lines into the topic notes without being asked:

- a directive the user stated in the turn ("from now on…", "je moet…", "@rule …"), with the session and turn as its source;
- approved specs (spec id and approved revision) and approved rules captured from a directive (rule id);
- vault decisions and conventions that have a trigger name (memory id and trigger).

Each line ends with `(source: …)`. A line without a source, from a draft, holding a secret, or repeating a line already there is refused. You do not have to copy these yourself; store what ax cannot see (a lesson in your own words, a phase outcome) with the layers above. `ax intel promote` runs the same step by hand.

## When not to store

- Trivia: what is obvious from the code, the diff or the commit message; a file you only read.
- Work in progress that the next turn of this chat will redo: keep it in `ax_session` (working notes of this chat), not in the vault.
- Secrets: tokens, passwords, keys, connection strings, personal data. Never, not even in a note.
- Guesses: store what was decided or verified, not what might be true.
- The same thing again: update the memory, note or artifact that exists.

## CLI-only / Mode: CLI

When ax MCP is unreachable, report it once, state `Mode: CLI`, and use the same layers from the shell: `ax preflight`, `ax explore`, `ax remember --trigger <name>`, `ax notes append <topic> "<line>"`, `ax artifact create --title "<title>" --kind plan --topic <topic> < plan.md`, `ax intel proposals`.
