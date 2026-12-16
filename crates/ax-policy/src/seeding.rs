//! Selective seeding: which bundled rules and skills a project (or this
//! machine) carries.
//!
//! AX core is not AX content. The bundled rules and skills are content: one
//! catalog ([`catalog`]), one authoritative selection in the config file
//! (`ax.json` → `policy.seeding`, machine: `~/.ax/config.json`), and one
//! apply path ([`plan`] + [`apply`]) that the CLI, MCP and ax-admin share.
//!
//! File presence never decides activation. A component with no entry in the
//! selection was never chosen and stays inactive, which is also how a
//! component that a newer ax adds arrives. Writing the selection comes first
//! in [`apply`]; reconciling the files after it is idempotent, so an
//! interrupted apply is finished by the next seed or apply.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use crate::instructions::audience::{self, Audience, Audiences};
use crate::revisions::content_hash;

pub const SCHEMA_VERSION: u32 = 1;
/// The config key under `policy`.
const SEEDING_KEY: &str = "seeding";
const LOCK_FILE: &str = "seeding.lock.json";
const APPLY_LOCK_FILE: &str = "seeding.apply.lock";
const EXPORT_FORMAT: &str = "ax-seeding";

/// D8 in `docs/specs/selective-seeding/SPEC.md`: the ax protocol aids and
/// general engineering practice. Project-specific rules are not in it.
const RECOMMENDED: &[&str] = &[
    "rule:explore-before-grep",
    "rule:mcp-callmcp-shape",
    "rule:prefer-mcp-ops",
    "rule:subagents",
    "rule:utf8-no-bom",
    "rule:generated-files",
    "rule:policy-capture",
    "rule:emoji-moments",
    "skill:startup",
    "skill:capture",
    "skill:subagents",
    "skill:systematic-debugging",
    "skill:tdd",
    "skill:design-first",
    "skill:import-chats",
    // Machine scope.
    "skill:review-loop",
    "skill:pr-review-comments",
];

/// The reviewed list of groups (P05 decision 2): the Command Center skill
/// group ids (`data/skill-groups.json`) the bundled templates use, plus
/// `supply-chain`, which a template named before P05. Every bundled template
/// names one in its `group:` frontmatter; the architecture seed is
/// `architecture`. A group is a toggle: [`Request::enable_groups`] /
/// [`Request::disable_groups`].
pub const GROUPS: &[&str] = &[
    "session-protocol",
    "agent-orchestration",
    "exploration",
    "architecture",
    "design",
    "implementation-quality",
    "apis-contracts",
    "testing",
    "debugging",
    "conventions",
    "documentation",
    "code-review",
    "pull-requests",
    "cicd",
    "release",
    "deploy-ops",
    "tooling",
    "supply-chain",
];

/// Names that belong to the essential IDE bootstrap (`ax.mdc`, `ax.md`, the
/// CLI-only `ax-cli` rule and skill). Essential instructions are not catalog
/// items, so no profile, toggle or `--clean` can remove them (P05 decision 2).
const ESSENTIAL_IDS: &[&str] = &["ax", "ax-cli"];

// ---------------------------------------------------------------------------
// Catalog

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ComponentKind {
    Rule,
    Skill,
}

impl ComponentKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Rule => "rule",
            Self::Skill => "skill",
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "rule" | "rules" => Some(Self::Rule),
            "skill" | "skills" => Some(Self::Skill),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Origin {
    /// An embedded template (`crates/ax-policy/templates`).
    Template,
    /// A vendored multi-file skill bundle.
    Bundle,
    /// A rule or skill of the versioned architecture seed (`ax bootstrap`).
    ArchitectureSeed,
    /// A machine-wide rule or skill (`~/.ax/global_policy`).
    Machine,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SeedScope {
    Project,
    Machine,
}

impl SeedScope {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Project => "project",
            Self::Machine => "machine",
        }
    }
}

#[derive(Debug, Clone)]
pub struct ComponentFile {
    /// Path under the policy folder: `rules/<id>.mdc`, `skills/<name>/…`.
    pub rel: String,
    pub body: String,
}

/// One optional rule or skill that ax can seed.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Component {
    /// Stable id: `rule:<id>` or `skill:<name>`.
    pub key: String,
    pub kind: ComponentKind,
    pub id: String,
    pub description: String,
    pub version: String,
    pub origin: Origin,
    pub scope: SeedScope,
    /// Category for group selection (the frontmatter `group`, else by origin).
    pub category: String,
    /// Keys this component needs enabled.
    pub requires: Vec<String>,
    pub recommended: bool,
    /// Managed files, relative to the policy folder.
    pub files: Vec<String>,
    #[serde(skip)]
    pub(crate) bodies: Vec<ComponentFile>,
    /// Also stored as a machine skill in `~/.ax/global.db`.
    #[serde(skip)]
    pub global_db: bool,
    /// Who the component is for (frontmatter `audience`, ADR-010). An
    /// `internal` component is in the catalog only for a target that opted
    /// in ([`audiences`]).
    pub audience: Audience,
    /// Problems found while reading the embedded frontmatter (an unknown
    /// `audience` value, for example).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub warnings: Vec<String>,
}

impl Component {
    fn primary(&self) -> &ComponentFile {
        &self.bodies[0]
    }
}

pub fn key_of(kind: ComponentKind, id: &str) -> String {
    format!("{}:{id}", kind.as_str())
}

pub fn split_key(key: &str) -> Option<(ComponentKind, &str)> {
    let (kind, id) = key.split_once(':')?;
    let kind = ComponentKind::parse(kind)?;
    (!id.is_empty()).then_some((kind, id))
}

/// The customer catalog of `scope`: every bundled component except the
/// `internal` ones (ADR-010). Built once from the embedded content.
pub fn catalog(scope: SeedScope) -> &'static [Component] {
    catalog_for(scope, Audiences::CUSTOMER)
}

/// A catalog cache and the function that builds its unfiltered contents.
type CatalogCell = (&'static OnceLock<Vec<Component>>, fn() -> Vec<Component>);

/// The catalog of `scope` for `audiences`: `internal` components only when
/// the audiences include them.
pub fn catalog_for(scope: SeedScope, audiences: Audiences) -> &'static [Component] {
    static PROJECT: OnceLock<Vec<Component>> = OnceLock::new();
    static MACHINE: OnceLock<Vec<Component>> = OnceLock::new();
    static PROJECT_INTERNAL: OnceLock<Vec<Component>> = OnceLock::new();
    static MACHINE_INTERNAL: OnceLock<Vec<Component>> = OnceLock::new();
    let (cell, all): CatalogCell = match (scope, audiences.internal()) {
        (SeedScope::Project, false) => (&PROJECT, build_project_catalog),
        (SeedScope::Project, true) => (&PROJECT_INTERNAL, build_project_catalog),
        (SeedScope::Machine, false) => (&MACHINE, build_machine_catalog),
        (SeedScope::Machine, true) => (&MACHINE_INTERNAL, build_machine_catalog),
    };
    cell.get_or_init(|| {
        all()
            .into_iter()
            .filter(|c| audiences.includes(c.audience))
            .collect()
    })
}

/// The audiences a target receives: the `instructions.audience` key of its
/// config file (project `ax.json`, machine `~/.ax/config.json`). Customer
/// only unless the target opted in.
pub fn audiences(target: &Target) -> Audiences {
    audience::load(&target.config_path())
}

/// The catalog a target sees ([`catalog_for`] with [`audiences`]).
fn target_catalog(target: &Target) -> &'static [Component] {
    catalog_for(target.scope(), audiences(target))
}

/// The customer catalog entry for `key`.
pub fn find(scope: SeedScope, key: &str) -> Option<&'static Component> {
    find_for(scope, Audiences::CUSTOMER, key)
}

/// The catalog entry for `key` that `audiences` may see.
pub fn find_for(scope: SeedScope, audiences: Audiences, key: &str) -> Option<&'static Component> {
    catalog_for(scope, audiences).iter().find(|c| c.key == key)
}

/// The groups of the catalog `audiences` may see: those of [`GROUPS`] in its
/// order, then any other value a component names.
pub fn group_names(scope: SeedScope, audiences: Audiences) -> Vec<String> {
    let present: BTreeSet<&str> = catalog_for(scope, audiences)
        .iter()
        .map(|c| c.category.as_str())
        .collect();
    let mut out: Vec<String> = GROUPS
        .iter()
        .filter(|g| present.contains(**g))
        .map(|g| g.to_string())
        .collect();
    out.extend(
        present
            .iter()
            .filter(|g| !GROUPS.contains(*g))
            .map(|g| g.to_string()),
    );
    out
}

/// The keys of one group (of `kind`, when given) in the catalog `audiences`
/// may see. A group no component names is an error that lists the groups.
fn group_keys(
    scope: SeedScope,
    audiences: Audiences,
    kind: Option<ComponentKind>,
    group: &str,
) -> Result<BTreeSet<String>, String> {
    let group = group.trim().to_ascii_lowercase();
    let catalog = catalog_for(scope, audiences);
    if !catalog.iter().any(|c| c.category == group) {
        return Err(format!(
            "unknown group '{group}': use one of {}",
            group_names(scope, audiences).join(", ")
        ));
    }
    Ok(catalog
        .iter()
        .filter(|c| c.category == group && kind.is_none_or(|k| k == c.kind))
        .map(|c| c.key.clone())
        .collect())
}

/// Turn a user-typed id into a customer catalog key. `kind` comes from the
/// command (`ax skills …`); a bare id that names both a rule and a skill is
/// refused.
pub fn resolve_key(
    scope: SeedScope,
    kind: Option<ComponentKind>,
    raw: &str,
) -> Result<String, String> {
    resolve_key_for(scope, Audiences::CUSTOMER, kind, raw)
}

