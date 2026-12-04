//! YAML as a portable copy of a definition. The database stays the authority:
//! an import is a normal create or save, an export is a rendering.

use crate::error::{Error, Result};
use crate::model::AgentDefinition;

/// Render a definition as YAML.
pub fn to_yaml(definition: &AgentDefinition) -> Result<String> {
    serde_yaml::to_string(definition).map_err(|error| Error::Invalid(error.to_string()))
}

/// Parse a definition from YAML. Unknown fields are refused, as for JSON.
pub fn from_yaml(text: &str) -> Result<AgentDefinition> {
    serde_yaml::from_str(text).map_err(|error| Error::Invalid(error.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{canonical_json, content_hash, parse_definition};

    #[test]
    fn a_definition_survives_yaml_with_the_same_hash() {
        let definition = parse_definition(
            r#"{"id":"reviewer","name":"Reviewer","parent":"base","skills":["x"],
                "permissions":{"filesystem":"read","network":{"allowlist":["a.example"]}},
                "budget":{"maxCostUsd":2.5,"maxTurns":null},
                "vendorOverrides":{"claude":{"model":"m"}},"listMode":{"skills":"append"}}"#,
        )
        .unwrap();
        let yaml = to_yaml(&definition).unwrap();
        let back = from_yaml(&yaml).unwrap();
        assert_eq!(back, definition);
        let hash = |d: &AgentDefinition| content_hash(&canonical_json(d).unwrap());
        assert_eq!(hash(&back), hash(&definition));
        assert!(from_yaml("id: a\nname: A\napiKey: secret\n").is_err());
    }
}
