//! Full ship.toml parsing (remote + quality gate + sonar).

use std::collections::BTreeMap;
use std::path::Path;

use ax_quality::SonarConfig;
use serde::{Deserialize, Serialize};

use crate::config::RemoteConfig;

#[derive(Debug, Clone, Deserialize, Serialize, Default)]
pub struct ShipConfig {
    #[serde(default)]
    pub ship: ShipSection,
    #[serde(default)]
    pub quality_gate: QualityGateSection,
    #[serde(default)]
    pub remote: RemoteConfig,
    #[serde(default)]
    pub sonar: SonarConfig,
    #[serde(default)]
    pub ui: UiSection,
    #[serde(default)]
    pub auto_commit: AutoCommitSection,
    #[serde(default)]
    pub reviewers: BTreeMap<String, String>,
}

/// Opt-in Aider-style checkpointing around `ax ship --evaluate`. Disabled by
/// default — this is a deliberate automation feature, not a silent behavior
/// change. When enabled, uncommitted working-tree changes are committed
/// before the quality gate runs (so diff/TIA/Sonar see them as part of
/// history); on failure with `revert_on_fail`, that specific commit is undone
/// via `git reset --mixed` — never `--hard` — so file contents are never
/// discarded, only un-committed.
#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct AutoCommitSection {
    #[serde(default)]
    pub enabled: bool,
    #[serde(default = "default_auto_commit_message")]
    pub message: String,
    #[serde(default)]
    pub revert_on_fail: bool,
}

fn default_auto_commit_message() -> String {
    "ax: auto-checkpoint before quality gate".into()
}

