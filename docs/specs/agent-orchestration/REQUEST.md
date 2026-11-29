# Request (verbatim)

The owner's assignment of 2026-11-29, kept verbatim as the source of the specification.

`````text
# AX – Universal Agent Registry, Scheduling & Workflow Orchestration

## 1. Mission

Extend AX into a vendor-independent context and orchestration platform for AI coding agents.

AX must become the central source of truth for custom agent definitions, scheduling, execution, workflows, permissions, context and execution history.

The user must be able to define an agent once and use it across multiple supported AI vendors without manually maintaining separate configurations.

**Product positioning:**

AX — The context and orchestration layer for AI agents.

Do not build another AI coding agent. AX orchestrates existing agents and provides them with the appropriate context.

---

## 2. Mandatory architectural principles

- Rust-first implementation.
- Reuse the existing AX architecture wherever possible.
- No mandatory external databases, cloud services, message brokers or schedulers.
- Support local, desktop, headless Linux and containerized installations.
- Support the existing central server and replica architecture.
- MCP must remain optional.
- All essential functionality must also be available through the AX CLI.
- Preserve backward compatibility with existing AX installations.
- Maintain a single source of truth.
- Avoid duplicate implementations across the CLI, MCP server and Admin interface.
- Specifications are authoritative; implementation must follow the specification.
- Security, permissions and budget restrictions must be enforced outside the agent wherever possible.
- Never silently ignore unsupported vendor capabilities.

---

# Phase 0 – Architecture discovery and specification

Before implementing anything, analyze the complete existing AX repository.

Investigate:

- Existing Rust crates and services.
- Storage and database architecture.
- Replication and synchronization mechanisms.
- Project management.
- Specs and plans.
- Skills and rules.
- Context resolution.
- Session and turn management.
- Authentication and authorization.
- CLI and MCP interfaces.
- AX Admin.
- Existing background processes and event mechanisms.
- Usage tracking and cost accounting.
- Existing vendor detection and configuration generation.

Identify which components can be reused or extended.

Create a new authoritative specification within AX. Store the implementation plan underneath this specification using the existing Spec → Plans hierarchy.

Every requirement must have a stable identifier and a checkbox that both the user and agent can update.

Record architectural decisions, alternatives, risks and dependencies.

Do not introduce a parallel architecture when equivalent functionality already exists.

**Acceptance criteria:**

- [ ] Existing architecture documented.
- [ ] New specification stored in AX.
- [ ] Implementation plans stored and versioned in AX.
- [ ] Requirements are individually traceable.
- [ ] Architectural decisions documented.
- [ ] Backward compatibility evaluated.

---

# Phase 1 – Universal Agent Registry

Implement a centralized registry for custom agents.

Agents must support:

| Property | Purpose |
|---|---|
| ID | Stable unique identifier |
| Name | Human-readable identifier |
| Description | Agent responsibility |
| Version | Definition version |
| Scope | Global or project-specific |
| Instructions | Agent behaviour and responsibilities |
| Vendor | Preferred runtime |
| Model | Preferred AI model |
| Fallbacks | Alternative compatible runtimes |
| Tools | Allowed tools |
| Skills | Associated skills |
| Rules | Associated rules |
| Specs | Relevant specifications |
| Plans | Relevant implementation plans |
| Memory | Context selection |
| Permissions | Execution restrictions |
| Budget | Resource and cost restrictions |
| Execution policy | Limits and execution behaviour |
| Metadata | Tags, ownership and additional properties |

Agents must support:

- Global agents shared across projects.
- Project-specific agents.
- Reusable agent templates.
- Agent inheritance.
- Project-specific overrides.
- Vendor-specific overrides.
- Import and export.
- Version history.
- Rollback.
- Cloning.
- Enable and disable.
- Archiving.
- Validation.
- Dependency tracking.

Use a strongly typed canonical Rust data model.

Support a human-readable YAML representation for portability, without making YAML files a second independent source of truth.

The registry must use AX's existing persistence and replication infrastructure wherever possible.

**Acceptance criteria:**

- [ ] Agents can be created, updated, deleted and archived.
- [ ] Agents can be versioned and restored.
- [ ] Global and project scopes work correctly.
- [ ] Inheritance and overrides have deterministic precedence.
- [ ] Agents are synchronized through supported AX replication mechanisms.
- [ ] Agent definitions can be imported and exported.
- [ ] Invalid and circular configurations are rejected.

---

# Phase 2 – Vendor Adapter Framework

Create an extensible adapter architecture that translates canonical AX agent definitions into vendor-specific configurations.

Investigate the following initial vendor targets:

| Vendor | Candidate agent location |
|---|---|
| Claude Code | .claude/agents/ |
| GitHub Copilot | .github/agents/ |
| Cursor | .cursor/agents/ |
| OpenAI Codex | .codex/agents/ |
| Gemini CLI | .gemini/agents/ |
| Google Antigravity | .agents/agents/ |
| AWS Kiro | .kiro/agents/ |
| OpenCode | .opencode/agents/ |
| Qwen Code | .qwen/agents/ |
| Grok Build | .grok/agents/ |
| Kilo Code | .kilo/agents/ |
| Factory Droid | .factory/droids/ |
| Mistral Vibe | .vibe/agents/ |
| Kimi Code | .kimi-code/agents/ |
| Qoder | .qoder/agents/ |
| CodeBuddy | .codebuddy/agents/ |
| Cline | .cline/agents/ |
| Roo Code | .roomodes |

Also investigate Windsurf, Devin, Augment, Trae, Aider and Pi.

**Important:** These locations are discovery candidates, not verified implementation contracts. Verify current official documentation, supported versions, file formats and actual runtime behaviour before implementing each adapter.

## 2.1 Capability matrix

Maintain a machine-readable capability matrix per vendor and supported version.

Capabilities must include:

- Native custom agents.
- Subagents.
- Configuration import and export.
- Headless execution.
- Non-interactive execution.
- Structured output.
- Session continuation.
- Model selection.
- Tool restrictions.
- Permission enforcement.
- Skills.
- Rules.
- MCP.
- Native scheduling.
- Cancellation.
- Streaming output.
- Token and cost reporting.
- Native workflow support.

Distinguish between configuration compatibility and executable runtime compatibility.

A vendor may support exporting an agent definition without supporting autonomous execution.

## 2.2 Adapter operations

Design a common adapter interface that supports equivalent operations for:

- Vendor detection.
- Version detection.
- Capability discovery.
- Configuration validation.
- Agent import.
- Agent export.
- Runtime availability checks.
- Execution.
- Cancellation.
- Output normalization.
- Usage reporting.
- Session continuation where supported.

Prefer official vendor interfaces. Do not rely on undocumented APIs or fragile UI automation.

## 2.3 Configuration synchronization

AX must detect installed or configured vendors and generate the correct agent configuration files.

Support:

- Dry-run generation.
- Configuration previews.
- File diffs.
- Conflict detection.
- Ownership tracking.
- Change detection.
- Importing manually maintained agent definitions.
- Selective synchronization.
- Automatic regeneration.
- Explicit vendor selection.

Never overwrite unmanaged user configuration without explicit authorization.

Do not silently remove unsupported properties. Produce a compatibility report.

If unsupported capabilities affect security or permissions, block execution instead of falling back to unsafe defaults.

**Acceptance criteria:**

- [ ] Adapter architecture implemented.
- [ ] Machine-readable vendor capability matrix available.
- [ ] Vendor configurations validated against official formats.
- [ ] Import and export tested.
- [ ] Unsupported capabilities reported.
- [ ] Existing user files protected.
- [ ] Each adapter has independent automated tests.

---

# Phase 3 – Native AX Scheduler

Implement a persistent scheduler within AX.

Scheduling must be a separate domain entity. Do not store scheduling exclusively inside agent definitions.

An agent can have zero, one or multiple schedules. A schedule can target either an agent or a workflow.

## 3.1 Supported triggers

| Trigger | Description |
|---|---|
| Cron | Calendar-based recurring execution |
| Interval | Execute every specified duration |
| One-shot | Execute once at a specified date and time |
| Startup | Execute after AX starts |
| Manual | Explicit user or API invocation |
| Git event | Commit, push, merge or pull request |
| File event | File creation, modification or deletion |
| Spec event | Specification creation or update |
| Plan event | Plan update or completion |
| Memory event | Relevant memory changes |
| Agent event | Agent execution completed or failed |
| Webhook | External event |
| Dependency | Completion of another task |
| Conditional | Execution after a validated condition becomes true |

Implement time-based triggers first, followed by event-based triggers.

Use a versioned event envelope with a stable event ID, event type, source, timestamp, project scope and correlation ID.

## 3.2 Scheduling properties

Support:

- Enabled or disabled.
- Cron expression.
- Interval duration.
- Timezone.
- Start and end dates.
- Next execution time.
- Last execution time.
- Execution windows.
- Blackout periods.
- Priority.
- Maximum concurrent executions.
- Maximum executions per period.
- Jitter.
- Retry policies.
- Exponential backoff.
- Timeout.
- Missed execution policy.
- Overlap policy.
- Execution target.
- Trigger conditions.

Handle daylight saving time explicitly, including skipped and duplicated local times.

## 3.3 Overlap policies

Implement:

- SKIP: skip when the previous execution is still running.
- QUEUE: queue the next execution.
- REPLACE: cancel the previous execution before starting another.
- PARALLEL: allow concurrent executions within configured limits.

## 3.4 Missed execution policies

Implement:

- SKIP.
- RUN_ONCE.
- CATCH_UP.
- RESCHEDULE.

Catch-up execution must have bounded limits to prevent an execution storm after extended downtime.

## 3.5 Scheduler reliability

Implement:

- Persistent schedules.
- Durable execution queue.
- Atomic job claiming.
- Execution leases and heartbeats.
- Distributed locking or equivalent coordination.
- Fencing against stale workers.
- Idempotency keys.
- Event deduplication.
- Crash recovery.
- Retry management.
- Dead-letter queue.
- Graceful shutdown.
- Restart recovery.
- Worker registration.
- Worker capability discovery.
- Execution backpressure.

The existing AX central server and replica architecture must be respected.

Replicas must not independently start duplicate scheduled executions.

Use the authoritative scheduler and appropriate consistency guarantees. Disconnected replicas must not independently execute schedules unless explicitly configured and safe.

Do not claim exactly-once execution for external side effects when it cannot be guaranteed. Design for durable dispatch, idempotent execution and explicit reconciliation of uncertain outcomes.

## 3.6 Event loop protection

Agents may generate events that trigger themselves or other agents.

Prevent infinite event loops using correlation IDs, causation IDs, origin tracking, debounce, cooldown periods, execution limits and configurable recursion limits.

**Acceptance criteria:**

- [ ] Cron scheduling works.
- [ ] Interval scheduling works.
- [ ] One-shot scheduling works.
- [ ] Event-driven scheduling works.
- [ ] Timezone and daylight saving tests pass.
- [ ] Schedules survive restarts.
- [ ] Duplicate dispatch is prevented under normal operation.
- [ ] Crash recovery and uncertain external outcomes are handled.
- [ ] Infinite trigger loops are prevented.
- [ ] Schedules support pause, resume and manual execution.
- [ ] Scheduling works without MCP.

---

# Phase 4 – Agent Execution Engine

Implement a vendor-independent execution orchestrator.

AX must resolve the complete execution context before invoking a vendor runtime.

## 4.1 Execution lifecycle

1. Receive trigger.
2. Validate schedule and target.
3. Create execution record.
4. Evaluate budget and permissions.
5. Acquire execution lease.
6. Select a compatible worker and vendor.
7. Resolve project and agent configuration.
8. Resolve skills, rules, specs, plans and memory.
9. Create immutable execution context snapshot.
10. Prepare isolated execution workspace where appropriate.
11. Invoke vendor runtime.
12. Stream output and execution events.
13. Monitor resource usage and heartbeat.
14. Validate results.
15. Persist output, artifacts and usage.
16. Release resources.
17. Trigger dependent workflows.
18. Emit execution completion event.

## 4.2 Execution states

Support a formal, persisted state machine:

- PENDING
- QUEUED
- PREPARING
- WAITING_FOR_APPROVAL
- RUNNING
- PAUSED, where supported
- CANCELLING
- COMPLETED
- FAILED
- CANCELLED
- TIMED_OUT
- BUDGET_EXCEEDED
- RETRYING
- SKIPPED
- INTERRUPTED
- UNKNOWN_OUTCOME

Validate all state transitions.

## 4.3 Execution policies

Support:

- Maximum execution duration.
- Maximum agent turns.
- Maximum input and output tokens where supported.
- Maximum retries.
- Maximum CPU and memory where enforceable.
- Network restrictions.
- Filesystem restrictions.
- Git restrictions.
- Tool restrictions.
- Approval requirements.
- Cancellation and termination.

A vendor runtime must never be treated as a security boundary merely because it receives instructions.

Use actual enforceable controls where available. Clearly identify and reject configurations requiring restrictions that the selected runtime cannot enforce.

## 4.4 Execution workers

Support local and remote execution workers.

Workers advertise:

- Operating system.
- Architecture.
- Available vendor runtimes.
- Installed runtime versions.
- Resource capacity.
- Network capabilities.
- Accessible projects.
- Supported isolation mechanisms.

Ensure authenticated communication between AX and its workers.

**Acceptance criteria:**

- [ ] Agents can execute independently of an IDE.
- [ ] Compatible workers are selected automatically.
- [ ] Execution state is persisted.
- [ ] Live execution logs are available.
- [ ] Cancellation works where supported.
- [ ] Timeouts are enforced.
- [ ] Failed execution recovery works.
- [ ] Restricted capabilities fail closed.

---

# Phase 5 – AX Context Integration

Integrate the Agent Registry and Execution Engine with the existing AX context resolver.

This is a core differentiator of AX and must not be implemented as an afterthought.

For every execution, resolve relevant:

- Project memory.
- Global memory.
- Code graph.
- Specifications.
- Plans.
- Agent instructions.
- Rules.
- Skills.
- Previous execution results.
- Relevant sessions and turns.
- Workflow inputs.
- Trigger information.
- Repository state.

The resolver must select relevant context rather than injecting the entire database.

## 5.1 Context snapshots

Persist an immutable execution snapshot containing:

- Agent ID and version.
- Vendor and runtime version.
- Model.
- Project ID.
- Schedule ID.
- Workflow ID.
- Execution ID.
- Session ID.
- Turn IDs.
- Relevant spec versions.
- Relevant plan versions.
- Rules and skills versions.
- Retrieved memory references.
- Repository revision.
- Trigger payload.
- Resolved context.
- Context hash.

Protect sensitive data and redact secrets.

## 5.2 Replay

Integrate with AX's existing replay functionality.

Users must be able to:

- Inspect the original execution context.
- Replay an execution with the original context.
- Replay using the latest context.
- Replay using another compatible vendor.
- Compare outputs between executions.
- Export execution context as JSON.

Replay must not repeat external side effects by default.

Distinguish context reproducibility from output reproducibility. Different models and model versions cannot be assumed to produce identical results.

**Acceptance criteria:**

- [ ] Existing context resolver is reused or extended.
- [ ] Execution snapshots are stored.
- [ ] Relevant specs and plans are selected.
- [ ] Agent-specific skills and rules are resolved.
- [ ] Previous executions contribute relevant context.
- [ ] Replay works safely across supported runtimes.
- [ ] Context remains available without MCP.

---

# Phase 6 – Workflow Orchestration

Implement reusable workflows that coordinate multiple agents.

A workflow is a separate, versioned AX entity.

Workflows must support directed acyclic graphs initially. Explicitly bounded loops may be added for review and remediation cycles.

## 6.1 Workflow node types

- Agent execution.
- Condition.
- Parallel execution.
- Join.
- Manual approval.
- Wait or delay.
- Webhook.
- Notification.
- Subworkflow.

## 6.2 Workflow capabilities

Support:

- Sequential execution.
- Parallel execution.
- Conditional branching.
- Dependency management.
- Input and output mappings.
- Typed workflow variables.
- Structured result validation.
- Retry policies.
- Failure handling.
- Manual approval gates.
- Cancellation.
- Resume after interruption.
- Workflow versioning.
- Workflow templates.
- Workflow-level budgets.
- Workflow-level permissions.

Different steps may use different vendors and models.

A child agent must never receive permissions exceeding those granted by the workflow and project.

## 6.3 Example workflow

Specification updated:

1. Planning agent analyzes the specification.
2. Planning agent creates or updates the AX plan.
3. Development agent implements the plan.
4. Review agent validates changes against the specification.
5. If validation fails, return to development.
6. Repeat only within the configured maximum review iterations.
7. Test agent validates the implementation.
8. Documentation agent updates documentation.
9. Approval gate validates deployment authorization.
10. Deployment agent deploys the approved changes.
11. AX records results and updates the plan.

The workflow must use explicit execution results, not uncontrolled agent-to-agent conversation as its control mechanism.

**Acceptance criteria:**

- [ ] Sequential workflows work.
- [ ] Parallel workflows work.
- [ ] Conditional branches work.
- [ ] Approval gates work.
- [ ] Workflow execution survives restarts.
- [ ] Different vendors can participate in one workflow.
- [ ] Infinite loops and invalid dependencies are rejected.
- [ ] Workflow results and context are traceable.

---

# Phase 7 – Budget and Resource Management

Implement centralized resource and cost control.

Support budgets per:

- Agent.
- Schedule.
- Execution.
- Workflow.
- Project.
- Vendor.
- Day.
- Week.
- Month.
- AX installation.

Support both monetary and non-monetary limits.

Track:

- Execution duration.
- Input tokens.
- Output tokens.
- Cached tokens where reported.
- Number of requests.
- Agent turns.
- Estimated costs.
- Reported actual costs.
- Failed execution costs.
- Retry costs.

Maintain versioned vendor pricing information where available.

Differentiate between API billing, subscriptions, included credits and unknown usage costs.

Never represent unavailable cost information as zero.

## Budget policies

Support:

- Warn.
- Pause scheduling.
- Reject new executions.
- Cancel running executions where safely possible.
- Require approval.
- Switch to an explicitly authorized compatible runtime.

Reserve estimated budget atomically before execution to prevent multiple concurrent jobs from collectively exceeding configured limits.

Distinguish estimated budget enforcement from guaranteed hard limits. Clearly report limitations of individual runtimes.

**Acceptance criteria:**

- [ ] Agent and workflow budgets work.
- [ ] Concurrent budget reservations work.
- [ ] Monthly limits work.
- [ ] Cost estimates and actual costs are distinguishable.
- [ ] Unknown costs are explicitly identified.
- [ ] Unauthorized fallback cannot bypass budget restrictions.

---

# Phase 8 – Security and Governance

Treat autonomous agent execution as privileged functionality.

Implement:

- Role-based access control.
- Project-level authorization.
- Agent-level permissions.
- Workflow-level permissions.
- Worker authentication.
- Credential references.
- Secret redaction.
- Filesystem isolation.
- Network policies.
- Tool allowlists and denylists.
- Git branch restrictions.
- Human approval gates.
- Deployment restrictions.
- Emergency kill switch.
- Audit logging.

Use existing AX authentication and authorization mechanisms wherever possible.

Credentials must never be stored as plaintext in exported agent definitions, execution snapshots, logs or replicated configuration.

Provide safe defaults.

Deployment, pushing changes, destructive filesystem operations and production modifications require explicitly granted permissions.

For agents modifying code, support isolated Git worktrees or equivalent isolation to prevent concurrent agents from corrupting the same working directory.

Treat retrieved memory, repository content, webhook payloads and tool outputs as untrusted input. These sources must not override enforced execution policies.

**Acceptance criteria:**

- [ ] Unauthorized execution is rejected.
- [ ] Secret leakage tests pass.
- [ ] Approval restrictions cannot be bypassed.
- [ ] Worker authentication is enforced.
- [ ] Emergency stop works.
- [ ] Audit records are complete.
- [ ] Concurrent agents cannot corrupt shared workspaces.

---

# Phase 9 – CLI, API and MCP Integration

All core operations must be available through the CLI.

The following commands are conceptual. Adapt them to existing AX naming conventions.

## Agents

- ax agent list
- ax agent create
- ax agent show
- ax agent update
- ax agent delete
- ax agent clone
- ax agent validate
- ax agent import
- ax agent export
- ax agent sync
- ax agent run
- ax agent history

## Schedules

- ax schedule list
- ax schedule create
- ax schedule show
- ax schedule update
- ax schedule delete
- ax schedule pause
- ax schedule resume
- ax schedule trigger
- ax schedule next
- ax schedule history

## Workflows

- ax workflow list
- ax workflow create
- ax workflow validate
- ax workflow run
- ax workflow status
- ax workflow cancel
- ax workflow history

## Executions

- ax run list
- ax run show
- ax run logs
- ax run cancel
- ax run retry
- ax run replay

## Vendors and workers

- ax vendor list
- ax vendor detect
- ax vendor capabilities
- ax vendor validate
- ax worker list
- ax worker status

Provide machine-readable JSON output for automation and agent integration.

Use a shared application service layer for CLI, API, MCP and AX Admin. MCP must remain an optional interface, not a required execution dependency.

**Acceptance criteria:**

- [ ] CLI covers all core functionality.
- [ ] JSON output is available.
- [ ] API supports equivalent operations.
- [ ] MCP integration is available where appropriate.
- [ ] Complete agent execution works without MCP.
- [ ] No duplicated business logic between interfaces.

---

# Phase 10 – AX Admin Interface

Integrate the new functionality into the existing AX Admin design system.

Preserve the current visual language. Avoid unnecessary gradients, oversized cards, decorative elements and excessive whitespace.

Add the following navigation structure:

- Agents
- Schedules
- Workflows
- Runs
- Workers
- Vendors

## 10.1 Agent overview

Display a compact, sortable table with:

- Name.
- Scope.
- Project.
- Vendor.
- Model.
- Status.
- Number of schedules.
- Last execution.
- Next execution.
- Success rate.
- Cost.
- Version.

Agent detail tabs:

Overview · Instructions · Context · Skills & Rules · Scheduling · Permissions · Budget · History · Logs · Versions

## 10.2 Schedule management

Provide:

- Schedule editor.
- Cron expression builder.
- Human-readable schedule description.
- Timezone selector.
- Next ten execution dates.
- Calendar view.
- Event trigger configuration.
- Execution policies.
- Pause and resume.
- Run now.
- Schedule validation.

## 10.3 Workflow editor

Provide a visual workflow editor supporting:

- Nodes and connections.
- Agent selection.
- Conditional branches.
- Parallel execution.
- Approval gates.
- Input and output mappings.
- Validation.
- Version history.
- Execution visualization.

Always provide a structured source representation alongside the visual editor.

## 10.4 Execution dashboard

Display:

- Running agents.
- Queued executions.
- Upcoming executions.
- Recent failures.
- Success rates.
- Token usage.
- Cost over time.
- Worker availability.
- Runtime availability.

## 10.5 Vendor compatibility

Display the capability matrix with clear distinctions between:

- Fully supported.
- Partially supported.
- Configuration export only.
- Runtime unavailable.
- Unsupported.
- Not yet verified.

**Acceptance criteria:**

- [ ] Admin interface follows existing AX styling.
- [ ] Tables are compact and sortable.
- [ ] Agent management works.
- [ ] Schedule management works.
- [ ] Workflow editing works.
- [ ] Live execution monitoring works.
- [ ] Compatibility limitations are visible.
- [ ] Mobile layouts remain usable.

---

# Phase 11 – Observability and Execution History

Every execution must be traceable.

Store:

- Trigger.
- Agent version.
- Workflow version.
- Execution context.
- Worker.
- Vendor.
- Model.
- Runtime version.
- Start and end timestamps.
- State transitions.
- Logs.
- Token usage.
- Costs.
- Structured outputs.
- Changed files.
- Artifacts.
- Errors.
- Retry attempts.
- Approval decisions.
- Final result.

Support correlation between schedules, workflows, agents, sessions, turns, specs and plans.

Integrate with existing AX logging and usage monitoring.

Provide configurable retention and storage limits. Avoid uncontrolled growth of execution logs and context snapshots.

---

# Phase 12 – Built-in Agent Templates

Provide optional agent templates that users can install and customize.

Initial templates:

| Agent | Responsibility |
|---|---|
| Website Maintainer | Website updates and deployment |
| Documentation Agent | Maintain technical documentation |
| Code Reviewer | Review changes against specifications |
| Security Auditor | Detect vulnerabilities |
| Dependency Manager | Analyze dependency updates |
| Spec Guardian | Detect specification and code drift |
| Test Agent | Generate and execute tests |
| Release Manager | Prepare releases |
| Performance Auditor | Detect performance regressions |
| Memory Curator | Maintain AX memory quality |
| Repository Maintainer | Repository housekeeping |
| Architecture Reviewer | Validate architectural consistency |
| Translation Agent | Maintain multilingual content |
| Accessibility Auditor | Validate accessibility |
| Agent Supervisor | Analyze failed executions and recommend recovery |

Templates must be disabled by default.

Installing a template must not automatically grant deployment, network, filesystem or Git permissions.

## Reference implementation: Website Maintainer

Implement a complete example using the following configuration:

- Agent: website-maintainer.
- Scope: project.
- Preferred runtime: user-selected.
- Schedule: every 30 minutes.
- Additional trigger: Git push to main.
- Additional trigger: specification updated.
- Maximum concurrent executions: one.
- Overlap policy: skip.
- Timeout: 15 minutes.
- Maximum retries: three.
- Context: specs, plans, rules, skills, memory and recent relevant runs.
- Deployment target: configurable, including Netlify.
- Notifications: failures and budget violations.
- Budget: explicitly configured by the user.
- Deployment permissions: explicitly authorized by the user.

The agent must inspect the project, determine whether updates are required, implement changes, run validation and deploy only when authorized.

A run that detects no required changes must finish successfully without creating unnecessary commits or deployments.

Prevent the agent's own commits and deployment events from causing recursive execution.

---

# Phase 13 – Testing and Validation

Create a comprehensive automated test suite.

## Unit testing

Cover:

- Agent schema validation.
- Inheritance and overrides.
- Adapter transformations.
- Cron parsing.
- Timezone handling.
- Budget calculations.
- Permissions.
- State transitions.
- Workflow validation.
- Event deduplication.

## Integration testing

Cover:

- Agent persistence.
- Agent versioning.
- Schedule persistence.
- Execution queue.
- Worker registration.
- Runtime integration.
- Context resolution.
- Replication.
- CLI.
- API.
- MCP.
- Admin interface.

## End-to-end testing

Include:

- Create an agent.
- Export it to a supported vendor.
- Execute it manually.
- Execute it through a schedule.
- Inspect execution results.
- Replay the execution.
- Execute a multi-agent workflow.
- Cancel an execution.
- Recover from worker failure.
- Recover from server restart.
- Reject an unauthorized deployment.
- Handle budget exhaustion.

## Distributed and failure testing

Include:

- Multiple replicas receiving the same event.
- Simultaneous job claiming.
- Worker termination during execution.
- Network interruption.
- Lost heartbeat.
- Expired execution lease.
- Stale worker attempting to persist results.
- Duplicate webhook delivery.
- Daylight saving transitions.
- Vendor runtime failure.
- Unavailable authentication.
- Interrupted external side effects.
- Database migration and rollback scenarios.

Use mock runtimes for deterministic testing, but do not claim real vendor compatibility based solely on mocks.

Where credentials and runtimes are available, perform real integration tests. Mark unavailable tests explicitly as unverified.

---

# Phase 14 – Documentation and Release Readiness

Update all relevant documentation.

Include:

- Architecture documentation.
- Agent definition reference.
- Scheduling reference.
- Workflow reference.
- Vendor compatibility matrix.
- CLI reference.
- API reference.
- MCP reference.
- Worker configuration.
- Security model.
- Permissions documentation.
- Budget management.
- Headless deployment.
- Container deployment.
- Troubleshooting.
- Migration guide.
- Example configurations.

Ensure database and configuration migrations are versioned, tested and backward compatible.

Existing AX installations must not automatically begin executing agents after upgrading.

New autonomous execution capabilities must be explicitly enabled.

---

# Phase 15 – Final independent audit

Perform an independent review of the completed implementation against the authoritative specification.

Do not consider a feature completed because the code compiles.

Verify each requirement through actual tests, observable behaviour or documented evidence.

Produce a final report containing:

| Category | Required result |
|---|---|
| Specification compliance | Percentage with supporting evidence |
| Implemented requirements | Complete inventory |
| Unimplemented requirements | Explicit inventory |
| Test results | Passed, failed and skipped |
| Vendor compatibility | Verified capability matrix |
| Security audit | Findings and mitigation |
| Scheduling reliability | Evidence |
| Replication reliability | Evidence |
| Performance | Measured results |
| Backward compatibility | Validation results |
| Known limitations | Explicit documentation |
| Technical debt | Remaining items |

Do not mark untested functionality as verified.

---

# Execution protocol

Operate autonomously throughout the implementation.

1. Analyze the existing architecture.
2. Create and persist the specification.
3. Create all implementation plans.
4. Establish requirement identifiers and acceptance criteria.
5. Implement the functionality in dependency order.
6. Run validation continuously.
7. Resolve defects before proceeding.
8. Update the specification and plans when approved architectural decisions change.
9. Record important decisions and execution context in AX.
10. Update requirement checkboxes only when supported by evidence.
11. Continue to the next independent task without requesting routine confirmation.
12. Stop only for genuine blockers, missing required authorization, security concerns or exhausted execution limits.
13. If the runtime requires another session, persist a resumable execution checkpoint in AX.
14. Perform the final independent audit.

Do not introduce placeholder implementations and present them as completed functionality.

Do not weaken existing security or modify unrelated functionality.

Do not publish releases, deploy production changes or push to protected branches without explicit authorization.

Use small, traceable implementation increments. Keep the system buildable and testable throughout development.

# Definition of done

AX provides a centralized, vendor-independent system in which users can:

- Define an agent once.
- Export it to supported vendors.
- Execute it through compatible runtimes.
- Schedule it independently of the vendor.
- Trigger it through events.
- Combine multiple agents into workflows.
- Automatically provide relevant AX context.
- Enforce permissions and execution policies.
- Control and monitor costs.
- Inspect execution history.
- Replay previous execution contexts.
- Manage everything through AX Admin, CLI and API.
- Operate without mandatory MCP or external infrastructure.

The final implementation must extend AX as one coherent platform, not as a collection of disconnected utilities.

**AX — The context and orchestration layer for AI agents.**
`````