/// As [`resolve_key`], in the catalog `audiences` may see.
pub fn resolve_key_for(
    scope: SeedScope,
    audiences: Audiences,
    kind: Option<ComponentKind>,
    raw: &str,
) -> Result<String, String> {
    let raw = raw.trim();
    if let Some((k, id)) = split_key(raw) {
        if kind.is_some_and(|want| want != k) {
            return Err(format!(
                "{raw} is not a {}",
                kind.map(|k| k.as_str()).unwrap_or("")
            ));
        }
        let key = key_of(k, id);
        return find_for(scope, audiences, &key)
            .map(|c| c.key.clone())
            .ok_or_else(|| unknown_id(scope, raw));
    }
    let matches: Vec<&Component> = catalog_for(scope, audiences)
        .iter()
        .filter(|c| c.id == raw && kind.is_none_or(|k| k == c.kind))
        .collect();
    match matches.as_slice() {
        [one] => Ok(one.key.clone()),
        [] => Err(unknown_id(scope, raw)),
        many => Err(format!(
            "'{raw}' names more than one component; use one of {}",
            many.iter()
                .map(|c| c.key.as_str())
                .collect::<Vec<_>>()
                .join(", ")
        )),
    }
}

fn unknown_id(scope: SeedScope, raw: &str) -> String {
    format!(
        "no bundled {} rule or skill named '{raw}' (see `ax rules list` / `ax skills list`{})",
        scope.as_str(),
        if scope == SeedScope::Machine {
            " with --machine"
        } else {
            ""
        }
    )
}

fn build_project_catalog() -> Vec<Component> {
    let mut out = Vec::new();
    for t in crate::seed::project_templates() {
        if let Some(c) = component_from_files(
            t.rel,
            vec![ComponentFile {
                rel: t.rel.into(),
                body: t.body.into(),
            }],
            Origin::Template,
            SeedScope::Project,
            false,
        ) {
            out.push(c);
        }
    }
    for bundle in crate::seed::skill_bundles().iter().filter(|b| !b.global_db) {
        if let Some(c) = bundle_component(bundle, Origin::Bundle, SeedScope::Project) {
            out.push(c);
        }
    }
    for file in crate::bootstrap::seeded_policy_files() {
        if let Some(mut c) = component_from_files(
            &file.rel,
            vec![ComponentFile {
                rel: file.rel.clone(),
                body: file.body,
            }],
            Origin::ArchitectureSeed,
            SeedScope::Project,
            false,
        ) {
            c.description = file.description.into();
            c.version = crate::bootstrap::AX_SEED_VERSION.into();
            c.category = "architecture".into();
            debug_assert_eq!(c.kind.as_str(), file.kind);
            debug_assert_eq!(c.id, file.id);
            out.push(c);
        }
    }
    finish_catalog(out)
}

fn build_machine_catalog() -> Vec<Component> {
    let mut out = Vec::new();
    for t in crate::seed::machine_rule_templates() {
        if let Some(c) = component_from_files(
            t.rel,
            vec![ComponentFile {
                rel: t.rel.into(),
                body: t.body.into(),
            }],
            Origin::Machine,
            SeedScope::Machine,
            false,
        ) {
            out.push(c);
        }
    }
    for bundle in crate::seed::skill_bundles() {
        if let Some(c) = bundle_component(bundle, Origin::Machine, SeedScope::Machine) {
            out.push(c);
        }
    }
    finish_catalog(out)
}

fn finish_catalog(mut out: Vec<Component>) -> Vec<Component> {
    out.retain(|c| !ESSENTIAL_IDS.contains(&c.id.as_str()));
    out.sort_by(|a, b| (a.kind, &a.id).cmp(&(b.kind, &b.id)));
    out.dedup_by(|a, b| a.key == b.key);
    out
}

fn bundle_component(
    bundle: &crate::seed::SkillBundle,
    origin: Origin,
    scope: SeedScope,
) -> Option<Component> {
    let mut files: Vec<ComponentFile> = bundle
        .files
        .iter()
        .map(|f| ComponentFile {
            rel: format!("skills/{}/{}", bundle.name, f.rel),
            body: f.body.into(),
        })
        .collect();
    // SKILL.md first: it is the primary file.
    files.sort_by_key(|f| {
        !f.rel
            .ends_with(&format!("/{}", crate::paths::SKILL_FILENAME))
    });
    let primary = files.first()?.rel.clone();
    let mut c = component_from_files(&primary, files, origin, scope, bundle.global_db)?;
    if c.category == "general" {
        c.category = "code-review".into();
    }
    Some(c)
}

fn component_from_files(
    primary_rel: &str,
    bodies: Vec<ComponentFile>,
    origin: Origin,
    scope: SeedScope,
    global_db: bool,
) -> Option<Component> {
    let (kind, id) = if let Some(id) = primary_rel
        .strip_prefix("rules/")
        .and_then(|s| s.strip_suffix(".mdc"))
    {
        (ComponentKind::Rule, id.to_string())
    } else {
        let rest = primary_rel.strip_prefix("skills/")?;
        let name = rest.split('/').next()?;
        (ComponentKind::Skill, name.to_string())
    };
    let body = &bodies.first()?.body;
    let key = key_of(kind, &id);
    let fm = frontmatter_lines(body);
    let description = fm_value(&fm, "description")
        .or_else(|| first_heading(body))
        .unwrap_or_else(|| id.clone());
    let version = fm_value(&fm, "seedVersion").unwrap_or_else(|| "1".into());
    let category = fm_value(&fm, "group").unwrap_or_else(|| "general".into());
    let (audience, audience_warning) =
        audience::from_frontmatter(fm_value(&fm, audience::FRONTMATTER_KEY).as_deref());
    let warnings: Vec<String> = audience_warning
        .map(|w| format!("{primary_rel}: {w}"))
        .into_iter()
        .collect();
    let mut requires = BTreeSet::new();
    if let Some(list) = fm_value(&fm, "requires") {
        for item in parse_list(&list) {
            let item = if item.contains(':') {
                item
            } else {
                key_of(ComponentKind::Skill, &item)
            };
            requires.insert(item);
        }
    }
    for line in body.lines() {
        if let Some(rest) = line.split("require-skill:").nth(1) {
            let name = rest.trim().trim_matches(|c| c == '"' || c == '\'').trim();
            if !name.is_empty() {
                requires.insert(key_of(ComponentKind::Skill, name));
            }
        }
    }
    requires.remove(&key);
    Some(Component {
        recommended: RECOMMENDED.contains(&key.as_str()),
        files: bodies.iter().map(|f| f.rel.clone()).collect(),
        key,
        kind,
        id,
        description: one_line(&description),
        version,
        origin,
        scope,
        category,
        requires: requires.into_iter().collect(),
        bodies,
        global_db,
        audience,
        warnings,
    })
}

fn frontmatter_lines(body: &str) -> Vec<&str> {
    let Some(rest) = body.strip_prefix("---") else {
        return Vec::new();
    };
    let rest = rest.trim_start_matches(['\r', '\n']);
    let end = rest.find("\n---").unwrap_or(0);
    rest[..end].lines().collect()
}

fn fm_value(lines: &[&str], key: &str) -> Option<String> {
    lines.iter().find_map(|line| {
        let (k, v) = line.split_once(':')?;
        (k.trim() == key)
            .then(|| v.trim().trim_matches(|c| c == '"' || c == '\'').to_string())
            .filter(|v| !v.is_empty())
    })
}

fn parse_list(raw: &str) -> Vec<String> {
    raw.trim_matches(|c| c == '[' || c == ']')
        .split(',')
        .map(|s| s.trim().trim_matches(|c| c == '"' || c == '\'').to_string())
        .filter(|s| !s.is_empty())
        .collect()
}

fn first_heading(body: &str) -> Option<String> {
    let after = body
        .strip_prefix("---")
        .and_then(|rest| rest.split_once("\n---").map(|(_, b)| b))
        .unwrap_or(body);
    after
        .lines()
        .map(str::trim)
        .find(|l| l.starts_with('#'))
        .map(|l| l.trim_start_matches('#').trim().to_string())
}

fn one_line(text: &str) -> String {
    let flat = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if flat.chars().count() > 140 {
        let cut: String = flat.chars().take(137).collect();
        format!("{cut}…")
    } else {
        flat
    }
}

// ---------------------------------------------------------------------------
// Selection (authoritative)

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Choice {
    pub enabled: bool,
    /// When it was last changed (Unix ms).
    #[serde(default, skip_serializing_if = "is_zero")]
    pub at: i64,
}

fn is_zero(v: &i64) -> bool {
    *v == 0
}

fn default_schema() -> u32 {
    SCHEMA_VERSION
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Selection {
    #[serde(default = "default_schema")]
    pub schema_version: u32,
    #[serde(default)]
    pub profile: String,
    /// Off by default: a component a newer ax adds stays inactive.
    #[serde(default)]
    pub auto_enable_new: bool,
    #[serde(default)]
    pub rules: BTreeMap<String, Choice>,
    #[serde(default)]
    pub skills: BTreeMap<String, Choice>,
}

impl Default for Selection {
    fn default() -> Self {
        Self {
            schema_version: SCHEMA_VERSION,
            profile: Profile::Clean.as_str().into(),
            auto_enable_new: false,
            rules: BTreeMap::new(),
            skills: BTreeMap::new(),
        }
    }
}

impl Selection {
    fn map(&self, kind: ComponentKind) -> &BTreeMap<String, Choice> {
        match kind {
            ComponentKind::Rule => &self.rules,
            ComponentKind::Skill => &self.skills,
        }
    }

    fn map_mut(&mut self, kind: ComponentKind) -> &mut BTreeMap<String, Choice> {
        match kind {
            ComponentKind::Rule => &mut self.rules,
            ComponentKind::Skill => &mut self.skills,
        }
    }

    /// `Some(true)` enabled, `Some(false)` disabled, `None` never selected.
    pub fn get(&self, key: &str) -> Option<bool> {
        let (kind, id) = split_key(key)?;
        self.map(kind).get(id).map(|c| c.enabled)
    }

    pub fn set(&mut self, key: &str, enabled: bool, at: i64) {
        if let Some((kind, id)) = split_key(key) {
            self.map_mut(kind)
                .insert(id.to_string(), Choice { enabled, at });
        }
    }

    pub fn enabled_keys(&self) -> BTreeSet<String> {
        let mut out = BTreeSet::new();
        for (kind, map) in [
            (ComponentKind::Rule, &self.rules),
            (ComponentKind::Skill, &self.skills),
        ] {
            for (id, choice) in map {
                if choice.enabled {
                    out.insert(key_of(kind, id));
                }
            }
        }
        out
    }
}

/// Where a selection applies: one project, or this machine.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Target {
    Project(PathBuf),
    Machine { home: PathBuf },
}