impl Default for AutoCommitSection {
    fn default() -> Self {
        Self {
            enabled: false,
            message: default_auto_commit_message(),
            revert_on_fail: false,
        }
    }
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct ShipSection {
    #[serde(default = "default_branch")]
    pub target_branch: String,
    #[serde(default = "default_port")]
    pub web_port: u16,
    /// Relative path from workspace root to a single git repo (legacy — prefer `git_roots`).
    #[serde(default)]
    pub git_root: Option<String>,
    /// Git repos under this workspace (folder names). Auto-discovered when empty.
    #[serde(default)]
    pub git_roots: Vec<String>,
    /// Per-repo diff base branch overrides (folder name → branch). Falls back to smart detection.
    #[serde(default)]
    pub target_branches: BTreeMap<String, String>,
}

fn default_branch() -> String {
    "main".into()
}

fn default_port() -> u16 {
    7070
}

impl Default for ShipSection {
    fn default() -> Self {
        Self {
            target_branch: default_branch(),
            web_port: default_port(),
            git_root: None,
            git_roots: Vec::new(),
            target_branches: BTreeMap::new(),
        }
    }
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct QualityGateSection {
    #[serde(default = "default_steps")]
    pub steps: Vec<String>,
    #[serde(default)]
    pub tests: TestRunnerSection,
    /// `incremental` (sync dirty files) or `full` (re-index entire project).
    #[serde(default = "default_index_mode")]
    pub index_mode: String,
}

fn default_index_mode() -> String {
    "incremental".into()
}

fn default_steps() -> Vec<String> {
    vec![
        "index".into(),
        "tia".into(),
        "tests".into(),
        "sonar".into(),
        "policy".into(),
    ]
}

impl Default for QualityGateSection {
    fn default() -> Self {
        Self {
            steps: default_steps(),
            tests: TestRunnerSection::default(),
            index_mode: default_index_mode(),
        }
    }
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct TestRunnerSection {
    /// Command for tests no built-in runner claims. A `{filter}` argument is
    /// replaced by the impacted test names joined with `|`; without it the
    /// names are appended as separate arguments.
    #[serde(default = "default_runner")]
    pub runner: String,
    /// The impacted-test step is stopped (with its whole process group) when
    /// one runner takes longer than this. 0 means no limit.
    #[serde(default = "default_test_timeout_secs")]
    pub timeout_secs: u64,
}

fn default_runner() -> String {
    "cargo test".into()
}

fn default_test_timeout_secs() -> u64 {
    1800
}

impl Default for TestRunnerSection {
    fn default() -> Self {
        Self {
            runner: default_runner(),
            timeout_secs: default_test_timeout_secs(),
        }
    }
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct UiSection {
    /// Show the Savings page in the sidebar.
    #[serde(default = "default_show_savings", alias = "show_tokens")]
    pub show_savings: bool,
    /// Show the Agent terminal page in the sidebar.
    #[serde(default = "default_show_agent")]
    pub show_agent_terminal: bool,
    /// Emit inbound/outbound/enrichment MCP traces to stderr (Cursor Output).
    #[serde(default = "default_verbose_mcp")]
    pub verbose_mcp: bool,
    /// IANA timezone for Logging Date/time display (e.g. `Europe/Amsterdam`).
    /// Empty / `local` = browser local timezone in the Command Center UI.
    #[serde(default = "default_timezone")]
    pub timezone: String,
}

fn default_show_savings() -> bool {
    true
}

fn default_show_agent() -> bool {
    true
}

fn default_verbose_mcp() -> bool {
    true
}

fn default_timezone() -> String {
    String::new()
}

impl Default for UiSection {
    fn default() -> Self {
        Self {
            show_savings: true,
            show_agent_terminal: true,
            verbose_mcp: true,
            timezone: String::new(),
        }
    }
}

/// The ship settings of `project_root`, or defaults when there is no
/// `.ax/ship.toml`. A file that cannot be read or parsed is logged and gives
/// defaults; use [`try_load_ship_config`] to get that error instead.
pub fn load_ship_config(project_root: &Path) -> ShipConfig {
    try_load_ship_config(project_root).unwrap_or_else(|error| {
        tracing::warn!("{error}; using default ship settings");
        ShipConfig::default()
    })
}

/// Like [`load_ship_config`], but a `.ax/ship.toml` that cannot be read or
/// parsed is an error that names the file and the problem.
pub fn try_load_ship_config(project_root: &Path) -> Result<ShipConfig, String> {
    let path = crate::config::config_path(project_root);
    let mut config = match std::fs::read_to_string(&path) {
        Ok(text) => toml::from_str(&text)
            .map_err(|e| format!("Cannot parse {}: {}", path.display(), e.message()))?,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => ShipConfig::default(),
        Err(e) => return Err(format!("Cannot read {}: {e}", path.display())),
    };

    // Migrate legacy single git_root into git_roots when the list is empty.
    if config.ship.git_roots.is_empty() {
        if let Some(single) = config
            .ship
            .git_root
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            config.ship.git_roots = vec![single.to_string()];
        }
    }

