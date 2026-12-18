//! Policy discovery for database migration — rules and skills in the project's policy folders.

use std::collections::HashSet;
use std::path::Path;

use sqlx::SqlitePool;

use crate::capture::CaptureInterviewQuestion;
use crate::index::{upsert_rule_doc, upsert_skill_doc};
use crate::parse::{parse_rule_file, parse_skill_file, serialize_rule, serialize_skill};
use crate::types::{PolicyRuleDoc, PolicySkillDoc};

const SKIP_DIR_NAMES: &[&str] = &[
    ".git",
    "node_modules",
    "target",
    "target-dev",
    "dist",
    "build",
    ".next",
    ".nuxt",
    "vendor",
    "__pycache__",
    ".svn",
    ".hg",
    "coverage",
    ".turbo",
    ".cache",
    "playwright-report",
    ".gradle",
    ".idea",
];

const BOOTSTRAP_RULE_FILES: &[&str] = &["ax.mdc", "ax-agent-workflow.mdc"];

/// One discovered rule or skill candidate for database migration.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MigrateCandidate {
    pub kind: String,
    pub source: String,
    pub source_path: String,
    pub key: String,
    pub preview: String,
    pub questions: Vec<CaptureInterviewQuestion>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rule: Option<PolicyRuleDoc>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub skill: Option<PolicySkillDoc>,
}

/// File skipped during scan (bootstrap, invalid frontmatter, duplicate).
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MigrateSkipped {
    pub source_path: String,
    pub reason: String,
}

/// Full migration plan — propose mode returns this for per-item interview.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MigratePlan {
    pub rules_found: u32,
    pub skills_found: u32,
    pub candidates: Vec<MigrateCandidate>,
    pub skipped: Vec<MigrateSkipped>,
    pub interview_instruction: String,
}

#[derive(Debug, Clone, Default, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MigrateApplyResult {
    pub rules_imported: u32,
    pub skills_imported: u32,
    pub skipped: u32,
    #[serde(default)]
    pub files_removed: u32,
}

