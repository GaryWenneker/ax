---
title: "Rules"
description: "Every rule agents follow in this project: level, scope, triggers, the full text, and which rules match a prompt."
---

Policy > Rules lists every rule the connected Ax delivers to agents, with its level (critical, warning, info), its scope, its triggers and whether it is on. It needs `ax_rules`. Rules shared by colleagues show where they come from. See the [Policy engine](/guides/policy-engine/).

![ax policy rules: the rules from a terminal](/screenshots/cli-policy-rules.png)

## The list

The counters show the total, how many are on, how many are critical and how many always apply. **Shared with you** is one closed line above the list, with its counts and conflicts; **Show shared rules** opens it. It groups rules by source (repository, global, servers). Filter by text or source.

![The Rules page with the list of rules](/screenshots/ax-admin-page-shared-rules.png)

## Edit a rule

**Edit** opens the rule in a modal: id, level, triggers, scope, whether it always applies, and the Markdown text with a preview. Saving needs write access and asks first.

![A rule open in the editor](/screenshots/ax-admin-detail-rule-editor.png)

## Right click a row

A right click on a row opens its menu: open, edit, switch on or off, copy the id, and delete.

![The context menu of a rule](/screenshots/ax-admin-detail-rule-menu.png)

## Private rules

A rule you keep for yourself only is edited the same way and is marked private.

![A private rule in the editor](/screenshots/ax-admin-detail-rule-private-edit.png)

## Conflicts

Two files that give a rule the same id with a different text show up under **Shared with you** as a conflict. **Resolve** opens the two texts as a diff with line numbers and the changed words marked, and you build the merged rule line by line or hunk by hunk. See [Conflicts](/guides/shared-by-colleagues/#conflicts).

![The rule style from Cursor and from Copilot in the conflict view](/screenshots/ax-admin-shared-policy-conflict.png)

![A merge built from both sides, with the result below](/screenshots/ax-admin-conflict-merge.png)

## On a phone

The list becomes one column of cards.

![Rules at phone width](/screenshots/ax-admin-page-shared-rules-phone.png)

**Related:** [Policy engine](/guides/policy-engine/) · [Global rules and skills](/guides/global-policy/)
