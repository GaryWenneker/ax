---
title: "Offline & recovery"
description: "Offline events: state, inspection, recovery, conflicts and clients."
---

System > Offline & recovery (Pro mode) shows the offline event spool of the project: memory an agent wrote while ax could not be reached. It needs `ax_offline` with the admin grant. See [Offline memory](/guides/offline-memory/).

![Offline & recovery in the light theme](/screenshots/ax-admin-page-system-offline-light.png)

## State, imports and recovery

Pending, processing, conflicts, rejected and synced counts, the last import, and **Sync now**, **Validate**, **Prune acknowledged** and **Export diagnostics**.

![The Offline & recovery page](/screenshots/ax-admin-page-system-offline.png)

## Events per folder

One tab per folder, with filters by type, status, agent, session, turn, spec, plan, step and project.

![Processing events](/screenshots/ax-admin-page-system-offline-tab-processing.png)

![Conflicts](/screenshots/ax-admin-page-system-offline-tab-conflicts.png)

![Rejected events](/screenshots/ax-admin-page-system-offline-tab-rejected.png)

![Synced events](/screenshots/ax-admin-page-system-offline-tab-synced.png)

## On a phone

Offline & recovery at phone width.

![Offline & recovery at phone width](/screenshots/ax-admin-page-system-offline-phone.png)

**Related:** [Offline memory](/guides/offline-memory/) · [Index & sync](/admin/system-operations/)