/// Scan the project's policy folders for rules (`.mdc`) and skills (`SKILL.md`).
///
/// Only files inside a policy folder count: the agents folder
/// (`policy.agentsDir`, `.agents` by default), the legacy `.ax/policy`, and
/// the IDE folders `.cursor/rules`, `.cursor/skills`, `.claude/skills` and
/// `.github/skills` (at any depth, for monorepo members). Templates, fixtures and docs elsewhere
/// are ignored. Pending, inactive and private policy is reported as skipped
/// and never imported. When two files share an id, the one from the
/// higher-precedence folder wins (agents folder, then `.ax/policy`, then the
/// IDE folders), and ties go to the first path in sorted order.
pub fn scan_policy_candidates(project_root: &Path) -> MigratePlan {
    let agents = crate::config::agents_dir_name(project_root);
    let mut found: Vec<(u8, MigrateCandidate)> = Vec::new();
    let mut skipped = Vec::new();

    let mut walk = walkdir::WalkDir::new(project_root)
        .follow_links(false)
        .sort_by_file_name()
        .into_iter();
    while let Some(entry) = walk.next() {
        let entry = match entry {
            Ok(e) => e,
            Err(_) => continue,
        };
        let path = entry.path();
        let rel = match path.strip_prefix(project_root) {
            Ok(r) => r.to_string_lossy().replace('\\', "/"),
            Err(_) => continue,
        };

        if entry.file_type().is_dir() {
            if let Some(reason) = excluded_policy_dir(&rel) {
                skipped.push(MigrateSkipped {
                    source_path: rel,
                    reason: reason.into(),
                });
                walk.skip_current_dir();
            } else if should_skip_dir(path, &rel) {
                walk.skip_current_dir();
            }
            continue;
        }
        if !entry.file_type().is_file() {
            continue;
        }

        let file_name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");

        if file_name == "SKILL.md" {
            let Some(rank) = skill_folder_rank(&rel, &agents) else {
                continue;
            };
            match try_parse_skill(path, &rel) {
                Ok(Some(doc)) => {
                    let key = format!("skill:{}", doc.frontmatter.name);
                    let source = classify_source(&rel, &agents);
                    let preview = serialize_skill(&doc.frontmatter, &doc.body);
                    let questions = migrate_skill_questions(&doc, &source);
                    found.push((
                        rank,
                        MigrateCandidate {
                            kind: "skill".into(),
                            source,
                            source_path: rel,
                            key,
                            preview,
                            questions,
                            rule: None,
                            skill: Some(doc),
                        },
                    ));
                }
                Ok(None) => {}
                Err(reason) => skipped.push(MigrateSkipped {
                    source_path: rel,
                    reason,
                }),
            }
            continue;
        }

        if path.extension().and_then(|e| e.to_str()) != Some("mdc") {
            continue;
        }
        let Some(rank) = rule_folder_rank(&rel, &agents) else {
            continue;
        };

        if is_bootstrap_rule(&rel, file_name) {
            skipped.push(MigrateSkipped {
                source_path: rel,
                reason: "IDE bootstrap rule — not team policy".into(),
            });
            continue;
        }

        match try_parse_rule(path, &rel) {
            Ok(Some(doc)) => {
                let key = format!("rule:{}", doc.frontmatter.id);
                let source = classify_source(&rel, &agents);
                let preview = serialize_rule(&doc.frontmatter, &doc.body);
                let questions = migrate_rule_questions(&doc, &source);
                found.push((
                    rank,
                    MigrateCandidate {
                        kind: "rule".into(),
                        source,
                        source_path: rel,
                        key,
                        preview,
                        questions,
                        rule: Some(doc),
                        skill: None,
                    },
                ));
            }
            Ok(None) => {}
            Err(reason) => skipped.push(MigrateSkipped {
                source_path: rel,
                reason,
            }),
        }
    }

    found.sort_by(|a, b| (a.0, &a.1.source_path).cmp(&(b.0, &b.1.source_path)));
    let mut seen_keys: HashSet<String> = HashSet::new();
    let mut candidates = Vec::new();
    for (_, candidate) in found {
        if seen_keys.insert(candidate.key.clone()) {
            candidates.push(candidate);
        } else {
            let (what, name) = candidate
                .key
                .split_once(':')
                .map(|(k, n)| (if k == "rule" { "rule id" } else { "skill name" }, n))
                .unwrap_or(("key", candidate.key.as_str()));
            skipped.push(MigrateSkipped {
                reason: format!("duplicate {what} `{name}`"),
                source_path: candidate.source_path,
            });
        }
    }

    candidates.sort_by(|a, b| a.source_path.cmp(&b.source_path));

    let rules_found = candidates.iter().filter(|c| c.kind == "rule").count() as u32;
    let skills_found = candidates.iter().filter(|c| c.kind == "skill").count() as u32;

    MigratePlan {
        rules_found,
        skills_found,
        candidates,
        skipped,
        interview_instruction: migrate_interview_instruction(),
    }
}

/// Upsert all candidates into the database (apply after interview / `--yes`).
pub async fn import_migrate_candidates(
    pool: &SqlitePool,
    candidates: &[MigrateCandidate],
) -> Result<MigrateApplyResult, String> {
    let mut rules_imported = 0u32;
    let mut skills_imported = 0u32;

    for candidate in candidates {
        if let Some(mut rule) = candidate.rule.clone() {
            rule.frontmatter.storage = Some("database".into());
            upsert_rule_doc(pool, &rule)
                .await
                .map_err(|e| e.to_string())?;
            rules_imported += 1;
        } else if let Some(mut skill) = candidate.skill.clone() {
            skill.frontmatter.storage = Some("database".into());
            upsert_skill_doc(pool, &skill)
                .await
                .map_err(|e| e.to_string())?;
            skills_imported += 1;
        }
    }

    Ok(MigrateApplyResult {
        rules_imported,
        skills_imported,
        skipped: 0,
        files_removed: 0,
    })
}

