//! The canonical agent definition and the partial shapes that override it.

use serde::{Deserialize, Deserializer, Serialize};
use sha2::Digest;
use std::collections::{BTreeMap, BTreeSet};

/// Where a definition is stored: the machine store or one project's store.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Scope {
    Global,
    Project,
}

impl std::fmt::Display for Scope {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Scope::Global => "global",
            Scope::Project => "project",
        })
    }
}

/// An agent runs; a template only serves as a parent.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum AgentKind {
    #[default]
    Agent,
    Template,
}

impl AgentKind {
    /// The name stored in the `kind` column.
    pub fn as_str(self) -> &'static str {
        match self {
            AgentKind::Agent => "agent",
            AgentKind::Template => "template",
        }
    }
}

/// How a list in a layer combines with the same list below it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ListMode {
    #[default]
    Replace,
    Append,
}

/// Ordered from the least to the most access.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Filesystem {
    #[default]
    None,
    Read,
    Write,
}

/// Network access, from none to any host.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Network {
    #[default]
    None,
    Allowlist(BTreeSet<String>),
    Any,
}

/// A runtime to use when the preferred one cannot run the agent.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Fallback {
    pub vendor: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
}

/// The tool allowlist and denylist a layer sets.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ToolsPatch {
    /// Absent: no allowlist is declared at this layer.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub allow: Option<BTreeSet<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub deny: Option<BTreeSet<String>>,
}

/// Which memory vault a selector reads.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum MemoryScope {
    Project,
    Global,
}

/// Which memories an agent receives as context.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct MemorySelector {
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub scopes: BTreeSet<MemoryScope>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tags: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_items: Option<u32>,
}

/// The permissions a layer sets; an absent field inherits.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PermissionsPatch {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub filesystem: Option<Filesystem>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub network: Option<Network>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub git_commit: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub git_push: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub git_branches: Option<BTreeSet<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub deploy: Option<bool>,
}

/// A limit field has three states: absent (inherit), `null` (no limit), or a number.
pub type LimitPatch<T> = Option<Option<T>>;

fn limit<'de, T, D>(deserializer: D) -> Result<LimitPatch<T>, D::Error>
where
    T: Deserialize<'de>,
    D: Deserializer<'de>,
{
    Option::<T>::deserialize(deserializer).map(Some)
}

/// The spending limits a layer sets; see [`LimitPatch`].
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct BudgetPatch {
    #[serde(
        default,
        deserialize_with = "limit",
        skip_serializing_if = "Option::is_none"
    )]
    pub max_cost_usd: LimitPatch<f64>,
    #[serde(
        default,
        deserialize_with = "limit",
        skip_serializing_if = "Option::is_none"
    )]
    pub max_input_tokens: LimitPatch<u64>,
    #[serde(
        default,
        deserialize_with = "limit",
        skip_serializing_if = "Option::is_none"
    )]
    pub max_output_tokens: LimitPatch<u64>,
    #[serde(
        default,
        deserialize_with = "limit",
        skip_serializing_if = "Option::is_none"
    )]
    pub max_duration_secs: LimitPatch<u64>,
    #[serde(
        default,
        deserialize_with = "limit",
        skip_serializing_if = "Option::is_none"
    )]
    pub max_turns: LimitPatch<u64>,
}

/// The execution limits a layer sets.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ExecutionPolicyPatch {
    #[serde(
        default,
        deserialize_with = "limit",
        skip_serializing_if = "Option::is_none"
    )]
    pub timeout_secs: LimitPatch<u64>,
    #[serde(
        default,
        deserialize_with = "limit",
        skip_serializing_if = "Option::is_none"
    )]
    pub max_retries: LimitPatch<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub requires_approval: Option<bool>,
    /// Keep the run's Git worktree when it ends. Without it a worktree is
    /// removed, unless the run failed and left changes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub keep_worktree: Option<bool>,
    /// Variables of the parent environment the run asks for. Each needs the
    /// grant `env:<NAME>` (SPEC-05 X16).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub env: Option<BTreeSet<String>>,
}

