# Request, verbatim

Received from the owner on 2026-11-29. Kept unchanged; [SPEC.md](SPEC.md) is the document that is approved.

````text
AX Intelligence – Master Implementation Specification
1. Mission
Implement a comprehensive, optional, vendor-independent AI intelligence layer within AX (Agent Xpansion).
AX currently provides persistent memory, code graphs, neural retrieval, context management, specifications, plans, rules, skills, agent history and replay capabilities.
The objective is to transform AX from a passive context infrastructure into an adaptive intelligence platform that understands, evaluates, optimises and continuously improves the context supplied to AI agents.
Product name: AX Intelligence
Product positioning:
AX — The context layer for AI agents.
AX Intelligence — From persistent memory to adaptive intelligence.
AX does not just remember what agents know. It understands what they need to know next.
2. Mandatory implementation instructions
Before implementing anything:

* Inspect the complete existing AX repository.
* Understand the current architecture and implementation.
* Identify existing functionality that can be reused.
* Identify architectural limitations and dependencies.
* Inspect existing specifications, plans, rules and skills.
* Inspect AX Neural and its existing benchmarks.
* Inspect server, client, replica, MCP, CLI and administration architecture.
* Inspect custom agent definitions and scheduling functionality.
* Establish a reproducible performance and quality baseline.
* Create a comprehensive AX Intelligence Spec inside AX.
* Create an individual AX Plan for every implementation phase.
* Establish dependencies between plans.
* Add individually verifiable acceptance criteria and checkboxes to every specification and plan.
* Persist implementation progress, decisions and findings inside AX.
* Maintain specification and plan version history.
* Keep specifications and implementation synchronised.

The specification is the source of truth.
If implementation requires a deviation from the specification, document the reason and update the specification through the appropriate review process.
Do not simply create documentation and stop. Implement the functionality, execute tests, investigate failures, resolve defects and continue through all implementation phases.
Do not require manual confirmation between routine implementation phases. Continue autonomously within the approved scope until all acceptance criteria have been satisfied.
Pause only when an actual blocker exists, external credentials are required, an irreversible operation requires approval, or a decision materially changes the approved scope or security policy.
Do not mark unfinished functionality as completed.
3. Non-negotiable architecture principles

* Rust-first implementation.
* Local-first processing.
* External AI functionality is optional.
* No mandatory cloud dependency.
* Existing AX functionality must remain available offline.
* Backwards compatibility must be preserved.
* No regression in existing functionality.
* No vendor lock-in.
* No mandatory external runtime.
* No mandatory Python dependency.
* Deterministic behaviour wherever possible.
* Evidence-based intelligence.
* Explainable decisions.
* Configurable intelligence capabilities.
* Secure by default.
* Privacy by design.
* Explicit external data processing policies.
* Strict budget enforcement.
* Project and tenant isolation.
* Reproducible benchmarks.
* Graceful degradation.
* Controlled autonomous execution.
* Complete observability.
* Versioned configuration.
* Safe database migrations.
* Support for rollback.
* No duplication of existing AX functionality.

An AX installation without any external AI configuration must continue functioning exactly as expected.
4. Target architecture
Introduce the following logical architecture:

```
AI Coding Agents
    |
AX Interfaces
    |-- MCP
    |-- CLI
    |-- REST API
    |-- Rules
    |-- Skills
    |-- Custom Agents
    |-- Admin
    |
AX Core
    |-- Persistent Memory
    |-- Code Graph
    |-- Neural Retrieval
    |-- Context Resolver
    |-- Specifications
    |-- Plans
    |-- Rules and Skills
    |-- Agent Sessions
    |-- Replay
    |-- Replication
    |-- Scheduling
    |
AX Intelligence
    |-- Context Intelligence
    |-- Memory Intelligence
    |-- Neural Intelligence
    |-- Specification Intelligence
    |-- Plan Intelligence
    |-- Replay Intelligence
    |-- Agent Intelligence
    |-- Predictive Intelligence
    |-- Code Intelligence
    |-- Scheduling Intelligence
    |-- Adaptive Intelligence
    |-- Evaluation Engine
    |
Intelligence Infrastructure
    |-- Model Router
    |-- Policy Engine
    |-- Credential Management
    |-- Budget Management
    |-- Privacy Protection
    |-- Intelligence Cache
    |-- Audit Engine
    |-- Job Execution
    |
Universal Model Gateway
    |-- OpenAI
    |-- Anthropic
    |-- Google
    |-- Microsoft Azure
    |-- Amazon Bedrock
    |-- OpenRouter
    |-- DeepSeek
    |-- Mistral
    |-- xAI
    |-- Local Models
    |-- Custom Endpoints
```

The existing AX Core remains authoritative.
External models must never receive unrestricted database, filesystem, shell or administrative access.
All model interaction must pass through the Universal Model Gateway.
5. Intelligence levels
Implement configurable intelligence levels.
Level 0 – Deterministic

* Existing AX functionality.
* No external model execution.
* No external AI costs.
* Full offline support.

Level 1 – Local Intelligence

* Existing neural retrieval.
* Local embeddings.
* Local classification.
* Local reranking.
* Optional local language models.
* No cloud dependency.

Level 2 – Assisted Intelligence

* External AI for explicitly enabled tasks.
* Intelligent context selection.
* Memory analysis.
* Specification validation.
* Replay analysis.

Level 3 – Adaptive Intelligence

* Analyse historical agent performance.
* Discover recurring mistakes.
* Improve context strategies.
* Learn project-specific retrieval preferences.
* Generate evidence-based improvement proposals.

Level 4 – Autonomous Intelligence

* Scheduled intelligence jobs.
* Background validation.
* Proactive problem detection.
* Automated maintenance proposals.
* Controlled execution according to explicit permissions.

Support intelligence levels at organisation, project and user level.
Higher levels must never bypass existing security policies.
PHASE 01 – Repository and Architecture Discovery
Perform a complete technical audit.
Tasks:

* Inventory all existing crates.
* Map crate dependencies.
* Analyse existing storage engines.
* Analyse database schemas.
* Analyse memory architecture.
* Analyse code graph architecture.
* Analyse AX Neural.
* Analyse retrieval pipelines.
* Analyse context resolution.
* Analyse specification and plan storage.
* Analyse session and turn storage.
* Analyse replay functionality.
* Analyse existing scheduling capabilities.
* Analyse custom agent capabilities.
* Analyse server and replica architecture.
* Analyse authentication and authorisation.
* Analyse the administration interface.
* Analyse CLI and MCP interfaces.
* Analyse existing test coverage.
* Identify reusable infrastructure.
* Establish reproducible performance benchmarks.

Deliverables:

* Architecture audit.
* Dependency map.
* Integration point inventory.
* Security assessment.
* Migration strategy.
* Performance baseline.
* Architectural decision records.

Acceptance criteria:
The agent understands the existing system before introducing new architecture. No unnecessary duplication is introduced.
PHASE 02 – AX Intelligence Core
Introduce an independent Rust intelligence module.
Proposed structure:

```
crates/ax-intelligence/
    src/
        lib.rs
        config/
        providers/
        credentials/
        gateway/
        router/
        capabilities/
            context/
            memory/
            neural/
            specs/
            plans/
            replay/
            agents/
            predictive/
            code/
        policy/
        privacy/
        budget/
        cache/
        scheduler/
        evaluation/
        learning/
        audit/
        storage/
        telemetry/
    tests/
    benches/
    fixtures/
```

Adapt this structure to the existing repository conventions.
Define versioned contracts for:

* IntelligenceRequest.
* IntelligenceResponse.
* IntelligenceTask.
* IntelligenceProvider.
* IntelligencePolicy.
* IntelligenceEvidence.
* IntelligenceProposal.
* ModelDescriptor.
* ModelCapabilities.
* ProviderCapabilities.
* ExecutionContext.
* BudgetPolicy.
* EvaluationResult.
* IntelligenceAuditEvent.
* IntelligenceJob.
* IntelligenceFeedback.

Implement:

* Feature flags.
* Runtime enablement.
* Compile-time optionality where appropriate.
* Configuration validation.
* Structured errors.
* Cancellation.
* Timeout management.
* Mock intelligence provider.
* Deterministic test fixtures.
* Dependency injection.
* Versioned public contracts.

Acceptance criteria:
AX compiles and functions without external models, credentials or network access.
PHASE 03 – Universal Model Gateway
Implement a unified provider abstraction.
The gateway must expose a consistent interface for:

* Provider health checks.
* Credential validation.
* Model discovery.
* Model capability discovery.
* Structured generation.
* Reasoning requests.
* Embeddings.
* Streaming where appropriate.
* Batch execution.
* Usage accounting.
* Error normalisation.
* Cancellation.
* Rate-limit handling.

Illustrative Rust interface:

```
pub trait IntelligenceProvider: Send + Sync {
    fn provider_id(&self) -> &str;

    async fn health(
        &self,
    ) -> Result<ProviderHealth, ProviderError>;

    async fn models(
        &self,
    ) -> Result<Vec<ModelDescriptor>, ProviderError>;

    async fn execute(
        &self,
        request: IntelligenceRequest,
    ) -> Result<IntelligenceResponse, ProviderError>;
}
```

Adapt the async trait and dynamic dispatch implementation to the actual Rust architecture.
Provider priorities:
P0:

* OpenAI.
* Anthropic.
* Google Gemini.
* OpenAI-compatible endpoints.
* Ollama.

P1:

* LM Studio.
* Microsoft Azure AI.
* OpenRouter.
* DeepSeek.
* Mistral.
* xAI.

P2:

* Amazon Bedrock.
* Google Vertex AI.
* Groq.
* Together AI.
* Additional custom inference servers.

Verify current official API documentation before implementing each adapter.
Do not assume all OpenAI-compatible providers implement every capability identically.
Track model capabilities individually:

* Context window.
* Maximum output tokens.
* Structured output.
* JSON Schema support.
* Reasoning support.
* Embedding support.
* Streaming.
* Batch processing.
* Prompt caching.
* Input pricing.
* Output pricing.
* Reasoning pricing.
* Supported regions.
* Rate limits.
* Data retention.
* Authentication requirements.

Support multiple providers, models and credentials simultaneously.
Do not hardcode a permanent list of model names.
Implement configurable model discovery and model overrides.
PHASE 04 – BYOK and Credential Management
Implement Bring Your Own Key.
Users must be able to connect their own accounts without AX operating as a central AI billing intermediary.
Support:

* Add provider credentials.
* Replace credentials.
* Remove credentials.
* Test credentials.
* Validate provider permissions.
* Credential rotation.
* Multiple credentials per provider.
* Organisation credentials.
* Project-specific credentials.
* User-specific credentials.
* Environment variable references.
* Headless configuration.
* Container secret injection.
* External secret managers.
* Enterprise workload identity where applicable.

Use operating system credential stores where available:

* macOS Keychain.
* Windows Credential Manager.
* Linux Secret Service or suitable secure alternatives.
* Enterprise secret managers.
* Container-mounted secrets.

Credentials must never appear in:

* Logs.
* Memory records.
* Agent transcripts.
* Replicated project data.
* Configuration exports.
* Intelligence cache entries.
* Telemetry.
* Error messages.
* Diagnostic bundles.
* Git repositories.

Only credential references may be stored in regular AX configuration.
Implement credential masking and secure deletion where supported.
PHASE 05 – Security, Privacy and Governance
Implement a policy engine controlling every intelligence request.
Every request must pass through:

1. User and project authentication.
2. Capability authorisation.
3. Data classification.
4. Context filtering.
5. Secret detection.
6. Privacy redaction.
7. Provider policy validation.
8. Budget authorisation.
9. Model execution.
10. Response validation.
11. Audit registration.

Data classifications:

* Public.
* Internal.
* Confidential.
* Restricted.
* Secret.

Default behaviour:

* Public information may be transmitted according to configured policies.
* Internal information requires explicit external-processing permission.
* Confidential information is blocked unless specifically authorised.
* Restricted information is blocked.
* Secrets are never transmitted.

Implement:

* Provider allowlists.
* Model allowlists.
* Project-level external AI restrictions.
* Tenant isolation.
* File exclusion patterns.
* Directory exclusion patterns.
* Data classification.
* Secret detection.
* PII redaction.
* Prompt injection protection.
* SSRF protection.
* Secure transport.
* Endpoint validation.
* Request size limitations.
* Response size limitations.
* Schema validation.
* Evidence validation.
* Configurable retention policies.
* Security audit trails.
* Permission validation for proposed actions.

Treat source code, retrieved memories, specifications, documents and transcripts as potentially untrusted input.
External AI must never gain direct access to:

* AX databases.
* Filesystems.
* Shell commands.
* Credentials.
* Administrative functions.
* Replication configuration.
* Unrestricted tool execution.

AI-generated changes must pass through the existing AX authorisation mechanisms.
Implement a guaranteed offline mode that prevents external network requests.
PHASE 06 – Intelligent Model Router
Implement an adaptive model-selection engine.
Supported execution profiles:

* Deterministic.
* Local.
* Fast.
* Balanced.
* Reasoning.
* Long Context.
* Embedding.
* Custom.

Routing factors:

* Task complexity.
* Required capabilities.
* Required context length.
* Model quality.
* Historical model performance.
* Expected latency.
* Estimated cost.
* Available budget.
* Provider health.
* Provider rate limits.
* Data classification.
* Organisation policies.
* Project policies.
* User preferences.

Execution strategy:

```
Receive intelligence request
    |
Evaluate local capabilities
    |
Evaluate uncertainty and complexity
    |
Can local processing solve the task?
    |-- Yes: execute locally
    |-- No: evaluate external policy
                |
          Select suitable model
                |
          Reserve budget
                |
          Execute request
                |
          Validate response
                |
          Return validated result
```

Implement:

* Configurable routing strategies.
* Task-specific model selection.
* Provider fallback.
* Local fallback.
* Circuit breakers.
* Exponential backoff.
* Retry limits.
* Timeout limits.
* Rate-limit handling.
* Maximum concurrency.
* Health monitoring.
* Model capability validation.
* Explainable routing decisions.

Fallback providers must satisfy the same applicable data and privacy policies.
PHASE 07 – Budget and Cost Management
Implement comprehensive cost control.
Support budgets per:

* Organisation.
* User.
* Project.
* Provider.
* Model.
* Capability.
* Individual task.
* Day.
* Month.

Required functionality:

* Estimated cost calculation before execution.
* Atomic budget reservation.
* Maximum input token limits.
* Maximum output token limits.
* Reasoning token accounting where available.
* Actual usage reconciliation.
* Pricing version management.
* Currency handling.
* Daily usage limits.
* Monthly usage limits.
* Hard budget stops.
* Configurable warnings.
* Automatic local fallback.
* Usage exports.
* Historical cost analysis.
* Cost attribution per capability.
* Cost attribution per project.
* Cost attribution per provider.
* Provider billing reconciliation where supported.

When pricing is unknown, apply a conservative configured price or refuse execution.
Never interpret unknown prices as free usage.
Suggested initial monthly intelligence budget: EUR 10, configurable by the user.
This is separate from the user's existing coding-agent expenditure.
Implement budget simulations for:

* 50 agent cycles per day.
* 100 agent cycles per day.
* 200 agent cycles per day.
* 500 agent cycles per day.

Include different percentages of requests requiring external intelligence.
Explicitly distinguish AX-estimated expenditure from actual provider invoices.
PHASE 08 – Intelligence Storage and Caching
Introduce persistent intelligence metadata and results.
Proposed logical entities:

```
intelligence_providers
intelligence_models
intelligence_policies
intelligence_requests
intelligence_results
intelligence_usage
intelligence_jobs
intelligence_schedules
intelligence_evaluations
intelligence_feedback
intelligence_profiles
intelligence_proposals
intelligence_audit
```

Reuse existing AX storage mechanisms wherever appropriate.
Cache identity must include:

```
task_type
project_id
tenant_id
provider_id
model_id
model_version
prompt_version
policy_version
context_hash
source_revision_hash
schema_version
generation_parameters
```

Implement:

* Persistent caching.
* Memory caching where beneficial.
* Cache expiration.
* Source revision tracking.
* Policy-sensitive invalidation.
* Model-sensitive invalidation.
* Prompt-sensitive invalidation.
* Cache statistics.
* Maximum cache size.
* Automatic cleanup.
* Tenant isolation.
* Cache provenance.
* Negative result handling.
* Safe migrations.
* Rollback mechanisms.

Never cache malformed or unvalidated responses as successful intelligence results.
PHASE 09 – Context Intelligence
This is a primary intelligence capability.
AX must understand which information an AI agent actually needs instead of simply returning a collection of potentially relevant information.
Implement a hybrid pipeline:

1. Deterministic retrieval.
2. Full-text retrieval.
3. Code graph traversal.
4. Neural retrieval.
5. Candidate consolidation.
6. Local relevance scoring.
7. Uncertainty evaluation.
8. Optional external reranking.
9. Context optimisation.
10. Evidence validation.
11. Context delivery.

Capabilities:

* Intent classification.
* Context relevance scoring.
* Duplicate context elimination.
* Contradictory context detection.
* Missing context detection.
* Context prioritisation.
* Context compression.
* Token-aware context assembly.
* Project-aware context selection.
* Agent-aware context selection.
* Specification-aware context selection.
* Plan-aware context selection.
* Rule and skill selection.
* Historical relevance analysis.
* Context completeness evaluation.

Mandatory rules must never be removed through AI optimisation.
Example structured output:

```
{
  "task": "context_validation",
  "relevant_context_ids": [
    "mem_128",
    "spec_042",
    "plan_017"
  ],
  "missing_context": [
    "authentication_policy"
  ],
  "conflicts": [],
  "recommendation": "retrieve_additional_context",
  "evidence": [],
  "confidence": 0.94
}
```

