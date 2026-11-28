# Current specifications

[Primary setup, discovery and Replica pairing](settings-primary-pairing.md) is completed and merged to main in [PR #23](https://github.com/GaryWenneker/ax/pull/23). A user can select an available Primary in Settings and explicitly connect, with clear connection states and motion. Verification and remaining environment/deployment limits are recorded in [the evidence](settings-primary-pairing-EVIDENCE.md).

The extension to [preserve existing node data during synchronization](node-data-preservation.md) is also completed and merged to main in [PR #25](https://github.com/GaryWenneker/ax/pull/25). Its [evidence](node-data-preservation-EVIDENCE.md) covers data retention, two-way exchange, conflicts, policy review, authentication and three actual Ax processes. Release and deployment remain paused.

Related specifications from 2026-10-11:

- [Standalone Ax](standalone-ax.md) — transport and server lifecycle.
- [Team/client/node access](team-client-access-management.md) — identities and permissions.
- [Azure Portal UI](azure-portal-design.md) — shared Settings layout.

Specs from 2026-10-10 and earlier, plus their evidence and figures, are [archived](../archive/specs/README.md). They preserve history; they are not an active completion queue. No obsolete contract is marked complete to hide a gap. Automatic GitHub pipelines remain suspended.

[Universal deployment and distribution](universal-deployment/SPEC.md) (2026-11-28) is a **draft** awaiting review: the deployment registry, templates for 50 deployment methods, the `/deploy/` deployment centre and manual-only validation workflows, on branch `deploy/universal-deployment`. [Evidence](universal-deployment/EVIDENCE.md) lists what was and was not verified.
