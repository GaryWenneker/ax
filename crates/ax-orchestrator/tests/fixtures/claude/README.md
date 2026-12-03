# Claude Code output fixtures

These files are **written by hand from Claude Code's documented JSON shape**
(`claude -p --output-format json`), not recorded from a real run. They follow
the result message of the Agent SDK (`SDKResultMessage`,
https://code.claude.com/docs/en/agent-sdk/typescript); the CLI page
(https://code.claude.com/docs/en/headless) names `result` and `session_id` in
its JSON but shows no full example, so that the CLI prints exactly this shape
is not yet shown. The values are made up. They are replaced by the redacted output of
`evidence/record-claude.sh` once the owner has run it (SPEC-06 V4, V5).

- `success.json`: a run that answered.
- `max-turns.json`: a run that stopped at its turn limit (`error_max_turns`):
  the error arm has no `result`, and `errors` in its place.