    Ok(config)
}

/// Writes `config` to `.ax/ship.toml`. Refuses while the file on disk cannot be
/// read or parsed: the value to save was then built from defaults, and writing
/// it would replace the user's settings. Fix or remove the file first.
///
/// The existing file is edited in place: comments, commented-out sections and
/// the order of keys stay; only changed values are rewritten, keys the config
/// no longer has are removed and new keys are added. The write is atomic.
pub fn save_ship_config(project_root: &Path, config: &ShipConfig) -> Result<(), String> {
    if let Err(error) = try_load_ship_config(project_root) {
        return Err(format!(
            "{error}. Not saving ship settings over it; fix or remove the file first"
        ));
    }
    let ax_dir = project_root.join(".ax");
    std::fs::create_dir_all(&ax_dir).map_err(|e| e.to_string())?;
    let path = crate::config::config_path(project_root);
    let fresh = toml::to_string_pretty(config).map_err(|e| e.to_string())?;
    let text = match std::fs::read_to_string(&path) {
        Ok(existing) => merge_into_existing(&existing, &fresh)?,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => fresh + "\n",
        Err(e) => return Err(format!("Cannot read {}: {e}", path.display())),
    };
    ax_utils::atomic_write(&path, text.as_bytes()).map_err(|e| e.to_string())
}

/// The top-level tables [`ShipConfig`] owns. Other tables in the file (for
/// example `[retention]`, which ax-usage reads) are never removed on save.
const SHIP_CONFIG_SECTIONS: &[&str] = &[
    "ship",
    "quality_gate",
    "remote",
    "sonar",
    "ui",
    "auto_commit",
    "reviewers",
];

/// `existing` with the values of `fresh` (both TOML documents), keeping the
/// comments and layout of `existing`.
fn merge_into_existing(existing: &str, fresh: &str) -> Result<String, String> {
    let mut doc: toml_edit::DocumentMut = existing.parse().map_err(|e| format!("{e}"))?;
    let new: toml_edit::DocumentMut = fresh.parse().map_err(|e| format!("{e}"))?;
    merge_table(
        doc.as_table_mut(),
        new.as_table(),
        Some(SHIP_CONFIG_SECTIONS),
    );
    Ok(doc.to_string())
}

/// Merges `new` into `old`. A key of `old` that `new` lacks is removed, except
/// at the top level, where only the sections in `owned` may be removed.
fn merge_table(old: &mut toml_edit::Table, new: &toml_edit::Table, owned: Option<&[&str]>) {
    let stale: Vec<String> = old
        .iter()
        .filter(|(key, _)| !new.contains_key(key))
        .filter(|(key, _)| owned.is_none_or(|owned| owned.contains(key)))
        .map(|(key, _)| key.to_string())
        .collect();
    for key in stale {
        old.remove(&key);
    }
    for (key, new_item) in new.iter() {
        match (old.get_mut(key), new_item) {
            (Some(toml_edit::Item::Table(old_table)), toml_edit::Item::Table(new_table)) => {
                merge_table(old_table, new_table, None);
            }
            (Some(toml_edit::Item::Value(old_value)), toml_edit::Item::Value(new_value)) => {
                if !same_value(old_value, new_value) {
                    // Keep the comment that trails the old value.
                    let decor = old_value.decor().clone();
                    *old_value = new_value.clone();
                    *old_value.decor_mut() = decor;
                }
            }
            (Some(slot), _) => *slot = new_item.clone(),
            (None, _) => {
                old.insert(key, new_item.clone());
            }
        }
    }
}

/// Whether two values are equal, ignoring formatting and comments.
fn same_value(a: &toml_edit::Value, b: &toml_edit::Value) -> bool {
    let mut a = a.clone();
    let mut b = b.clone();
    a.decor_mut().clear();
    b.decor_mut().clear();
    let parse = |v: &toml_edit::Value| format!("v = {v}").parse::<toml::Table>().ok();
    match (parse(&a), parse(&b)) {
        (Some(x), Some(y)) => x == y,
        _ => a.to_string() == b.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn auto_commit_is_opt_in_by_default() {
        let config = ShipConfig::default();
        assert!(
            !config.auto_commit.enabled,
            "auto-commit must default to disabled"
        );
        assert!(!config.auto_commit.revert_on_fail);
        assert!(!config.auto_commit.message.is_empty());
    }

    #[test]
    fn auto_commit_survives_toml_round_trip() {
        let mut config = ShipConfig::default();
        config.auto_commit.enabled = true;
        config.auto_commit.revert_on_fail = true;
        config.auto_commit.message = "checkpoint!".into();

        let text = toml::to_string_pretty(&config).unwrap();
        let parsed: ShipConfig = toml::from_str(&text).unwrap();
        assert!(parsed.auto_commit.enabled);
        assert!(parsed.auto_commit.revert_on_fail);
        assert_eq!(parsed.auto_commit.message, "checkpoint!");
    }

    #[test]
    fn missing_auto_commit_section_in_older_toml_defaults_to_disabled() {
        // Simulates an existing ship.toml written before this feature existed.
        let text = "[ship]\ntarget_branch = \"main\"\n";
        let parsed: ShipConfig = toml::from_str(text).unwrap();
        assert!(!parsed.auto_commit.enabled);
    }

    #[test]
    fn missing_timezone_in_older_toml_defaults_to_empty_local() {
        let text = "[ui]\nverbose_mcp = true\n";
        let parsed: ShipConfig = toml::from_str(text).unwrap();
        assert!(parsed.ui.timezone.is_empty());
    }

    #[test]
    fn timezone_survives_toml_round_trip() {
        let mut config = ShipConfig::default();
        config.ui.timezone = "Europe/Amsterdam".into();
        let text = toml::to_string_pretty(&config).unwrap();
        let parsed: ShipConfig = toml::from_str(&text).unwrap();
        assert_eq!(parsed.ui.timezone, "Europe/Amsterdam");
    }

    const BROKEN: &str = "[ship]\nweb_port = \"7070\"\n\n[remote]\nprovider = \"github\"\n\n[sonar]\nenabled = true\n";

    #[test]
    fn a_ship_toml_that_does_not_parse_is_reported_and_never_overwritten() {
        let dir = tempfile::tempdir().unwrap();
        let path = crate::config::config_path(dir.path());
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, BROKEN).unwrap();

        let error = try_load_ship_config(dir.path()).unwrap_err();
        assert!(error.contains("ship.toml"), "{error}");

        // Callers that only need a value get the defaults ...
        let mut config = load_ship_config(dir.path());
        assert!(config.ship.git_roots.is_empty());
        // ... but saving them back would destroy the user's settings.
        config.ship.git_roots = vec!["repo-a".into()];
        let refused = save_ship_config(dir.path(), &config).unwrap_err();
        assert!(refused.contains("ship.toml"), "{refused}");
        assert_eq!(std::fs::read_to_string(&path).unwrap(), BROKEN);
    }

    #[test]
    fn a_valid_or_missing_ship_toml_loads_and_saves() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(
            try_load_ship_config(dir.path()).unwrap().ship.target_branch,
            ShipConfig::default().ship.target_branch
        );
        let mut config = ShipConfig::default();
        config.ship.git_roots = vec!["repo-a".into()];
        save_ship_config(dir.path(), &config).unwrap();
        let loaded = try_load_ship_config(dir.path()).unwrap();
        assert_eq!(loaded.ship.git_roots, vec!["repo-a".to_string()]);
        config.ship.git_roots.push("repo-b".into());
        save_ship_config(dir.path(), &config).unwrap();
        assert_eq!(load_ship_config(dir.path()).ship.git_roots.len(), 2);
    }