/// Scan + import in one step (used when `--migrate --yes`).
pub async fn migrate_to_database(
    pool: &SqlitePool,
    project_root: &Path,
) -> Result<(MigratePlan, MigrateApplyResult), String> {
    let plan = scan_policy_candidates(project_root);
    let apply = import_migrate_candidates(pool, &plan.candidates).await?;
    Ok((plan, apply))
}

/// Import into ax.db then delete `.agents/` and `.ax/policy/` sources (not `.cursor/`).
pub async fn exclusive_to_database(
    pool: &SqlitePool,
    project_root: &Path,
    keep_files: bool,
) -> Result<(MigratePlan, MigrateApplyResult), String> {
    let (plan, mut apply) = migrate_to_database(pool, project_root).await?;
    if !keep_files {
        apply.files_removed = remove_ax_policy_file_sources(project_root, &plan.candidates);
    }
    Ok((plan, apply))
}

/// Delete markdown for imported ax-policy candidates. Returns how many files were removed.
pub fn remove_ax_policy_file_sources(project_root: &Path, candidates: &[MigrateCandidate]) -> u32 {
    let mut n = 0u32;
    for c in candidates {
        if c.source != "ax-policy" {
            continue;
        }
        let path = project_root.join(&c.source_path);
        if path.is_file() && std::fs::remove_file(&path).is_ok() {
            n += 1;
            if c.kind == "skill" {
                if let Some(dir) = path.parent() {
                    let _ = std::fs::remove_dir(dir);
                }
            }
        }
    }
    n
}

pub fn migrate_interview_instruction() -> String {
    "For each candidate in order: ask every question in questions[]. Then run `ax policy storage database --yes` to import all with parsed defaults and delete the agents folder (`policy.agentsDir`, `.agents` by default) and `.ax/policy/` files. Use `--keep-files` to leave markdown on disk. `.cursor/` bootstrap files are never deleted.".into()
}

pub fn migrate_rule_questions(doc: &PolicyRuleDoc, source: &str) -> Vec<CaptureInterviewQuestion> {
    let fm = &doc.frontmatter;
    vec![
        CaptureInterviewQuestion {
            field: "import".into(),
            question: format!(
                "Import rule `{}` from {source} ({}) into ax.db?",
                fm.id, doc.source_path
            ),
            current: "pending".into(),
            options: vec!["yes".into(), "no".into(), "skip".into()],
            required: true,
        },
        CaptureInterviewQuestion {
            field: "storage".into(),
            question: "Storage destination for this rule".into(),
            current: "database".into(),
            options: vec!["database".into(), "skip".into()],
            required: true,
        },
        CaptureInterviewQuestion {
            field: "id".into(),
            question: format!("Rule id in ax.db — keep `{}` or rename?", fm.id),
            current: fm.id.clone(),
            options: vec![],
            required: true,
        },
        CaptureInterviewQuestion {
            field: "level".into(),
            question: "Severity: INFO, WARNING, or CRITICAL?".into(),
            current: fm.level.clone(),
            options: vec!["INFO".into(), "WARNING".into(), "CRITICAL".into()],
            required: true,
        },
        CaptureInterviewQuestion {
            field: "alwaysApply".into(),
            question: "Apply on every turn (alwaysApply) or only when triggers/globs match?".into(),
            current: fm.always_apply.to_string(),
            options: vec!["false".into(), "true".into()],
            required: true,
        },
        CaptureInterviewQuestion {
            field: "triggers".into(),
            question: "Activation keywords (comma-separated)".into(),
            current: fm.triggers.join(", "),
            options: vec![],
            required: false,
        },
        CaptureInterviewQuestion {
            field: "globs".into(),
            question: "File globs (empty = all files, e.g. **/*.tsx)".into(),
            current: fm.globs.join(", "),
            options: vec![],
            required: false,
        },
        CaptureInterviewQuestion {
            field: "priority".into(),
            question: "Priority 0–100 (higher = earlier in inject)".into(),
            current: fm.priority.to_string(),
            options: vec!["40".into(), "60".into(), "80".into(), "100".into()],
            required: false,
        },
        CaptureInterviewQuestion {
            field: "tags".into(),
            question: "Tags (comma-separated; add `migrated`?)".into(),
            current: fm.tags.join(", "),
            options: vec![],
            required: false,
        },
        CaptureInterviewQuestion {
            field: "sourceAction".into(),
            question: format!(
                "After exclusive database import, delete original file at {}?",
                doc.source_path
            ),
            current: "remove".into(),
            options: vec!["remove".into(), "keep".into()],
            required: false,
        },
    ]
}

