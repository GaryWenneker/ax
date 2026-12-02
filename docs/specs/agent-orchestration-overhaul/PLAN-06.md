# PLAN-06: security

Spec: [SPEC.md](SPEC.md) (N3, N8, N9) · Previous: [PLAN-05](PLAN-05.md) · Next: [PLAN-07](PLAN-07.md)

Plan id in ax: `aoo-plan-06`. Depends on: PLAN-03 (gate), PLAN-04.

Fixes: OD-06, OD-16, OD-19, OD-33, OD-34, OA-09. Old ids: AO-8-*.

## Requirements

- [ ] **AOO-06-01** Every run process gets a run capability token. It is stored hashed and expires at run end. The `gate` classifies operations as `read`, `author`, `operator` or `run-self` (a run reporting its own events).
  - *Acceptance:* the gate matrix test runs every `Operation` against the identities local owner, project admin key, client key and run token, and checks the expected allow or deny for each.
- [ ] **AOO-06-02** A process with a run token, or with `AX_RUN_ID` set, is denied every `operator` operation:
  - approve
  - kill switch
  - budget set or clear
  - enable or disable
  - grant
  - schedule change
  - accept-unenforced

  - *Acceptance:* a fake vendor that runs `ax run approve <its own id>` and `ax run kill-switch off` gets a refusal, and the audit records the attempt. This is RED on `7938f5bc`.
- [ ] **AOO-06-03** Event causation comes from the run token, not from the environment.
  - *Acceptance:* a fake vendor that unsets `AX_RUN_ID` and emits an event is still attributed to its run, so the depth and self-trigger limits hold.
- [ ] **AOO-06-04** Grants replace the CLI-only bypass:
  - `grants.<control> = unenforced-accepted` is stored as policy on the agent;
  - it is set only by an `operator` identity;
  - it is audited;
  - it applies to every trigger kind.

  `--accept-unenforced` stays, as a one-run grant for manual runs by an operator.
  - *Acceptance:* a scheduled run of an agent with a network grant runs. Without the grant it is blocked, naming the control (S6b stays the same).
  - *Acceptance:* a replay can never use a git or deploy grant.
- [ ] **AOO-06-05** Remote MCP writes are scoped to the credential's project. Global definitions, if Q2 keeps them, need a machine-admin grant.
  - *Acceptance:* a project-admin key calling `agentSave` on a global id is refused (test for OD-16).
- [ ] **AOO-06-06** The audit actor is the credential identity (member or client id), never the literal `"admin"`.
  - *Acceptance:* remote_admin test asserts that `orch_audit.actor` equals the key's member id.
- [ ] **AOO-06-07** Deploy, push and destructive filesystem work need an explicit grant (old AO-8-04). The environment allowlist removes credential variables unless the agent references them by store name.
  - *Acceptance:* a test checks the child environment: no `*_TOKEN`, `*_KEY` or `AWS_*` unless the agent references them by name.
- [ ] **AOO-06-08** Untrusted inputs cannot change enforced policy:
  - webhook payload
  - event payload
  - memory
  - repository content
  - tool output

  - *Acceptance:* a payload containing `{"acceptUnenforced":true,"grants":{...}}` is ignored, as the test shows.
- [ ] **AOO-06-09** Secret-leak suite over exports, snapshots, logs, outputs, events and audit (old AO-8-09).
  - *Acceptance:* part of the AOO-04-01 scanner, extended to YAML export and the MCP responses.
