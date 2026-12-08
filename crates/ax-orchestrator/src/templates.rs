//! Built-in agent templates. Installing one creates an ordinary agent that is
//! disabled and has no permission or budget: the owner sets those. Its vendor
//! is the machine's `orchestration.defaultRuntime` when one is set, else none
//! (SPEC-06 V8).

use crate::error::{Error, Result};
use crate::model::{AgentDefinition, ExecutionPolicyPatch, Metadata, Scope};
use crate::schedule::{Missed, Overlap, Schedule, Trigger};
use crate::store::{AgentRecord, Registry};

const TEMPLATES: [(&str, &str, &str, &str); 16] = [
    (
        "website-maintainer",
        "Website Maintainer",
        "Keeps the project website accurate and working, and deploys only when authorized.",
        "Inspect the website sources and the product they describe. Decide whether an update is needed. If nothing needs to change, say so and stop: make no commit and no deployment. Otherwise make the change, run the site's build and checks, and report what changed. Deploy only when this run was given deployment permission; if it was not, stop after validation and report that the change is ready.",
    ),
    (
        "website-deployer",
        "Website Deployer",
        "Deploys the project website once a person approved the change.",
        "Deploy the website with the project's own deploy command and do nothing else: change no file and make no commit. Deploy only when this run was given deployment permission; if it was not, stop and say so. Report the command you ran, its result and where the site was deployed.",
    ),
    (
        "documentation-agent",
        "Documentation Agent",
        "Keeps technical documentation in step with the code.",
        "Compare the documentation with the current behavior of the code. Fix what is wrong or missing, in place. Do not add per-version pages. Report each page you changed and why.",
    ),
    (
        "code-reviewer",
        "Code Reviewer",
        "Reviews changes against the specifications.",
        "Review the given change against the linked specs and plans. Report findings with file and line, a severity, and the requirement each one touches. Do not change code.",
    ),
    (
        "security-auditor",
        "Security Auditor",
        "Looks for vulnerabilities in code and dependencies.",
        "Audit the code and its dependencies for vulnerabilities. For each finding give the location, how it can be exploited, and a fix. Do not change code and do not contact external systems beyond advisory lookups you were permitted.",
    ),
    (
        "dependency-manager",
        "Dependency Manager",
        "Analyses dependency updates.",
        "List outdated and vulnerable dependencies. For each proposed update state the risk, the changes that matter to this project, and the tests that cover it. Do not update anything unless this run was given write permission.",
    ),
    (
        "spec-guardian",
        "Spec Guardian",
        "Detects drift between specifications and code.",
        "Compare the approved specs with the code. Report every place where they disagree and which side changed last. Never edit an approved spec; propose a draft instead.",
    ),
    (
        "test-agent",
        "Test Agent",
        "Writes and runs tests.",
        "Find behavior that has no test. Write tests that fail when the behavior breaks, run the suite, and report results with real numbers. Never weaken a test to make it pass.",
    ),
    (
        "release-manager",
        "Release Manager",
        "Prepares releases.",
        "Check that the release criteria are met: tests, version numbers, assets for every platform, documentation. Report what is missing. Do not tag, publish or push unless this run was given that permission.",
    ),
    (
        "performance-auditor",
        "Performance Auditor",
        "Detects performance regressions.",
        "Measure the agreed benchmarks and compare them with the recorded baseline. Report regressions with numbers and the change that most likely caused each.",
    ),
    (
        "memory-curator",
        "Memory Curator",
        "Keeps the ax memory vault useful.",
        "Review project memories. Report duplicates, stale entries and entries that contradict the code. Propose merges and removals; change nothing without permission.",
    ),
    (
        "repository-maintainer",
        "Repository Maintainer",
        "Repository housekeeping.",
        "Find stale branches, dead files, broken links and failing checks. Report them in order of cost. Make only the changes this run is permitted to make.",
    ),
    (
        "architecture-reviewer",
        "Architecture Reviewer",
        "Checks that changes fit the architecture.",
        "Check the change against the documented architecture and its decisions. Report violations, new dependencies between modules, and duplicated mechanisms.",
    ),
    (
        "translation-agent",
        "Translation Agent",
        "Keeps multilingual content in step.",
        "Compare the source language content with each translation. Report missing and outdated strings and propose translations. Keep product names unchanged.",
    ),
    (
        "accessibility-auditor",
        "Accessibility Auditor",
        "Checks accessibility.",
        "Check the interface against WCAG 2.2 AA: contrast, keyboard use, focus order, names and roles. Report each failure with the element and the criterion.",
    ),
    (
        "agent-supervisor",
        "Agent Supervisor",
        "Analyses failed runs and recommends recovery.",
        "Read the failed and uncertain runs. For each, state the most likely cause from the recorded events and logs, whether a retry is safe, and what a person must check first. Start nothing yourself.",
    ),
];

