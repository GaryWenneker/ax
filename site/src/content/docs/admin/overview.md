---
title: "Overview"
description: "The first page of AX Admin: one card per pillar with live numbers, and a question to the memory straight from it."
---

The Overview is the page AX Admin opens on. It shows the health of every pillar of the connected Ax in one screen, each card with live numbers and a link to the page that goes deeper. It needs `ax_status` on the server.

![ax status: the same figures from a terminal](/screenshots/cli-status.png)

## What the cards show

Policy, specs, orchestration, code, memory, activity and the environment each get a card. A number links to the page behind it, so a red count of failed runs opens Runs, filtered. The line under the title says when the index was last checked against the files on disk ("Index checked 2 min ago."), the same time the pill on [Stats](/admin/activity-stats/) gives. A sync that finds nothing to change still counts as a check. It says "Index updated" when a change was written after the last check.

![The Overview page with one card per pillar](/screenshots/ax-admin-page-overview.png)

## Ask the memory from anywhere

**Jump to…** at the top (or ⌘K / Ctrl+K) opens the command palette. Type a page name to go there, or type a question and choose **Ask** to have it answered from the History of this project.

![The command palette with a question to ask](/screenshots/ax-admin-detail-palette-ask.png)

## When a newer release is out

A bar at the top says when a newer ax is released. **Update ax and AX Admin** updates both on this computer and restarts them. See [Updating](/guides/remote-admin/#updating).

![The update bar above the Overview](/screenshots/ax-admin-detail-update-banner.png)

## On a phone

Every page of AX Admin works at phone and tablet widths. The sidebar folds into a menu and the cards stack.

![The Overview at phone width](/screenshots/ax-admin-page-overview-phone.png)

**Related:** [AX Admin](/guides/remote-admin/) · [Environments](/admin/system-environments/)