/// Tags, an owner and free key-value pairs. Not inherited.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Metadata {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tags: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub owner: Option<String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub extra: BTreeMap<String, String>,
}

impl Metadata {
    fn is_empty(&self) -> bool {
        self == &Metadata::default()
    }
}

/// Every field a layer may set. A project override is exactly this shape.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Patch {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub instructions: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub vendor: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fallbacks: Option<Vec<Fallback>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tools: Option<ToolsPatch>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub skills: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rules: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub specs: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub plans: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub memory: Option<MemorySelector>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub permissions: Option<PermissionsPatch>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub budget: Option<BudgetPatch>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub execution_policy: Option<ExecutionPolicyPatch>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub list_mode: BTreeMap<String, ListMode>,
}

/// What a vendor override may set. Any other key is refused when parsed.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct VendorOverride {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub instructions: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tools: Option<ToolsPatch>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub permissions: Option<PermissionsPatch>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub budget: Option<BudgetPatch>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub execution_policy: Option<ExecutionPolicyPatch>,
}

impl VendorOverride {
    /// This override as a layer.
    pub fn patch(&self) -> Patch {
        Patch {
            model: self.model.clone(),
            instructions: self.instructions.clone(),
            tools: self.tools.clone(),
            permissions: self.permissions.clone(),
            budget: self.budget.clone(),
            execution_policy: self.execution_policy.clone(),
            ..Patch::default()
        }
    }
}

/// What an operator accepted for one agent (SPEC-05 X15). The only value:
/// the control may go unenforced, or (for `env:<NAME>`, `git`, `deploy`) the
/// agent may have what it names.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Grant {
    UnenforcedAccepted,
}

/// How much project context a run gets, and whether it may run without
/// (SPEC-05 X19). Not inherited.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ContextSettings {
    /// Token budget of the context; 8,000 when unset.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_tokens: Option<u32>,
    /// Fail the run when its context cannot be built.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub required: Option<bool>,
    /// Add what the preflight engine matches by the task text. Off when
    /// unset: a run receives what the agent names and the team's
    /// always-apply rules (SPEC-08 C1).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub matching: Option<bool>,
}

/// The context budget of a run whose agent sets none.
pub const DEFAULT_CONTEXT_TOKENS: u32 = 8_000;

/// The grant keys besides `env:<NAME>`.
pub const GRANT_KEYS: [&str; 6] = [
    "network",
    "filesystem",
    "git",
    "deploy",
    "tools",
    "fs-destructive",
];

/// One revision of an agent as it is stored: identity plus the layer it contributes.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AgentDefinition {
    pub id: String,
    pub name: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub description: String,
    #[serde(default)]
    pub kind: AgentKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub instructions: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub vendor: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fallbacks: Option<Vec<Fallback>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tools: Option<ToolsPatch>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub skills: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rules: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub specs: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub plans: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub memory: Option<MemorySelector>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub permissions: Option<PermissionsPatch>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub budget: Option<BudgetPatch>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub execution_policy: Option<ExecutionPolicyPatch>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub vendor_overrides: BTreeMap<String, VendorOverride>,
    #[serde(default, skip_serializing_if = "Metadata::is_empty")]
    pub metadata: Metadata,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub list_mode: BTreeMap<String, ListMode>,
    /// Set and changed by an operator only; never inherited, never exported.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub grants: BTreeMap<String, Grant>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub context: Option<ContextSettings>,
}

impl AgentDefinition {
    /// The layer this definition contributes when it is merged over its parent.
    pub fn patch(&self) -> Patch {
        Patch {
            instructions: self.instructions.clone(),
            vendor: self.vendor.clone(),
            model: self.model.clone(),
            fallbacks: self.fallbacks.clone(),
            tools: self.tools.clone(),
            skills: self.skills.clone(),
            rules: self.rules.clone(),
            specs: self.specs.clone(),
            plans: self.plans.clone(),
            memory: self.memory.clone(),
            permissions: self.permissions.clone(),
            budget: self.budget.clone(),
            execution_policy: self.execution_policy.clone(),
            list_mode: self.list_mode.clone(),
        }
    }
}