pub fn migrate_skill_questions(
    doc: &PolicySkillDoc,
    source: &str,
) -> Vec<CaptureInterviewQuestion> {
    let fm = &doc.frontmatter;
    vec![
        CaptureInterviewQuestion {
            field: "import".into(),
            question: format!(
                "Import skill `{}` from {source} ({}) into ax.db?",
                fm.name, doc.source_path
            ),
            current: "pending".into(),
            options: vec!["yes".into(), "no".into(), "skip".into()],
            required: true,
        },
        CaptureInterviewQuestion {
            field: "storage".into(),
            question: "Storage destination for this skill".into(),
            current: "database".into(),
            options: vec!["database".into(), "skip".into()],
            required: true,
        },
        CaptureInterviewQuestion {
            field: "name".into(),
            question: format!("Skill name in ax.db — keep `{}` or rename?", fm.name),
            current: fm.name.clone(),
            options: vec![],
            required: true,
        },
        CaptureInterviewQuestion {
            field: "description".into(),
            question: "One-line description for matcher / inject".into(),
            current: fm.description.clone(),
            options: vec![],
            required: true,
        },
        CaptureInterviewQuestion {
            field: "triggers".into(),
            question: "Activation keywords (comma-separated)".into(),
            current: fm.triggers.join(", "),
            options: vec![],
            required: false,
        },
        CaptureInterviewQuestion {
            field: "priority".into(),
            question: "Priority 0–100".into(),
            current: fm.priority.to_string(),
            options: vec!["40".into(), "60".into(), "80".into(), "100".into()],
            required: false,
        },
        CaptureInterviewQuestion {
            field: "contextTask".into(),
            question: "Optional contextTask hint for ax_context routing".into(),
            current: fm.context_task.clone().unwrap_or_default(),
            options: vec![],
            required: false,
        },
        CaptureInterviewQuestion {
            field: "tags".into(),
            question: "Tags (comma-separated; add `migrated`?)".into(),
            current: fm.tags.join(", "),
            options: vec![],
            required: false,
        },
        CaptureInterviewQuestion {
            field: "sourceAction".into(),
            question: format!(
                "After exclusive database import, delete original file at {}?",
                doc.source_path
            ),
            current: "remove".into(),
            options: vec!["remove".into(), "keep".into()],
            required: false,
        },
    ]
}

/// Policy folders the migration must not import: unreviewed, disabled and
/// private items keep their own state on disk.
fn excluded_policy_dir(rel: &str) -> Option<&'static str> {
    match rel {
        ".ax/policy/pending" => Some("pending review — approve it before migrating"),
        ".ax/policy-inactive" => Some("disabled policy — not imported"),
        ".ax/policy-private" => Some("private policy — stays on disk"),
        _ => None,
    }
}

fn should_skip_dir(path: &Path, rel: &str) -> bool {
    if rel.is_empty() {
        return false;
    }
    let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
    if SKIP_DIR_NAMES.contains(&name) {
        return true;
    }
    rel.starts_with(".ax/") && rel != ".ax/policy" && !rel.starts_with(".ax/policy/")
}

