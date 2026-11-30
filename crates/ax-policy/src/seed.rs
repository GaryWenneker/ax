//! Default policy templates — embedded at compile time, written on `ax init`.
//! Team policy → `.agents/` (MCP). IDE bootstrap → per-IDE instructions via `ide_seed`.

use std::path::{Path, PathBuf};

use crate::paths::{rule_file, skill_file};

/// Relative path under `.agents/` and file body (UTF-8, no BOM).
struct Template {
    rel: &'static str,
    body: &'static str,
}

const TEMPLATES: &[Template] = &[
    Template {
        rel: "rules/subagents.mdc",
        body: include_str!("../templates/rules/subagents.mdc"),
    },
    Template {
        rel: "rules/english-only.mdc",
        body: include_str!("../templates/rules/english-only.mdc"),
    },
    Template {
        rel: "rules/dutch-pr-comments.mdc",
        body: include_str!("../templates/rules/dutch-pr-comments.mdc"),
    },
    Template {
        rel: "rules/utf8-no-bom.mdc",
        body: include_str!("../templates/rules/utf8-no-bom.mdc"),
    },
    Template {
        rel: "rules/release-all-platforms.mdc",
        body: include_str!("../templates/rules/release-all-platforms.mdc"),
    },
    Template {
        rel: "rules/install-version-resolution.mdc",
        body: include_str!("../templates/rules/install-version-resolution.mdc"),
    },
    Template {
        rel: "rules/codegraph-parity.mdc",
        body: include_str!("../templates/rules/codegraph-parity.mdc"),
    },
    Template {
        rel: "rules/policy-capture.mdc",
        body: include_str!("../templates/rules/policy-capture.mdc"),
    },
    Template {
        rel: "rules/author-skill-rule.mdc",
        body: include_str!("../templates/rules/author-skill-rule.mdc"),
    },
    Template {
        rel: "rules/web-ui-rebuild.mdc",
        body: include_str!("../templates/rules/web-ui-rebuild.mdc"),
    },
    Template {
        rel: "rules/docs-with-features.mdc",
        body: include_str!("../templates/rules/docs-with-features.mdc"),
    },
    Template {
        rel: "rules/modal-forms.mdc",
        body: include_str!("../templates/rules/modal-forms.mdc"),
    },
    Template {
        rel: "rules/explore-before-grep.mdc",
        body: include_str!("../templates/rules/explore-before-grep.mdc"),
    },
    Template {
        rel: "rules/mcp-callmcp-shape.mdc",
        body: include_str!("../templates/rules/mcp-callmcp-shape.mdc"),
    },
    Template {
        rel: "rules/prefer-mcp-ops.mdc",
        body: include_str!("../templates/rules/prefer-mcp-ops.mdc"),
    },
    Template {
        rel: "skills/startup/SKILL.md",
        body: include_str!("../templates/skills/startup/SKILL.md"),
    },
    Template {
        rel: "skills/subagents/SKILL.md",
        body: include_str!("../templates/skills/subagents/SKILL.md"),
    },
    Template {
        rel: "skills/systematic-debugging/SKILL.md",
        body: include_str!("../templates/skills/systematic-debugging/SKILL.md"),
    },
    Template {
        rel: "skills/tdd/SKILL.md",
        body: include_str!("../templates/skills/tdd/SKILL.md"),
    },
    Template {
        rel: "skills/design-first/SKILL.md",
        body: include_str!("../templates/skills/design-first/SKILL.md"),
    },
    Template {
        rel: "rules/generated-files.mdc",
        body: include_str!("../templates/rules/generated-files.mdc"),
    },
    Template {
        rel: "rules/kubernetes-safety.mdc",
        body: include_str!("../templates/rules/kubernetes-safety.mdc"),
    },
    Template {
        rel: "rules/docker-images.mdc",
        body: include_str!("../templates/rules/docker-images.mdc"),
    },
    Template {
        rel: "rules/design-tokens.mdc",
        body: include_str!("../templates/rules/design-tokens.mdc"),
    },
    Template {
        rel: "rules/css-layers.mdc",
        body: include_str!("../templates/rules/css-layers.mdc"),
    },
    Template {
        rel: "skills/pnpm-release-age/SKILL.md",
        body: include_str!("../templates/skills/pnpm-release-age/SKILL.md"),
    },
];

/// Relative path + embedded body within a skill directory (e.g. `SKILL.md`, `references/gauntlet.md`).
struct SkillBundleFile {
    rel: &'static str,
    body: &'static str,
}

/// Multi-file skill bundle (SKILL.md + references/). Vendored from upstream repos.
struct SkillBundle {
    name: &'static str,
    files: &'static [SkillBundleFile],
    /// Also stored as a machine skill in `~/.ax/global.db` on install / init.
    global_db: bool,
}

/// Global company-scope rules seeded to `~/.ax/global_policy/rules/`.
const GLOBAL_RULE_TEMPLATES: &[Template] = &[
    Template {
        rel: "rules/old-coder-mandatory.mdc",
        body: include_str!("../templates/rules/old-coder-mandatory.mdc"),
    },
    Template {
        rel: "rules/frontend-production-build.mdc",
        body: include_str!("../templates/rules/frontend-production-build.mdc"),
    },
];

/// Machine-wide skills seeded to `~/.ax/global_policy/skills/` and `~/.cursor/skills/`.
/// Source: https://github.com/AmazingAng/old-coder (MIT)
const GLOBAL_SKILL_BUNDLES: &[SkillBundle] = &[
    SkillBundle {
        name: "old-coder",
        files: &[
            SkillBundleFile {
                rel: "SKILL.md",
                body: include_str!("../templates/skills/old-coder/SKILL.md"),
            },
            SkillBundleFile {
                rel: "references/gauntlet.md",
                body: include_str!("../templates/skills/old-coder/references/gauntlet.md"),
            },
            SkillBundleFile {
                rel: "references/templates.md",
                body: include_str!("../templates/skills/old-coder/references/templates.md"),
            },
            SkillBundleFile {
                rel: "references/verifier-case-study.md",
                body: include_str!(
                    "../templates/skills/old-coder/references/verifier-case-study.md"
                ),
            },
            SkillBundleFile {
                rel: "references/verifier.md",
                body: include_str!("../templates/skills/old-coder/references/verifier.md"),
            },
        ],
        global_db: false,
    },
    SkillBundle {
        name: "old-coder-api",
        files: &[
            SkillBundleFile {
                rel: "SKILL.md",
                body: include_str!("../templates/skills/old-coder-api/SKILL.md"),
            },
            SkillBundleFile {
                rel: "references/breaking-changes.md",
                body: include_str!(
                    "../templates/skills/old-coder-api/references/breaking-changes.md"
                ),
            },
            SkillBundleFile {
                rel: "references/examples.md",
                body: include_str!("../templates/skills/old-coder-api/references/examples.md"),
            },
            SkillBundleFile {
                rel: "references/patterns.md",
                body: include_str!("../templates/skills/old-coder-api/references/patterns.md"),
            },
        ],
        global_db: false,
    },
    SkillBundle {
        name: "review-loop",
        files: &[SkillBundleFile {
            rel: "SKILL.md",
            body: include_str!("../templates/skills/review-loop/SKILL.md"),
        }],
        global_db: true,
    },
    SkillBundle {
        name: "pr-review-comments",
        files: &[SkillBundleFile {
            rel: "SKILL.md",
            body: include_str!("../templates/skills/pr-review-comments/SKILL.md"),
        }],
        global_db: true,
    },
    SkillBundle {
        name: "pr",
        files: &[SkillBundleFile {
            rel: "SKILL.md",
            body: include_str!("../templates/skills/pr/SKILL.md"),
        }],
        global_db: false,
    },
    SkillBundle {
        name: "dotnet-code-review",
        files: &[SkillBundleFile {
            rel: "SKILL.md",
            body: include_str!("../templates/stacks/dotnet/skills/dotnet-code-review/SKILL.md"),
        }],
        global_db: false,
    },
    SkillBundle {
        name: "typescript-review",
        files: &[SkillBundleFile {
            rel: "SKILL.md",
            body: include_str!("../templates/stacks/typescript/skills/typescript-review/SKILL.md"),
        }],
        global_db: false,
    },
    SkillBundle {
        name: "react-review",
        files: &[SkillBundleFile {
            rel: "SKILL.md",
            body: include_str!("../templates/stacks/react/skills/react-review/SKILL.md"),
        }],
        global_db: false,
    },
];

