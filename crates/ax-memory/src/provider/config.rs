//! Activation of memory providers (P02.G, ADR-007, ADR-008).
//!
//! The `"memoryProviders"` key of `~/.ax/config.json` (machine) and
//! `<project root>/ax.json` (project), camelCase, with `schemaVersion`:
//!
//! ```json
//! {
//!   "memoryProviders": {
//!     "schemaVersion": 1,
//!     "enabled": true,
//!     "providers": { "lexical": true, "semantic": true, "structural": true,
//!                    "hybrid": true, "learned": false },
//!     "order": ["hybrid", "lexical"],
//!     "timeoutMs": 250,
//!     "maxConcurrency": 4,
//!     "breaker": { "failures": 3, "cooldownMs": 1000 },
//!     "allowExternal": false
//!   }
//! }
//! ```
//!
//! Rules:
//! - The whole layer is opt-in (`enabled` defaults to false).
//! - The machine decides; the project may only restrict. A project may set
//!   `enabled: false`, switch a provider off, drop or reorder kinds the
//!   machine order lists, shorten `timeoutMs`, lower `maxConcurrency`, lower
//!   `breaker.failures` (open sooner) and lengthen `breaker.cooldownMs`. Any
//!   other change of a key is an escalation: that key keeps the machine value
//!   and a warning names it. `allowExternal` comes from the machine only.
//! - Unknown keys are ignored. A key of the wrong type or out of range keeps
//!   its previous value and adds a warning.
//! - A file that cannot be used (malformed JSON, unreadable, a non-object
//!   `memoryProviders`, a `schemaVersion` this build does not read) fails
//!   closed: the result is the defaults (layer off) plus a warning, so a
//!   broken project file can never lift a restriction it meant to impose.
//!   Nothing panics.
//!
//! Project authority (ADR-008, finding P02-R05-F02): the
//! [`ProjectRef`](super::ProjectRef) in a
//! [`ProviderQuery`] is only the caller's *claim*. The authority is a
//! [`ResolvedProject`], which the server builds from its own project table
//! for the project it is about to serve (the pool it will pass to the
//! providers), never from caller input. [`permit`] refuses a query whose
//! claim disagrees with the resolved project (`invalid`), derives the
//! activation key from the resolved project only (the replication project id
//! when one exists, otherwise the canonical root; see
//! [`ResolvedProject::activation_key`]) and authorises only a caller whose
//! scope holds exactly that key. Nothing is trimmed, and an empty or
//! whitespace-padded key is refused, so a caller scoped by path does not
//! reach a project that has a replication id. The verified
//! replication-id/path mapping that fills a `ResolvedProject` lives on the
//! server side and is wired in P12; this module only consumes its result.

use std::path::Path;

use serde_json::{Map, Value};

use super::{BreakerSettings, ProviderError, ProviderKind, ProviderQuery};

/// The JSON key in both files.
pub const CONFIG_KEY: &str = "memoryProviders";
/// The configuration version this build reads.
pub const CONFIG_SCHEMA_VERSION: u32 = 1;

/// Longest per-call deadline the loader accepts.
pub(crate) const MAX_TIMEOUT_MS: u64 = 60_000;
/// Highest `maxConcurrency` the loader accepts; the executor clamps to it too.
pub(crate) const MAX_CONCURRENCY: usize = 64;
const MAX_BREAKER_FAILURES: u32 = 1_000;
const MAX_COOLDOWN_SETTING_MS: u64 = 3_600_000;

/// Which provider kinds may run.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ProviderSwitches {
    pub lexical: bool,
    pub semantic: bool,
    pub structural: bool,
    pub hybrid: bool,
    /// Learned memory is advisory and off unless the machine turns it on.
    pub learned: bool,
}

impl Default for ProviderSwitches {
    fn default() -> Self {
        Self {
            lexical: true,
            semantic: true,
            structural: true,
            hybrid: true,
            learned: false,
        }
    }
}