Treat model-reported confidence as an uncalibrated signal until validated against benchmarks.
The model may only reference legitimate and authorised context identifiers.
Implement context optimisation without changing the meaning of authoritative source data.
PHASE 10 – Neural Intelligence
Extend AX Neural with optional intelligence-assisted retrieval.
Preserve the current local neural architecture and existing retrieval strategies.
Do not replace an effective deterministic or local retrieval strategy simply because an external AI model is available.
Implement:

* External reranking.
* Local LLM reranking.
* Semantic relevance evaluation.
* Query expansion.
* Query reformulation.
* Semantic classification.
* Retrieval uncertainty detection.
* Hybrid lexical and semantic retrieval.
* Graph-aware reranking.
* Negative example recognition.
* False-positive reduction.
* Adaptive retrieval profiles.
* Optional external embedding providers.
* Embedding version management.

Existing local embedding models and indexes must remain supported.
Different embedding dimensions and model families must not be mixed within incompatible indexes.
Use shadow indexes and controlled migration for new embedding configurations.
Benchmark:

* Mean Reciprocal Rank.
* Recall@1.
* Recall@3.
* Recall@5.
* Recall@10.
* Precision.
* nDCG.
* False-positive rate.
* Abstention accuracy.
* Retrieval latency.
* Token consumption.
* External processing cost.

Use the existing AX Neural benchmark as the authoritative starting point.
Do not change production defaults unless the candidate strategy demonstrates measurable improvement.
PHASE 11 – Memory Intelligence
Transform persistent memory from passive storage into an actively maintained knowledge system.
Implement:

* Automatic memory classification.
* Memory importance scoring.
* Duplicate memory detection.
* Near-duplicate detection.
* Contradiction detection.
* Obsolete memory detection.
* Memory consolidation proposals.
* Related memory discovery.
* Temporal relevance analysis.
* Source quality evaluation.
* Memory dependency tracking.
* Memory versioning.
* Memory confidence calibration.
* Memory feedback.
* Memory provenance.
* Memory lifecycle management.

Memory lifecycle:

```
Captured
    |
Classified
    |
Validated
    |
Active
    |
Reviewed
    |
Superseded / Archived
```

Do not allow external models to silently delete, rewrite or replace authoritative memories.
Implement proposed changes with:

* Original content.
* Proposed content.
* Reason.
* Supporting evidence.
* Expected impact.
* Approval requirements.
* Rollback information.

Support scheduled memory maintenance.
Preserve historical memories and their relationships where appropriate.
Prevent untrusted model-generated statements from becoming authoritative facts without validation.
PHASE 12 – Specification and Plan Intelligence
Specifications remain authoritative.
Maintain the hierarchy:

```
Specification
    |
    |-- Plan 1
    |-- Plan 2
    |-- Plan 3
    |-- Plan N
```

Implement:

* Automatic specification analysis.
* Specification completeness checks.
* Ambiguity detection.
* Contradictory requirement detection.
* Missing acceptance criteria detection.
* Requirement dependency analysis.
* Code-to-specification mapping.
* Plan-to-specification mapping.
* Specification drift detection.
* Implementation drift detection.
* Plan progress validation.
* Checklist verification.
* Regression risk analysis.
* Impact analysis.
* Specification change proposals.
* Plan change proposals.
* Version comparison.
* Historical decision tracking.

Whenever code changes:

* Identify affected specifications.
* Identify affected plans.
* Determine whether implementation remains compliant.
* Detect potentially outdated acceptance criteria.
* Generate evidence-based findings.

Whenever specifications change:

* Identify affected code.
* Identify affected tests.
* Identify affected plans.
* Identify affected documentation.
* Generate implementation impact proposals.

Maintain bidirectional traceability:

```
Requirement
    -> Plan
    -> Implementation
    -> Test
    -> Validation Result
```

Checkboxes must remain editable by both authorised users and agents.
Agent-generated checklist completion requires verifiable evidence.
PHASE 13 – Replay Intelligence
Improve the ability of a completely new agent or chat to continue previous work accurately.
Existing AX replay functionality must be extended rather than replaced.
Analyse:

* Session IDs.
* Agent chat IDs.
* Turn IDs.
* User requests.
* Agent responses.
* Relevant tool calls.
* Tool results.
* Decisions.
* Specifications.
* Plans.
* Current implementation state.
* Unresolved issues.
* Applicable rules.
* Applicable skills.
* Relevant source code.
* Test results.

Implement:

* Replay context quality assessment.
* Missing information detection.
* Historical decision reconstruction.
* Task-state reconstruction.
* Context completeness scoring.
* Replay token optimisation.
* Evidence-based replay validation.
* Replay comparison.
* Cross-agent replay.
* Cross-vendor replay.
* Replay schema versioning.
* Regression testing.
* Detection of unsupported reconstructed facts.

Generate a structured replay package containing:

* Original objective.
* Relevant historical decisions.
* Current state.
* Completed work.
* Remaining work.
* Known blockers.
* Source references.
* Relevant specifications.
* Relevant plans.
* Applicable rules and skills.
* Open questions.
* Next recommended actions.

Target at least 95% measured reconstruction accuracy on a representative, independently evaluated replay dataset.
For deterministic identifiers, mandatory instructions and authoritative specification references, target exact preservation.
Semantic similarity alone is insufficient to establish replay correctness.
Report actual measured accuracy rather than claiming success without evidence.
PHASE 14 – Agent Intelligence
Integrate intelligence with AX custom agents and vendor-specific agent definitions.
AX must understand which agent is best suited to a task.
Implement:

* Agent capability registration.
* Agent discovery.
* Vendor capability mapping.
* Agent profile management.
* Task-to-agent matching.
* Skill selection.
* Rule selection.
* Context preparation per agent.
* Agent handoff.
* Agent performance tracking.
* Agent outcome evaluation.
* Agent recommendations.
* Agent configuration export.
* Vendor compatibility validation.

Support differences between:

* Cursor.
* Claude Code.
* GitHub Copilot.
* OpenAI Codex.
* Cline.
* Gemini-based agents.
* Other supported agent environments.

Discover and validate actual vendor-specific agent formats and conventions using current documentation.
Do not invent vendor capabilities.
Maintain a canonical AX agent definition that can be translated to vendor-specific formats where supported.
Support workflows that cannot use MCP.
CLI, rules and skills must remain valid integration paths.
PHASE 15 – Predictive Context Intelligence
Implement proactive context preparation.
Analyse current work, agent history and recurring patterns to predict which context will probably be needed next.
Examples:

* Authentication changes may require security policies.
* Database changes may require migration rules.
* API changes may require compatibility specifications.
* UI changes may require design system rules.
* Test failures may require relevant historical bug fixes.

Implement:

* Task progression analysis.
* Related file prediction.
* Related symbol prediction.
* Relevant memory prediction.
* Specification prediction.
* Rule prediction.
* Skill prediction.
* Context prefetching.
* Background cache warming.
* Prediction evaluation.
* False-prediction suppression.
* Resource limits.

Predictive context must be optional.
Do not increase context payloads indiscriminately.
Measure whether predictions improve retrieval quality, reduce latency or reduce repeated agent requests.
PHASE 16 – Code and Architecture Intelligence
Use AX's existing code graph as the foundation.
Implement intelligence-assisted analysis for:

* Architectural patterns.
* Architectural inconsistencies.
* Dependency risks.
* Circular dependencies.
* Potential code duplication.
* Dead code candidates.
* Deprecated functionality.
* Inconsistent implementations.
* Missing error handling.
* Missing test coverage.
* Specification violations.
* Security concerns.
* Potential performance bottlenecks.
* Technical debt.
* Migration impact.
* API compatibility risks.

Use deterministic static analysis wherever possible.
Use external AI for semantic interpretation, explanation and prioritisation.
Every finding must contain:

* Severity.
* Description.
* Affected files.
* Affected symbols.
* Supporting evidence.
* Relevant specifications.
* Recommended remediation.
* Confidence limitations.

Never present an unverified AI-generated suspicion as a confirmed defect.
PHASE 17 – Scheduling Intelligence
Integrate with the existing AX scheduling architecture.
Avoid introducing a second scheduler if AX already has suitable scheduling infrastructure.
Support:

* One-time jobs.
* Recurring jobs.
* Cron-based scheduling.
* Interval scheduling.
* Event-driven jobs.
* Repository change triggers.
* Specification change triggers.
* Plan completion triggers.
* Memory change triggers.
* Agent session completion triggers.
* Manual execution.
* Conditional execution.

Example background jobs:

* Daily memory quality analysis.
* Weekly specification drift analysis.
* Weekly architecture review.
* Replay quality monitoring.
* Context retrieval evaluation.
* Model performance analysis.
* Cost analysis.
* Technical debt analysis.
* Stale specification detection.
* Intelligence cache maintenance.
* Agent performance comparison.

Implement:

* Persistent job definitions.
* Job history.
* Job state.
* Job cancellation.
* Retry policies.
* Timezone handling.
* Missed execution policies.
* Concurrency limitations.
* Resource limits.
* Budget limitations.
* Distributed execution locks.
* Idempotency.
* Crash recovery.
* Execution ownership.
* Notification integration.
* Manual intervention.

Scheduled jobs must respect the same authorisation, data protection and budget policies as interactive requests.
Prevent duplicate execution across replicas.
PHASE 18 – Adaptive Intelligence and Learning
Create a controlled learning loop.
AX should learn which strategies produce better results without requiring the training of a proprietary large language model.
Learning cycle:

```
Observe
    |
Collect evidence
    |
Identify weaknesses
    |
Generate improvement proposal
    |
Evaluate candidate
    |
Compare with baseline
    |
Approve
    |
Activate
    |
Monitor
```

Collect signals including:

* Retrieved context.
* Context accepted or rejected by agents.
* Explicit feedback.
* Task success.
* Test success.
* Repeated requests.
* Context omissions.
* Retrieval corrections.
* Agent errors.
* Memory corrections.
* Specification violations.
* Token usage.
* Cost.
* Latency.
* Replay quality.

Implement:

* Feedback collection.
* Historical pattern analysis.
* Project-specific retrieval profiles.
* Capability-specific routing profiles.
* Model performance profiles.
* Threshold optimisation.
* Ranking weight proposals.
* Context selection improvements.
* Memory relevance improvements.
* Controlled experimentation.
* Candidate strategy evaluation.
* Strategy versioning.
* Approval mechanisms.
* Rollback.

Do not treat correlation as proof that a strategy caused an improvement.
Avoid feedback loops where an AI model generates findings and then validates its own findings without independent evidence.
Prevent model-generated misinformation from becoming self-reinforcing knowledge.
PHASE 19 – Cross-Project Intelligence
Implement optional knowledge reuse across projects.
Examples:

* Shared architecture conventions.
* Reusable skills.
* Reusable rules.
* Recurring implementation patterns.
* Common security requirements.
* Previously resolved technical problems.

Implement:

* Explicitly shared knowledge collections.
* Cross-project classification.
* Shared memory discovery.
* Shared skill discovery.
* Shared rule discovery.
* Cross-project pattern detection.
* Organisation-specific knowledge profiles.
* Knowledge provenance.
* Permission validation.
* Shared knowledge lifecycle.

Cross-project intelligence must be disabled by default unless explicitly authorised.
Never expose project-specific confidential information to another project or tenant.
Do not use one customer's data to improve another customer's intelligence without explicit authorisation.
PHASE 20 – Intelligence Evaluation Engine
Implement a comprehensive evaluation framework.
Each intelligence capability must have:

* A deterministic baseline.
* A representative test dataset.
* Positive examples.
* Negative examples.
* Ambiguous examples.
* Security-related examples.
* Regression tests.
* A measurable quality target.

Evaluation dimensions:

* Retrieval quality.
* Factual correctness.
* Evidence correctness.
* Context completeness.
* Context relevance.
* False-positive rate.
* False-negative rate.
* Abstention correctness.
* Replay fidelity.
* Specification compliance.
* Token efficiency.
* Cost efficiency.
* Latency.
* Reliability.
* Security compliance.

Support:

* Evaluation datasets.
* Frozen benchmark datasets.
* Holdout datasets.
* Versioned benchmark results.
* Provider comparisons.
* Model comparisons.
* Strategy comparisons.
* Local versus external comparisons.
* Shadow execution.
* A/B testing.
* Human review.
* Automated deterministic evaluation.
* Independent model-based evaluation where justified.
* Statistical significance analysis where appropriate.
* Benchmark exports.

