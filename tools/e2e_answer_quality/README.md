# End-to-end answer quality

Measures the whole chain a person sees: a question to an agent CLI, the agent's
calls to ax, and the agent's final answer. Every question runs twice:

- `ax`: the project's own settings, hooks and the ax MCP server;
- `base`: no ax (user hooks off, no MCP servers, `ax` CLI refused).

Only installed vendor CLIs are used (`claude -p` with the user's own login),
never an API key.

## Run

```bash
export AX_E2E_DIR=~/ax-e2e            # holds questions.json and results/
export AX_E2E_PROJECT=~/code/my-repo   # the project the agent works in
python3 tools/e2e_answer_quality/run.py r1 sonnet            # all questions, both arms
python3 tools/e2e_answer_quality/run.py r1 sonnet P1,T2 ax   # some questions, one arm
python3 tools/e2e_answer_quality/summarize.py r1 --show      # answers next to the truth
python3 tools/e2e_answer_quality/summarize.py r1             # table per category
```

`questions.json` is a list of `{id, cat, q, truth, facts, negative?}`. `facts`
are the strings (alternatives split by `|`) that must appear in what ax returned
for an "ax context hit"; `negative` marks a question whose correct answer is
"that does not exist". Grades go in `results/<run>/grades.json` as
`{"<id>-<arm>": {"correct": 0|0.5|1, "halluc": n}}`: a person grades each
answer against `truth`.

The questions are about the person's own work, so the set lives outside the
repository.