/// True when `rel` lies under `folder` at the root or under a nested
/// `/<folder>` (a monorepo member's IDE folder).
fn under_folder(rel: &str, folder: &str, nested: bool) -> Option<bool> {
    if rel.starts_with(folder) {
        Some(false)
    } else if nested && rel.contains(&format!("/{folder}")) {
        Some(true)
    } else {
        None
    }
}

/// Precedence of the folder holding a rule file (lower wins), or `None` when
/// the file is not in a policy folder.
fn rule_folder_rank(rel: &str, agents: &str) -> Option<u8> {
    if rel.starts_with(&format!("{agents}/rules/")) {
        return Some(0);
    }
    if rel.starts_with(".ax/policy/rules/") {
        return Some(1);
    }
    under_folder(rel, ".cursor/rules/", true).map(|nested| if nested { 4 } else { 2 })
}

/// Precedence of the folder holding a `SKILL.md` (lower wins), or `None` when
/// the file is not in a policy folder.
fn skill_folder_rank(rel: &str, agents: &str) -> Option<u8> {
    if rel.starts_with(&format!("{agents}/skills/")) {
        return Some(0);
    }
    if rel.starts_with(".ax/policy/skills/") {
        return Some(1);
    }
    if let Some(nested) = under_folder(rel, ".cursor/skills/", true) {
        return Some(if nested { 4 } else { 2 });
    }
    if let Some(nested) = under_folder(rel, ".claude/skills/", true) {
        return Some(if nested { 5 } else { 3 });
    }
    // GitHub Copilot keeps repository skills in `.github/skills` (F-028).
    under_folder(rel, ".github/skills/", true).map(|nested| if nested { 7 } else { 6 })
}

fn classify_source(rel_path: &str, agents: &str) -> String {
    if rel_path.starts_with(".ax/policy/rules/")
        || rel_path.starts_with(".ax/policy/skills/")
        || rel_path.starts_with(&format!("{agents}/rules/"))
        || rel_path.starts_with(&format!("{agents}/skills/"))
    {
        "ax-policy".into()
    } else if rel_path.starts_with(".cursor/rules/") {
        "cursor-rules".into()
    } else if rel_path.contains(".cursor/skills/") {
        "cursor-skills".into()
    } else if rel_path.contains(".claude/skills/") {
        "claude-skills".into()
    } else if rel_path.contains(".github/skills/") {
        "copilot-skills".into()
    } else if rel_path.ends_with(".mdc") {
        "discovered-rule".into()
    } else if rel_path.ends_with("SKILL.md") {
        "discovered-skill".into()
    } else {
        "discovered".into()
    }
}

fn is_bootstrap_rule(rel_path: &str, file_name: &str) -> bool {
    if !rel_path.starts_with(".cursor/rules/") {
        return false;
    }
    BOOTSTRAP_RULE_FILES.contains(&file_name)
}

fn try_parse_rule(path: &Path, rel: &str) -> Result<Option<PolicyRuleDoc>, String> {
    let raw = match std::fs::read_to_string(path) {
        Ok(s) => s,
        Err(e) => return Err(format!("read error: {e}")),
    };
    if !raw.trim_start().starts_with("---") {
        return Ok(None);
    }
    let mut doc = parse_rule_file(path, &raw).map_err(|e| e.error)?;
    doc.source_path = rel.to_string();
    Ok(Some(doc))
}