impl Target {
    pub fn project(root: &Path) -> Self {
        Self::Project(root.to_path_buf())
    }

    /// This machine's `~/.ax`. `None` without a home directory.
    pub fn machine() -> Option<Self> {
        crate::paths::home_dir().map(|home| Self::Machine { home })
    }

    pub fn scope(&self) -> SeedScope {
        match self {
            Self::Project(_) => SeedScope::Project,
            Self::Machine { .. } => SeedScope::Machine,
        }
    }

    fn ax_dir(&self) -> PathBuf {
        match self {
            Self::Project(root) => root.join(".ax"),
            Self::Machine { home } => home.join(".ax"),
        }
    }

    pub fn config_path(&self) -> PathBuf {
        match self {
            Self::Project(root) => crate::config::config_path(root),
            Self::Machine { home } => home.join(".ax").join("config.json"),
        }
    }

    pub fn policy_root(&self) -> PathBuf {
        match self {
            Self::Project(root) => crate::agents_share::agents_dir(root),
            Self::Machine { home } => home.join(".ax").join("global_policy"),
        }
    }

    /// Where a switched-off component that the user changed is kept. Never
    /// loaded as active policy.
    pub fn inactive_root(&self) -> PathBuf {
        match self {
            Self::Project(root) => crate::agents_share::inactive_dir(root),
            Self::Machine { home } => home.join(".ax").join("global_policy-inactive"),
        }
    }

    fn lock_path(&self) -> PathBuf {
        match self {
            Self::Project(_) => self.ax_dir().join(LOCK_FILE),
            Self::Machine { .. } => self.policy_root().join(LOCK_FILE),
        }
    }

    fn history_path(&self) -> PathBuf {
        match self {
            Self::Project(root) => crate::history::project_history_path(root),
            Self::Machine { .. } => crate::history::global_history_path(&self.policy_root()),
        }
    }

    /// Extra skill copies ax keeps for an IDE (machine: `~/.cursor/skills`
    /// when Cursor is installed). Project skills are linked, not copied.
    fn skill_mirror(&self) -> Option<PathBuf> {
        match self {
            Self::Project(_) => None,
            Self::Machine { home } => {
                let cursor = home.join(".cursor");
                cursor.is_dir().then(|| cursor.join("skills"))
            }
        }
    }

    /// Whether anything of ax exists here yet; reading never creates it.
    fn exists(&self) -> bool {
        match self {
            Self::Project(_) => self.ax_dir().is_dir(),
            Self::Machine { .. } => self.policy_root().is_dir() || self.config_path().is_file(),
        }
    }
}

pub fn read_selection(target: &Target) -> Option<Selection> {
    let value = crate::config::read_policy_value(&target.config_path(), SEEDING_KEY)?;
    serde_json::from_value(value).ok()
}

fn write_selection(target: &Target, selection: &Selection) -> Result<(), String> {
    let value = serde_json::to_value(selection).map_err(|e| e.to_string())?;
    crate::config::write_policy_value(&target.config_path(), SEEDING_KEY, value)
}

/// The selection, migrated from what is on disk the first time a new ax
/// meets an existing install (see SPEC "Migration"). A target with nothing
/// of ax yet reads as a clean, unsaved selection.
pub fn ensure_selection(target: &Target) -> Result<Selection, String> {
    if let Some(selection) = read_selection(target) {
        return Ok(with_new_components(target, selection));
    }
    if !target.exists() {
        return Ok(Selection::default());
    }
    let selection = migrate(target)?;
    // Nothing to remember: a project with no bundled files reads as clean
    // again next time, so no config file is created just for that.
    if !selection.rules.is_empty() || !selection.skills.is_empty() {
        write_selection(target, &selection)?;
    }
    Ok(selection)
}

/// With `autoEnableNew`, a component this selection has never seen is
/// enabled. Otherwise the selection is returned as it is.
fn with_new_components(target: &Target, mut selection: Selection) -> Selection {
    if !selection.auto_enable_new {
        return selection;
    }
    let seen = read_lock(target).seen;
    if seen.is_empty() {
        // Nothing was reconciled yet: every key would look new.
        return selection;
    }
    let at = now_ms();
    for c in target_catalog(target) {
        if selection.get(&c.key).is_none() && !seen.contains(&c.key) {
            selection.set(&c.key, true, at);
        }
    }
    selection
}

/// Enabled keys of a project, for callers that only need to ask "is this on?"
/// (the architecture seed, preflight helpers). Migrates on first use.
pub fn enabled_keys(project_root: &Path) -> BTreeSet<String> {
    ensure_selection(&Target::project(project_root))
        .map(|s| s.enabled_keys())
        .unwrap_or_default()
}

/// Save a profile as the selection without touching files; the next
/// reconcile (`seed_default_policy`, `ax init`) makes the files follow it.
/// Used by `ax init --profile` before the project's first seed.
pub fn select_profile(target: &Target, profile: Profile) -> Result<Selection, String> {
    let current = ensure_selection(target)?;
    let keys = profile_keys_for(profile, target.scope(), audiences(target), &current);
    let at = now_ms();
    let mut selection = Selection {
        profile: profile.as_str().into(),
        auto_enable_new: current.auto_enable_new,
        ..Selection::default()
    };
    for c in target_catalog(target) {
        let on = keys.contains(&c.key);
        // A never-selected component stays unselected under Clean, so a
        // user's own file with the same id is left alone.
        if on || current.get(&c.key).is_some() {
            selection.set(&c.key, on, at);
        }
    }
    write_selection(target, &selection)?;
    Ok(selection)
}

fn migrate(target: &Target) -> Result<Selection, String> {
    let events = crate::history::read_events(&target.history_path()).unwrap_or_default();
    let mut selection = Selection::default();
    let at = now_ms();
    for c in target_catalog(target) {
        let disk = disk_state(target, c);
        if disk.active {
            selection.set(&c.key, true, at);
        } else if disk.inactive || history_removed(target, c, &events) {
            selection.set(&c.key, false, at);
        }
    }
    selection.profile = if selection.enabled_keys().is_empty() {
        Profile::Clean
    } else {
        Profile::Existing
    }
    .as_str()
    .into();
    Ok(selection)
}

/// The ids under which the removal ledger records a component.
fn history_ids(target: &Target, c: &Component) -> Vec<(&'static str, String)> {
    match target.scope() {
        SeedScope::Project => {
            let mut ids = vec![(c.kind.as_str(), c.primary().rel.clone())];
            if c.origin == Origin::Bundle {
                ids.push(("skill", c.id.clone()));
            }
            ids
        }
        SeedScope::Machine => match c.kind {
            ComponentKind::Rule => vec![("global-rule", c.id.clone())],
            ComponentKind::Skill => vec![
                ("global-skill", c.id.clone()),
                ("cursor-skill", c.id.clone()),
            ],
        },
    }
}

fn history_removed(target: &Target, c: &Component, events: &[crate::history::PolicyEvent]) -> bool {
    history_ids(target, c)
        .iter()
        .any(|(kind, id)| crate::history::latest(events, kind, id) == Some("removed"))
}