fn definition(entry: &(&str, &str, &str, &str)) -> AgentDefinition {
    let (id, name, description, instructions) = *entry;
    AgentDefinition {
        id: id.into(),
        name: name.into(),
        description: description.into(),
        instructions: Some(instructions.into()),
        metadata: Metadata {
            tags: vec!["template".into()],
            ..Metadata::default()
        },
        ..AgentDefinition::default()
    }
}

/// Every built-in template.
pub fn templates() -> Vec<AgentDefinition> {
    let mut all: Vec<AgentDefinition> = TEMPLATES.iter().map(definition).collect();
    // The reference agent: 15 minutes per run, three retries.
    all[0].execution_policy = Some(ExecutionPolicyPatch {
        timeout_secs: Some(Some(900)),
        max_retries: Some(Some(3)),
        requires_approval: None,
        keep_worktree: None,
        env: None,
    });
    // The deployer of the Website Maintainer workflow: a deploy is never
    // repeated by itself.
    all[1].execution_policy = Some(ExecutionPolicyPatch {
        timeout_secs: Some(Some(900)),
        max_retries: Some(Some(0)),
        requires_approval: None,
        keep_worktree: None,
        env: None,
    });
    all
}

/// Install a template as a new agent. It is disabled and grants nothing; its
/// vendor is the machine's default runtime, when one is set. In a project
/// with the policy writer it is a policy agent (`.agents/agents/<id>.md`).
pub async fn install(
    registry: &Registry,
    template: &str,
    new_id: Option<&str>,
    scope: Scope,
    actor: &str,
) -> Result<AgentRecord> {
    let mut definition = templates()
        .into_iter()
        .find(|candidate| candidate.id == template)
        .ok_or_else(|| Error::not_found("template", template.to_string()))?;
    if let Some(id) = new_id {
        definition.id = id.to_string();
    }
    definition.vendor = registry.module().machine.default_runtime;
    registry
        .create_with_source(scope, definition, actor, "template")
        .await
}

/// The reference schedule of the Website Maintainer: every 30 minutes, one
/// run at a time, skip while a run is going, one run when ax was off at a
/// fire time (the missed default of SPEC-09 C2). It is stored paused.
pub fn website_maintainer_schedule(agent: &str) -> Schedule {
    Schedule {
        id: format!("{agent}-every-30-minutes"),
        agent: agent.to_string(),
        workflow: None,
        trigger: Trigger::Interval { every_secs: 1800 },
        timezone: "UTC".into(),
        overlap: Overlap::Skip,
        missed: Missed::RunOnce,
        max_concurrent: 1,
        catch_up_limit: 0,
        prompt: "Check whether the website needs an update. If it does not, stop without changing anything.".into(),
        start_at: None,
        end_at: None,
        priority: 0,
        max_runs_per_hour: None,
    }
}

/// `ax agent install`: a template installed, and with `with_schedule` the
/// template's schedule for it stored paused. The agent stays installed
/// when its schedule cannot be stored: that result is the schedule's own.
pub async fn install_with_schedule(
    registry: &Registry,
    template: &str,
    new_id: Option<&str>,
    scope: Scope,
    actor: &str,
    with_schedule: bool,
) -> Result<(AgentRecord, Option<Result<crate::schedule::ScheduleRecord>>)> {
    let installed = install(registry, template, new_id, scope, actor).await?;
    let schedule = if with_schedule {
        let reference = website_maintainer_schedule(&installed.definition.id);
        Some(crate::schedule::save(registry, reference, actor).await)
    } else {
        None
    };
    Ok((installed, schedule))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_template_is_valid_and_grants_nothing() {
        let all = templates();
        assert_eq!(all.len(), 16);
        for template in &all {
            crate::validate::definition(template, Scope::Global).unwrap();
            assert!(template.permissions.is_none() && template.budget.is_none());
            assert!(template.vendor.is_none() && template.tools.is_none());
        }
        crate::schedule::validate(&website_maintainer_schedule("website-maintainer")).unwrap();
    }
}
