---
title: "Index & sync"
description: "Sync, rebuild the index and reload policy."
---

System > Index & sync (Pro mode) runs the upkeep of the index and policy, each after asking and naming the environment. It needs `ax_sync`, `ax_index` and `ax_policy_index` with the admin grant.

![Index & sync in the light theme](/screenshots/ax-admin-page-system-operations-light.png)

## Sync, rebuild and reload

Sync reads the files that changed; Rebuild index reads every file; Reload policy reads `.agents/`. Each shows the outcome of its last run. **Excluded from the index** shows what is skipped and why.

![The Index & sync page](/screenshots/ax-admin-page-system-operations.png)

## It asks first

Every operation asks first and names the environment.

![Sync asks first](/screenshots/ax-admin-page-system-operations-confirm.png)

## The same from a terminal

`ax sync` and `ax index` do the same on the server machine.

![ax sync --help](/screenshots/cli-help-sync.png)

![ax index --help](/screenshots/cli-help-index.png)

## On a phone

Index & sync at phone width.

![Index & sync at phone width](/screenshots/ax-admin-page-system-operations-phone.png)

**Related:** [Indexing a project](/guides/indexing/) · [Stats](/admin/activity-stats/)