// ---------------------------------------------------------------------------
// Ownership lock

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct LockFile {
    #[serde(default)]
    components: BTreeMap<String, LockEntry>,
    /// Catalog keys known when the selection was last reconciled, so a key a
    /// newer ax adds can be told apart from one the user never picked.
    #[serde(default)]
    seen: BTreeSet<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct LockEntry {
    version: String,
    /// Path under the policy folder → hash of the bytes ax wrote.
    files: BTreeMap<String, String>,
}

fn read_lock(target: &Target) -> LockFile {
    std::fs::read_to_string(target.lock_path())
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}

fn write_lock(target: &Target, lock: &LockFile) -> Result<(), String> {
    let path = target.lock_path();
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let text = serde_json::to_string_pretty(lock).map_err(|e| e.to_string())? + "\n";
    ax_utils::atomic_write(&path, text.as_bytes()).map_err(|e| e.to_string())
}

/// Serialises apply and reconcile of one target across processes (CLI, MCP
/// server, ax-admin). Held only while files change.
struct ApplyGuard(std::fs::File);

impl ApplyGuard {
    fn take(target: &Target) -> Result<Self, String> {
        use fs2::FileExt;
        let dir = target.ax_dir();
        std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        let path = dir.join(APPLY_LOCK_FILE);
        let file = std::fs::OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .open(&path)
            .map_err(|e| format!("{}: {e}", path.display()))?;
        file.lock_exclusive().map_err(|e| {
            format!(
                "another ax is changing skills and rules ({}): {e}",
                path.display()
            )
        })?;
        Ok(Self(file))
    }
}

impl Drop for ApplyGuard {
    fn drop(&mut self) {
        let _ = fs2::FileExt::unlock(&self.0);
    }
}

// ---------------------------------------------------------------------------
// State

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Activation {
    /// In the catalog, never selected.
    Available,
    Enabled,
    Disabled,
}

#[derive(Debug, Clone, Default)]
struct DiskState {
    /// The primary file is in the active policy folder.
    active: bool,
    /// A kept copy is in the inactive folder.
    inactive: bool,
    /// Every existing active file matches the template or what ax wrote.
    active_managed: bool,
    /// The kept copy differs from the template and from what ax wrote.
    inactive_modified: bool,
}

fn file_hash(path: &Path) -> Option<String> {
    std::fs::read(path)
        .ok()
        .map(|bytes| content_hash(&String::from_utf8_lossy(&bytes)))
}

/// The template as it was before P05 gave every bundled template a `group:`
/// frontmatter line (the only change to those bytes): a copy an older ax wrote
/// from it is still unchanged bundled content. `None` without such a line.
fn pre_group_body(body: &str) -> Option<String> {
    let rest = body.strip_prefix("---")?;
    let front_end = 3 + rest.find("\n---")?;
    let start = body[..front_end].find("\ngroup:")? + 1;
    let end = body[start..]
        .find('\n')
        .map_or(body.len(), |i| start + i + 1);
    Some(format!("{}{}", &body[..start], &body[end..]))
}

fn known_hashes(file: &ComponentFile, lock: Option<&LockEntry>) -> BTreeSet<String> {
    let mut known = BTreeSet::new();
    known.insert(content_hash(&file.body));
    known.insert(content_hash(&set_enabled_line(&file.body, false)));
    if let Some(previous) = pre_group_body(&file.body) {
        known.insert(content_hash(&set_enabled_line(&previous, false)));
        known.insert(content_hash(&previous));
    }
    if let Some(hash) = lock.and_then(|l| l.files.get(&file.rel)) {
        known.insert(hash.clone());
    }
    known
}

fn disk_state_with(target: &Target, c: &Component, lock: &LockFile) -> DiskState {
    let root = target.policy_root();
    let inactive = target.inactive_root();
    let entry = lock.components.get(&c.key);
    let primary = c.primary();
    let mut state = DiskState {
        active: root.join(&primary.rel).is_file(),
        inactive: inactive.join(&primary.rel).is_file(),
        active_managed: true,
        inactive_modified: false,
    };
    for file in &c.bodies {
        let known = known_hashes(file, entry);
        if let Some(hash) = file_hash(&root.join(&file.rel)) {
            if !known.contains(&hash) {
                state.active_managed = false;
            }
        }
        if let Some(hash) = file_hash(&inactive.join(&file.rel)) {
            if !known.contains(&hash) {
                state.inactive_modified = true;
            }
        }
    }
    state
}

fn disk_state(target: &Target, c: &Component) -> DiskState {
    disk_state_with(target, c, &read_lock(target))
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ComponentState {
    #[serde(flatten)]
    pub component: Component,
    pub state: Activation,
    /// The active file, or the kept copy, holds the user's changes.
    pub modified: bool,
    /// Enabled, but no file is there (the user deleted it).
    pub missing: bool,
    /// A file with this id that ax did not write is active while the
    /// selection does not enable it.
    pub conflict: bool,
    /// Added by an ax version after this selection was last applied.
    pub new: bool,
    /// Enabled components that need this one.
    pub required_by: Vec<String>,
    /// Where the active file is, when there is one.
    pub location: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Counts {
    pub rules_enabled: usize,
    pub rules_total: usize,
    pub skills_enabled: usize,
    pub skills_total: usize,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SeedingStatus {
    pub scope: SeedScope,
    pub profile: String,
    pub auto_enable_new: bool,
    pub config_path: String,
    pub components: Vec<ComponentState>,
    pub counts: Counts,
    /// Each group with how many of its components are enabled.
    pub groups: Vec<GroupState>,
    /// `internal` components this target no longer receives (it did not opt
    /// in) that are still on disk, in the lock or in the selection
    /// (P03-R05-F06). ax no longer manages them here: `disable` and
    /// [`remove_internal`] are the ways out.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub orphaned: Vec<OrphanState>,
}

/// One group of the catalog a target sees ([`GROUPS`]).
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GroupState {
    pub name: String,
    pub enabled: usize,
    pub total: usize,
}

/// The note every orphaned component carries.
pub const ORPHAN_NOTE: &str = "internal, no longer managed for this audience";

/// An `internal` component that a target without the opt-in still carries.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OrphanState {
    pub key: String,
    pub kind: ComponentKind,
    pub id: String,
    /// Always [`ORPHAN_NOTE`].
    pub note: &'static str,
    /// The selection's choice, if it holds one.
    pub selected: Option<bool>,
    /// A file is in the active policy folder.
    pub active: bool,
    /// A kept copy is in the inactive folder.
    pub inactive: bool,
    /// ax recorded the files it wrote (the lock): only then can
    /// [`remove_internal`] tell its own copy from the user's.
    pub managed: bool,
    /// An active file differs from what ax wrote, or the kept copy holds
    /// the user's changes. Such files are never removed.
    pub modified: bool,
    /// Where the active file is, when there is one.
    pub location: Option<String>,
}

/// `internal` components of the target's scope outside the catalog it sees
/// (empty for a target that opted in).
fn internal_outside(target: &Target) -> impl Iterator<Item = &'static Component> {
    let seen: BTreeSet<&str> = target_catalog(target)
        .iter()
        .map(|c| c.key.as_str())
        .collect();
    catalog_for(target.scope(), Audiences::WITH_INTERNAL)
        .iter()
        .filter(move |c| !seen.contains(c.key.as_str()))
}

/// The orphaned components of a target ([`SeedingStatus::orphaned`]).
pub fn orphaned(target: &Target) -> Vec<OrphanState> {
    let selection = read_selection(target).unwrap_or_default();
    orphaned_with(target, &selection, &read_lock(target))
}

fn orphaned_with(target: &Target, selection: &Selection, lock: &LockFile) -> Vec<OrphanState> {
    internal_outside(target)
        .filter_map(|c| {
            let disk = disk_state_with(target, c, lock);
            let selected = selection.get(&c.key);
            let managed = lock.components.contains_key(&c.key);
            if !disk.active && !disk.inactive && !managed && selected.is_none() {
                return None;
            }
            Some(OrphanState {
                key: c.key.clone(),
                kind: c.kind,
                id: c.id.clone(),
                note: ORPHAN_NOTE,
                selected,
                active: disk.active,
                inactive: disk.inactive,
                managed,
                modified: (disk.active && (!managed || !disk.active_managed))
                    || disk.inactive_modified,
                location: disk.active.then(|| {
                    target
                        .policy_root()
                        .join(&c.primary().rel)
                        .display()
                        .to_string()
                }),
            })
        })
        .collect()
}

pub fn status(target: &Target) -> Result<SeedingStatus, String> {
    let selection = ensure_selection(target)?;
    Ok(status_of(target, &selection))
}

fn status_of(target: &Target, selection: &Selection) -> SeedingStatus {
    let lock = read_lock(target);
    let enabled = selection.enabled_keys();
    let mut counts = Counts::default();
    let components: Vec<ComponentState> = target_catalog(target)
        .iter()
        .map(|c| {
            let disk = disk_state_with(target, c, &lock);
            let state = match selection.get(&c.key) {
                Some(true) => Activation::Enabled,
                Some(false) => Activation::Disabled,
                None => Activation::Available,
            };
            let on = state == Activation::Enabled;
            match c.kind {
                ComponentKind::Rule => {
                    counts.rules_total += 1;
                    counts.rules_enabled += usize::from(on);
                }
                ComponentKind::Skill => {
                    counts.skills_total += 1;
                    counts.skills_enabled += usize::from(on);
                }
            }
            let required_by = target_catalog(target)
                .iter()
                .filter(|o| enabled.contains(&o.key) && o.requires.contains(&c.key))
                .map(|o| o.key.clone())
                .collect();
            ComponentState {
                component: c.clone(),
                state,
                modified: (disk.active && !disk.active_managed) || disk.inactive_modified,
                missing: on && !disk.active && !disk.inactive,
                conflict: !on && disk.active && !disk.active_managed,
                new: state == Activation::Available
                    && !lock.seen.is_empty()
                    && !lock.seen.contains(&c.key),
                required_by,
                location: disk.active.then(|| {
                    target
                        .policy_root()
                        .join(&c.primary().rel)
                        .display()
                        .to_string()
                }),
            }
        })
        .collect();
    let groups = group_names(target.scope(), audiences(target))
        .into_iter()
        .map(|name| {
            let members = components.iter().filter(|c| c.component.category == name);
            GroupState {
                enabled: members
                    .clone()
                    .filter(|c| c.state == Activation::Enabled)
                    .count(),
                total: members.count(),
                name,
            }
        })
        .collect();
    SeedingStatus {
        scope: target.scope(),
        profile: selection.profile.clone(),
        auto_enable_new: selection.auto_enable_new,
        config_path: target.config_path().display().to_string(),
        components,
        counts,
        groups,
        orphaned: orphaned_with(target, selection, &lock),
    }
}

// ---------------------------------------------------------------------------
// Profiles

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Profile {
    Clean,
    Recommended,
    Full,
    Custom,
    Existing,
}

impl Profile {
    pub const ALL: [Profile; 5] = [
        Profile::Clean,
        Profile::Recommended,
        Profile::Full,
        Profile::Custom,
        Profile::Existing,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Clean => "clean",
            Self::Recommended => "recommended",
            Self::Full => "full",
            Self::Custom => "custom",
            Self::Existing => "existing",
        }
    }

    pub fn parse(raw: &str) -> Result<Self, String> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "clean" | "none" => Ok(Self::Clean),
            "recommended" => Ok(Self::Recommended),
            "full" | "all" => Ok(Self::Full),
            "custom" => Ok(Self::Custom),
            "existing" | "keep" => Ok(Self::Existing),
            other => Err(format!(
                "unknown profile '{other}': use clean, recommended, full, custom or existing"
            )),
        }
    }

    pub fn description(self) -> &'static str {
        match self {
            Self::Clean => "No optional skills or rules",
            Self::Recommended => "A maintained selection of recommended components",
            Self::Full => "All bundled skills and rules",
            Self::Custom => "Pick components one by one",
            Self::Existing => "Keep the current selection",
        }
    }
}

/// The enabled set a profile stands for in the customer catalog. Custom
/// and Existing start from what is enabled now.
pub fn profile_keys(profile: Profile, scope: SeedScope, current: &Selection) -> BTreeSet<String> {
    profile_keys_for(profile, scope, Audiences::CUSTOMER, current)
}

/// As [`profile_keys`], in the catalog `audiences` may see: `full` holds an
/// `internal` component only for a target that opted in.
pub fn profile_keys_for(
    profile: Profile,
    scope: SeedScope,
    audiences: Audiences,
    current: &Selection,
) -> BTreeSet<String> {
    let catalog = catalog_for(scope, audiences);
    match profile {
        Profile::Clean => BTreeSet::new(),
        Profile::Recommended => catalog
            .iter()
            .filter(|c| c.recommended)
            .map(|c| c.key.clone())
            .collect(),
        Profile::Full => catalog.iter().map(|c| c.key.clone()).collect(),
        Profile::Custom | Profile::Existing => current
            .enabled_keys()
            .into_iter()
            .filter(|k| find_for(scope, audiences, k).is_some())
            .collect(),
    }
}

