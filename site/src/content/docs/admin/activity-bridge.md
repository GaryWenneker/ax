---
title: "Agent bridge"
description: "Tasks, findings and messages between agents, and the approvals only the user gives."
---

Activity > Agent bridge (Pro mode) shows the [agent bridge](/guides/bridge/) of the machine the connection reaches: the threads, tasks, findings and messages agents send each other with `ax bridge` and `ax_bridge`. It needs `ax_bridge_admin`, which the server offers only to a connection with the admin grant, and it is the only place where an approval, a denial or a task move is written as the user's word.

![ax bridge --help](/screenshots/cli-help-bridge.png)

## Waiting for your approval

The state strip counts what waits for approval, the tasks, findings, threads and messages. Below it, every task request that asks for the user's approval (`requiresApproval`, or autonomy `act_with_approval`) and has no local decision yet, with **Decide**.

![The Agent bridge page](/screenshots/ax-admin-page-activity-bridge.png)

**Decide** opens the request with **Approve** and **Deny**. A denial needs a reason; an approval takes an optional note. The decision is written with your signed-in name (`key:<id>` for an API key, `oauth:<subject>` for a sign-in) and the time, sent to the agent the request was for, and audited on the server as `bridge.decision`. A decision is never changed afterwards.

![Approve or deny a task request](/screenshots/ax-admin-page-activity-bridge-decide.png)

## Tasks

Every task's state, from the newest message about it, and its approval: waiting, approved, denied, or "elsewhere (not local)" for an approval that came in through `ax bridge import`, an offline event or `ax bridge pull`. Such an approval is shown but never counted, and the task still waits for your own decision. A click on a task opens its blade: the approvals with who decided and when, **Move** to set its state (requested, accepted, in-progress, done or cancelled), the durable task each agent runs for it, and the whole thread.

![A task's blade: decisions, Move, durable task and thread](/screenshots/ax-admin-page-activity-bridge-task.png)

After **Approve**, the decision line names who approved and when:

![An approval written in AX Admin, with who and when](/screenshots/ax-admin-page-activity-bridge-approved.png)

## Findings, threads and messages

A session link opens that agent's chat on the Sessions page:

![A thread's session, opened in Sessions](/screenshots/ax-admin-page-activity-bridge-open.png)

**Findings** shows each finding's state from its `finding.report` and the newest `finding.status`, with severity and version. **Threads** lists each thread with its participants and the ax sessions they wrote from; a session opens that chat in [Sessions](/admin/memory-sessions/). **Messages** lists the newest messages with their origin (`local`, `import` or `remote`, the last two marked "not local") and who has read them; a click shows the envelope.

![ax bridge tasks in a terminal](/screenshots/cli-bridge-tasks.png)

## On a phone

The Agent bridge page at phone width.

![The Agent bridge page at phone width](/screenshots/ax-admin-page-activity-bridge-phone.png)

**Related:** [Agent bridge guide](/guides/bridge/) · [Offline & recovery](/admin/system-offline/) · [Sessions](/admin/memory-sessions/)