const MANAGED: &[(&str, &str, bool)] = &[
    (
        ".agents/skills/startup/SKILL.md",
        "skills/startup/SKILL.md",
        false,
    ),
    (
        ".agents/rules/explore-before-grep.mdc",
        "rules/explore-before-grep.mdc",
        false,
    ),
    (
        ".agents/rules/mcp-callmcp-shape.mdc",
        "rules/mcp-callmcp-shape.mdc",
        false,
    ),
    (
        ".agents/rules/prefer-mcp-ops.mdc",
        "rules/prefer-mcp-ops.mdc",
        true, // ops mapping — not a preflight instruction file
    ),
    (".agents/rules/subagents.mdc", "rules/subagents.mdc", true),
    (
        ".agents/skills/subagents/SKILL.md",
        "skills/subagents/SKILL.md",
        true,
    ),
];

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct SeedResult {
    pub created: Vec<String>,
    pub skipped: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InstructionCheck {
    pub label: String,
    pub path: PathBuf,
    pub ok: bool,
    pub issues: Vec<String>,
    pub optional: bool,
}

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct SyncResult {
    pub checks: Vec<InstructionCheck>,
    pub fixed: Vec<String>,
    pub fail_count: usize,
}

fn policy_path(policy_root: &Path, rel: &str) -> PathBuf {
    if let Some(id) = rel
        .strip_prefix("rules/")
        .and_then(|s| s.strip_suffix(".mdc"))
    {
        rule_file(&policy_root.join("rules"), id)
    } else if let Some(rest) = rel.strip_prefix("skills/") {
        let name = rest.strip_suffix("/SKILL.md").unwrap_or(rest);
        skill_file(&policy_root.join("skills"), name)
    } else {
        policy_root.join(rel)
    }
}

fn template_by_rel(rel: &str) -> Option<&'static Template> {
    TEMPLATES.iter().find(|t| t.rel == rel)
}

fn write_template(policy_root: &Path, rel: &str) -> std::io::Result<PathBuf> {
    let t = template_by_rel(rel).ok_or_else(|| {
        std::io::Error::new(
            std::io::ErrorKind::NotFound,
            format!("unknown template: {rel}"),
        )
    })?;
    let dest = policy_path(policy_root, rel);
    if let Some(parent) = dest.parent() {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::write(&dest, t.body.as_bytes())?;
    Ok(dest)
}

fn shareable_policy_root(ax_dir: &Path) -> PathBuf {
    let project = ax_dir.parent().unwrap_or(ax_dir);
    crate::agents_share::agents_dir(project)
}

/// Write embedded default policy files when missing. Never overwrites existing files.
pub fn seed_default_policy(ax_dir: &Path) -> std::io::Result<SeedResult> {
    let project = ax_dir.parent().unwrap_or(ax_dir);
    let _ = crate::agents_share::migrate_legacy_policy_to_agents(project);
    let policy = shareable_policy_root(ax_dir);
    std::fs::create_dir_all(policy.join("rules"))?;
    std::fs::create_dir_all(policy.join("skills"))?;
    let history = crate::history::project_history_path(project);
    record_template_catalog(&history, &policy, ax_dir)?;
    let mut result = SeedResult::default();
    for t in TEMPLATES {
        let dest = policy_path(&policy, t.rel);
        let kind = kind_for_rel(t.rel);
        if dest.exists() {
            result.skipped.push(t.rel.to_string());
            continue;
        }
        if crate::history::leave_absent(&history, kind, t.rel, false)? {
            result.skipped.push(t.rel.to_string());
            continue;
        }
        write_template(&policy, t.rel)?;
        crate::history::note_written(&history, kind, t.rel, false)?;
        result.created.push(t.rel.to_string());
    }
    Ok(result)
}

#[derive(Debug, Clone, serde::Serialize)]
pub struct RestoredItem {
    pub ok: bool,
    pub id: String,
    pub kind: String,
    pub action: String,
    pub path: String,
}

/// Write one removed bundled rule or skill back and record `restored`.
pub fn restore_removed_item(project_root: &Path, id: &str) -> std::io::Result<RestoredItem> {
    if let Some(restored) = restore_project_template(project_root, id)? {
        return Ok(restored);
    }
    let (wanted_kind, bare_id) = match id.split_once(':') {
        Some((kind @ ("rule" | "skill"), rest)) => (Some(kind), rest),
        _ => (None, id),
    };
    restore_global_rule(id, wanted_kind, bare_id)
}

/// As [`restore_removed_item`], but only for the project at `project_root`:
/// a rule of the machine's global policy is never written. For callers that
/// act for one project only, such as the remote server.
pub fn restore_removed_project_item(
    project_root: &Path,
    id: &str,
) -> std::io::Result<RestoredItem> {
    restore_project_template(project_root, id)?.ok_or_else(|| {
        std::io::Error::new(
            std::io::ErrorKind::NotFound,
            format!("no bundled rule or skill of this project matches '{id}'"),
        )
    })
}

/// The project half of a restore. `None` when no bundled template matches.
fn restore_project_template(
    project_root: &Path,
    id: &str,
) -> std::io::Result<Option<RestoredItem>> {
    let ax_dir = project_root.join(".ax");
    let policy = shareable_policy_root(&ax_dir);
    let (wanted_kind, bare_id) = match id.split_once(':') {
        Some((kind @ ("rule" | "skill"), rest)) => (Some(kind), rest),
        _ => (None, id),
    };
    let matches: Vec<&Template> = TEMPLATES
        .iter()
        .filter(|template| {
            let (kind, template_id) = template_id(template.rel);
            template.rel == id
                || (template_id == bare_id && wanted_kind.is_none_or(|want| want == kind))
        })
        .collect();
    if matches.len() > 1 {
        let options: Vec<String> = matches
            .iter()
            .map(|t| {
                let (kind, template_id) = template_id(t.rel);
                format!("{kind}:{template_id}")
            })
            .collect();
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            format!(
                "ambiguous policy id '{id}': use one of {}",
                options.join(", ")
            ),
        ));
    }
    if let Some(template) = matches.first() {
        std::fs::create_dir_all(policy.join("rules"))?;
        std::fs::create_dir_all(policy.join("skills"))?;
        write_template(&policy, template.rel)?;
        let kind = kind_for_rel(template.rel);
        let dest = policy_path(&policy, template.rel);
        crate::history::note_restored(
            &crate::history::project_history_path(project_root),
            kind,
            template.rel,
        )?;
        return Ok(Some(RestoredItem {
            ok: true,
            id: template.rel.to_string(),
            kind: kind.to_string(),
            action: "restored".into(),
            path: dest.display().to_string(),
        }));
    }
    Ok(None)
}

/// The machine half of a restore: a bundled rule of the global policy.
fn restore_global_rule(
    id: &str,
    wanted_kind: Option<&str>,
    bare_id: &str,
) -> std::io::Result<RestoredItem> {
    if let Some(home) = crate::paths::home_dir() {
        let rules = home.join(".ax").join("global_policy").join("rules");
        if let Some(template) = GLOBAL_RULE_TEMPLATES.iter().find(|template| {
            template.rel == id
                || (wanted_kind != Some("skill") && global_rule_id(template.rel) == bare_id)
        }) {
            let rule_id = global_rule_id(template.rel);
            std::fs::create_dir_all(&rules)?;
            let dest = rules.join(format!("{rule_id}.mdc"));
            std::fs::write(&dest, template.body.as_bytes())?;
            crate::history::note_restored(
                &crate::history::global_history_path(&home.join(".ax").join("global_policy")),
                "global-rule",
                rule_id,
            )?;
            return Ok(RestoredItem {
                ok: true,
                id: rule_id.to_string(),
                kind: "global-rule".into(),
                action: "restored".into(),
                path: dest.display().to_string(),
            });
        }
    }
    Err(std::io::Error::new(
        std::io::ErrorKind::NotFound,
        format!("no bundled rule or skill matches '{id}'"),
    ))
}