// ---------------------------------------------------------------------------
// Plan

#[derive(Debug, Clone, Copy, Default)]
pub struct PlanOptions {
    /// Enable what a newly enabled component needs.
    pub with_deps: bool,
    /// Disable what needs a component that is being disabled.
    pub cascade: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Blocked {
    pub key: String,
    pub reason: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SeedingPlan {
    pub scope: SeedScope,
    pub profile: String,
    pub activate: Vec<String>,
    pub deactivate: Vec<String>,
    /// Enabled before and after.
    pub keep: Vec<String>,
    /// Pulled in by `with_deps`.
    pub added_dependencies: Vec<String>,
    /// Switched off by `cascade`.
    pub cascaded: Vec<String>,
    /// Problems that stop the apply. A plan with blocked entries writes nothing.
    pub blocked: Vec<Blocked>,
    /// The enabled set after the apply.
    pub enabled_after: Vec<String>,
    /// Orphaned `internal` components a disable names (P03-R05-F06): they
    /// are switched off like any other (an unchanged copy ax wrote is
    /// removed, a changed one moved to the inactive folder).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub retire_internal: Vec<String>,
}

impl SeedingPlan {
    pub fn is_noop(&self) -> bool {
        self.activate.is_empty() && self.deactivate.is_empty() && self.retire_internal.is_empty()
    }

    pub fn is_blocked(&self) -> bool {
        !self.blocked.is_empty()
    }
}

/// What applying `desired` (the full enabled set) would change. Unknown keys
/// are an error; dependency problems are `blocked` entries.
pub fn plan(
    target: &Target,
    desired: &BTreeSet<String>,
    profile: &str,
    options: PlanOptions,
) -> Result<SeedingPlan, String> {
    let scope = target.scope();
    let audiences = audiences(target);
    let find = |key: &str| find_for(scope, audiences, key);
    let unknown: Vec<&String> = desired
        .iter()
        .filter(|k| find(k.as_str()).is_none())
        .collect();
    if !unknown.is_empty() {
        return Err(format!(
            "not in the {} catalog: {}",
            scope.as_str(),
            unknown
                .iter()
                .map(|k| k.as_str())
                .collect::<Vec<_>>()
                .join(", ")
        ));
    }
    let current = ensure_selection(target)?;
    let before = current.enabled_keys();
    let mut want = desired.clone();
    let mut added = BTreeSet::new();
    let mut cascaded = BTreeSet::new();
    let mut blocked: BTreeMap<String, String> = BTreeMap::new();
    let cycles = dependency_cycles(scope, audiences);

    // Settle dependencies to a fixed point: each round either adds a needed
    // component (with_deps), drops a dependant (cascade), or blocks.
    loop {
        let mut changed = false;
        for key in want.clone() {
            let c = find(key.as_str()).expect("checked above");
            if cycles.contains(&key) {
                blocked.insert(key.clone(), "is part of a dependency cycle".into());
                continue;
            }
            for need in &c.requires {
                if want.contains(need) {
                    continue;
                }
                if find(need.as_str()).is_none() {
                    if !user_item_exists(target, need) {
                        blocked.insert(
                            key.clone(),
                            format!("needs {need}, which is neither bundled nor in this project"),
                        );
                    }
                    continue;
                }
                let newly_enabled = !before.contains(&key);
                if newly_enabled && options.with_deps {
                    want.insert(need.clone());
                    added.insert(need.clone());
                    changed = true;
                } else if !newly_enabled && options.cascade {
                    want.remove(&key);
                    cascaded.insert(key.clone());
                    changed = true;
                    break;
                } else if newly_enabled {
                    blocked.insert(
                        key.clone(),
                        format!("needs {need}; enable it too (or pass --with-deps)"),
                    );
                } else {
                    blocked.insert(
                        need.clone(),
                        format!(
                            "{key} needs it; disable {key} too (or pass --cascade), or keep it"
                        ),
                    );
                }
            }
        }
        if !changed {
            break;
        }
        blocked.clear();
    }

    // An enabled component whose files the user deleted is written again
    // when the request names it (`ax skills enable <id>`, a profile apply).
    let lock = read_lock(target);
    let mut activate: Vec<String> = want.difference(&before).cloned().collect();
    for key in want.intersection(&before) {
        let c = find(key.as_str()).expect("checked above");
        let disk = disk_state_with(target, c, &lock);
        if !disk.active && !disk.inactive {
            activate.push(key.clone());
        }
    }
    activate.sort();
    let deactivate: Vec<String> = before
        .difference(&want)
        .filter(|k| find(k.as_str()).is_some())
        .cloned()
        .collect();
    let keep: Vec<String> = want
        .intersection(&before)
        .filter(|k| !activate.contains(k))
        .cloned()
        .collect();
    Ok(SeedingPlan {
        scope,
        profile: profile.to_string(),
        activate,
        deactivate,
        keep,
        added_dependencies: added.into_iter().collect(),
        cascaded: cascaded.into_iter().collect(),
        blocked: blocked
            .into_iter()
            .map(|(key, reason)| Blocked { key, reason })
            .collect(),
        enabled_after: want.into_iter().collect(),
        retire_internal: Vec::new(),
    })
}

/// What a caller asks for, in the words of the CLI, MCP tool and ax-admin:
/// a profile or an exact set as the base, then ids switched on and off.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Request {
    pub profile: Option<String>,
    /// Exactly these keys (the picker's result, an import).
    pub select: Option<Vec<String>>,
    pub enable: Vec<String>,
    pub disable: Vec<String>,
    /// Enable every component of this kind (`rule`, `skill` or `all`).
    pub enable_all: Option<String>,
    /// Disable every component of this kind (`rule`, `skill` or `all`).
    pub disable_all: Option<String>,
    /// Enable every component of these groups ([`GROUPS`]), and what they
    /// need (as with `with_deps`).
    pub enable_groups: Vec<String>,
    /// Disable every component of these groups; a disable wins over an
    /// enable of the same component.
    pub disable_groups: Vec<String>,
    pub with_deps: bool,
    pub cascade: bool,
}

/// The plan for a request. Ids may be bare (`startup`) or keyed
/// (`skill:startup`); `kind` narrows bare ids (`ax skills enable`).
pub fn plan_request(
    target: &Target,
    request: &Request,
    kind: Option<ComponentKind>,
) -> Result<SeedingPlan, String> {
    let scope = target.scope();
    let audiences = audiences(target);
    let current = ensure_selection(target)?;
    let resolve = |ids: &[String]| -> Result<BTreeSet<String>, String> {
        ids.iter()
            .map(|id| resolve_key_for(scope, audiences, kind, id))
            .collect()
    };
    let profile = request.profile.as_deref().map(Profile::parse).transpose()?;
    let mut desired = match (&request.select, profile) {
        (Some(select), _) => resolve(select)?,
        (None, Some(p)) => profile_keys_for(p, scope, audiences, &current),
        (None, None) => current
            .enabled_keys()
            .into_iter()
            .filter(|k| find_for(scope, audiences, k).is_some())
            .collect(),
    };
    let every = |which: &str| -> Result<BTreeSet<String>, String> {
        let want = match which {
            "all" | "" => None,
            other => Some(
                ComponentKind::parse(other.trim_end_matches('s'))
                    .ok_or_else(|| format!("--all takes rule, skill or all, not '{other}'"))?,
            ),
        };
        let want = want.or(kind);
        Ok(catalog_for(scope, audiences)
            .iter()
            .filter(|c| want.is_none_or(|k| k == c.kind))
            .map(|c| c.key.clone())
            .collect())
    };
    let mut enable = resolve(&request.enable)?;
    // A disable may name an orphaned `internal` component (P03-R05-F06): the
    // target no longer sees it, but it can still switch it off.
    let mut retire = BTreeSet::new();
    let mut disable_ids = Vec::new();
    for id in &request.disable {
        match resolve_key_for(scope, audiences, kind, id) {
            Ok(key) => disable_ids.push(key),
            Err(err) => {
                let orphan = resolve_key_for(scope, Audiences::WITH_INTERNAL, kind, id)
                    .ok()
                    .filter(|key| internal_outside(target).any(|c| &c.key == key));
                match orphan {
                    Some(key) => {
                        retire.insert(key);
                    }
                    None => return Err(err),
                }
            }
        }
    }
    let mut disable: BTreeSet<String> = disable_ids.into_iter().collect();
    if let Some(which) = &request.enable_all {
        enable.extend(every(which)?);
    }
    if let Some(which) = &request.disable_all {
        disable.extend(every(which)?);
    }
    for group in &request.enable_groups {
        enable.extend(group_keys(scope, audiences, kind, group)?);
    }
    for group in &request.disable_groups {
        disable.extend(group_keys(scope, audiences, kind, group)?);
    }
    desired.extend(enable.iter().cloned());
    for key in &disable {
        desired.remove(key);
    }
    let label = match profile {
        Some(p) if request.select.is_none() && enable.is_empty() && disable.is_empty() => {
            p.as_str().to_string()
        }
        // An exact set that is a named profile keeps that name (an import of
        // a Recommended export stays Recommended).
        _ => [Profile::Clean, Profile::Recommended, Profile::Full]
            .into_iter()
            .find(|p| profile_keys_for(*p, scope, audiences, &current) == desired)
            .unwrap_or(Profile::Custom)
            .as_str()
            .to_string(),
    };
    let mut plan = plan(
        target,
        &desired,
        &label,
        PlanOptions {
            // A group switched on brings what its components need.
            with_deps: request.with_deps || !request.enable_groups.is_empty(),
            cascade: request.cascade,
        },
    )?;
    plan.retire_internal = retire.into_iter().collect();
    Ok(plan)
}

/// A rule or skill the user wrote themselves can satisfy a dependency.
fn user_item_exists(target: &Target, key: &str) -> bool {
    let Some((kind, id)) = split_key(key) else {
        return false;
    };
    let root = target.policy_root();
    match kind {
        ComponentKind::Rule => crate::paths::rule_file(&root.join("rules"), id).is_file(),
        ComponentKind::Skill => crate::paths::skill_file(&root.join("skills"), id).is_file(),
    }
}

/// Keys that sit on a dependency cycle within the catalog.
fn dependency_cycles(scope: SeedScope, audiences: Audiences) -> BTreeSet<String> {
    let graph: BTreeMap<&str, Vec<&str>> = catalog_for(scope, audiences)
        .iter()
        .map(|c| {
            (
                c.key.as_str(),
                c.requires.iter().map(String::as_str).collect(),
            )
        })
        .collect();
    cycles_in(&graph)
}

/// Nodes of `graph` (key → what it needs) that can reach themselves.
fn cycles_in(graph: &BTreeMap<&str, Vec<&str>>) -> BTreeSet<String> {
    let mut on_cycle = BTreeSet::new();
    for start in graph.keys() {
        let mut stack: Vec<&str> = graph.get(start).cloned().unwrap_or_default();
        let mut seen = BTreeSet::new();
        while let Some(node) = stack.pop() {
            if node == *start {
                on_cycle.insert(start.to_string());
                break;
            }
            if seen.insert(node) {
                stack.extend(graph.get(node).cloned().unwrap_or_default());
            }
        }
    }
    on_cycle
}

// ---------------------------------------------------------------------------
// Apply and reconcile

#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ApplyReport {
    /// Template files written.
    pub written: Vec<String>,
    /// Kept copies taken back from the inactive folder.
    pub restored: Vec<String>,
    /// Unchanged files ax wrote, brought up to the bundled template.
    pub upgraded: Vec<String>,
    /// Files ax had written, removed.
    pub removed: Vec<String>,
    /// Components with user changes, moved to the inactive folder.
    pub kept_inactive: Vec<String>,
    /// IDE links and copies removed with their skill.
    pub unlinked: Vec<String>,
    /// Enabled components left absent because the user deleted their file.
    pub missing: Vec<String>,
    pub warnings: Vec<String>,
}