impl ProviderSwitches {
    pub fn get(&self, kind: ProviderKind) -> bool {
        match kind {
            ProviderKind::Lexical => self.lexical,
            ProviderKind::Semantic => self.semantic,
            ProviderKind::Structural => self.structural,
            ProviderKind::Hybrid => self.hybrid,
            ProviderKind::Learned => self.learned,
        }
    }

    pub fn set(&mut self, kind: ProviderKind, on: bool) {
        match kind {
            ProviderKind::Lexical => self.lexical = on,
            ProviderKind::Semantic => self.semantic = on,
            ProviderKind::Structural => self.structural = on,
            ProviderKind::Hybrid => self.hybrid = on,
            ProviderKind::Learned => self.learned = on,
        }
    }
}

/// The resolved `memoryProviders` configuration.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MemoryProvidersConfig {
    pub schema_version: u32,
    /// The whole provider layer. Off by default.
    pub enabled: bool,
    pub providers: ProviderSwitches,
    /// Preference order; the executor tries kinds in this order only.
    pub order: Vec<ProviderKind>,
    /// Per-call deadline, including the wait for a concurrency permit.
    pub timeout_ms: u64,
    /// Concurrent provider calls per executor.
    pub max_concurrency: usize,
    pub breaker: BreakerSettings,
    /// Whether providers marked external may run. Machine only.
    pub allow_external: bool,
}

impl Default for MemoryProvidersConfig {
    fn default() -> Self {
        Self {
            schema_version: CONFIG_SCHEMA_VERSION,
            enabled: false,
            providers: ProviderSwitches::default(),
            order: vec![ProviderKind::Hybrid, ProviderKind::Lexical],
            timeout_ms: 250,
            max_concurrency: 4,
            breaker: BreakerSettings::default(),
            allow_external: false,
        }
    }
}

impl MemoryProvidersConfig {
    /// Whether `kind` may run: the layer is on and the kind is switched on.
    pub fn kind_enabled(&self, kind: ProviderKind) -> bool {
        self.enabled && self.providers.get(kind)
    }
}

/// A configuration and what was ignored on the way.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct LoadedConfig {
    pub config: MemoryProvidersConfig,
    pub warnings: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Layer {
    Machine,
    Project,
}

impl Layer {
    fn label(self) -> &'static str {
        match self {
            Layer::Machine => "config.json",
            Layer::Project => "ax.json",
        }
    }
}

/// One unusable file: the defaults, plus the reason.
fn fail_closed(mut warnings: Vec<String>, warning: String) -> LoadedConfig {
    warnings.push(warning);
    LoadedConfig {
        config: MemoryProvidersConfig::default(),
        warnings,
    }
}

fn escalation(layer: Layer, key: &str, warnings: &mut Vec<String>) {
    warnings.push(format!(
        "{}: {CONFIG_KEY}.{key} would widen what the machine allows; ignored",
        layer.label()
    ));
}

fn bad_value(layer: Layer, key: &str, expected: &str, warnings: &mut Vec<String>) {
    warnings.push(format!(
        "{}: {CONFIG_KEY}.{key} must be {expected}; ignored",
        layer.label()
    ));
}

fn read_bool(
    object: &Map<String, Value>,
    name: &str,
    path: &str,
    layer: Layer,
    warnings: &mut Vec<String>,
) -> Option<bool> {
    let value = object.get(name)?;
    match value.as_bool() {
        Some(flag) => Some(flag),
        None => {
            bad_value(layer, path, "true or false", warnings);
            None
        }
    }
}

fn read_u64(
    object: &Map<String, Value>,
    name: &str,
    path: &str,
    range: (u64, u64),
    layer: Layer,
    warnings: &mut Vec<String>,
) -> Option<u64> {
    let value = object.get(name)?;
    match value.as_u64() {
        Some(number) if (range.0..=range.1).contains(&number) => Some(number),
        _ => {
            let expected = format!("an integer from {} to {}", range.0, range.1);
            bad_value(layer, path, &expected, warnings);
            None
        }
    }
}

/// Whether `inner` keeps only kinds of `outer` (in any order).
fn within(inner: &[ProviderKind], outer: &[ProviderKind]) -> bool {
    inner.iter().all(|kind| outer.contains(kind))
}

