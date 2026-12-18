---
title: "History"
description: "What was done when: one search box for a question, a topic, file, symbol or commit."
---

Reference > History answers "what did I do when?". It needs `ax_history` and `ax_recall`. See [What did I do when?](/guides/memory/#what-did-i-do-when).

![ax history today --all in a terminal](/screenshots/cli-history-period.png)

## The timeline

With an empty box: a timeline per day, its header sticky with the day's counts. Chats show agent, folder and requests; commits show hash, subject and repository; three or more commits in a row fold into a burst.

![The History timeline](/screenshots/ax-admin-page-memory-history.png)

History follows new chats and turns as they arrive: the newest week is read again at once, and the older weeks you scrolled to are read again a moment later, so the whole timeline stays current without a reload.

## Ask a question

A question in your own words gets a written answer above the chats, commits and memories it found. The period follows the question: "yesterday" picks Yesterday.

![A question in History](/screenshots/ax-admin-detail-history-question.png)

![A written answer in History](/screenshots/ax-admin-detail-history-answer.png)

![An answer from the answer model](/screenshots/ax-admin-detail-history-model-answer.png)

![The answer model at work](/screenshots/ax-admin-detail-history-thinking.png)

## Periods

All time, Today, Yesterday, This week, Last week, Last 30 days, This month, Last month and Dates. When a period holds nothing, History says so and shows what it found in another period.

![A question about a period with nothing in it](/screenshots/ax-admin-detail-history-period-fallback.png)

![Results from another period](/screenshots/ax-admin-detail-history-chat-other-period.png)

## A chat

An open chat shows its requests and answers, the files it touched as a tree or a list, the commits that followed, its memories and its session.

![A chat open](/screenshots/ax-admin-detail-history-chat.png)

![The files of a chat as a list](/screenshots/ax-admin-detail-history-chat-list.png)

![Files changed in a chat](/screenshots/ax-admin-detail-history-chat-files.png)

![Code in a chat](/screenshots/ax-admin-detail-history-chat-code.png)

![The parts of a chat](/screenshots/ax-admin-detail-history-chat-components.png)

![A chat as a thread with reactions](/screenshots/ax-admin-detail-history-chat-thread.png)

![Scopes of a chat](/screenshots/ax-admin-detail-history-chat-scopes.png)

![A table in a chat answer](/screenshots/ax-admin-detail-history-chat-table.png)

![A chat with your own requests](/screenshots/ax-admin-detail-history-chat-gary.png)

## A turn

A single turn with its request and outcome.

![A turn open](/screenshots/ax-admin-detail-history-turn.png)

## Files and commits

Which files changed, and the commits with links to their pull requests.

![Files changed yesterday](/screenshots/ax-admin-detail-history-files.png)

![A commit open](/screenshots/ax-admin-detail-history-commit.png)

![Commit lines with pull request links](/screenshots/ax-admin-detail-history-commit-links.png)

## Ask ax about code, calls and rules

History also answers questions about the code, the call log and the rules.

![A question about code](/screenshots/ax-admin-detail-ask-ax-code.png)

![A question about calls](/screenshots/ax-admin-detail-ask-ax-calls.png)

![A question about rules](/screenshots/ax-admin-detail-ask-ax-rules.png)

## How results are found

What History searched and what it found per source.

![The retrieval behind an answer](/screenshots/ax-admin-detail-history-retrieval.png)

## Import agent chats

Chats of other agents can be imported, with a preview first. See [Import agent chats](/guides/import-chats/).

![Import agent chats](/screenshots/ax-admin-detail-history-import-agents.png)

![The import preview](/screenshots/ax-admin-detail-history-import-preview.png)

## On a phone

History at phone width.

![History at phone width](/screenshots/ax-admin-page-memory-history-phone.png)

**Related:** [Memory](/guides/memory/) · [Vault](/admin/memory-vault/)