impl ApplyReport {
    pub fn changed(&self) -> bool {
        !(self.written.is_empty()
            && self.restored.is_empty()
            && self.upgraded.is_empty()
            && self.removed.is_empty()
            && self.kept_inactive.is_empty()
            && self.unlinked.is_empty())
    }
}

/// Apply a plan: the selection is written first, then the files follow it.
/// A blocked plan changes nothing.
pub fn apply(target: &Target, plan: &SeedingPlan) -> Result<ApplyReport, String> {
    if plan.is_blocked() {
        return Err(format!(
            "nothing was changed: {}",
            plan.blocked
                .iter()
                .map(|b| format!("{} {}", b.key, b.reason))
                .collect::<Vec<_>>()
                .join("; ")
        ));
    }
    let _guard = ApplyGuard::take(target)?;
    let mut selection = ensure_selection(target)?;
    let at = now_ms();
    for key in &plan.activate {
        selection.set(key, true, at);
    }
    for key in plan
        .deactivate
        .iter()
        .chain(&plan.cascaded)
        .chain(&plan.retire_internal)
    {
        selection.set(key, false, at);
    }
    if !plan.profile.is_empty() {
        selection.profile = plan.profile.clone();
    }
    // The desired state is durable before any file changes.
    write_selection(target, &selection)?;
    let explicit: BTreeSet<String> = plan.activate.iter().cloned().collect();
    let mut report = reconcile_locked(target, &selection, &explicit, false)?;
    if !plan.retire_internal.is_empty() {
        retire_internal_locked(target, &plan.retire_internal, &mut report)?;
    }
    Ok(report)
}

/// Switch off orphaned `internal` components the way a disable switches off
/// any component: an unchanged copy ax wrote is removed, a changed one is
/// moved to the inactive folder (never deleted).
fn retire_internal_locked(
    target: &Target,
    keys: &[String],
    report: &mut ApplyReport,
) -> Result<(), String> {
    let mut lock = read_lock(target);
    for key in keys {
        let Some(c) = find_for(target.scope(), Audiences::WITH_INTERNAL, key) else {
            continue;
        };
        let disk = disk_state_with(target, c, &lock);
        // Without a lock record ax cannot prove the file is its own copy.
        let disk = DiskState {
            active_managed: disk.active_managed && lock.components.contains_key(key),
            ..disk
        };
        if let Err(err) = ensure_inactive(target, c, &disk, &mut lock, report) {
            report.warnings.push(format!("{key}: {err}"));
        }
    }
    write_lock(target, &lock)
}

/// What [`remove_internal`] did (or, as a dry run, would do).
#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OrphanRemoval {
    pub dry_run: bool,
    /// Files removed: unchanged copies ax wrote (their hash is the one the
    /// lock recorded, or the bundled template's).
    pub removed: Vec<String>,
    /// Files kept because they differ from what ax wrote, or ax has no lock
    /// record for them, and every other file of the same component (a skill
    /// bundle is removed whole or kept whole). Never removed.
    pub kept: Vec<String>,
    /// Components whose every ax-written file is gone; their lock and
    /// selection entries are dropped.
    pub released: Vec<String>,
    pub warnings: Vec<String>,
}

/// Remove the unchanged, ax-written copies of orphaned `internal`
/// components (P03-R05-F06). A file whose hash is not one ax wrote (the
/// lock) or the bundled template, or one ax has no lock record for, is
/// kept and reported; kept copies in the inactive folder are the user's and
/// are never touched. With `dry_run` nothing changes.
pub fn remove_internal(target: &Target, dry_run: bool) -> Result<OrphanRemoval, String> {
    let mut out = OrphanRemoval {
        dry_run,
        ..OrphanRemoval::default()
    };
    if !target.exists() {
        return Ok(out);
    }
    let _guard = if dry_run {
        None
    } else {
        Some(ApplyGuard::take(target)?)
    };
    let mut lock = read_lock(target);
    let mut selection = read_selection(target);
    let root = target.policy_root();
    let history = target.history_path();
    let orphans: Vec<&'static Component> = internal_outside(target).collect();
    for c in orphans {
        let entry = lock.components.get(&c.key).cloned();
        let (removable, kept) = whole_removal(&root, c, entry.as_ref());
        let mut kept_any = !kept.is_empty();
        let mut removed_any = false;
        out.kept
            .extend(kept.iter().map(|path| path.display().to_string()));
        for path in removable {
            if !dry_run {
                if let Err(e) = std::fs::remove_file(&path) {
                    kept_any = true;
                    out.warnings.push(format!("{}: {e}", path.display()));
                    continue;
                }
            }
            removed_any = true;
            out.removed.push(path.display().to_string());
        }
        if kept_any || (!removed_any && entry.is_none()) {
            continue;
        }
        out.released.push(c.key.clone());
        if dry_run {
            continue;
        }
        remove_empty_dirs(&root, &c.primary().rel);
        let mut mirror = ApplyReport::default();
        if let Err(err) = remove_mirror(target, c, &lock, &mut mirror) {
            out.warnings.push(format!("{}: {err}", c.key));
        }
        if removed_any {
            for (kind, id) in history_ids(target, c).into_iter().take(1) {
                let _ = crate::history::note_removed(&history, kind, &id);
            }
        }
        lock.components.remove(&c.key);
        if let Some(selection) = selection.as_mut() {
            selection.map_mut(c.kind).remove(&c.id);
        }
    }
    if !dry_run && !out.released.is_empty() {
        write_lock(target, &lock)?;
        if let Some(selection) = &selection {
            write_selection(target, selection)?;
        }
    }
    Ok(out)
}

/// Split the existing files of `c` under `root` into the ones ax may remove
/// and the ones it keeps. A component is removed whole or kept whole
/// (C01-F04): when any file differs from what ax wrote (the lock, or the
/// bundled template), or ax has no lock record, every file is kept, so a
/// skill bundle is never left half removed.
fn whole_removal(
    root: &Path,
    c: &Component,
    entry: Option<&LockEntry>,
) -> (Vec<PathBuf>, Vec<PathBuf>) {
    let mut ours = Vec::new();
    let mut theirs = Vec::new();
    for file in &c.bodies {
        let path = root.join(&file.rel);
        let Some(hash) = file_hash(&path) else {
            continue;
        };
        if entry.is_some() && known_hashes(file, entry).contains(&hash) {
            ours.push(path);
        } else {
            theirs.push(path);
        }
    }
    if theirs.is_empty() {
        (ours, theirs)
    } else {
        theirs.extend(ours);
        (Vec::new(), theirs)
    }
}

/// Make the files follow the saved selection. Never writes a component the
/// user deleted unless it is in `explicit` (an apply that enables it).
pub fn reconcile(target: &Target) -> Result<ApplyReport, String> {
    reconcile_with(target, false)
}

/// `reconcile`, and an enabled file from before the ownership lock whose
/// template carries a newer `seedVersion` is upgraded too (`ax upgrade`,
/// `ax sync --fix --force`). Files ax recorded in the lock are upgraded by
/// every reconcile when they are unchanged.
pub fn reconcile_upgrading(target: &Target) -> Result<ApplyReport, String> {
    reconcile_with(target, true)
}

fn reconcile_with(target: &Target, legacy_upgrade: bool) -> Result<ApplyReport, String> {
    if !target.exists() {
        return Ok(ApplyReport::default());
    }
    let _guard = ApplyGuard::take(target)?;
    let selection = ensure_selection(target)?;
    reconcile_locked(target, &selection, &BTreeSet::new(), legacy_upgrade)
}

fn reconcile_locked(
    target: &Target,
    selection: &Selection,
    explicit: &BTreeSet<String>,
    legacy_upgrade: bool,
) -> Result<ApplyReport, String> {
    let mut lock = read_lock(target);
    let events = crate::history::read_events(&target.history_path()).unwrap_or_default();
    let mut report = ApplyReport::default();
    for c in target_catalog(target) {
        let disk = disk_state_with(target, c, &lock);
        let result = match selection.get(&c.key) {
            Some(true) => ensure_active(
                target,
                c,
                &disk,
                explicit.contains(&c.key),
                legacy_upgrade,
                &events,
                &mut lock,
                &mut report,
            ),
            Some(false) => ensure_inactive(target, c, &disk, &mut lock, &mut report),
            // Never selected: a file of the user's with this id is theirs.
            None => Ok(()),
        };
        if let Err(err) = result {
            report.warnings.push(format!("{}: {err}", c.key));
        }
    }
    lock.seen = target_catalog(target)
        .iter()
        .map(|c| c.key.clone())
        .collect();
    write_lock(target, &lock)?;
    if matches!(target, Target::Project(_)) {
        prune_dangling_cursor_links(target, &mut report);
    }
    Ok(report)
}