/// Apply one file's `memoryProviders` object on top of `base`. Returns an
/// error string when the file as a whole is unusable.
fn apply(
    base: &MemoryProvidersConfig,
    value: &Value,
    layer: Layer,
    warnings: &mut Vec<String>,
) -> Result<MemoryProvidersConfig, String> {
    let Some(root) = value.as_object() else {
        return Err(format!(
            "{}: {CONFIG_KEY} is not an object; provider layer off",
            layer.label()
        ));
    };
    if let Some(version) = root.get("schemaVersion") {
        if version.as_u64() != Some(u64::from(CONFIG_SCHEMA_VERSION)) {
            return Err(format!(
                "{}: {CONFIG_KEY}.schemaVersion {version} is not a version this build reads \
                 ({CONFIG_SCHEMA_VERSION}); provider layer off",
                layer.label()
            ));
        }
    }
    let mut config = base.clone();
    let project = layer == Layer::Project;

    if let Some(enabled) = read_bool(root, "enabled", "enabled", layer, warnings) {
        if project && enabled && !base.enabled {
            escalation(layer, "enabled", warnings);
        } else {
            config.enabled = enabled;
        }
    }

    if let Some(providers) = root.get("providers") {
        match providers.as_object() {
            Some(providers) => {
                for kind in ProviderKind::ALL {
                    let path = format!("providers.{}", kind.as_str());
                    let Some(on) = read_bool(providers, kind.as_str(), &path, layer, warnings)
                    else {
                        continue;
                    };
                    if project && on && !base.providers.get(kind) {
                        escalation(layer, &path, warnings);
                    } else {
                        config.providers.set(kind, on);
                    }
                }
            }
            None => bad_value(layer, "providers", "an object", warnings),
        }
    }

    if let Some(order) = root.get("order") {
        let parsed: Option<Vec<ProviderKind>> = order.as_array().and_then(|items| {
            items
                .iter()
                .map(|item| item.as_str().and_then(ProviderKind::from_name))
                .collect()
        });
        match parsed {
            Some(mut kinds) => {
                // Keep the first mention of a kind.
                let mut seen = Vec::new();
                kinds.retain(|kind| {
                    let first = !seen.contains(kind);
                    seen.push(*kind);
                    first
                });
                if project && !within(&kinds, &base.order) {
                    escalation(layer, "order", warnings);
                } else {
                    config.order = kinds;
                }
            }
            None => bad_value(
                layer,
                "order",
                "an array of provider kinds (lexical, semantic, structural, hybrid, learned)",
                warnings,
            ),
        }
    }

    if let Some(timeout) = read_u64(
        root,
        "timeoutMs",
        "timeoutMs",
        (1, MAX_TIMEOUT_MS),
        layer,
        warnings,
    ) {
        if project && timeout > base.timeout_ms {
            escalation(layer, "timeoutMs", warnings);
        } else {
            config.timeout_ms = timeout;
        }
    }

    if let Some(limit) = read_u64(
        root,
        "maxConcurrency",
        "maxConcurrency",
        (1, MAX_CONCURRENCY as u64),
        layer,
        warnings,
    ) {
        let limit = usize::try_from(limit).unwrap_or(MAX_CONCURRENCY);
        if project && limit > base.max_concurrency {
            escalation(layer, "maxConcurrency", warnings);
        } else {
            config.max_concurrency = limit;
        }
    }

    if let Some(breaker) = root.get("breaker") {
        match breaker.as_object() {
            Some(breaker) => {
                if let Some(failures) = read_u64(
                    breaker,
                    "failures",
                    "breaker.failures",
                    (1, u64::from(MAX_BREAKER_FAILURES)),
                    layer,
                    warnings,
                ) {
                    let failures = u32::try_from(failures).unwrap_or(MAX_BREAKER_FAILURES);
                    if project && failures > base.breaker.failures {
                        escalation(layer, "breaker.failures", warnings);
                    } else {
                        config.breaker.failures = failures;
                    }
                }
                if let Some(cooldown) = read_u64(
                    breaker,
                    "cooldownMs",
                    "breaker.cooldownMs",
                    (1, MAX_COOLDOWN_SETTING_MS),
                    layer,
                    warnings,
                ) {
                    if project && cooldown < base.breaker.cooldown_ms {
                        escalation(layer, "breaker.cooldownMs", warnings);
                    } else {
                        config.breaker.cooldown_ms = cooldown;
                    }
                }
            }
            None => bad_value(layer, "breaker", "an object", warnings),
        }
    }

    if let Some(allow) = read_bool(root, "allowExternal", "allowExternal", layer, warnings) {
        if project && allow && !base.allow_external {
            escalation(layer, "allowExternal", warnings);
        } else {
            config.allow_external = allow;
        }
    }

    Ok(config)
}

