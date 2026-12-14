---
name: ax-model-wait
description: What to do when ax preflight says ax's answer model needs longer (<ax_model_pending>).
triggers: ["ax_model_pending", "model-job", "answer model", "still searching"]
---

# ax answer model: wait or skip

ax can run a small local answer model inside preflight to find more of your memories. It
never replaces you, the agent; it only helps ax find and present information. When it
needs longer than the quick budget (250 ms), preflight prints only:

```text
<ax_model_pending job="pf_…" elapsed_ms="…">…</ax_model_pending>
```

and no rules yet. Then:

1. Write ONE line to the user: "ax is still searching with its model; say skip to go on without it." Do not end your turn and do not ask a blocking question.
2. Poll until you get the preflight:

```bash
ax preflight --model-job pf_… --wait    # blocks up to 7 s; prints "still working" or the full preflight
```

   Run it again while it says the model is still working.
3. If the user says skip, run `ax preflight --model-job pf_… --skip` for the standard preflight.

AX Admin shows the same choice (Wait / Go on without it). A skip there ends the job, and
your next poll gets the standard preflight. When the model finishes first, the choice
disappears in AX Admin and your poll gets the full preflight.

Settings: `ax model preflight off|mcp|all --budget <ms>`.