    #[test]
    fn saving_writes_map_entries_in_a_stable_sorted_order() {
        let dir = tempfile::tempdir().unwrap();
        let mut config = ShipConfig::default();
        for name in ["zed", "amy", "kim", "bob", "lee", "eve", "dan", "ian"] {
            config
                .reviewers
                .insert(format!("{name}@example.com"), format!("{name}-id"));
            config
                .ship
                .target_branches
                .insert(format!("repo-{name}"), "main".into());
        }
        save_ship_config(dir.path(), &config).unwrap();
        let path = crate::config::config_path(dir.path());
        let first = std::fs::read_to_string(&path).unwrap();
        let reviewer_lines: Vec<&str> = first
            .lines()
            .filter(|line| line.contains("@example.com"))
            .collect();
        let mut sorted = reviewer_lines.clone();
        sorted.sort();
        assert_eq!(reviewer_lines, sorted, "{first}");
        let reloaded = load_ship_config(dir.path());
        save_ship_config(dir.path(), &reloaded).unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), first);
    }

    #[test]
    fn saving_an_existing_file_keeps_its_entry_order_and_appends_new_entries() {
        let dir = tempfile::tempdir().unwrap();
        let path = crate::config::config_path(dir.path());
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(
            &path,
            "[reviewers]\n\"zed@example.com\" = \"zed-id\"\n\"kim@example.com\" = \"kim-id\"\n",
        )
        .unwrap();
        let mut config = load_ship_config(dir.path());
        config
            .reviewers
            .insert("amy@example.com".into(), "amy-id".into());
        save_ship_config(dir.path(), &config).unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        let order: Vec<&str> = text
            .lines()
            .filter_map(|line| line.split_once('@').map(|(name, _)| name.trim_matches('"')))
            .collect();
        assert_eq!(order, vec!["zed", "kim", "amy"], "{text}");
        let reloaded = load_ship_config(dir.path());
        save_ship_config(dir.path(), &reloaded).unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), text);
    }

    #[test]
    fn saving_keeps_the_comments_of_the_seeded_template() {
        let dir = tempfile::tempdir().unwrap();
        let ax_dir = dir.path().join(".ax");
        crate::seed_ship_config(&ax_dir, Some("demo")).unwrap();
        let mut config = load_ship_config(dir.path());
        config.ship.target_branch = "develop".into();
        config.ui.timezone = "Europe/Amsterdam".into();
        save_ship_config(dir.path(), &config).unwrap();
        let text = std::fs::read_to_string(crate::config::config_path(dir.path())).unwrap();
        assert!(text.contains("# ax Command Center configuration"), "{text}");
        assert!(text.contains("# [remote.github]"), "{text}");
        assert!(text.contains("# incremental | full"), "{text}");
        assert!(text.contains("# Map git blame emails"), "{text}");
        let loaded = load_ship_config(dir.path());
        assert_eq!(loaded.ship.target_branch, "develop");
        assert_eq!(loaded.ui.timezone, "Europe/Amsterdam");
        assert_eq!(loaded.sonar.project_key, config.sonar.project_key);
    }

    #[test]
    fn saving_removes_keys_the_config_no_longer_has() {
        let dir = tempfile::tempdir().unwrap();
        let path = crate::config::config_path(dir.path());
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(
            &path,
            "# keep me\n[ship]\ntarget_branch = \"main\"\n\n[reviewers]\n\"a@example.com\" = \"a\"\n",
        )
        .unwrap();
        let mut config = load_ship_config(dir.path());
        config.reviewers.clear();
        config.reviewers.insert("b@example.com".into(), "b".into());
        save_ship_config(dir.path(), &config).unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.starts_with("# keep me"), "{text}");
        assert!(!text.contains("a@example.com"), "{text}");
        let loaded = load_ship_config(dir.path());
        assert_eq!(
            loaded.reviewers.get("b@example.com").map(String::as_str),
            Some("b")
        );
        assert_eq!(loaded.reviewers.len(), 1);
    }

    #[test]
    fn saving_keeps_sections_that_other_parts_of_ax_read() {
        let dir = tempfile::tempdir().unwrap();
        let path = crate::config::config_path(dir.path());
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(
            &path,
            "[ship]\ntarget_branch = \"main\"\n\n[retention]\nactivity_days = 90\n",
        )
        .unwrap();
        let mut config = load_ship_config(dir.path());
        config.ship.target_branch = "develop".into();
        save_ship_config(dir.path(), &config).unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.contains("[retention]\nactivity_days = 90"), "{text}");
        assert!(text.contains("target_branch = \"develop\""), "{text}");
    }

    #[test]
    fn the_list_of_ship_config_sections_matches_the_struct() {
        let text = toml::to_string(&ShipConfig::default()).unwrap();
        let table: toml::Table = toml::from_str(&text).unwrap();
        for key in table.keys() {
            assert!(SHIP_CONFIG_SECTIONS.contains(&key.as_str()), "{key}");
        }
        assert_eq!(table.len(), SHIP_CONFIG_SECTIONS.len());
    }
}