/// Combine the machine's `memoryProviders` value with the project's. Pure;
/// `load` reads the files and calls this.
pub fn resolve(machine: Option<&Value>, project: Option<&Value>) -> LoadedConfig {
    let mut warnings = Vec::new();
    let defaults = MemoryProvidersConfig::default();
    let base = match machine {
        Some(value) => match apply(&defaults, value, Layer::Machine, &mut warnings) {
            Ok(config) => config,
            Err(warning) => return fail_closed(warnings, warning),
        },
        None => defaults,
    };
    let config = match project {
        Some(value) => match apply(&base, value, Layer::Project, &mut warnings) {
            Ok(config) => config,
            Err(warning) => return fail_closed(warnings, warning),
        },
        None => base,
    };
    LoadedConfig { config, warnings }
}

/// The `memoryProviders` value of one file. A missing file or key is `None`.
fn read_key(path: &Path, label: &str) -> Result<Option<Value>, String> {
    let text = match std::fs::read_to_string(path) {
        Ok(text) => text,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(_) => return Err(format!("{label}: could not be read; provider layer off")),
    };
    let mut value: Value = serde_json::from_str(&text)
        .map_err(|_| format!("{label}: is not valid JSON; provider layer off"))?;
    if !value.is_object() {
        return Err(format!("{label}: is not a JSON object; provider layer off"));
    }
    Ok(value.get_mut(CONFIG_KEY).map(Value::take))
}

/// Read `user_config` (the machine's `~/.ax/config.json`, if any) and
/// `<project_root>/ax.json`, then [`resolve`] them. Reads only; never creates
/// a file or a directory, and never panics on bad input.
pub fn load(user_config: Option<&Path>, project_root: &Path) -> LoadedConfig {
    let machine = match user_config.map(|path| read_key(path, Layer::Machine.label())) {
        Some(Ok(value)) => value,
        Some(Err(warning)) => return fail_closed(Vec::new(), warning),
        None => None,
    };
    let project = match read_key(&project_root.join("ax.json"), Layer::Project.label()) {
        Ok(value) => value,
        Err(warning) => return fail_closed(Vec::new(), warning),
    };
    resolve(machine.as_ref(), project.as_ref())
}

/// The project a request is served for, as the **server** resolved it from
/// its own project table (ADR-008). Construct it only from server state,
/// never from a query, header or other caller input: it is the authority
/// [`permit`] decides on, while [`ProjectRef`](super::ProjectRef) in a query
/// is only a claim.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedProject {
    /// The replication project id, when the project has one.
    pub replication_id: Option<String>,
    /// The canonical local root of the project.
    pub canonical_root: String,
}

impl ResolvedProject {
    /// The key the project is activated and authorised by (ADR-008): the
    /// replication project id when the project has one, else the canonical
    /// root. Nothing is trimmed: `None` when that key is empty or carries
    /// leading or trailing whitespace, which [`permit`] refuses as `invalid`.
    pub fn activation_key(&self) -> Option<&str> {
        let key = self
            .replication_id
            .as_deref()
            .unwrap_or(self.canonical_root.as_str());
        if key.is_empty() || key.trim() != key {
            None
        } else {
            Some(key)
        }
    }
}