/// The kind and id of a bundled template: `rules/<id>.mdc` is the rule
/// `<id>`, `skills/<name>/SKILL.md` is the skill `<name>`.
fn template_id(rel: &str) -> (&'static str, &str) {
    if let Some(id) = rel
        .strip_prefix("rules/")
        .and_then(|s| s.strip_suffix(".mdc"))
    {
        ("rule", id)
    } else if let Some(rest) = rel.strip_prefix("skills/") {
        ("skill", rest.strip_suffix("/SKILL.md").unwrap_or(rest))
    } else {
        (kind_for_rel(rel), rel)
    }
}

fn kind_for_rel(rel: &str) -> &'static str {
    if rel.starts_with("skills/") {
        "skill"
    } else {
        "rule"
    }
}

fn record_template_catalog(history: &Path, policy: &Path, ax_dir: &Path) -> std::io::Result<()> {
    let mut rules = Vec::new();
    let mut skills = Vec::new();
    for t in TEMPLATES {
        let item = (t.rel.to_string(), policy_path(policy, t.rel).exists());
        if kind_for_rel(t.rel) == "skill" {
            skills.push(item);
        } else {
            rules.push(item);
        }
    }
    let established = ax_dir.join("ax.db").exists()
        || rules.iter().any(|(_, exists)| *exists)
        || skills.iter().any(|(_, exists)| *exists);
    crate::history::establish(history, "rule", &rules, established)?;
    crate::history::establish(history, "skill", &skills, established)?;
    Ok(())
}

fn write_skill_bundle(
    skills_root: &Path,
    bundle: &SkillBundle,
    force: bool,
) -> std::io::Result<bool> {
    let skill_dir = skills_root.join(bundle.name);
    let skill_md = skill_dir.join(crate::paths::SKILL_FILENAME);
    let template_skill = bundle
        .files
        .iter()
        .find(|f| f.rel == crate::paths::SKILL_FILENAME)
        .map(|f| f.body)
        .unwrap_or("");
    if skill_md.exists() {
        if !force {
            return Ok(false);
        }
        let existing = std::fs::read_to_string(&skill_md).unwrap_or_default();
        let missing_triggers = !existing.contains("triggers:");
        if !missing_triggers && !seeded_content_needs_upgrade(&existing, template_skill) {
            return Ok(false);
        }
    }
    for file in bundle.files {
        let dest = skill_dir.join(file.rel);
        if let Some(parent) = dest.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::write(&dest, file.body.as_bytes())?;
    }
    Ok(true)
}

/// `seedVersion: N` from the frontmatter; 0 when absent or unreadable.
fn seed_version(content: &str) -> u32 {
    let Some(frontmatter) = content
        .strip_prefix("---")
        .and_then(|rest| rest.split("\n---").next())
    else {
        return 0;
    };
    frontmatter
        .lines()
        .find_map(|line| line.trim().strip_prefix("seedVersion:"))
        .and_then(|v| v.trim().parse().ok())
        .unwrap_or(0)
}

/// Skills that `ax install` / `ax init` also store as machine skills in `~/.ax/global.db`.
pub fn global_db_seed_skills() -> Vec<(&'static str, &'static str)> {
    GLOBAL_SKILL_BUNDLES
        .iter()
        .filter(|b| b.global_db)
        .filter_map(|b| {
            b.files
                .iter()
                .find(|f| f.rel == crate::paths::SKILL_FILENAME)
                .map(|f| (b.name, f.body))
        })
        .collect()
}

/// A seeded file is rewritten when the template carries a newer `seedVersion`
/// (hand edits included), or when it lacks a guard the template requires.
fn seeded_content_needs_upgrade(existing: &str, template: &str) -> bool {
    if seed_version(template) > seed_version(existing) {
        return true;
    }
    let ex = existing.to_ascii_lowercase();
    let tmpl = template.to_ascii_lowercase();
    if tmpl.contains("alwaysapply: true") && !ex.contains("alwaysapply: true") {
        return true;
    }
    if tmpl.contains("require-skill:") && !ex.contains("require-skill:") {
        return true;
    }
    false
}

fn seed_skill_bundles(
    skills_root: &Path,
    label_prefix: &str,
    force: bool,
) -> std::io::Result<SeedResult> {
    seed_bundles(
        skills_root,
        label_prefix,
        GLOBAL_SKILL_BUNDLES.iter(),
        force,
    )
}

fn seed_bundles<'a>(
    skills_root: &Path,
    label_prefix: &str,
    bundles: impl Iterator<Item = &'a SkillBundle>,
    force: bool,
) -> std::io::Result<SeedResult> {
    let bundles: Vec<&SkillBundle> = bundles.collect();
    let history = history_for_skills(skills_root);
    let kind = skill_history_kind(skills_root);
    let items: Vec<(String, bool)> = bundles
        .iter()
        .map(|bundle| {
            (
                bundle.name.to_string(),
                skills_root
                    .join(bundle.name)
                    .join(crate::paths::SKILL_FILENAME)
                    .exists(),
            )
        })
        .collect();
    let established = catalog_is_established(skills_root, &history, &items);
    crate::history::establish(&history, kind, &items, established)?;
    std::fs::create_dir_all(skills_root)?;
    let mut result = SeedResult::default();
    for bundle in bundles {
        let label = format!(
            "{label_prefix}/{}/{}",
            bundle.name,
            crate::paths::SKILL_FILENAME
        );
        let skill_md = skills_root
            .join(bundle.name)
            .join(crate::paths::SKILL_FILENAME);
        if !skill_md.exists() && crate::history::leave_absent(&history, kind, bundle.name, force)? {
            result.skipped.push(label);
            continue;
        }
        if write_skill_bundle(skills_root, bundle, force)? {
            crate::history::note_written(&history, kind, bundle.name, force)?;
            result.created.push(label);
        } else {
            result.skipped.push(label);
        }
    }
    Ok(result)
}

fn skill_history_kind(skills_root: &Path) -> &'static str {
    if let Some(home) = crate::paths::home_dir() {
        if skills_root.starts_with(home.join(".cursor")) {
            return "cursor-skill";
        }
        if skills_root.starts_with(home.join(".ax")) {
            return "global-skill";
        }
    }
    "skill"
}

fn history_for_skills(skills_root: &Path) -> PathBuf {
    if let Some(home) = crate::paths::home_dir() {
        if skills_root.starts_with(home.join(".cursor"))
            || skills_root.starts_with(home.join(".ax").join("global_policy"))
        {
            return crate::history::global_history_path(&home.join(".ax").join("global_policy"));
        }
    }
    if let Some(parent) = skills_root.parent() {
        let name = parent.file_name().and_then(|s| s.to_str());
        if name == Some(".agents") || name == Some(".cursor") {
            if let Some(project) = parent.parent() {
                return crate::history::project_history_path(project);
            }
        }
    }
    skills_root.join(".history.jsonl")
}

/// An empty directory, or a history file from an earlier run, is an existing install.
/// A path that does not exist yet is a first seed and still receives the catalog.
fn catalog_is_established(root: &Path, history: &Path, items: &[(String, bool)]) -> bool {
    root.is_dir() || history.is_file() || items.iter().any(|(_, exists)| *exists)
}

fn history_for_rules(rules_root: &Path) -> PathBuf {
    if let Some(parent) = rules_root.parent() {
        if parent.file_name().and_then(|s| s.to_str()) == Some("global_policy") {
            return crate::history::global_history_path(parent);
        }
    }
    rules_root.join(".history.jsonl")
}

/// Write machine-wide bundled skills to a Cursor skills directory.
/// Project-specific skills are installed only through stack packs.
pub fn seed_cursor_skills(skills_root: &Path) -> std::io::Result<SeedResult> {
    let mut result = SeedResult::default();
    let bundles = seed_skill_bundles(skills_root, ".cursor/skills", false)?;
    result.created.extend(bundles.created);
    result.skipped.extend(bundles.skipped);
    Ok(result)
}

fn seed_project_bundles(skills_root: &Path) -> std::io::Result<SeedResult> {
    seed_bundles(
        skills_root,
        ".cursor/skills",
        GLOBAL_SKILL_BUNDLES.iter().filter(|b| !b.global_db),
        false,
    )
}