#[allow(clippy::too_many_arguments)]
fn ensure_active(
    target: &Target,
    c: &Component,
    disk: &DiskState,
    explicit: bool,
    legacy_upgrade: bool,
    events: &[crate::history::PolicyEvent],
    lock: &mut LockFile,
    report: &mut ApplyReport,
) -> Result<(), String> {
    let root = target.policy_root();
    let history = target.history_path();
    if disk.active {
        let upgraded = upgrade_files(&root, c, lock.components.get(&c.key), legacy_upgrade)?;
        if upgraded {
            report.upgraded.push(c.key.clone());
        }
        if upgraded || disk.active_managed {
            record_lock(lock, c, &root);
        }
        ensure_mirror(target, c, report)?;
        return Ok(());
    }
    if disk.inactive {
        let inactive = target.inactive_root();
        for file in &c.bodies {
            let from = inactive.join(&file.rel);
            if !from.is_file() {
                continue;
            }
            let to = root.join(&file.rel);
            move_file(&from, &to)?;
            if file.rel == c.primary().rel {
                let text = std::fs::read_to_string(&to).map_err(|e| e.to_string())?;
                ax_utils::atomic_write(&to, set_enabled_line(&text, true).as_bytes())
                    .map_err(|e| e.to_string())?;
            }
        }
        remove_empty_dirs(&inactive, &c.primary().rel);
        for (kind, id) in history_ids(target, c).into_iter().take(1) {
            let _ = crate::history::note_restored(&history, kind, &id);
        }
        report.restored.push(c.key.clone());
        ensure_mirror(target, c, report)?;
        return Ok(());
    }
    if !explicit && history_removed(target, c, events) {
        report.missing.push(c.key.clone());
        return Ok(());
    }
    for file in &c.bodies {
        let dest = root.join(&file.rel);
        if dest.is_file() {
            continue;
        }
        if let Some(parent) = dest.parent() {
            std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        ax_utils::atomic_write(&dest, file.body.as_bytes()).map_err(|e| e.to_string())?;
    }
    record_lock(lock, c, &root);
    for (kind, id) in history_ids(target, c).into_iter().take(1) {
        let _ = crate::history::note_written(&history, kind, &id, explicit);
    }
    report.written.push(c.key.clone());
    ensure_mirror(target, c, report)?;
    Ok(())
}

/// Rewrite the files of an enabled component that ax wrote and nobody
/// changed since (hash recorded in the lock) when the bundled template is
/// newer. With `legacy`, a file from before the lock is upgraded when the
/// template carries a higher `seedVersion` (the old `--force` rule).
fn upgrade_files(
    root: &Path,
    c: &Component,
    entry: Option<&LockEntry>,
    legacy: bool,
) -> Result<bool, String> {
    let mut changed = false;
    for file in &c.bodies {
        let path = root.join(&file.rel);
        let Ok(existing) = std::fs::read_to_string(&path) else {
            continue;
        };
        let hash = content_hash(&existing);
        if hash == content_hash(&file.body) {
            continue;
        }
        let ours = entry.and_then(|e| e.files.get(&file.rel)) == Some(&hash)
            || pre_group_body(&file.body).is_some_and(|previous| content_hash(&previous) == hash);
        let legacy_due = legacy
            && entry.is_none()
            && crate::seed::seeded_content_needs_upgrade(&existing, &file.body);
        if ours || legacy_due {
            ax_utils::atomic_write(&path, file.body.as_bytes())
                .map_err(|e| format!("{}: {e}", path.display()))?;
            changed = true;
        }
    }
    Ok(changed)
}

fn ensure_inactive(
    target: &Target,
    c: &Component,
    disk: &DiskState,
    lock: &mut LockFile,
    report: &mut ApplyReport,
) -> Result<(), String> {
    remove_mirror(target, c, lock, report)?;
    let root = target.policy_root();
    // P03-C01-F04: the component goes whole or stays whole, as in
    // `whole_removal`. A bundle whose primary file is gone still has its
    // other files handled together, so no half bundle stays active.
    let any_active = c.bodies.iter().any(|file| root.join(&file.rel).is_file());
    if !disk.active && !any_active {
        lock.components.remove(&c.key);
        return Ok(());
    }
    let history = target.history_path();
    if disk.active_managed {
        // Every file is what ax wrote: it can be written again on activation.
        for file in &c.bodies {
            let path = root.join(&file.rel);
            if path.is_file() {
                std::fs::remove_file(&path).map_err(|e| format!("{}: {e}", path.display()))?;
            }
        }
        remove_empty_dirs(&root, &c.primary().rel);
        for (kind, id) in history_ids(target, c).into_iter().take(1) {
            let _ = crate::history::note_removed(&history, kind, &id);
        }
        lock.components.remove(&c.key);
        report.removed.push(c.key.clone());
        return Ok(());
    }
    // The user changed it: keep their version where it is never loaded as
    // active policy, marked disabled. Activation brings it back.
    let inactive = target.inactive_root();
    for file in &c.bodies {
        let from = root.join(&file.rel);
        if !from.is_file() {
            continue;
        }
        let to = inactive.join(&file.rel);
        if to.exists() {
            // An older kept copy: keep both, never overwrite the user's text.
            let stamp = format!("{}.{}", to.display(), now_ms());
            move_file(&to, Path::new(&stamp))?;
        }
        move_file(&from, &to)?;
        if file.rel == c.primary().rel {
            let text = std::fs::read_to_string(&to).map_err(|e| e.to_string())?;
            ax_utils::atomic_write(&to, set_enabled_line(&text, false).as_bytes())
                .map_err(|e| e.to_string())?;
        }
    }
    remove_empty_dirs(&root, &c.primary().rel);
    report.kept_inactive.push(c.key.clone());
    Ok(())
}

/// Record what ax wrote for `c`. Only a file whose bytes are ax's own (the
/// template, or what the lock already holds) is recorded with its current
/// hash; for a file the user changed the earlier record is kept, or none is
/// made (C01-F04), so a changed sibling of an upgraded file never counts as
/// ax's own and is never removed or overwritten later.
fn record_lock(lock: &mut LockFile, c: &Component, root: &Path) {
    let previous = lock.components.get(&c.key).cloned();
    let mut files = BTreeMap::new();
    for file in &c.bodies {
        let Some(hash) = file_hash(&root.join(&file.rel)) else {
            continue;
        };
        if known_hashes(file, previous.as_ref()).contains(&hash) {
            files.insert(file.rel.clone(), hash);
        } else if let Some(wrote) = previous.as_ref().and_then(|p| p.files.get(&file.rel)) {
            files.insert(file.rel.clone(), wrote.clone());
        }
    }
    lock.components.insert(
        c.key.clone(),
        LockEntry {
            version: c.version.clone(),
            files,
        },
    );
}

/// Machine skills are also copied into `~/.cursor/skills` when Cursor exists.
fn ensure_mirror(target: &Target, c: &Component, report: &mut ApplyReport) -> Result<(), String> {
    let Some(mirror) = target.skill_mirror() else {
        return Ok(());
    };
    if c.kind != ComponentKind::Skill
        || mirror
            .join(&c.id)
            .join(crate::paths::SKILL_FILENAME)
            .is_file()
    {
        return Ok(());
    }
    let root = target.policy_root();
    for file in &c.bodies {
        let rel = file.rel.strip_prefix("skills/").unwrap_or(&file.rel);
        let dest = mirror.join(rel);
        if dest.exists() {
            continue;
        }
        let src = root.join(&file.rel);
        let body = std::fs::read(&src).unwrap_or_else(|_| file.body.as_bytes().to_vec());
        if let Some(parent) = dest.parent() {
            std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        std::fs::write(&dest, body).map_err(|e| e.to_string())?;
    }
    let _ = report;
    Ok(())
}

fn remove_mirror(
    target: &Target,
    c: &Component,
    lock: &LockFile,
    report: &mut ApplyReport,
) -> Result<(), String> {
    let Some(mirror) = target.skill_mirror() else {
        return Ok(());
    };
    if c.kind != ComponentKind::Skill {
        return Ok(());
    }
    let dir = mirror.join(&c.id);
    if !dir.is_dir() {
        return Ok(());
    }
    let entry = lock.components.get(&c.key);
    let unchanged = c.bodies.iter().all(|file| {
        let rel = file.rel.strip_prefix("skills/").unwrap_or(&file.rel);
        file_hash(&mirror.join(rel)).is_none_or(|h| known_hashes(file, entry).contains(&h))
    });
    if unchanged {
        for file in &c.bodies {
            let rel = file.rel.strip_prefix("skills/").unwrap_or(&file.rel);
            let _ = std::fs::remove_file(mirror.join(rel));
        }
        remove_empty_dirs(
            &mirror,
            &format!("{}/{}", c.id, crate::paths::SKILL_FILENAME),
        );
        report.unlinked.push(dir.display().to_string());
    } else {
        let keep = target.inactive_root().join("cursor-skills").join(&c.id);
        if let Some(parent) = keep.parent() {
            std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        if !keep.exists() {
            move_file(&dir, &keep)?;
            report.unlinked.push(dir.display().to_string());
        }
    }
    Ok(())
}

/// `.cursor/skills/<name>` links into the policy folder that no longer
/// resolve (their skill was switched off) are removed. Real folders stay.
fn prune_dangling_cursor_links(target: &Target, report: &mut ApplyReport) {
    let Target::Project(root) = target else {
        return;
    };
    let dir = root.join(".cursor").join("skills");
    let Ok(entries) = std::fs::read_dir(&dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let is_link = path
            .symlink_metadata()
            .map(|m| m.file_type().is_symlink())
            .unwrap_or(false);
        if is_link && !path.exists() {
            #[cfg(windows)]
            let removed = std::fs::remove_dir(&path).or_else(|_| std::fs::remove_file(&path));
            #[cfg(not(windows))]
            let removed = std::fs::remove_file(&path);
            if removed.is_ok() {
                report.unlinked.push(path.display().to_string());
            }
        }
    }
}

fn move_file(from: &Path, to: &Path) -> Result<(), String> {
    if let Some(parent) = to.parent() {
        std::fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
    }
    if std::fs::rename(from, to).is_ok() {
        return Ok(());
    }
    // Another volume: copy, then remove the original.
    if from.is_dir() {
        for entry in walkdir::WalkDir::new(from).into_iter().flatten() {
            let rel = entry.path().strip_prefix(from).unwrap_or(entry.path());
            let dest = to.join(rel);
            if entry.file_type().is_dir() {
                std::fs::create_dir_all(&dest).map_err(|e| e.to_string())?;
            } else {
                std::fs::copy(entry.path(), &dest).map_err(|e| e.to_string())?;
            }
        }
        std::fs::remove_dir_all(from).map_err(|e| e.to_string())
    } else {
        std::fs::copy(from, to)
            .map_err(|e| format!("{} → {}: {e}", from.display(), to.display()))?;
        std::fs::remove_file(from).map_err(|e| format!("{}: {e}", from.display()))
    }
}

/// Remove the folders of `rel` under `root` that are now empty (a skill's
/// `references/` and its own folder). Never `root` itself or `rules/`.
fn remove_empty_dirs(root: &Path, rel: &str) {
    let Some(top) = rel
        .strip_prefix("skills/")
        .and_then(|r| r.split('/').next())
    else {
        return;
    };
    let dir = root.join("skills").join(top);
    if !dir.is_dir() {
        return;
    }
    let mut dirs: Vec<PathBuf> = walkdir::WalkDir::new(&dir)
        .into_iter()
        .flatten()
        .filter(|e| e.file_type().is_dir())
        .map(|e| e.into_path())
        .collect();
    dirs.sort_by_key(|d| std::cmp::Reverse(d.components().count()));
    for d in dirs {
        let _ = std::fs::remove_dir(d);
    }
}

/// Set or drop `enabled: false` in a file's frontmatter. `true` removes the
/// line (enabled is the default), so a restored file reads as before.
pub(crate) fn set_enabled_line(text: &str, enabled: bool) -> String {
    let Some(rest) = text.strip_prefix("---") else {
        return text.to_string();
    };
    let Some(end) = rest.find("\n---") else {
        return text.to_string();
    };
    let (front, tail) = rest.split_at(end);
    // Keep the file's own line endings: a CRLF file (a Windows checkout)
    // stays CRLF, so a restored file is byte-for-byte what it was.
    let crlf = front.contains("\r\n");
    let eol = if crlf { "\r\n" } else { "\n" };
    // `front` starts with the newline after the opening `---`.
    let mut lines: Vec<String> = front
        .split('\n')
        .map(|l| l.trim_end_matches('\r'))
        .filter(|l| !l.trim_start().starts_with("enabled:"))
        .map(str::to_string)
        .collect();
    if !enabled {
        let at = usize::from(lines.first().is_some_and(|l| l.is_empty()));
        lines.insert(at, "enabled: false".into());
    }
    let before_tail = if crlf { "\r" } else { "" };
    format!("---{}{before_tail}{tail}", lines.join(eol))
}

// ---------------------------------------------------------------------------
// Hooks for other writers of the same items

/// `ax policy enable/disable` and `ax_policy_manage set_enabled` change a
/// bundled component: keep the selection in step, so a later seed does not
/// undo the user's choice. Items outside the catalog are ignored.
pub fn note_user_choice(project_root: &Path, kind: ComponentKind, id: &str, enabled: bool) {
    set_choice(&Target::project(project_root), &key_of(kind, id), enabled);
}

/// Record one choice in a target's selection without touching files (the
/// caller already wrote or removed them). Keys outside the catalog are ignored.
pub fn set_choice(target: &Target, key: &str, enabled: bool) {
    if find_for(target.scope(), audiences(target), key).is_none() || !target.exists() {
        return;
    }
    if let Ok(mut selection) = ensure_selection(target) {
        if selection.get(key) != Some(enabled) {
            selection.set(key, enabled, now_ms());
            selection.profile = Profile::Custom.as_str().into();
            let _ = write_selection(target, &selection);
        }
    }
}

/// What `ax_skill("startup")` answers when the optional startup skill is not
/// enabled (SPEC D4). The IDE bootstrap files are core and name that call as a
/// fallback, so it must not fail on a clean project.
pub const STARTUP_CORE_NOTICE: &str = "\
# ax startup (core)

The optional `startup` skill is not enabled in this project; ax works without it.

1. Call `ax_preflight` once per turn, before other work. Apply the rules it returns.
2. For how code works, use `ax_explore` / `ax_node` before broad text searches.
3. Store durable decisions with `ax_remember`; look them up with `ax_recall`.

Optional skills and rules: `ax skills list`, `ax rules list`, `ax configure`.
";

/// The startup notice when `name` is `startup` and that skill is not active.
pub fn core_skill_notice(name: &str) -> Option<&'static str> {
    (name == "startup").then_some(STARTUP_CORE_NOTICE)
}

/// Whether a replicated rule or skill with this id must be left out because
/// the project switched the bundled component off (SPEC D9).
pub fn blocks_replica_item(project_root: &Path, kind: ComponentKind, id: &str) -> bool {
    let key = key_of(kind, id);
    if find_for(
        SeedScope::Project,
        audience::for_project(project_root),
        &key,
    )
    .is_none()
    {
        return false;
    }
    read_selection(&Target::project(project_root)).is_some_and(|s| s.get(&key) == Some(false))
}

// ---------------------------------------------------------------------------
// Export and import

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SelectionExport {
    pub format: String,
    pub schema_version: u32,
    pub scope: SeedScope,
    pub profile: String,
    /// Enabled rule ids.
    pub rules: Vec<String>,
    /// Enabled skill names.
    pub skills: Vec<String>,
    /// Explicitly disabled ids, kept so an import can tell them from never selected.
    #[serde(default)]
    pub disabled_rules: Vec<String>,
    #[serde(default)]
    pub disabled_skills: Vec<String>,
}

pub fn export(target: &Target) -> Result<SelectionExport, String> {
    let selection = ensure_selection(target)?;
    let pick = |map: &BTreeMap<String, Choice>, on: bool| -> Vec<String> {
        map.iter()
            .filter(|(_, c)| c.enabled == on)
            .map(|(id, _)| id.clone())
            .collect()
    };
    Ok(SelectionExport {
        format: EXPORT_FORMAT.into(),
        schema_version: SCHEMA_VERSION,
        scope: target.scope(),
        profile: selection.profile.clone(),
        rules: pick(&selection.rules, true),
        skills: pick(&selection.skills, true),
        disabled_rules: pick(&selection.rules, false),
        disabled_skills: pick(&selection.skills, false),
    })
}

/// The enabled set an export stands for, and the ids this ax does not know
/// (skipped with a warning, so an export from a newer ax still imports).
///
/// Ids resolve in the catalog the target sees ([`audiences`], P03-R05-F15):
/// an `internal` id imports into a target that opted in, and counts as
/// unknown elsewhere.
pub fn desired_from_export(
    target: &Target,
    export: &SelectionExport,
) -> Result<(BTreeSet<String>, Vec<String>), String> {
    let scope = target.scope();
    let audiences = audiences(target);
    if export.format != EXPORT_FORMAT {
        return Err(format!(
            "not an ax seeding export (format '{}')",
            export.format
        ));
    }
    if export.schema_version > SCHEMA_VERSION {
        return Err(format!(
            "export schema {} is newer than this ax understands ({SCHEMA_VERSION})",
            export.schema_version
        ));
    }
    let mut desired = BTreeSet::new();
    let mut unknown = Vec::new();
    for (kind, ids) in [
        (ComponentKind::Rule, &export.rules),
        (ComponentKind::Skill, &export.skills),
    ] {
        for id in ids {
            let key = key_of(kind, id);
            if find_for(scope, audiences, &key).is_some() {
                desired.insert(key);
            } else {
                unknown.push(key);
            }
        }
    }
    Ok((desired, unknown))
}

fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

// ---------------------------------------------------------------------------
// Database follow-up

/// Apply a plan to a project and bring the policy index in line once.
/// Files mode re-imports (rows whose file is gone are dropped); database mode
/// removes the rows of removed components and merges the rest.
pub async fn apply_and_index(
    pool: &sqlx::SqlitePool,
    project_root: &Path,
    plan: &SeedingPlan,
) -> Result<ApplyReport, String> {
    let target = Target::project(project_root);
    let report = apply(&target, plan)?;
    reindex(pool, project_root, &report).await?;
    Ok(report)
}

/// The index step of [`apply_and_index`], also used after [`reconcile`].
pub async fn reindex(
    pool: &sqlx::SqlitePool,
    project_root: &Path,
    report: &ApplyReport,
) -> Result<(), String> {
    use crate::config::PolicyStorage;
    use crate::index::{import_policy_from_files, ImportMode};
    match crate::config::load_policy_config(project_root).storage {
        PolicyStorage::Files => {
            import_policy_from_files(pool, project_root, ImportMode::Replace)
                .await
                .map_err(|e| e.to_string())?;
        }
        PolicyStorage::Database => {
            let store = crate::store::PolicyStore::new(pool.clone(), project_root.to_path_buf());
            for key in report.removed.iter().chain(&report.kept_inactive) {
                if let Some((kind, id)) = split_key(key) {
                    let _ = match kind {
                        ComponentKind::Rule => store.delete_rule(id).await,
                        ComponentKind::Skill => store.delete_skill(id).await,
                    };
                }
            }
            import_policy_from_files(pool, project_root, ImportMode::Merge)
                .await
                .map_err(|e| e.to_string())?;
        }
    }
    Ok(())
}

#[cfg(test)]
#[path = "seeding_tests.rs"]
mod tests;
