//! Who seeded content is for (ADR-010): `customer` (every project) or
//! `internal` (the ax repository's own governance).
//!
//! - Instruction fragments carry an [`Audience`]; internal fragments render
//!   only when the project opts in.
//! - Bundled rules and skills may declare `audience: internal | customer` in
//!   their frontmatter. Absent means `customer`. An unknown value also means
//!   `customer`, with a warning: a typo never widens what a project receives.
//! - The opt-in is a JSON key in the project `ax.json` (ADR-007), machine:
//!   `~/.ax/config.json`:
//!
//!   ```json
//!   { "instructions": { "audience": ["customer", "internal"] } }
//!   ```
//!
//!   Absent, empty or unreadable means customer only.

use std::path::Path;

use serde::Serialize;

/// The top-level config key that holds instruction settings.
pub const CONFIG_KEY: &str = "instructions";
/// The key under [`CONFIG_KEY`] that lists the audiences a project receives.
pub const AUDIENCE_KEY: &str = "audience";
/// The frontmatter key of a bundled rule or skill.
pub const FRONTMATTER_KEY: &str = "audience";

/// Who a fragment, rule or skill is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Default, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Audience {
    /// Every project that installs ax. The default.
    #[default]
    Customer,
    /// The ax repository's own development governance.
    Internal,
}

impl Audience {
    pub const fn as_str(self) -> &'static str {
        match self {
            Audience::Customer => "customer",
            Audience::Internal => "internal",
        }
    }

    /// `customer` or `internal`, any case, surrounding quotes and space
    /// ignored. Anything else is `None`.
    pub fn parse(raw: &str) -> Option<Self> {
        match raw
            .trim()
            .trim_matches(|c| c == '"' || c == '\'')
            .trim()
            .to_ascii_lowercase()
            .as_str()
        {
            "customer" => Some(Audience::Customer),
            "internal" => Some(Audience::Internal),
            _ => None,
        }
    }
}

/// The audience a frontmatter value declares, and a warning when the value
/// is not one ax knows. Absent or empty: customer, no warning. Unknown:
/// customer plus a warning, never internal.
pub fn from_frontmatter(value: Option<&str>) -> (Audience, Option<String>) {
    let Some(raw) = value.map(str::trim).filter(|v| !v.is_empty()) else {
        return (Audience::Customer, None);
    };
    match Audience::parse(raw) {
        Some(audience) => (audience, None),
        None => (
            Audience::Customer,
            Some(format!(
                "unknown {FRONTMATTER_KEY} '{raw}': use customer or internal; treated as customer"
            )),
        ),
    }
}

/// The audiences a project (or this machine) receives. Customer is always
/// included; internal only after an explicit opt-in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct Audiences {
    internal: bool,
}

impl Audiences {
    /// What every project receives without opting in.
    pub const CUSTOMER: Audiences = Audiences { internal: false };
    /// Customer plus the ax repository's internal governance.
    pub const WITH_INTERNAL: Audiences = Audiences { internal: true };

    pub const fn includes(self, audience: Audience) -> bool {
        match audience {
            Audience::Customer => true,
            Audience::Internal => self.internal,
        }
    }

    pub const fn internal(self) -> bool {
        self.internal
    }

    /// The audiences a parsed config value selects: the
    /// `instructions.audience` list (or a single string). Unknown entries are
    /// ignored; customer is always included.
    pub fn from_config(config: &serde_json::Value) -> Self {
        let Some(value) = config.get(CONFIG_KEY).and_then(|v| v.get(AUDIENCE_KEY)) else {
            return Self::CUSTOMER;
        };
        let names: Vec<&str> = match value {
            serde_json::Value::String(one) => vec![one.as_str()],
            serde_json::Value::Array(list) => list.iter().filter_map(|v| v.as_str()).collect(),
            _ => Vec::new(),
        };
        let internal = names
            .iter()
            .any(|name| Audience::parse(name) == Some(Audience::Internal));
        Audiences { internal }
    }
}

/// The audiences configured in one config file (`ax.json`, `.ax.json` or
/// `~/.ax/config.json`). A missing or unparseable file means customer only.
pub fn load(config_path: &Path) -> Audiences {
    std::fs::read_to_string(config_path)
        .ok()
        .and_then(|text| serde_json::from_str::<serde_json::Value>(&text).ok())
        .map(|value| Audiences::from_config(&value))
        .unwrap_or(Audiences::CUSTOMER)
}

/// The audiences of the project at `project_root` (its `ax.json`, or
/// `.ax.json` when only that exists).
pub fn for_project(project_root: &Path) -> Audiences {
    load(&crate::config::config_path(project_root))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn frontmatter_absent_or_empty_is_customer_without_warning() {
        assert_eq!(from_frontmatter(None), (Audience::Customer, None));
        assert_eq!(from_frontmatter(Some("  ")), (Audience::Customer, None));
    }

    #[test]
    fn frontmatter_known_values_parse_in_any_case() {
        assert_eq!(from_frontmatter(Some("internal")).0, Audience::Internal);
        assert_eq!(from_frontmatter(Some("\"Internal\"")).0, Audience::Internal);
        assert_eq!(
            from_frontmatter(Some("CUSTOMER")),
            (Audience::Customer, None)
        );
    }

    #[test]
    fn an_unknown_frontmatter_value_is_customer_with_a_warning_never_internal() {
        for raw in [
            "internals",
            "ax-repo",
            "private",
            "internal,customer",
            "yes",
        ] {
            let (audience, warning) = from_frontmatter(Some(raw));
            assert_eq!(audience, Audience::Customer, "{raw}");
            let warning = warning.unwrap_or_else(|| panic!("{raw}: no warning"));
            assert!(warning.contains(raw), "{warning}");
        }
    }

    #[test]
    fn config_without_the_key_is_customer_only() {
        for config in [
            json!({}),
            json!({"instructions": {}}),
            json!({"instructions": {"audience": []}}),
            json!({"instructions": {"audience": ["customer"]}}),
            json!({"instructions": {"audience": ["intern", 3]}}),
            json!({"instructions": {"audience": {"internal": true}}}),
            json!({"policy": {"audience": ["internal"]}}),
        ] {
            let audiences = Audiences::from_config(&config);
            assert_eq!(audiences, Audiences::CUSTOMER, "{config}");
            assert!(audiences.includes(Audience::Customer));
            assert!(!audiences.includes(Audience::Internal));
        }
    }

    #[test]
    fn config_opt_in_adds_internal() {
        for config in [
            json!({"instructions": {"audience": ["customer", "internal"]}}),
            json!({"instructions": {"audience": ["internal"]}}),
            json!({"instructions": {"audience": "Internal"}}),
        ] {
            let audiences = Audiences::from_config(&config);
            assert!(audiences.includes(Audience::Internal), "{config}");
            assert!(audiences.includes(Audience::Customer), "{config}");
        }
    }

    #[test]
    fn load_reads_the_project_config_and_fails_closed() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(for_project(dir.path()), Audiences::CUSTOMER);
        std::fs::write(dir.path().join("ax.json"), "{ not json").unwrap();
        assert_eq!(for_project(dir.path()), Audiences::CUSTOMER);
        std::fs::write(
            dir.path().join("ax.json"),
            r#"{"instructions": {"audience": ["customer", "internal"]}}"#,
        )
        .unwrap();
        assert_eq!(for_project(dir.path()), Audiences::WITH_INTERNAL);
    }
}
