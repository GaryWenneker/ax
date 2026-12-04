//! Remote PR provider configuration.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct RemoteConfig {
    #[serde(default = "default_provider")]
    pub provider: String,
    pub github: Option<GithubSection>,
    pub azure_devops: Option<AzureDevOpsSection>,
}

fn default_provider() -> String {
    "azure_devops".into()
}

// By hand, so a missing `[remote]` table gives the same provider as a
// `[remote]` table without the key.
impl Default for RemoteConfig {
    fn default() -> Self {
        Self {
            provider: default_provider(),
            github: None,
            azure_devops: None,
        }
    }
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct GithubSection {
    pub owner: String,
    pub repo: String,
    #[serde(default = "default_gh_token_env")]
    pub token_env: String,
}

fn default_gh_token_env() -> String {
    "GITHUB_TOKEN".into()
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct AzureDevOpsSection {
    pub org: String,
    pub project: String,
    pub repo_id: String,
    #[serde(default = "default_azdo_token_env")]
    pub token_env: String,
}

fn default_azdo_token_env() -> String {
    "AZDO_PAT".into()
}

pub fn config_path(project_root: &std::path::Path) -> std::path::PathBuf {
    project_root.join(".ax").join("ship.toml")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_remote_config_uses_the_same_provider_as_serde() {
        let from_serde: RemoteConfig = toml::from_str("").unwrap();
        assert_eq!(from_serde.provider, "azure_devops");
        assert_eq!(RemoteConfig::default().provider, from_serde.provider);
    }

    #[test]
    fn an_empty_ship_toml_equals_the_default_ship_config() {
        let parsed: crate::ShipConfig = toml::from_str("").unwrap();
        let default = crate::ShipConfig::default();
        assert_eq!(
            toml::to_string(&parsed).unwrap(),
            toml::to_string(&default).unwrap()
        );
    }
}