Prevent benchmark contamination.
Separate development datasets from final holdout datasets.
Do not optimise only for a single benchmark score.
Measure actual impact on realistic agent workflows.
PHASE 21 – AX Admin Integration
Introduce a main administration section named Intelligence.
Follow the existing AX Admin visual language and interaction patterns.
Do not introduce a disconnected design system.
Required navigation:

```
Intelligence
    Overview
    Providers
    Models
    Credentials
    Capabilities
    Routing
    Policies
    Budgets
    Usage
    Cache
    Jobs
    Schedules
    Evaluations
    Learning
    Proposals
    Audit
    Settings
```

Overview dashboard:

* Intelligence status.
* Active providers.
* Active models.
* Intelligence level.
* Local versus external requests.
* Monthly cost.
* Available budget.
* Token consumption.
* Cache hit rate.
* Average latency.
* Active jobs.
* Failed jobs.
* Quality improvements.
* Pending proposals.
* Provider health.

Provider management:

* Add provider.
* Configure provider.
* Configure credentials.
* Test connection.
* Discover models.
* Enable provider.
* Disable provider.
* Configure endpoint.
* Configure privacy policies.

Model management:

* Supported capabilities.
* Pricing.
* Context window.
* Performance history.
* Assigned capabilities.
* Routing priority.
* Fallback models.

Capability management:
Allow every intelligence capability to be configured individually.
For each capability display:

* Enabled status.
* Execution mode.
* Selected model.
* Fallback strategy.
* Maximum cost.
* Timeout.
* Recent executions.
* Quality metrics.
* Configuration history.

Budget management:

* Daily budget.
* Monthly budget.
* Project budget.
* Provider budget.
* Capability budget.
* Usage history.
* Cost projections.
* Budget warnings.

Proposal management:

* Pending proposals.
* Supporting evidence.
* Proposed changes.
* Expected impact.
* Approve.
* Reject.
* Request revision.
* Rollback.

UI requirements:

* Responsive.
* Compact.
* Consistent with existing AX Admin.
* Accessible.
* Clear loading states.
* Clear failure states.
* Sortable tables.
* Search.
* Filtering.
* Appropriate pagination.
* No exposed credentials.
* No excessive decorative elements.

PHASE 22 – CLI, MCP and REST API Integration
All major intelligence features must be available outside the administration interface.
Proposed CLI commands:

```
ax intelligence status
ax intelligence enable
ax intelligence disable

ax intelligence provider list
ax intelligence provider add
ax intelligence provider test
ax intelligence provider remove

ax intelligence model list
ax intelligence model inspect

ax intelligence capability list
ax intelligence capability enable
ax intelligence capability disable

ax intelligence context analyse
ax intelligence memory analyse
ax intelligence spec validate
ax intelligence plan validate
ax intelligence replay validate

ax intelligence budget status
ax intelligence budget set
ax intelligence usage
ax intelligence cache status

ax intelligence job list
ax intelligence job run
ax intelligence job cancel

ax intelligence schedule list
ax intelligence schedule add

ax intelligence evaluate
ax intelligence benchmark

ax intelligence proposal list
ax intelligence proposal inspect
ax intelligence proposal approve
ax intelligence proposal reject

ax intelligence audit
```

Adapt command names to existing AX CLI conventions.
Provide appropriate:

* JSON output.
* Human-readable output.
* Exit codes.
* Headless operation.
* Non-interactive configuration.
* Authentication.
* Authorisation.
* Error handling.
* Shell completion.
* Documentation.

Integrate with existing MCP tools where appropriate.
Avoid unnecessarily increasing the number of MCP tools or preflight payload size.
Use existing tools and capability discovery where possible.
Ensure that users restricted from running MCP servers can access relevant intelligence capabilities through CLI, rules and skills.
REST API requirements:

* Versioned endpoints.
* Authentication.
* Authorisation.
* Pagination.
* Consistent errors.
* Request validation.
* Audit trails.
* Rate limiting.
* OpenAPI documentation.

PHASE 23 – Server, Replication and Distributed Intelligence
Ensure AX Intelligence functions correctly in distributed AX installations.
Support:

* Central AX servers.
* Local clients.
* Remote clients.
* Replicas.
* Headless installations.
* Container deployments.
* Offline replicas.
* Disconnected operation.
* Reconnection.
* Synchronisation.

Implement:

* Intelligence execution ownership.
* Distributed job coordination.
* Duplicate job prevention.
* Distributed budget enforcement.
* Authorised result replication.
* Intelligence configuration replication where permitted.
* Conflict resolution.
* Revision tracking.
* Offline job handling.
* Reconnection recovery.
* Replication compatibility.
* Mixed-version handling.
* Upgrade handling.

Credentials must never be included in normal replication.
Replicas must not independently spend the same shared budget without coordination.
When shared budget coordination is unavailable, external execution must fail safely or use an explicitly allocated offline quota.
Maintain deterministic local functionality when external intelligence infrastructure is unavailable.
PHASE 24 – Observability, Testing and Security Audit
Implement comprehensive operational visibility.
Metrics:

* Request count.
* Success rate.
* Failure rate.
* Provider latency.
* End-to-end latency.
* Input tokens.
* Output tokens.
* Reasoning tokens.
* Estimated cost.
* Actual reported usage.
* Cache hit rate.
* Cache miss rate.
* Fallback frequency.
* Timeout frequency.
* Rate-limit events.
* Policy blocks.
* Budget blocks.
* Job duration.
* Evaluation scores.
* Quality changes.

Logging requirements:

* Structured logs.
* Correlation IDs.
* Project identifiers where authorised.
* Request identifiers.
* Provider identifiers.
* Model identifiers.
* Decision explanations.
* Sanitised error messages.

Do not log full prompts or responses by default.
Implement optional diagnostics with explicit privacy controls.
Testing requirements:

* Unit tests.
* Integration tests.
* End-to-end tests.
* Provider contract tests.
* Mock provider tests.
* Real provider tests when credentials are available.
* Offline tests.
* Migration tests.
* Rollback tests.
* Configuration tests.
* Security tests.
* Privacy tests.
* Prompt injection tests.
* Secret leakage tests.
* Tenant isolation tests.
* SSRF tests.
* Budget concurrency tests.
* Cache isolation tests.
* Scheduling tests.
* Replica coordination tests.
* Crash recovery tests.
* Load tests.
* Long-running stability tests.
* Existing AX regression tests.

Test failure scenarios including:

* Invalid credentials.
* Revoked credentials.
* Provider unavailable.
* Network unavailable.
* Request timeout.
* Rate limit exceeded.
* Budget exceeded.
* Malformed JSON.
* Invalid evidence references.
* Unsupported model capabilities.
* Unknown model pricing.
* Model changes.
* Context limit exceeded.
* Database migration failure.
* Replica disconnection.
* Duplicate scheduled jobs.
* Interrupted execution.
* Malicious retrieved content.
* Attempted secret disclosure.

External failures must not compromise existing AX Core functionality.
PHASE 25 – Production Rollout and Documentation
Implement a controlled rollout strategy.
Stage 1:

* Intelligence infrastructure.
* Disabled by default.
* Mock providers.
* Offline validation.

Stage 2:

* Provider configuration.
* BYOK.
* Security policies.
* Budget controls.

Stage 3:

* Context Intelligence.
* Neural Intelligence.
* Shadow execution.
* Benchmark comparison.

Stage 4:

* Memory Intelligence.
* Specification and Plan Intelligence.
* Replay Intelligence.

Stage 5:

* Agent Intelligence.
* Predictive Intelligence.
* Code Intelligence.
* Scheduling.

Stage 6:

* Adaptive Intelligence.
* Controlled learning.
* Cross-project intelligence.
* Production optimisation.

Documentation must include:

* Architecture overview.
* Installation guide.
* Configuration guide.
* Provider integration guide.
* BYOK guide.
* Security guide.
* Privacy guide.
* Budget guide.
* Scheduling guide.
* Model routing guide.
* Evaluation guide.
* Troubleshooting guide.
* API documentation.
* CLI documentation.
* MCP integration guide.
* Enterprise deployment guide.
* Offline deployment guide.
* Container deployment guide.
* Upgrade guide.
* Migration guide.
* Rollback guide.

Update the existing AX website and product documentation to introduce AX Intelligence accurately.
Do not advertise unimplemented functionality as available.
6. Capability execution contracts
Every intelligence capability must return structured, validated information.
Example:

```
{
  "schema_version": 1,
  "task": "specification_validation",
  "request_id": "request-identifier",
  "project_id": "project-identifier",
  "status": "completed",
  "findings": [
    {
      "severity": "warning",
      "type": "specification_drift",
      "description": "Potential implementation deviation",
      "source_ids": [
        "spec-identifier",
        "source-identifier"
      ],
      "evidence": [],
      "recommended_action": "review_implementation"
    }
  ],
  "usage": {
    "input_tokens": 0,
    "output_tokens": 0,
    "estimated_cost": 0
  },
  "execution": {
    "provider": "configured-provider",
    "model": "configured-model",
    "cached": false,
    "latency_ms": 0
  }
}
```

All output must be validated independently.
Implement schema evolution and backwards compatibility.
Distinguish between:

* Confirmed findings.
* Suspected findings.
* Recommendations.
* Insufficient evidence.
* Unsupported conclusions.

Never interpret a syntactically valid response as automatically correct.
7. Configuration specification
Introduce a configuration model conceptually equivalent to:

```
[intelligence]
enabled = false
level = 2
strategy = "hybrid"

[intelligence.budget]
currency = "EUR"
monthly_limit = 10.00
hard_limit = true
fallback_to_local = true

[intelligence.security]
external_processing = false
secret_detection = true
redaction = true
audit_enabled = true
cross_project_access = false

[intelligence.providers.primary]
type = "openai"
enabled = false
credential_ref = "secure-store:ax-primary"

[intelligence.providers.local]
type = "openai-compatible"
enabled = false
endpoint = "http://127.0.0.1:8000"

[intelligence.capabilities.context]
enabled = false
strategy = "hybrid"
model_profile = "fast"
fallback = "deterministic"

[intelligence.capabilities.memory]
enabled = false
model_profile = "balanced"
require_approval = true

[intelligence.capabilities.neural]
enabled = false
strategy = "hybrid"

[intelligence.capabilities.specification]
enabled = false
model_profile = "reasoning"
require_evidence = true

[intelligence.capabilities.replay]
enabled = false
model_profile = "balanced"

[intelligence.capabilities.predictive]
enabled = false

[intelligence.capabilities.scheduling]
enabled = false

[intelligence.capabilities.learning]
enabled = false
automatic_activation = false
```

Adapt the configuration format to existing AX conventions.
Do not introduce a conflicting configuration system.
All external processing must require deliberate enablement and applicable policy permission.
8. Performance and quality targets
Establish actual baseline values during Phase 01.
The following are proposed engineering targets, not guaranteed results.
Context Intelligence:

* Target at least 20% reduction in unnecessary context tokens without reducing required context completeness.
* Preserve all mandatory rules and authoritative requirements.
* Reduce repeated context retrieval.

Neural Intelligence:

* Target at least 10% relative improvement in retrieval quality where feasible.
* No unacceptable increase in false positives.
* Preserve or improve abstention correctness.

Replay Intelligence:

* At least 95% measured reconstruction accuracy.
* Exact preservation of mandatory identifiers.
* Exact preservation of applicable authoritative instructions.

Memory Intelligence:

* Detect duplicates and contradictions with independently measured precision.
* Zero unapproved destructive memory modifications.

Specification Intelligence:

* Detect known specification violations in a representative validation dataset.
* Provide verifiable evidence for every confirmed finding.

Performance:

* Target no more than 5% regression in existing local workflows when intelligence is disabled.
* Bound enabled-path latency through configurable deadlines.
* Do not block routine preflight execution on unnecessary external requests.

Cost:

* No execution after applicable budget reservations fail.
* Minimise repeated API calls through caching.
* Track quality gained per unit of cost.

Security:

* Zero known critical security vulnerabilities.
* Zero credential leaks in security test datasets.
* Zero unauthorised cross-tenant disclosures.
* Zero external AI requests in offline mode.

If a target is not achieved, document the measured result, investigate causes and propose improvements.
Do not fabricate benchmark results.
9. Intelligence capability matrix
Each intelligence capability must be evaluated independently.
Context Intelligence:

* Default: disabled.
* Recommended priority: P0.
* Execution: hybrid.
* Fallback: existing context resolver.

Neural Intelligence:

* Default: disabled.
* Recommended priority: P0.
* Execution: hybrid.
* Fallback: existing AX Neural.

Memory Intelligence:

* Default: disabled.
* Recommended priority: P0.
* Execution: background or on demand.
* Fallback: existing memory functionality.

Specification Intelligence:

* Default: disabled.
* Recommended priority: P0.
* Execution: on demand or event driven.
* Fallback: deterministic validation.

Replay Intelligence:

* Default: disabled.
* Recommended priority: P0.
* Execution: on demand.
* Fallback: existing replay.

Agent Intelligence:

* Default: disabled.
* Recommended priority: P1.
* Execution: hybrid.
* Fallback: existing agent selection mechanisms.

Predictive Intelligence:

* Default: disabled.
* Recommended priority: P1.
* Execution: background.
* Fallback: no prediction.

Code Intelligence:

* Default: disabled.
* Recommended priority: P1.
* Execution: on demand or scheduled.
* Fallback: code graph and static analysis.

Scheduling Intelligence:

* Default: disabled.
* Recommended priority: P1.
* Execution: scheduled.
* Fallback: existing scheduler.

Adaptive Intelligence:

* Default: disabled.
* Recommended priority: P2.
* Execution: background.
* Fallback: fixed validated strategies.

Cross-Project Intelligence:

* Default: disabled.
* Recommended priority: P2.
* Execution: explicitly authorised.
* Fallback: project-local knowledge.

10. Autonomous implementation protocol
The coding agent must maintain continuous implementation progress.
For every phase:

1. Read the corresponding specification.
2. Read the corresponding AX Plan.
3. Retrieve relevant context from AX.
4. Inspect the affected implementation.
5. Identify dependencies.
6. Implement the required functionality.
7. Add or update tests.
8. Execute relevant tests.
9. Resolve failures.
10. Execute regression tests.
11. Validate acceptance criteria.
12. Update documentation.
13. Update specification and plan history.
14. Store relevant implementation decisions in AX.
15. Mark verified checklist items as completed.
16. Continue to the next eligible phase.

When context limits require a new session:

* Persist the current implementation state.
* Persist completed tasks.
* Persist remaining tasks.
* Persist relevant decisions.
* Persist test results.
* Persist known blockers.
* Generate a replay package.
* Resume from the stored state.

Do not stop after producing a plan.
Do not stop after implementing only the foundational architecture.
Do not stop simply to summarise progress.
Continue implementation until the next meaningful acceptance gate or an actual blocker is reached.
Do not bypass permission restrictions or approval mechanisms.
Do not perform destructive repository operations without authorisation.
11. Definition of Done
AX Intelligence is complete only when:

* All 25 phases are implemented or explicitly documented as deferred.
* Every phase has a corresponding AX Plan.
* Specifications are synchronised with implementation.
* All mandatory acceptance criteria pass.
* Existing AX functionality remains operational.
* AX functions without external AI.
* AX functions without API credentials.
* AX functions offline.
* Provider abstraction is vendor-independent.
* BYOK functions securely.
* Model routing functions correctly.
* Budget controls are enforced.
* Privacy policies are enforced.
* Credentials cannot leak through standard AX operations.
* Structured responses are validated.
* Intelligence caching functions correctly.
* Context Intelligence is operational.
* Neural Intelligence is operational.
* Memory Intelligence is operational.
* Specification and Plan Intelligence are operational.
* Replay Intelligence is operational.
* Agent Intelligence is operational.
* Predictive Intelligence is operational.
* Scheduling Intelligence is operational.
* Adaptive Intelligence is operational.
* Admin integration is complete.
* CLI integration is complete.
* REST integration is complete.
* Relevant MCP integration is complete.
* Distributed execution is validated.
* Replication is validated.
* Existing tests pass.
* New tests pass.
* Security tests pass.
* Benchmarks are reproducible.
* Quality improvements are demonstrated.
* Performance regressions are within approved limits.
* Documentation is complete.
* Migration and rollback procedures are validated.

12. Final implementation report
At completion, produce a comprehensive report containing:

* Executive summary.
* Architecture changes.
* Implemented capabilities.
* Created and modified crates.
* Created and modified database structures.
* Supported providers.
* Supported model capabilities.
* Security implementation.
* Privacy implementation.
* Budget implementation.
* Test coverage.
* Benchmark methodology.
* Baseline benchmark results.
* Final benchmark results.
* Context quality improvements.
* Neural retrieval improvements.
* Replay accuracy.
* Token savings.
* Cost analysis.
* Performance impact.
* Known limitations.
* Unresolved risks.
* Deferred functionality.
* Migration instructions.
* Rollback instructions.
* Recommendations for future development.

Every claimed improvement must be supported by actual measurements.
Clearly distinguish implemented, tested, experimental, disabled and planned functionality.
13. Final directive
Build AX Intelligence as a production-quality extension of AX, not as an experimental wrapper around a language model.
The intelligence layer must exploit the unique information already available inside AX: persistent memory, code graphs, agent behaviour, historical sessions, specifications, plans, rules, skills, replay and implementation decisions.
External language models are interchangeable computational resources.
AX remains the authoritative intelligence infrastructure.
The ultimate objective is not to send more information to more powerful AI models.
The objective is to ensure that every AI agent receives the right information, at the right moment, with the right constraints, at the lowest reasonable cost, while AX continuously and measurably improves its ability to support that agent.
Begin with Phase 01. Establish the specification, create the complete plan hierarchy, and proceed with implementation.
````