fn seed_global_policy_rules(rules_root: &Path, force: bool) -> std::io::Result<SeedResult> {
    let history = history_for_rules(rules_root);
    let items: Vec<(String, bool)> = GLOBAL_RULE_TEMPLATES
        .iter()
        .map(|t| {
            let id = global_rule_id(t.rel);
            (
                id.to_string(),
                rules_root.join(format!("{id}.mdc")).exists(),
            )
        })
        .collect();
    let established = catalog_is_established(rules_root, &history, &items);
    crate::history::establish(&history, "global-rule", &items, established)?;
    std::fs::create_dir_all(rules_root)?;
    let mut result = SeedResult::default();
    for t in GLOBAL_RULE_TEMPLATES {
        let id = global_rule_id(t.rel);
        let dest = rules_root.join(format!("{id}.mdc"));
        let label = format!("~/.ax/global_policy/rules/{id}.mdc");
        if !dest.exists() && crate::history::leave_absent(&history, "global-rule", id, force)? {
            result.skipped.push(label);
            continue;
        }
        if dest.exists() {
            if !force {
                result.skipped.push(label);
                continue;
            }
            let existing = std::fs::read_to_string(&dest).unwrap_or_default();
            if !seeded_content_needs_upgrade(&existing, t.body) {
                result.skipped.push(label);
                continue;
            }
        }
        std::fs::write(&dest, t.body.as_bytes())?;
        crate::history::note_written(&history, "global-rule", id, force)?;
        result.created.push(label);
    }
    Ok(result)
}

fn global_rule_id(rel: &str) -> &str {
    rel.strip_prefix("rules/")
        .and_then(|s| s.strip_suffix(".mdc"))
        .unwrap_or("rule")
}

fn global_policy_root() -> Option<PathBuf> {
    crate::paths::home_dir().map(|home| home.join(".ax").join("global_policy"))
}

/// Seed `~/.ax/global_policy/` with machine-wide rules and skills (company scope via MCP).
/// Existing files are never overwritten (create-missing only).
pub fn seed_global_policy() -> std::io::Result<SeedResult> {
    seed_global_policy_with_force(false)
}

/// Like [`seed_global_policy`], but `force` may rewrite existing files that need a template upgrade.
pub fn seed_global_policy_with_force(force: bool) -> std::io::Result<SeedResult> {
    let Some(global) = global_policy_root() else {
        return Ok(SeedResult::default());
    };
    std::fs::create_dir_all(&global)?;
    let mut result = seed_global_policy_rules(&global.join("rules"), force)?;
    let skills = seed_skill_bundles(&global.join("skills"), "~/.ax/global_policy/skills", force)?;
    result.created.extend(skills.created);
    result.skipped.extend(skills.skipped);
    Ok(result)
}

/// Seed `~/.ax/global_policy/skills/` with machine-wide skills (company scope via MCP).
pub fn seed_global_policy_skills() -> std::io::Result<SeedResult> {
    seed_global_policy()
}

/// Seed `~/.cursor/skills/` with baseline rollout skills (machine-wide Cursor agents).
pub fn seed_global_cursor_skills() -> std::io::Result<SeedResult> {
    let Some(home) = crate::paths::home_dir() else {
        return Ok(SeedResult::default());
    };
    seed_cursor_skills(&home.join(".cursor").join("skills"))
}

/// Seed `<project>/.cursor/skills/` with baseline rollout skills.
/// Skills stored in `~/.ax/global.db` are left out: a project copy would only duplicate them.
pub fn seed_project_cursor_skills(project_root: &Path) -> std::io::Result<SeedResult> {
    let agents_skills = crate::agents_share::agents_dir(project_root).join("skills");
    let mut result = seed_project_bundles(&agents_skills)?;
    match crate::agents_share::link_cursor_skills_to_agents(project_root) {
        Ok(linked) => {
            for name in linked {
                result
                    .created
                    .push(format!(".cursor/skills/{name} -> .agents/skills/{name}"));
            }
        }
        Err(_) => {
            let copied = seed_project_bundles(&project_root.join(".cursor").join("skills"))?;
            result.created.extend(copied.created);
            result.skipped.extend(copied.skipped);
        }
    }
    Ok(result)
}

pub fn verify_content(content: &str) -> Vec<String> {
    let mut issues = Vec::new();
    if !content.contains("ax_preflight") {
        issues.push("missing ax_preflight".into());
    }
    if !content.contains("once per turn") && !content.contains("exactly once per turn") {
        issues.push("missing once-per-turn dedup".into());
    }
    let lower = content.to_lowercase();
    if lower.contains("recall_context_preflight") || lower.contains("recall_context") {
        issues.push("stale Recall MCP references — run ax policy sync --fix".into());
    }
    if lower.contains("preflight")
        && lower.contains("recall_context_status")
        && lower.contains("recall_context")
    {
        issues.push("forbidden three-step Recall startup".into());
    }
    issues
}

/// Issues for a managed instruction file, including drift from the embedded init template
/// when the file is required (not optional).
fn managed_file_issues(rel: &str, content: &str, optional: bool) -> Vec<String> {
    let mut issues = verify_content(content);
    if let Some(t) = template_by_rel(rel) {
        if !optional && content.trim() != t.body.trim() {
            issues.push("drifted from embedded init template".into());
        } else if optional && seed_version(t.body) > seed_version(content) {
            issues.push("older seedVersion than the embedded template".into());
        }
    }
    issues
}

/// Verify default instruction files match ax preflight workflow (Recall instruction-sync parity).
pub fn verify_instructions(ax_dir: &Path) -> Vec<InstructionCheck> {
    let policy = shareable_policy_root(ax_dir);
    MANAGED
        .iter()
        .map(|(label, rel, optional)| {
            let path = policy_path(&policy, rel);
            if *optional && !path.exists() {
                return InstructionCheck {
                    label: (*label).to_string(),
                    path,
                    ok: true,
                    issues: vec![],
                    optional: *optional,
                };
            }
            if !path.exists() {
                let project = ax_dir.parent().unwrap_or(ax_dir);
                let removed = crate::history::is_intentional_absence(
                    &crate::history::project_history_path(project),
                    kind_for_rel(rel),
                    rel,
                )
                .unwrap_or(false);
                return InstructionCheck {
                    label: (*label).to_string(),
                    path,
                    ok: removed,
                    issues: if removed {
                        vec![]
                    } else {
                        vec!["missing".into()]
                    },
                    optional: *optional,
                };
            }
            let content = std::fs::read_to_string(&path).unwrap_or_default();
            let issues = managed_file_issues(rel, &content, *optional);
            InstructionCheck {
                label: (*label).to_string(),
                path,
                ok: issues.is_empty(),
                issues,
                optional: *optional,
            }
        })
        .collect()
}

/// Verify instruction files; with `fix`, restore missing or drifted managed files from embedded templates.
pub fn sync_instructions(ax_dir: &Path, fix: bool) -> std::io::Result<SyncResult> {
    sync_instructions_with_force(ax_dir, fix, false)
}

/// Verify/repair managed instruction files.
/// `fix` restores missing files; `force` also rewrites drifted templates.
pub fn sync_instructions_with_force(
    ax_dir: &Path,
    fix: bool,
    force: bool,
) -> std::io::Result<SyncResult> {
    let project = ax_dir.parent().unwrap_or(ax_dir);
    let policy = shareable_policy_root(ax_dir);
    std::fs::create_dir_all(policy.join("rules"))?;
    std::fs::create_dir_all(policy.join("skills"))?;
    record_template_catalog(
        &crate::history::project_history_path(project),
        &policy,
        ax_dir,
    )?;
    let history = crate::history::project_history_path(project);
    let mut result = SyncResult::default();
    for (label, rel, optional) in MANAGED {
        let path = policy_path(&policy, rel);
        let kind = kind_for_rel(rel);
        if !path.exists() && crate::history::leave_absent(&history, kind, rel, force)? {
            result.checks.push(InstructionCheck {
                label: (*label).to_string(),
                path,
                ok: true,
                issues: vec![],
                optional: *optional,
            });
            continue;
        }
        if *optional && !path.exists() {
            continue;
        }
        let content = if path.exists() {
            std::fs::read_to_string(&path).unwrap_or_default()
        } else {
            String::new()
        };
        let issues = if path.exists() {
            managed_file_issues(rel, &content, *optional)
        } else {
            vec!["missing".into()]
        };
        if issues.is_empty() {
            result.checks.push(InstructionCheck {
                label: (*label).to_string(),
                path,
                ok: true,
                issues: vec![],
                optional: *optional,
            });
            continue;
        }
        let missing = !path.exists() || issues.iter().any(|i| i == "missing");
        // `fix` restores a file this history has never removed. Drift needs `force`.
        let may_write = fix && (force || missing);
        if may_write {
            write_template(&policy, rel)?;
            crate::history::note_written(&history, kind, rel, force)?;
            result.fixed.push((*rel).to_string());
            result.checks.push(InstructionCheck {
                label: (*label).to_string(),
                path: policy_path(&policy, rel),
                ok: true,
                issues: vec![],
                optional: *optional,
            });
        } else {
            result.checks.push(InstructionCheck {
                label: (*label).to_string(),
                path,
                ok: false,
                issues,
                optional: *optional,
            });
            if !*optional {
                result.fail_count += 1;
            }
        }
    }
    Ok(result)
}

