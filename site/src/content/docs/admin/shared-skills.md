---
title: "Skills"
description: "Workflows handed to agents: every skill with its text, triggers and where it comes from."
---

Policy > Skills lists every skill the connected Ax hands to agents, with its description, triggers and source. It needs `ax_skill`. See [Optional skills and rules](/guides/skills-and-rules/).

![ax policy skills: the skills from a terminal](/screenshots/cli-policy-skills.png)

## The list

Each skill shows its path, its source and whether it is on. Counters show the total, how many are on and how many always apply.

![The Skills page](/screenshots/ax-admin-page-shared-skills.png)

## A new skill

**New skill** opens a modal: name, description, scope, priority, triggers, tags, files, whether it always applies, and the Markdown text with a preview.

![The New skill modal](/screenshots/ax-admin-page-shared-skills-new.png)

## Conflicts

When two files give a skill the same name with a different text, the card **Shared with you** lists the conflict. **Resolve** opens a GitHub-style diff where you take lines or whole hunks from either side, keep the merged text in the files you choose and move the others to the trash. Tick several conflicts to settle or ignore them at once. See [Conflicts](/guides/shared-by-colleagues/#conflicts).

![The skill deploy side by side, with a bar per hunk](/screenshots/ax-admin-conflict-split.png)

![Keep one file, trash the other](/screenshots/ax-admin-conflict-files.png)

## A skill as a slash command

In Settings a skill can be offered as a slash command in the agent's IDE.

![A skill offered as a command](/screenshots/ax-admin-detail-skill-command.png)

## On a phone

Skills at phone width.

![Skills at phone width](/screenshots/ax-admin-page-shared-skills-phone.png)

**Related:** [Optional skills and rules](/guides/skills-and-rules/) · [Rules](/admin/shared-rules/)
