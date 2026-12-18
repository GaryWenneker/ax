---
title: Work tracker
description: Cached, append-only state of pull requests and work items in ax, so agents read it in milliseconds with its age instead of asking Azure DevOps or GitHub again every turn, with the history of state changes and of your own actions.
---

An agent that follows a pull request or a work item asks Azure DevOps or GitHub for the same state turn after turn: is it published, who voted, did the state move to Done, was a review request already sent. The work tracker keeps that state in ax: one typed snapshot per entity, and an append-only list of events for every change and every action of your own. A read comes from the local database, with no network, and says how old the value is.

Azure DevOps and GitHub stay the source of truth. **A cached value is never the basis of a final verdict (merge-ready, done) or of a write (publish, vote, post): fetch fresh first, then store what you fetched.**

## Keys

| Entity | Key | Example |
|---|---|---|
| Pull request | `pr:<repo>/<id>` | `pr:web/120876` |
| Work item | `wi:<project>/<id>` | `wi:XM/1145699` |

A read also takes the short form `pr:120876` when one repository has that id. A write needs the full key.

## Snapshots

`put` stores a snapshot you just fetched. Every field is optional; a put changes the fields it names and keeps the others.

| Pull request | Work item |
|---|---|
| `status`, `isDraft`, `title`, `author`, `isOwn`, `sourceBranch`, `targetBranch`, `lastSourceCommit`, `reviewers` (`name`, `vote`, `required`), `threads` (`active`, `resolved`, `human` counts), `workItems`, `createdUtc`, `sourceUpdated` (the source's `lastUpdated`), `url` | `state`, `title`, `workItemType`, `assignee`, `parent`, `iteration`, `area`, `changedDate`, `url` |

A put that changes no field stores nothing (only the fetch time). A changed field is one typed event: `published`, `set_to_draft`, `completed`, `abandoned`, `status_changed`, `state_changed` (`Committed` to `Done`), `assigned`, `pushed`, `reviewer_added`, `vote_changed`, `reviewer_removed`, `comment_added`, `thread_resolved`, `threads_changed` or `field_changed`. The first put of an entity is `tracked`.

Unknown fields are refused, and so is anything that reads like a secret. There is no field for comment text: only ids, states, counts, names and timestamps are kept.

## Your own actions

`event` records something you or your agent did: `review_request_sent`, `reminder_sent`, `thread_replied`, `comment_posted`, `pr_published`, `commit_pushed`, `vote_cast`, `work_item_updated` or `note`, with `channel`, `postId`, `threadId`, `commit`, `vote`, `reviewer`, `url`, `note` and `at`. "Was a Teams review request already sent for this pull request?" is then `ax track history pr:web/120876 --types review_request_sent`, without a browser.

Every event carries the session and turn that wrote it, so it shows in `ax_history` as a dated item of that turn.

## Reading

```bash
ax track get pr:120876 --max-age-min 15
ax track history wi:XM/1145699 --types state_changed
ax track list --own --waiting-office-hours 4
ax track list --kind wi --status Active --older-than-min 60
```

`get` returns the snapshot, `ageMin`, `fetchedUtc`, `sourceUpdated`, the newest own actions and, with `maxAgeMin`, `stale: true` when the snapshot is older. `list --waiting-office-hours N` lists open, published pull requests without a vote that have waited more than N office hours (Monday to Friday, 09:00 to 17:00 local time) since they were published. A read takes a few milliseconds.

When a prompt names a tracked id, preflight adds one line, for example `<ax_tracker>Tracked: pr:web/120876 active, 2 reviewers, cached 12 min ago (ax_track get pr:web/120876; fetch fresh before a final verdict or a write)</ax_tracker>`. Snapshots never go into the memory vault, `ax_session` or `ax_remember`: they go stale.

## Writing

```bash
echo '{"status":"active","isDraft":false,"title":"Footer fix","reviewers":[{"name":"Ann","vote":0}],"threads":{"active":2,"resolved":5,"human":1}}' | ax track put pr:web/120876
ax track event pr:web/120876 review_request_sent --channel teams --post-id 1718
ax track event wi:XM/1145699 work_item_updated --note "moved to Done after the release"
```

The MCP tool is `ax_track` with the same actions (`get`, `history`, `list`, `put`, `event`). It is callable by name and listed with `AX_MCP_TOOLS=track`. On a remote server `put` and `event` need memory write access.

## Where it is stored

The tracker is built on the durable store of [`ax_durable`](/reference/mcp-server/): one durable conversation per entity, with the snapshot as a document and the events as entries, in the project's history database. It is kept apart from chats: chat retention never prunes it, and chat search and reads do not show it. Each write touches `.ax/tracker.stamp`, so an open AX Admin page refreshes its history.