/// Known ax policy rule ids that must not be duplicated in `.cursor/rules/`.
/// `ax` is the IDE bootstrap rule — see `ide_seed`.
const KNOWN_POLICY_IDS: &[&str] = &[
    "subagents",
    "english-only",
    "utf8-no-bom",
    "release-all-platforms",
    "install-version-resolution",
    "codegraph-parity",
    "policy-capture",
    "author-skill-rule",
];

/// Cursor rule filenames that alias ax policy ids.
const CURSOR_RULE_ALIASES: &[(&str, &str)] = &[
    ("no-mojibake", "utf8-no-bom"),
    ("ax-codegraph-parity", "codegraph-parity"),
];

/// Warn when `.cursor/rules/*.mdc` duplicates ax policy — delivery must be MCP-only.
pub fn check_cursor_rule_duplicates(project_root: &Path) -> Vec<String> {
    let cursor_rules = project_root.join(".cursor").join("rules");
    let Ok(entries) = std::fs::read_dir(&cursor_rules) else {
        return vec![];
    };
    let mut warnings = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        if path.extension().and_then(|e| e.to_str()) != Some("mdc") {
            continue;
        }
        let stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or("");
        if stem == "ax" || stem == "ax-agent-workflow" {
            continue;
        }
        let fname = path.file_name().and_then(|s| s.to_str()).unwrap_or(stem);
        let content = std::fs::read_to_string(&path).unwrap_or_default();

        for (cursor_name, policy_id) in CURSOR_RULE_ALIASES {
            if stem == *cursor_name {
                warnings.push(format!(
                    "`.cursor/rules/{cursor_name}.mdc` duplicates ax policy rule `{policy_id}` — remove it; use `.agents/rules/{policy_id}.mdc` + ax_preflight MCP instead"
                ));
            }
        }

        if KNOWN_POLICY_IDS.contains(&stem) {
            warnings.push(format!(
                "`.cursor/rules/{stem}.mdc` mirrors ax policy rule `{stem}` — remove it; delivery is via ax_preflight MCP only"
            ));
        }

        for id in KNOWN_POLICY_IDS {
            if content.contains(&format!("id: {id}")) {
                let msg = format!(
                    "`.cursor/rules/{fname}` contains ax policy id `{id}` — remove it; use MCP inject instead"
                );
                if !warnings.iter().any(|w| w == &msg) {
                    warnings.push(msg);
                }
            }
        }
    }
    warnings
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn generic_candidate_rules_are_in_the_default_seed() {
        for rel in [
            "rules/generated-files.mdc",
            "rules/kubernetes-safety.mdc",
            "rules/docker-images.mdc",
            "rules/design-tokens.mdc",
            "rules/css-layers.mdc",
            "skills/pnpm-release-age/SKILL.md",
        ] {
            let body = TEMPLATES
                .iter()
                .find(|t| t.rel == rel)
                .unwrap_or_else(|| panic!("missing {rel}"))
                .body;
            assert!(!body.trim().is_empty(), "{rel} is empty");
            let lower = body.to_ascii_lowercase();
            for banned in ["vanlanschot", "sitecore", "vfpf", "mijn-pf", "adviseur"] {
                assert!(!lower.contains(banned), "{rel} still names {banned}");
            }
        }
    }
    use tempfile::tempdir;

    #[test]
    fn seed_writes_defaults_once() {
        let dir = tempdir().unwrap();
        let ax = dir.path().join(".ax");
        let first = seed_default_policy(&ax).unwrap();
        assert_eq!(first.created.len(), TEMPLATES.len());
        assert!(first.skipped.is_empty());
        let second = seed_default_policy(&ax).unwrap();
        assert!(second.created.is_empty());
        assert_eq!(second.skipped.len(), TEMPLATES.len());
    }

    #[test]
    fn seed_writes_author_skill_rule_from_its_template() {
        let dir = tempdir().unwrap();
        let ax = dir.path().join(".ax");
        seed_default_policy(&ax).unwrap();
        let seeded =
            std::fs::read_to_string(dir.path().join(".agents/rules/author-skill-rule.mdc"))
                .expect("author-skill-rule is seeded");
        // This repository's own policy no longer carries the rule; new projects get the template.
        let template = include_str!("../templates/rules/author-skill-rule.mdc");
        assert_eq!(seeded, template);
    }

    #[test]
    fn seeded_files_pass_verify() {
        let dir = tempdir().unwrap();
        let ax = dir.path().join(".ax");
        seed_default_policy(&ax).unwrap();
        let checks = verify_instructions(&ax);
        for c in checks.iter().filter(|c| !c.optional) {
            assert!(c.ok, "{:?}: {:?}", c.label, c.issues);
        }
    }

    #[test]
    fn sync_fix_keeps_a_deleted_startup_skill() {
        let dir = tempdir().unwrap();
        let ax = dir.path().join(".ax");
        seed_default_policy(&ax).unwrap();
        let startup = dir.path().join(".agents/skills/startup/SKILL.md");
        std::fs::remove_file(&startup).unwrap();
        let synced = sync_instructions(&ax, true).unwrap();
        assert!(
            synced.fixed.is_empty(),
            "a deleted skill must not be written back: {:?}",
            synced.fixed
        );
        assert!(!startup.exists());
        assert_eq!(synced.fail_count, 0);
        let forced = sync_instructions_with_force(&ax, true, true).unwrap();
        assert!(
            forced.fixed.iter().any(|rel| rel.contains("startup")),
            "{:?}",
            forced.fixed
        );
        assert!(startup.exists());
    }

    #[test]
    fn an_existing_database_does_not_receive_missing_templates() {
        let dir = tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join(".ax")).unwrap();
        std::fs::write(dir.path().join(".ax").join("ax.db"), b"already").unwrap();
        let ax = dir.path().join(".ax");
        let seeded = seed_default_policy(&ax).unwrap();
        assert!(
            seeded.created.is_empty(),
            "existing project must keep deleted templates absent: {:?}",
            seeded.created
        );
        assert!(!dir.path().join(".agents/skills/startup/SKILL.md").exists());
    }

    #[test]
    fn a_global_rule_that_is_already_gone_stays_gone() {
        let dir = tempdir().unwrap();
        let rules = dir.path().join("global_policy").join("rules");
        std::fs::create_dir_all(&rules).unwrap();
        std::fs::write(rules.join("old-coder-mandatory.mdc"), "kept\n").unwrap();
        let seeded = seed_global_policy_rules(&rules, false).unwrap();
        assert!(
            !rules.join("frontend-production-build.mdc").exists(),
            "the absent sibling must stay absent: {seeded:?}"
        );
        assert!(rules.join("old-coder-mandatory.mdc").exists());
    }

    #[test]
    fn an_empty_global_rules_directory_is_not_refilled() {
        let dir = tempdir().unwrap();
        let rules = dir.path().join("global_policy").join("rules");
        std::fs::create_dir_all(&rules).unwrap();
        let seeded = seed_global_policy_rules(&rules, false).unwrap();
        assert!(
            seeded.created.is_empty(),
            "deleted rules must not be written back: {seeded:?}"
        );
        assert!(std::fs::read_dir(&rules).unwrap().next().is_none());
    }

    #[test]
    fn restore_item_writes_one_deleted_rule_back() {
        let dir = tempdir().unwrap();
        let ax = dir.path().join(".ax");
        seed_default_policy(&ax).unwrap();
        let rule = dir.path().join(".agents/rules/utf8-no-bom.mdc");
        std::fs::remove_file(&rule).unwrap();
        sync_instructions(&ax, true).unwrap();
        assert!(!rule.exists());
        let restored = restore_removed_item(dir.path(), "utf8-no-bom").unwrap();
        assert!(restored.ok);
        assert_eq!(restored.action, "restored");
        assert!(rule.exists());
    }

    #[test]
    fn restore_item_writes_one_deleted_skill_back_by_its_name() {
        let dir = tempdir().unwrap();
        let ax = dir.path().join(".ax");
        seed_default_policy(&ax).unwrap();
        let skill = dir.path().join(".agents/skills/startup/SKILL.md");
        std::fs::remove_file(&skill).unwrap();
        let restored = restore_removed_item(dir.path(), "startup").unwrap();
        assert_eq!(restored.kind, "skill");
        assert!(skill.is_file());
    }

    #[test]
    fn restore_item_needs_a_kind_when_a_rule_and_a_skill_share_the_id() {
        let dir = tempdir().unwrap();
        let ax = dir.path().join(".ax");
        seed_default_policy(&ax).unwrap();
        let rule = dir.path().join(".agents/rules/subagents.mdc");
        let skill = dir.path().join(".agents/skills/subagents/SKILL.md");
        std::fs::remove_file(&rule).unwrap();
        std::fs::remove_file(&skill).unwrap();
        let err = restore_removed_item(dir.path(), "subagents").unwrap_err();
        assert!(err.to_string().contains("skill:subagents"), "{err}");
        let restored = restore_removed_item(dir.path(), "skill:subagents").unwrap();
        assert_eq!(restored.kind, "skill");
        assert!(skill.is_file());
        assert!(!rule.exists());
        let restored = restore_removed_item(dir.path(), "rule:subagents").unwrap();
        assert_eq!(restored.kind, "rule");
        assert!(rule.is_file());
        assert!(restore_removed_item(dir.path(), "SKILL").is_err());
    }

    #[test]
    fn a_project_restore_writes_a_project_item_and_never_a_global_rule() {
        let dir = tempdir().unwrap();
        let ax = dir.path().join(".ax");
        seed_default_policy(&ax).unwrap();
        let rule = dir.path().join(".agents/rules/utf8-no-bom.mdc");
        std::fs::remove_file(&rule).unwrap();
        let restored = restore_removed_project_item(dir.path(), "rules/utf8-no-bom.mdc").unwrap();
        assert_eq!(restored.kind, "rule");
        assert!(rule.is_file());
        // A rule of the machine's global policy is not this project's to restore.
        for id in [
            GLOBAL_RULE_TEMPLATES[0].rel,
            global_rule_id(GLOBAL_RULE_TEMPLATES[0].rel),
        ] {
            if TEMPLATES
                .iter()
                .any(|t| t.rel == id || template_id(t.rel).1 == id)
            {
                continue;
            }
            let err = restore_removed_project_item(dir.path(), id).unwrap_err();
            assert_eq!(err.kind(), std::io::ErrorKind::NotFound, "{id}: {err}");
        }
        assert!(restore_removed_project_item(dir.path(), "no-such-item").is_err());
    }

    #[test]
    fn seed_cursor_skills_writes_once() {
        let dir = tempdir().unwrap();
        let skills = dir.path().join(".cursor").join("skills");
        let first = seed_cursor_skills(&skills).unwrap();
        assert_eq!(first.created.len(), GLOBAL_SKILL_BUNDLES.len());
        assert!(!skills.join("noti").exists());
        assert!(skills.join("pr/SKILL.md").is_file());
        assert!(skills.join("dotnet-code-review/SKILL.md").is_file());
        assert!(skills.join("typescript-review/SKILL.md").is_file());
        assert!(skills.join("react-review/SKILL.md").is_file());
        assert!(!skills.join("deploy").exists());
        let second = seed_cursor_skills(&skills).unwrap();
        assert!(second.created.is_empty());
        assert_eq!(second.skipped.len(), GLOBAL_SKILL_BUNDLES.len());
    }

    #[test]
    fn project_seed_leaves_global_db_skills_out() {
        let dir = tempdir().unwrap();
        seed_project_cursor_skills(dir.path()).unwrap();
        let skills = dir.path().join(".agents/skills");
        assert!(skills.join("old-coder/SKILL.md").is_file());
        for bundle in GLOBAL_SKILL_BUNDLES.iter().filter(|b| b.global_db) {
            assert!(
                !skills.join(bundle.name).exists(),
                "{} seeded into the project",
                bundle.name
            );
        }
    }

    #[test]
    fn global_skill_bundles_include_references() {
        let dir = tempdir().unwrap();
        let skills = dir.path().join("skills");
        let result = seed_skill_bundles(&skills, "test/skills", false).unwrap();
        assert_eq!(result.created.len(), GLOBAL_SKILL_BUNDLES.len());
        assert!(skills.join("old-coder/references/gauntlet.md").is_file());
        assert!(skills
            .join("old-coder-api/references/patterns.md")
            .is_file());
    }

    #[test]
    fn global_skill_bundle_templates_parse() {
        use crate::parse::parse_skill_file;

        for bundle in GLOBAL_SKILL_BUNDLES {
            let skill_md = bundle
                .files
                .iter()
                .find(|f| f.rel == "SKILL.md")
                .expect("bundle has SKILL.md");
            let tmp = tempdir().unwrap();
            let path = tmp.path().join("SKILL.md");
            std::fs::write(&path, skill_md.body).unwrap();
            parse_skill_file(&path, skill_md.body).expect(bundle.name);
        }
    }

    #[test]
    fn write_skill_bundle_upgrades_missing_always_apply() {
        let dir = tempdir().unwrap();
        let skills = dir.path();
        let dest_dir = skills.join("old-coder");
        std::fs::create_dir_all(&dest_dir).unwrap();
        std::fs::write(
            dest_dir.join("SKILL.md"),
            "---\nname: old-coder\ndescription: x\ntriggers: [\"a\"]\n---\n\nold\n",
        )
        .unwrap();
        let bundle = GLOBAL_SKILL_BUNDLES
            .iter()
            .find(|b| b.name == "old-coder")
            .unwrap();
        assert!(write_skill_bundle(skills, bundle, true).unwrap());
        let body = std::fs::read_to_string(dest_dir.join("SKILL.md")).unwrap();
        assert!(body.to_ascii_lowercase().contains("alwaysapply: true"));
        assert!(!write_skill_bundle(skills, bundle, true).unwrap());
    }

    #[test]
    fn seed_global_policy_rules_upgrades_require_skill() {
        let dir = tempdir().unwrap();
        let rules = dir.path().join("rules");
        std::fs::create_dir_all(&rules).unwrap();
        std::fs::write(
            rules.join("old-coder-mandatory.mdc"),
            "---\nid: old-coder-mandatory\nlevel: CRITICAL\nalwaysApply: true\n---\n\nNo guard yet.\n",
        )
        .unwrap();
        let result = seed_global_policy_rules(&rules, true).unwrap();
        assert!(
            result
                .created
                .iter()
                .any(|s| s.contains("old-coder-mandatory")),
            "{:?}",
            result
        );
        let body = std::fs::read_to_string(rules.join("old-coder-mandatory.mdc")).unwrap();
        assert!(body.to_ascii_lowercase().contains("require-skill"));
        let second = seed_global_policy_rules(&rules, false).unwrap();
        assert!(second.created.is_empty());
        assert!(second
            .skipped
            .iter()
            .any(|s| s.contains("old-coder-mandatory")));
    }

    fn review_loop_bundle() -> &'static SkillBundle {
        GLOBAL_SKILL_BUNDLES
            .iter()
            .find(|b| b.name == "review-loop")
            .expect("review-loop is a global skill bundle")
    }

    #[test]
    fn global_rules_include_frontend_production_build() {
        let body = GLOBAL_RULE_TEMPLATES
            .iter()
            .find(|t| t.rel == "rules/frontend-production-build.mdc")
            .map(|t| t.body)
            .expect("frontend-production-build is a seeded global rule");
        assert!(body.contains("pnpm run build"));
        assert!(body.contains("UNRESOLVED_IMPORT"));
        assert!(seed_version(body) >= 1);
    }

    fn old_coder_rule() -> &'static str {
        GLOBAL_RULE_TEMPLATES
            .iter()
            .find(|t| t.rel == "rules/old-coder-mandatory.mdc")
            .map(|t| t.body)
            .unwrap()
    }

    #[test]
    fn old_coder_rule_requires_the_review_loop() {
        let rule = old_coder_rule();
        assert!(rule.contains("level: CRITICAL"), "stays CRITICAL");
        assert!(
            rule.contains("ax_skill({ name: \"review-loop\" })"),
            "{rule}"
        );
        assert!(rule.contains("GAUNTLET → REVIEW LOOP → EVIDENCE"));
        assert!(
            seed_version(rule) >= 2,
            "the rule change must bump seedVersion"
        );
    }

    #[test]
    fn review_loop_skill_pins_every_step() {
        let body = review_loop_bundle().files[0].body;
        for phrase in [
            "name: review-loop",
            "## 1. Skill check",
            "`usable`",
            "`missing`",
            "`empty`",
            "## 2. Stack review",
            "## 3. Process findings",
            "RED test",
            "## 4. Repeat",
            "The loop ends after the first round with **zero findings**",
            "There is no round cap",
            "## Production build",
            "UNRESOLVED_IMPORT",
            "Review rounds",
        ] {
            assert!(body.contains(phrase), "review-loop skill lost {phrase:?}");
        }
        assert!(seed_version(body) >= 1);
    }

    #[test]
    fn global_seed_writes_review_loop_everywhere() {
        let dir = tempdir().unwrap();
        seed_skill_bundles(&dir.path().join("global"), "g", false).unwrap();
        seed_cursor_skills(&dir.path().join("cursor")).unwrap();
        assert!(dir.path().join("global/review-loop/SKILL.md").is_file());
        assert!(dir.path().join("cursor/review-loop/SKILL.md").is_file());
    }

    #[test]
    fn seed_version_decides_upgrades() {
        let v2 = "---\nid: x\nseedVersion: 2\n---\nbody\n";
        assert!(
            seeded_content_needs_upgrade("---\nid: x\n---\nold\n", v2),
            "missing version upgrades"
        );
        assert!(seeded_content_needs_upgrade(
            "---\nid: x\nseedVersion: 1\n---\nold\n",
            v2
        ));
        assert!(!seeded_content_needs_upgrade(
            "---\nid: x\nseedVersion: 2\n---\nhand edit\n",
            v2
        ));
        assert!(!seeded_content_needs_upgrade(
            "---\nid: x\nseedVersion: 3\n---\nnewer\n",
            v2
        ));
        assert!(
            !seeded_content_needs_upgrade("---\nid: x\n---\nold\n", "---\nid: x\n---\nnew\n"),
            "unversioned templates never force an overwrite"
        );
    }

    #[test]
    fn seed_version_only_counts_the_frontmatter() {
        assert_eq!(
            seed_version("---\nid: x\n---\nExample:\nseedVersion: 9\n"),
            0
        );
        assert_eq!(
            seed_version("seedVersion: 9\n"),
            0,
            "no frontmatter, no version"
        );
        assert_eq!(seed_version("---\nseedVersion: 4\n---\nbody\n"), 4);
    }

    #[test]
    fn older_seeded_old_coder_rule_is_upgraded_once() {
        let dir = tempdir().unwrap();
        let rules = dir.path().join("rules");
        std::fs::create_dir_all(&rules).unwrap();
        std::fs::write(
            rules.join("old-coder-mandatory.mdc"),
            "---\nid: old-coder-mandatory\nlevel: CRITICAL\nalwaysApply: true\n---\n\nguard: require-skill: \"old-coder\"\nhand edited\n",
        )
        .unwrap();
        let first = seed_global_policy_rules(&rules, true).unwrap();
        assert!(
            first
                .created
                .iter()
                .any(|s| s.contains("old-coder-mandatory")),
            "{first:?}"
        );
        let body = std::fs::read_to_string(rules.join("old-coder-mandatory.mdc")).unwrap();
        assert!(body.contains("review-loop"));
        let second = seed_global_policy_rules(&rules, false).unwrap();
        assert!(second.created.is_empty(), "{second:?}");
    }

    #[test]
    fn current_review_loop_skill_is_not_overwritten() {
        let dir = tempdir().unwrap();
        let bundle = review_loop_bundle();
        assert!(write_skill_bundle(dir.path(), bundle, false).unwrap());
        let path = dir.path().join("review-loop/SKILL.md");
        let edited = format!("{}\nlocal note\n", std::fs::read_to_string(&path).unwrap());
        std::fs::write(&path, &edited).unwrap();
        assert!(!write_skill_bundle(dir.path(), bundle, false).unwrap());
        assert_eq!(std::fs::read_to_string(&path).unwrap(), edited);
    }

    #[test]
    fn seed_global_keeps_hand_edited_rule_without_force() {
        let dir = tempdir().unwrap();
        let rules = dir.path().join("rules");
        std::fs::create_dir_all(&rules).unwrap();
        let dest = rules.join("old-coder-mandatory.mdc");
        let custom = "---\nid: old-coder-mandatory\nlevel: CRITICAL\nalwaysApply: true\n---\n\nCUSTOM HAND EDIT\n";
        std::fs::write(&dest, custom).unwrap();
        let result = seed_global_policy_rules(&rules, false).unwrap();
        assert!(
            result
                .skipped
                .iter()
                .any(|s| s.contains("old-coder-mandatory")),
            "custom rule must be skipped, got {result:?}"
        );
        assert!(
            !result
                .created
                .iter()
                .any(|s| s.contains("old-coder-mandatory")),
            "custom rule must not be rewritten, got {result:?}"
        );
        assert_eq!(std::fs::read_to_string(&dest).unwrap(), custom);
    }

    #[test]
    fn global_db_skills_are_review_loop_and_pr_review_comments() {
        let skills = global_db_seed_skills();
        assert_eq!(
            skills.iter().map(|(n, _)| *n).collect::<Vec<_>>(),
            vec!["review-loop", "pr-review-comments"]
        );
        assert!(skills[0].1.contains("## 4. Repeat"));
        assert!(skills[1].1.contains("one question per comment"));
    }

    fn pr_review_comments_body() -> &'static str {
        GLOBAL_SKILL_BUNDLES
            .iter()
            .find(|b| b.name == "pr-review-comments")
            .expect("pr-review-comments is a global skill bundle")
            .files[0]
            .body
    }

    #[test]
    fn pr_review_comments_skill_pins_every_step() {
        let body = pr_review_comments_body();
        for phrase in [
            "name: pr-review-comments",
            "someone else's pull request",
            "Do not fix",
            "one question per comment",
            "`AskQuestion`",
            "`AskUserQuestion`",
            "`Post: <proposed text 1>`",
            "`Do not post`",
            "- free text: the user writes their own comment",
            "Never ask for a batch approval of several comments",
            "Never post a comment the user did not choose",
            "## 5. Summary",
        ] {
            assert!(body.contains(phrase), "pr-review-comments lost {phrase:?}");
        }
        assert!(seed_version(body) >= 1);
    }

    #[test]
    fn seed_includes_pr_and_the_review_skills_it_uses() {
        let names: Vec<_> = GLOBAL_SKILL_BUNDLES.iter().map(|b| b.name).collect();
        for name in [
            "pr",
            "old-coder",
            "old-coder-api",
            "review-loop",
            "dotnet-code-review",
            "typescript-review",
            "react-review",
        ] {
            assert!(names.contains(&name), "{name} is not seeded");
        }
        let pr = GLOBAL_SKILL_BUNDLES
            .iter()
            .find(|b| b.name == "pr")
            .unwrap()
            .files[0]
            .body;
        assert!(pr.contains("Review the draft until it is clean"));
        assert!(pr.contains("zero findings"));
        assert!(
            pr.contains("az repos pr work-item add"),
            "creating a PR must try to link the work item"
        );
        assert!(
            seed_version(pr) >= 2,
            "the work-item link must bump seedVersion"
        );

        let dir = tempdir().unwrap();
        seed_project_cursor_skills(dir.path()).unwrap();
        let skills = dir.path().join(".agents/skills");
        for name in [
            "pr",
            "old-coder",
            "old-coder-api",
            "dotnet-code-review",
            "typescript-review",
            "react-review",
        ] {
            assert!(skills.join(name).join("SKILL.md").is_file(), "{name}");
        }
        let seeded = std::fs::read_to_string(skills.join("pr/SKILL.md")).unwrap();
        assert!(seeded.contains("Review the draft until it is clean"));
        assert!(seeded.contains("az repos pr work-item add"));
        assert!(!skills.join("review-loop").exists());
        seed_cursor_skills(&dir.path().join(".cursor/skills")).unwrap();
        assert!(dir
            .path()
            .join(".cursor/skills/review-loop/SKILL.md")
            .is_file());
    }

    #[test]
    fn global_seed_writes_pr_review_comments() {
        let dir = tempdir().unwrap();
        seed_skill_bundles(&dir.path().join("global"), "g", false).unwrap();
        seed_cursor_skills(&dir.path().join("cursor")).unwrap();
        let review =
            std::fs::read_to_string(dir.path().join("global/pr-review-comments/SKILL.md")).unwrap();
        assert!(
            review.contains("az repos pr work-item add"),
            "a PR review must try to link the work item"
        );
        assert!(
            seed_version(&review) >= 3,
            "the work-item link must bump seedVersion"
        );
        assert!(dir
            .path()
            .join("cursor/pr-review-comments/SKILL.md")
            .is_file());
    }

    #[test]
    fn review_loop_hands_colleague_prs_to_pr_review_comments() {
        let review_loop = review_loop_bundle().files[0].body;
        assert!(
            review_loop.contains("`pr-review-comments`"),
            "{review_loop}"
        );
        assert!(review_loop.contains("colleague's pull request"));
        assert!(
            seed_version(review_loop) >= 3,
            "the review-loop change must bump seedVersion"
        );
        let rule = old_coder_rule();
        assert!(
            rule.contains("ax_skill({ name: \"pr-review-comments\" })"),
            "{rule}"
        );
        assert!(
            seed_version(rule) >= 3,
            "the rule change must bump seedVersion"
        );
    }

    #[test]
    fn sync_fix_restores_drifted_startup_template() {
        let dir = tempdir().unwrap();
        let ax = dir.path().join(".ax");
        seed_default_policy(&ax).unwrap();
        let startup = dir.path().join(".agents/skills/startup/SKILL.md");
        let mut body = std::fs::read_to_string(&startup).unwrap();
        body.push_str("\n<!-- drifted -->\n");
        std::fs::write(&startup, body).unwrap();
        let synced = sync_instructions_with_force(&ax, true, true).unwrap();
        assert!(
            synced.fixed.iter().any(|r| r.contains("startup")),
            "expected drifted startup skill to be restored from init template"
        );
        let restored = std::fs::read_to_string(&startup).unwrap();
        assert!(restored.contains("paths"));
        assert!(!restored.contains("<!-- drifted -->"));
    }

    #[test]
    fn sync_fix_keeps_drifted_startup_without_force() {
        let dir = tempdir().unwrap();
        let ax = dir.path().join(".ax");
        seed_default_policy(&ax).unwrap();
        let startup = dir.path().join(".agents/skills/startup/SKILL.md");
        let mut body = std::fs::read_to_string(&startup).unwrap();
        body.push_str("\n<!-- drifted -->\n");
        std::fs::write(&startup, &body).unwrap();
        let synced = sync_instructions(&ax, true).unwrap();
        assert!(
            !synced.fixed.iter().any(|r| r.contains("startup")),
            "drifted startup must not be rewritten without --force"
        );
        assert!(std::fs::read_to_string(&startup)
            .unwrap()
            .contains("<!-- drifted -->"));
        assert!(synced.fail_count > 0);
    }

    #[test]
    fn sync_fix_brings_pre_cache_projects_the_conversation_cache_text() {
        let dir = tempdir().unwrap();
        let ax = dir.path().join(".ax");
        seed_default_policy(&ax).unwrap();
        let rels = [
            ".agents/rules/explore-before-grep.mdc",
            ".agents/rules/prefer-mcp-ops.mdc",
            ".agents/rules/subagents.mdc",
            ".agents/skills/startup/SKILL.md",
            ".agents/skills/subagents/SKILL.md",
        ];
        for rel in rels {
            let path = dir.path().join(rel);
            let old = std::fs::read_to_string(&path)
                .unwrap()
                .lines()
                .filter(|l| {
                    !l.contains(crate::CONVERSATION_CACHE_SENTENCE)
                        && !l.starts_with("seedVersion:")
                })
                .collect::<Vec<_>>()
                .join("\n");
            assert!(!old.contains(crate::CONVERSATION_CACHE_SENTENCE));
            std::fs::write(&path, old).unwrap();
        }
        sync_instructions_with_force(&ax, true, true).unwrap();
        for rel in rels {
            let body = std::fs::read_to_string(dir.path().join(rel)).unwrap();
            assert!(
                body.contains(crate::CONVERSATION_CACHE_SENTENCE),
                "{rel} not upgraded"
            );
            assert!(
                body.contains(crate::WORKING_CONTEXT_SENTENCE),
                "{rel} missing working context"
            );
            assert!(
                body.contains(crate::SESSION_ID_SENTENCE),
                "{rel} missing session id"
            );
        }
    }

    #[test]
    fn sync_fix_keeps_hand_edits_of_optional_files_at_the_current_seed_version() {
        let dir = tempdir().unwrap();
        let ax = dir.path().join(".ax");
        seed_default_policy(&ax).unwrap();
        let path = dir.path().join(".agents/rules/subagents.mdc");
        let edited = format!("{}\n- team note\n", std::fs::read_to_string(&path).unwrap());
        std::fs::write(&path, &edited).unwrap();
        sync_instructions(&ax, true).unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), edited);
    }

    #[test]
    fn conversation_cache_templates_bump_seed_version() {
        for body in [
            include_str!("../templates/rules/explore-before-grep.mdc"),
            include_str!("../templates/rules/prefer-mcp-ops.mdc"),
            include_str!("../templates/rules/subagents.mdc"),
            include_str!("../templates/skills/startup/SKILL.md"),
            include_str!("../templates/skills/subagents/SKILL.md"),
        ] {
            assert!(
                seed_version(body) >= 5,
                "the durable transcript must bump seedVersion"
            );
            assert!(
                body.contains(crate::WORKING_CONTEXT_SENTENCE),
                "missing working context"
            );
            assert!(
                body.contains(crate::SESSION_ID_SENTENCE),
                "missing session id"
            );
            assert!(
                body.contains("`fork`, `handoff`"),
                "missing fork and handoff"
            );
            assert!(body.contains("`ax_durable`"), "missing durable transcript");
        }
    }

    #[test]
    fn startup_template_documents_guard_aliases() {
        let body = include_str!("../templates/skills/startup/SKILL.md");
        assert!(body.contains("ax_guard"));
        assert!(body.contains("\"path\""));
        assert!(body.contains("\"operation\""));
        assert!(body.contains("paths"));
        assert!(body.contains("action"));
    }

    #[test]
    fn detect_stale_recall_references() {
        let issues = verify_content("call recall_context_preflight every turn");
        assert!(issues.iter().any(|i| i.contains("Recall")));
    }

    #[test]
    fn detect_cursor_rule_duplicate_by_alias() {
        let dir = tempdir().unwrap();
        let cursor_rules = dir.path().join(".cursor").join("rules");
        std::fs::create_dir_all(&cursor_rules).unwrap();
        std::fs::write(
            cursor_rules.join("no-mojibake.mdc"),
            b"---\nid: utf8\n---\nbody",
        )
        .unwrap();
        let warnings = check_cursor_rule_duplicates(dir.path());
        assert!(warnings.iter().any(|w| w.contains("no-mojibake")));
        assert!(warnings.iter().any(|w| w.contains("utf8-no-bom")));
    }
}