/// What a caller may read.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CallerScope {
    /// Activation keys ([`ResolvedProject::activation_key`]) of the projects
    /// the caller may read. Compared exactly; entries are not trimmed.
    pub project_ids: Vec<String>,
    pub may_read_memory: bool,
}

/// Permission hook: may `caller` run `query` against `resolved`, the project
/// the server resolved for this request?
///
/// - `unauthorised` when the caller lacks the memory-read permission.
/// - `invalid` when the query's project claim disagrees with `resolved` (an
///   id that is present and differs from the replication id, or an alias
///   that is present and differs from the canonical root), or when the
///   resolved key is empty or whitespace-padded. A query without a claim is
///   judged on `resolved` alone.
/// - `unauthorised` when the caller's scope does not hold exactly the
///   resolved activation key.
pub fn permit(
    query: &ProviderQuery,
    resolved: &ResolvedProject,
    caller: &CallerScope,
) -> Result<(), ProviderError> {
    if !caller.may_read_memory {
        return Err(ProviderError::Unauthorised {
            reason: "caller may not read memory".into(),
        });
    }
    let claim = &query.project;
    if let Some(id) = claim.id.as_deref() {
        if resolved.replication_id.as_deref() != Some(id) {
            return Err(ProviderError::Invalid {
                reason: "query project id does not match the resolved project".into(),
            });
        }
    }
    if let Some(alias) = claim.root_alias.as_deref() {
        if alias != resolved.canonical_root {
            return Err(ProviderError::Invalid {
                reason: "query project root does not match the resolved project".into(),
            });
        }
    }
    let Some(key) = resolved.activation_key() else {
        return Err(ProviderError::Invalid {
            reason: "resolved project has no usable activation key".into(),
        });
    };
    if caller.project_ids.iter().any(|id| id == key) {
        Ok(())
    } else {
        Err(ProviderError::Unauthorised {
            reason: "project is outside the caller's scope".into(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::provider::ProjectRef;
    use serde_json::json;

    fn has_warning(loaded: &LoadedConfig, needle: &str) -> bool {
        loaded
            .warnings
            .iter()
            .any(|warning| warning.contains(needle))
    }

    #[test]
    fn defaults_when_nothing_is_configured() {
        let loaded = resolve(None, None);
        let config = &loaded.config;
        assert!(loaded.warnings.is_empty());
        assert!(!config.enabled);
        assert!(config.providers.lexical);
        assert!(config.providers.semantic);
        assert!(config.providers.structural);
        assert!(config.providers.hybrid);
        assert!(!config.providers.learned);
        assert_eq!(
            config.order,
            vec![ProviderKind::Hybrid, ProviderKind::Lexical]
        );
        assert_eq!(config.timeout_ms, 250);
        assert_eq!(config.max_concurrency, 4);
        assert_eq!(config.breaker.failures, 3);
        assert_eq!(config.breaker.cooldown_ms, 1_000);
        assert!(!config.allow_external);
        assert!(!config.kind_enabled(ProviderKind::Hybrid));
    }

    #[test]
    fn machine_sets_values_and_unknown_keys_are_ignored() {
        let machine = json!({
            "schemaVersion": 1,
            "enabled": true,
            "providers": { "learned": true, "semantic": false, "future": true },
            "order": ["lexical", "hybrid", "lexical"],
            "timeoutMs": 500,
            "maxConcurrency": 8,
            "breaker": { "failures": 5, "cooldownMs": 2000 },
            "allowExternal": true,
            "somethingNew": { "x": 1 }
        });
        let loaded = resolve(Some(&machine), None);
        assert!(loaded.warnings.is_empty(), "{:?}", loaded.warnings);
        let config = loaded.config;
        assert!(config.enabled);
        assert!(config.providers.learned);
        assert!(!config.providers.semantic);
        assert_eq!(
            config.order,
            vec![ProviderKind::Lexical, ProviderKind::Hybrid]
        );
        assert_eq!(config.timeout_ms, 500);
        assert_eq!(config.max_concurrency, 8);
        assert_eq!(config.breaker.failures, 5);
        assert_eq!(config.breaker.cooldown_ms, 2_000);
        assert!(config.allow_external);
    }

    #[test]
    fn project_may_restrict() {
        let machine = json!({ "enabled": true, "maxConcurrency": 4 });
        let project = json!({
            "providers": { "semantic": false },
            "order": ["lexical"],
            "timeoutMs": 100,
            "maxConcurrency": 2,
            "breaker": { "failures": 1, "cooldownMs": 5000 },
            "allowExternal": false
        });
        let loaded = resolve(Some(&machine), Some(&project));
        assert!(loaded.warnings.is_empty(), "{:?}", loaded.warnings);
        let config = loaded.config;
        assert!(config.enabled);
        assert!(!config.providers.semantic);
        assert_eq!(config.order, vec![ProviderKind::Lexical]);
        assert_eq!(config.timeout_ms, 100);
        assert_eq!(config.max_concurrency, 2);
        assert_eq!(config.breaker.failures, 1);
        assert_eq!(config.breaker.cooldown_ms, 5_000);

        let off = resolve(Some(&machine), Some(&json!({ "enabled": false })));
        assert!(!off.config.enabled);
        assert!(off.warnings.is_empty());
    }

    #[test]
    fn project_escalation_is_ignored_per_key_with_a_warning() {
        let machine = json!({
            "enabled": true,
            "providers": { "structural": false },
            "order": ["hybrid", "lexical"]
        });
        let project = json!({
            "providers": { "structural": true, "learned": true, "lexical": false },
            "order": ["semantic", "hybrid"],
            "timeoutMs": 1000,
            "maxConcurrency": 16,
            "breaker": { "failures": 10, "cooldownMs": 10 }
        });
        let loaded = resolve(Some(&machine), Some(&project));
        let config = &loaded.config;
        // Restrictions in the same file still apply.
        assert!(!config.providers.lexical);
        // Escalations keep the machine value.
        assert!(!config.providers.structural);
        assert!(!config.providers.learned);
        assert_eq!(
            config.order,
            vec![ProviderKind::Hybrid, ProviderKind::Lexical]
        );
        assert_eq!(config.timeout_ms, 250);
        assert_eq!(config.max_concurrency, 4);
        assert_eq!(config.breaker.failures, 3);
        assert_eq!(config.breaker.cooldown_ms, 1_000);
        for key in [
            "providers.structural",
            "providers.learned",
            "order",
            "timeoutMs",
            "maxConcurrency",
            "breaker.failures",
            "breaker.cooldownMs",
        ] {
            assert!(has_warning(&loaded, key), "{key}: {:?}", loaded.warnings);
        }

        let enable = resolve(None, Some(&json!({ "enabled": true })));
        assert!(!enable.config.enabled);
        assert!(has_warning(&enable, "enabled"));
    }

    #[test]
    fn allow_external_comes_from_the_machine_only() {
        let project = json!({ "allowExternal": true });
        let loaded = resolve(Some(&json!({ "enabled": true })), Some(&project));
        assert!(!loaded.config.allow_external);
        assert!(has_warning(&loaded, "allowExternal"));

        let machine = json!({ "enabled": true, "allowExternal": true });
        let loaded = resolve(Some(&machine), Some(&json!({ "allowExternal": false })));
        assert!(!loaded.config.allow_external);
        assert!(loaded.warnings.is_empty());
    }

    #[test]
    fn wrong_types_keep_the_previous_value_with_a_warning() {
        let machine = json!({
            "enabled": "yes",
            "timeoutMs": 0,
            "order": ["hybrid", "telepathic"],
            "breaker": 3
        });
        let loaded = resolve(Some(&machine), None);
        assert_eq!(loaded.config, MemoryProvidersConfig::default());
        for key in ["enabled", "timeoutMs", "order", "breaker"] {
            assert!(has_warning(&loaded, key), "{key}: {:?}", loaded.warnings);
        }
    }

    #[test]
    fn unreadable_versions_fail_closed() {
        let machine = json!({ "enabled": true });
        let newer = json!({ "schemaVersion": 2, "providers": { "semantic": false } });
        let loaded = resolve(Some(&machine), Some(&newer));
        assert_eq!(loaded.config, MemoryProvidersConfig::default());
        assert!(has_warning(&loaded, "schemaVersion"));

        let loaded = resolve(Some(&json!({ "schemaVersion": 9, "enabled": true })), None);
        assert!(!loaded.config.enabled);
        assert!(has_warning(&loaded, "schemaVersion"));

        let loaded = resolve(Some(&json!(true)), None);
        assert!(!loaded.config.enabled);
        assert!(has_warning(&loaded, "not an object"));
    }

    #[test]
    fn load_reads_both_files_and_survives_malformed_json() {
        let dir = tempfile::tempdir().unwrap();
        let machine = dir.path().join("config.json");
        let root = dir.path().join("project");
        std::fs::create_dir_all(&root).unwrap();

        // Neither file exists.
        let loaded = load(Some(&machine), &root);
        assert_eq!(loaded, LoadedConfig::default());

        std::fs::write(
            &machine,
            r#"{ "other": 1, "memoryProviders": { "enabled": true, "timeoutMs": 400 } }"#,
        )
        .unwrap();
        std::fs::write(
            root.join("ax.json"),
            r#"{ "memoryProviders": { "timeoutMs": 300 } }"#,
        )
        .unwrap();
        let loaded = load(Some(&machine), &root);
        assert!(loaded.warnings.is_empty(), "{:?}", loaded.warnings);
        assert!(loaded.config.enabled);
        assert_eq!(loaded.config.timeout_ms, 300);

        std::fs::write(root.join("ax.json"), "{ not json").unwrap();
        let loaded = load(Some(&machine), &root);
        assert_eq!(loaded.config, MemoryProvidersConfig::default());
        assert!(has_warning(&loaded, "not valid JSON"));

        std::fs::write(&machine, "[1, 2").unwrap();
        std::fs::remove_file(root.join("ax.json")).unwrap();
        let loaded = load(Some(&machine), &root);
        assert_eq!(loaded.config, MemoryProvidersConfig::default());
        assert!(has_warning(&loaded, "config.json"));

        // No machine file at all.
        let loaded = load(None, &root);
        assert_eq!(loaded, LoadedConfig::default());
    }

    fn resolved(id: Option<&str>, root: &str) -> ResolvedProject {
        ResolvedProject {
            replication_id: id.map(str::to_string),
            canonical_root: root.into(),
        }
    }

    fn scope(keys: &[&str]) -> CallerScope {
        CallerScope {
            project_ids: keys.iter().map(|key| key.to_string()).collect(),
            may_read_memory: true,
        }
    }

    fn claiming(id: Option<&str>, alias: Option<&str>) -> ProviderQuery {
        let mut query = ProviderQuery::new("retry", 5);
        query.project = ProjectRef {
            id: id.map(str::to_string),
            root_alias: alias.map(str::to_string),
        };
        query
    }

    #[test]
    fn activation_key_prefers_the_replication_id_and_is_never_trimmed() {
        assert_eq!(
            resolved(Some("proj-1"), "/work/app").activation_key(),
            Some("proj-1")
        );
        assert_eq!(
            resolved(None, "/work/app").activation_key(),
            Some("/work/app")
        );
        // A present replication id wins even when it is unusable: no fallback.
        assert_eq!(resolved(Some(""), "/work/app").activation_key(), None);
        assert_eq!(resolved(Some("  "), "/work/app").activation_key(), None);
        assert_eq!(
            resolved(Some(" proj-1"), "/work/app").activation_key(),
            None
        );
        assert_eq!(resolved(None, "/work/app ").activation_key(), None);
        assert_eq!(resolved(None, "").activation_key(), None);
    }

    #[test]
    fn permit_refuses_foreign_projects_and_missing_permission() {
        let project = resolved(Some("proj-a"), "/work/a");
        let query = claiming(Some("proj-a"), Some("/work/a"));
        assert_eq!(permit(&query, &project, &scope(&["proj-a"])), Ok(()));

        // The path of a project with a replication id is not its key.
        let foreign = scope(&["proj-b", "/work/a"]);
        assert_eq!(
            permit(&query, &project, &foreign).unwrap_err().code(),
            "unauthorised"
        );

        let no_read = CallerScope {
            project_ids: vec!["proj-a".into()],
            may_read_memory: false,
        };
        assert_eq!(
            permit(&query, &project, &no_read).unwrap_err().code(),
            "unauthorised"
        );

        // No claim at all: judged on the resolved project alone.
        let anonymous = ProviderQuery::new("retry", 5);
        assert_eq!(permit(&anonymous, &project, &scope(&["proj-a"])), Ok(()));
        assert_eq!(
            permit(&anonymous, &project, &scope(&["/work/a"]))
                .unwrap_err()
                .code(),
            "unauthorised"
        );

        // A project without a replication id is keyed by its canonical root.
        let local = resolved(None, "/work/c");
        let query = claiming(None, Some("/work/c"));
        assert_eq!(permit(&query, &local, &scope(&["/work/c"])), Ok(()));
    }

    /// P02-R05-F02: omitting the id from the claim no longer falls back to
    /// the alias; the key comes from the resolved project.
    #[test]
    fn alias_only_claim_cannot_escape_to_a_project_with_a_replication_id() {
        let project = resolved(Some("proj-b"), "/work/b");
        let alias_only = claiming(None, Some("/work/b"));
        assert_eq!(
            permit(&alias_only, &project, &scope(&["/work/b"]))
                .unwrap_err()
                .code(),
            "unauthorised"
        );
        assert_eq!(permit(&alias_only, &project, &scope(&["proj-b"])), Ok(()));
    }

    /// P02-R05-F02: keys and scope entries are compared exactly.
    #[test]
    fn whitespace_padded_keys_are_refused() {
        let project = resolved(Some("proj-a"), "/work/a");
        let query = claiming(Some("proj-a"), None);
        for padded in [" proj-a", "proj-a ", "\tproj-a\n"] {
            assert_eq!(
                permit(&query, &project, &scope(&[padded]))
                    .unwrap_err()
                    .code(),
                "unauthorised",
                "{padded:?}"
            );
        }

        let padded_project = resolved(Some("proj-a "), "/work/a");
        let query = claiming(None, Some("/work/a"));
        for keys in [&["proj-a "][..], &["proj-a"][..]] {
            assert_eq!(
                permit(&query, &padded_project, &scope(keys))
                    .unwrap_err()
                    .code(),
                "invalid",
                "{keys:?}"
            );
        }

        let empty = resolved(None, "");
        assert_eq!(
            permit(&ProviderQuery::new("retry", 5), &empty, &scope(&[""]))
                .unwrap_err()
                .code(),
            "invalid"
        );
    }

    /// P02-R05-F02: a claim that disagrees with the resolved project is
    /// `invalid`, whatever the caller's scope holds.
    #[test]
    fn mismatching_project_claim_is_invalid() {
        let project = resolved(Some("proj-a"), "/work/a");
        let everything = scope(&["proj-a", "proj-b", "/work/a", "/work/b"]);
        for query in [
            claiming(Some("proj-b"), None),
            claiming(Some("proj-b"), Some("/work/a")),
            claiming(Some("proj-a"), Some("/work/b")),
            claiming(None, Some("/work/b")),
            claiming(Some(" proj-a"), None),
            claiming(None, Some("/work/a/")),
            claiming(Some(""), None),
        ] {
            assert_eq!(
                permit(&query, &project, &everything).unwrap_err().code(),
                "invalid",
                "{:?}",
                query.project
            );
        }
        // An id claim for a project that has no replication id disagrees too.
        let local = resolved(None, "/work/c");
        assert_eq!(
            permit(
                &claiming(Some("proj-c"), None),
                &local,
                &scope(&["proj-c", "/work/c"])
            )
            .unwrap_err()
            .code(),
            "invalid"
        );
    }
}