/// Parse a definition from JSON. An unknown field is an error that names it.
pub fn parse_definition(json: &str) -> crate::Result<AgentDefinition> {
    serde_json::from_str(json).map_err(|error| {
        let text = error.to_string();
        // An unknown key is named with the section it is in (SPEC-08 C5),
        // so `colour` inside `permissions` reads `permissions.colour`.
        let named = serde_json::from_str::<serde_json::Value>(json)
            .ok()
            .and_then(|value| unknown_key_path(&text, &value))
            .map(|(key, path)| text.replacen(&format!("`{key}`"), &format!("`{path}`"), 1));
        crate::Error::Invalid(named.unwrap_or(text))
    })
}

/// The dotted path of the key an `unknown field` error names, when that key
/// occurs once in `value`.
fn unknown_key_path(error: &str, value: &serde_json::Value) -> Option<(String, String)> {
    let key = error
        .strip_prefix("unknown field `")?
        .split('`')
        .next()?
        .to_string();
    fn walk(value: &serde_json::Value, key: &str, at: &str, found: &mut Vec<String>) {
        match value {
            serde_json::Value::Object(map) => {
                for (name, inner) in map {
                    let path = if at.is_empty() {
                        name.clone()
                    } else {
                        format!("{at}.{name}")
                    };
                    if name == key {
                        found.push(path.clone());
                    }
                    walk(inner, key, &path, found);
                }
            }
            serde_json::Value::Array(items) => {
                for (index, inner) in items.iter().enumerate() {
                    walk(inner, key, &format!("{at}[{index}]"), found);
                }
            }
            _ => {}
        }
    }
    let mut found = Vec::new();
    walk(value, &key, "", &mut found);
    match found.as_slice() {
        [path] => Some((key, path.clone())),
        _ => None,
    }
}

fn sort_keys(value: serde_json::Value) -> serde_json::Value {
    match value {
        serde_json::Value::Object(map) => {
            let sorted: BTreeMap<String, serde_json::Value> = map
                .into_iter()
                .map(|(key, value)| (key, sort_keys(value)))
                .collect();
            serde_json::Value::Object(sorted.into_iter().collect())
        }
        serde_json::Value::Array(items) => {
            serde_json::Value::Array(items.into_iter().map(sort_keys).collect())
        }
        other => other,
    }
}

/// JSON with object keys in sorted order at every depth.
pub fn canonical_json<T: Serialize>(value: &T) -> crate::Result<String> {
    let value =
        serde_json::to_value(value).map_err(|error| crate::Error::Invalid(error.to_string()))?;
    Ok(sort_keys(value).to_string())
}

/// SHA-256 over the canonical JSON, as 64 lowercase hex characters.
pub fn content_hash(canonical: &str) -> String {
    sha2::Sha256::digest(canonical.as_bytes())
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

/// What a save expects to find stored (SPEC-07 U4).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Expect {
    /// Create or change, whatever is stored.
    #[default]
    Any,
    /// Create only: a taken id is refused with `exists`.
    New,
    /// Change only this stored version: another version is refused with `conflict`.
    Version(i64),
}

impl Expect {
    /// Checks the stored version (`None`: nothing stored) of `kind` `id`.
    pub fn check(self, kind: &str, id: &str, stored: Option<i64>) -> crate::Result<()> {
        match (self, stored) {
            (Expect::Any, _) | (Expect::New, None) => Ok(()),
            (Expect::New, Some(_)) => Err(crate::Error::Exists {
                kind: kind.into(),
                id: id.into(),
            }),
            (Expect::Version(_), None) => Err(crate::Error::MissingReference {
                kind: kind.into(),
                id: id.into(),
            }),
            (Expect::Version(based_on), Some(current)) if current != based_on => {
                Err(crate::Error::Changed {
                    kind: kind.into(),
                    id: id.into(),
                    current,
                    based_on,
                })
            }
            (Expect::Version(_), Some(_)) => Ok(()),
        }
    }
}