fn try_parse_skill(path: &Path, rel: &str) -> Result<Option<PolicySkillDoc>, String> {
    let raw = match std::fs::read_to_string(path) {
        Ok(s) => s,
        Err(e) => return Err(format!("read error: {e}")),
    };
    if !raw.trim_start().starts_with("---") {
        return Ok(None);
    }
    let mut doc = parse_skill_file(path, &raw).map_err(|e| e.error)?;
    doc.source_path = rel.to_string();
    Ok(Some(doc))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn write_rule(dir: &Path, rel: &str, id: &str) {
        let path = dir.join(rel);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).unwrap();
        }
        let body = format!(
            r#"---
id: {id}
level: WARNING
triggers: [test]
---
# {id}
"#
        );
        fs::write(path, body).unwrap();
    }

    fn write_skill(dir: &Path, rel: &str, name: &str) {
        let path = dir.join(rel);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).unwrap();
        }
        let body = format!(
            r#"---
name: {name}
description: Test skill {name}
triggers: [test]
---
# {name}
"#
        );
        fs::write(path, body).unwrap();
    }

    #[test]
    fn scan_finds_ax_policy_and_cursor_rules() {
        let dir = tempfile::tempdir().unwrap();
        write_rule(dir.path(), ".ax/policy/rules/team.mdc", "team");
        write_rule(dir.path(), ".cursor/rules/custom.mdc", "custom");
        write_rule(dir.path(), ".cursor/rules/ax.mdc", "ax-bootstrap");

        let plan = scan_policy_candidates(dir.path());
        assert_eq!(plan.rules_found, 2);
        assert!(plan
            .skipped
            .iter()
            .any(|s| s.source_path.contains("ax.mdc")));
        assert!(plan.candidates.iter().any(|c| c.key == "rule:team"));
        assert!(plan.candidates.iter().any(|c| c.key == "rule:custom"));
    }

    #[test]
    fn scan_finds_skills_recursively() {
        let dir = tempfile::tempdir().unwrap();
        write_skill(dir.path(), ".cursor/skills/deploy/SKILL.md", "deploy");
        write_skill(
            dir.path(),
            "packages/app/.cursor/skills/review/SKILL.md",
            "review",
        );

        let plan = scan_policy_candidates(dir.path());
        assert_eq!(plan.skills_found, 2);
        assert!(plan.candidates.iter().all(|c| !c.questions.is_empty()));
    }

    /// F-028: Copilot keeps repository skills in `.github/skills`; an agent
    /// that names one must find it after migration.
    #[test]
    fn scan_finds_copilot_skills_in_github_folder() {
        let dir = tempfile::tempdir().unwrap();
        write_skill(
            dir.path(),
            ".github/skills/agent-contract/SKILL.md",
            "agent-contract",
        );
        write_skill(
            dir.path(),
            "packages/web/.github/skills/visual/SKILL.md",
            "visual",
        );
        // The ax copy wins over the Copilot copy of the same name.
        write_skill(dir.path(), ".agents/skills/shared/SKILL.md", "shared");
        write_skill(dir.path(), ".github/skills/shared/SKILL.md", "shared");

        let plan = scan_policy_candidates(dir.path());
        let contract = plan
            .candidates
            .iter()
            .find(|c| c.key == "skill:agent-contract")
            .expect("the .github skill is a candidate");
        assert_eq!(contract.source, "copilot-skills");
        assert!(plan.candidates.iter().any(|c| c.key == "skill:visual"));
        let shared: Vec<_> = plan
            .candidates
            .iter()
            .filter(|c| c.key == "skill:shared")
            .collect();
        assert_eq!(shared.len(), 1);
        assert_eq!(shared[0].source, "ax-policy");
    }

    #[test]
    fn scan_skips_node_modules() {
        let dir = tempfile::tempdir().unwrap();
        write_rule(dir.path(), "node_modules/pkg/rules/hidden.mdc", "hidden");
        let plan = scan_policy_candidates(dir.path());
        assert_eq!(plan.rules_found, 0);
    }

    #[test]
    fn migrate_rule_questions_include_storage() {
        let dir = tempfile::tempdir().unwrap();
        write_rule(dir.path(), ".ax/policy/rules/foo.mdc", "foo");
        let plan = scan_policy_candidates(dir.path());
        let c = plan.candidates.first().unwrap();
        assert!(c.questions.iter().any(|q| q.field == "storage"));
        assert!(c.questions.iter().any(|q| q.field == "import"));
    }

    #[test]
    fn scan_leaves_pending_private_and_inactive_files_alone() {
        let dir = tempfile::tempdir().unwrap();
        write_rule(dir.path(), ".agents/rules/live.mdc", "live");
        write_rule(dir.path(), ".ax/policy/pending/rules/new.mdc", "new");
        write_rule(dir.path(), ".ax/policy-inactive/rules/off.mdc", "off");
        write_rule(dir.path(), ".ax/policy-private/rules/mine.mdc", "mine");
        write_skill(dir.path(), ".ax/policy/pending/skills/wip/SKILL.md", "wip");

        let plan = scan_policy_candidates(dir.path());
        let keys: Vec<&str> = plan.candidates.iter().map(|c| c.key.as_str()).collect();
        assert_eq!(keys, vec!["rule:live"]);
        for skipped in [
            ".ax/policy/pending",
            ".ax/policy-inactive",
            ".ax/policy-private",
        ] {
            assert!(
                plan.skipped.iter().any(|s| s.source_path == skipped),
                "{skipped} should be reported as skipped: {:?}",
                plan.skipped
            );
        }
    }

    #[test]
    fn scan_ignores_rule_and_skill_files_outside_policy_folders() {
        let dir = tempfile::tempdir().unwrap();
        write_rule(dir.path(), "crates/x/templates/rules/tmpl.mdc", "tmpl");
        write_skill(
            dir.path(),
            "crates/x/templates/skills/tmpl/SKILL.md",
            "tmpl",
        );
        write_rule(dir.path(), "docs/example.mdc", "example");
        write_skill(dir.path(), "fixtures/SKILL.md", "fixture");
        let plan = scan_policy_candidates(dir.path());
        assert!(plan.candidates.is_empty(), "{:?}", plan.candidates);
    }

    #[test]
    fn duplicate_ids_resolve_by_layer_precedence_not_walk_order() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(
            dir.path().join("ax.json"),
            serde_json::json!({"policy": {"agentsDir": "zz-agents"}}).to_string(),
        )
        .unwrap();
        write_rule(dir.path(), ".ax/policy/rules/foo.mdc", "foo");
        write_rule(dir.path(), ".cursor/rules/foo.mdc", "foo");
        write_rule(dir.path(), "zz-agents/rules/foo.mdc", "foo");
        write_skill(dir.path(), ".claude/skills/deploy/SKILL.md", "deploy");
        write_skill(dir.path(), "zz-agents/skills/deploy/SKILL.md", "deploy");

        let plan = scan_policy_candidates(dir.path());
        let rule = plan
            .candidates
            .iter()
            .find(|c| c.key == "rule:foo")
            .unwrap();
        assert_eq!(rule.source_path, "zz-agents/rules/foo.mdc");
        assert_eq!(rule.source, "ax-policy");
        let skill = plan
            .candidates
            .iter()
            .find(|c| c.key == "skill:deploy")
            .unwrap();
        assert_eq!(skill.source_path, "zz-agents/skills/deploy/SKILL.md");
        assert_eq!(skill.source, "ax-policy");
        assert_eq!(
            plan.skipped
                .iter()
                .filter(|s| s.reason.starts_with("duplicate"))
                .count(),
            3
        );
    }

    #[test]
    fn remove_ax_policy_files_leaves_cursor_bootstrap() {
        let dir = tempfile::tempdir().unwrap();
        write_rule(dir.path(), ".agents/rules/team.mdc", "team");
        write_skill(dir.path(), ".agents/skills/deploy/SKILL.md", "deploy");
        write_rule(dir.path(), ".cursor/rules/custom.mdc", "custom");
        write_rule(dir.path(), ".cursor/rules/ax.mdc", "ax-bootstrap");

        let plan = scan_policy_candidates(dir.path());
        let n = remove_ax_policy_file_sources(dir.path(), &plan.candidates);
        assert_eq!(n, 2);
        assert!(!dir.path().join(".agents/rules/team.mdc").is_file());
        assert!(!dir.path().join(".agents/skills/deploy/SKILL.md").is_file());
        assert!(dir.path().join(".cursor/rules/custom.mdc").is_file());
        assert!(dir.path().join(".cursor/rules/ax.mdc").is_file());
    }
}
