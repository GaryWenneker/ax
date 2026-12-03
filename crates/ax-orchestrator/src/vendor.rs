//! Vendor adapters: turn a resolved agent into a vendor's own configuration
//! and back, and say plainly what a vendor file cannot hold.

use crate::error::{Error, Result};
use crate::model::{AgentDefinition, BudgetPatch, ToolsPatch};
use crate::resolve::ResolvedAgent;
use crate::validate::valid_id;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// The capability matrix, one entry per vendor. Every cell starts as
/// `not_verified` and changes only with a named source.
pub const MATRIX_JSON: &str = include_str!("../data/vendor-capabilities.json");

/// The capability matrix as JSON.
pub fn matrix() -> Result<serde_json::Value> {
    serde_json::from_str(MATRIX_JSON).map_err(|error| Error::Storage(error.to_string()))
}

/// The matrix entry of one vendor.
pub fn matrix_entry(vendor: &str) -> Result<serde_json::Value> {
    matrix()?["vendors"]
        .as_array()
        .and_then(|vendors| vendors.iter().find(|entry| entry["id"] == vendor))
        .cloned()
        .ok_or_else(|| Error::NotFound(format!("vendor {vendor}")))
}

/// A property of the agent that the vendor file does not carry.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Dropped {
    pub field: String,
    pub reason: String,
}

/// What an export leaves out. Nothing is dropped without a line here.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CompatibilityReport {
    pub vendor: String,
    pub agent: String,
    pub dropped: Vec<Dropped>,
}

/// One generated vendor file, relative to the project root.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ExportFile {
    pub path: PathBuf,
    pub content: String,
    pub report: CompatibilityReport,
}

/// What was found of a vendor on this machine and in this project.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Detection {
    pub vendor: String,
    pub configured: bool,
    pub executable: Option<PathBuf>,
    pub version: Option<String>,
}

/// One vendor. An operation a vendor cannot do returns [`Error::Unsupported`].
pub trait VendorAdapter: Send + Sync {
    /// The vendor id used in definitions and in the matrix.
    fn id(&self) -> &'static str;
    /// Look for the vendor's configuration folder and executable.
    fn detect(&self, project_root: &Path) -> Detection;
    /// Render a resolved agent as the vendor's file.
    fn export(&self, agent: &ResolvedAgent) -> Result<ExportFile>;
    /// Read a vendor file into a draft definition.
    fn import(&self, text: &str) -> Result<AgentDefinition>;
    /// Check that a vendor file is well formed.
    fn validate(&self, text: &str) -> Result<()> {
        self.import(text).map(|_| ())
    }
}

/// The adapter of a vendor. Only vendors with a verified format have one.
pub fn adapter(vendor: &str) -> Result<Box<dyn VendorAdapter>> {
    match vendor {
        "claude" => Ok(Box::new(ClaudeCode)),
        other => {
            matrix_entry(other)?;
            Err(Error::Unsupported(
                format!("vendor {other}"),
                "its agent format is not verified, so there is no adapter".into(),
            ))
        }
    }
}

/// The vendors that have an adapter.
pub fn adapters() -> Vec<Box<dyn VendorAdapter>> {
    vec![Box::new(ClaudeCode)]
}

fn find_on_path(program: &str) -> Option<PathBuf> {
    let paths = std::env::var_os("PATH")?;
    std::env::split_paths(&paths)
        .map(|folder| folder.join(program))
        .find(|candidate| candidate.is_file())
}

/// Claude Code: `.claude/agents/<id>.md`, YAML front matter and a Markdown body.
pub struct ClaudeCode;

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ClaudeFrontMatter {
    name: String,
    #[serde(default)]
    description: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    tools: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    max_turns: Option<u64>,
}

fn split_front_matter(text: &str) -> Result<(&str, &str)> {
    let rest = text
        .strip_prefix("---\n")
        .or_else(|| text.strip_prefix("---\r\n"))
        .ok_or_else(|| Error::Invalid("the file does not start with front matter".into()))?;
    let end = rest
        .find("\n---")
        .ok_or_else(|| Error::Invalid("the front matter is not closed".into()))?;
    let body = rest[end + 4..].trim_start_matches(['\r', '\n']);
    Ok((&rest[..end], body))
}

impl VendorAdapter for ClaudeCode {
    fn id(&self) -> &'static str {
        "claude"
    }

    fn detect(&self, project_root: &Path) -> Detection {
        let executable = find_on_path("claude");
        let version = executable.as_ref().and_then(|path| {
            let output = std::process::Command::new(path)
                .arg("--version")
                .output()
                .ok()?;
            let text = String::from_utf8_lossy(&output.stdout).trim().to_string();
            (output.status.success() && !text.is_empty()).then_some(text)
        });
        Detection {
            vendor: self.id().into(),
            configured: project_root.join(".claude").is_dir(),
            executable,
            version,
        }
    }

    fn export(&self, agent: &ResolvedAgent) -> Result<ExportFile> {
        if !valid_id(&agent.id) {
            return Err(Error::Invalid(format!(
                "id {:?} is not a valid file name",
                agent.id
            )));
        }
        let merged = &agent.merged;
        let description = if agent.description.trim().is_empty() {
            agent.name.clone()
        } else {
            agent
                .description
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ")
        };
        let front = ClaudeFrontMatter {
            name: agent.id.clone(),
            description,
            tools: merged
                .tools
                .allow
                .as_ref()
                .map(|allow| allow.iter().cloned().collect::<Vec<_>>().join(", ")),
            model: merged.model.clone(),
            max_turns: merged.budget.max_turns,
        };
        let yaml =
            serde_yaml::to_string(&front).map_err(|error| Error::Invalid(error.to_string()))?;
        let mut dropped = Vec::new();
        let mut drop = |present: bool, field: &str, reason: &str| {
            if present {
                dropped.push(Dropped {
                    field: field.into(),
                    reason: reason.into(),
                });
            }
        };
        let not_in_file =
            "the agent file has no field for it; ax applies it when ax starts the run";
        drop(
            merged.permissions != Default::default(),
            "permissions",
            "the agent file has no field for them; inside the vendor's own session they are not enforced",
        );
        drop(!merged.tools.deny.is_empty(), "tools.deny", not_in_file);
        let budget = &merged.budget;
        drop(
            budget.max_cost_usd.is_some()
                || budget.max_input_tokens.is_some()
                || budget.max_output_tokens.is_some()
                || budget.max_duration_secs.is_some(),
            "budget",
            "only maxTurns is written; the other limits apply when ax starts the run",
        );
        drop(
            merged.execution_policy != Default::default(),
            "executionPolicy",
            not_in_file,
        );
        drop(!merged.fallbacks.is_empty(), "fallbacks", not_in_file);
        drop(
            !merged.skills.is_empty(),
            "skills",
            "ax delivers skills as context; the file does not list them",
        );
        drop(
            !merged.rules.is_empty(),
            "rules",
            "ax delivers rules as context; the file does not list them",
        );
        drop(
            !merged.specs.is_empty(),
            "specs",
            "ax delivers specs as context; the file does not list them",
        );
        drop(
            !merged.plans.is_empty(),
            "plans",
            "ax delivers plans as context; the file does not list them",
        );
        drop(
            merged.memory != Default::default(),
            "memory",
            "ax selects memory as context; the file does not carry it",
        );
        drop(
            agent.metadata != Default::default(),
            "metadata",
            "not part of the vendor format",
        );
        Ok(ExportFile {
            path: PathBuf::from(".claude")
                .join("agents")
                .join(format!("{}.md", agent.id)),
            content: format!("---\n{yaml}---\n\n{}\n", merged.instructions.trim_end()),
            report: CompatibilityReport {
                vendor: self.id().into(),
                agent: agent.id.clone(),
                dropped,
            },
        })
    }

    fn import(&self, text: &str) -> Result<AgentDefinition> {
        let (front, body) = split_front_matter(text)?;
        let front: ClaudeFrontMatter =
            serde_yaml::from_str(front).map_err(|error| Error::Invalid(error.to_string()))?;
        let id: String = front
            .name
            .trim()
            .to_ascii_lowercase()
            .chars()
            .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
            .collect();
        let id = id.trim_matches('-').to_string();
        if !valid_id(&id) {
            return Err(Error::Invalid(format!(
                "name {:?} gives no valid id",
                front.name
            )));
        }
        let allow = front.tools.map(|tools| {
            tools
                .split(',')
                .map(|tool| tool.trim().to_string())
                .filter(|tool| !tool.is_empty())
                .collect()
        });
        Ok(AgentDefinition {
            id,
            name: front.name.trim().to_string(),
            description: front.description,
            instructions: Some(body.trim_end().to_string()),
            vendor: Some(self.id().into()),
            model: front.model,
            tools: allow.map(|allow| ToolsPatch {
                allow: Some(allow),
                deny: None,
            }),
            budget: front.max_turns.map(|turns| BudgetPatch {
                max_turns: Some(Some(turns)),
                ..BudgetPatch::default()
            }),
            ..AgentDefinition::default()
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::resolve::{resolve_layers, Layer, LayerKind, LayerRef};

    fn resolved(definition: &AgentDefinition) -> ResolvedAgent {
        let merged = resolve_layers(&[Layer {
            origin: LayerRef {
                kind: LayerKind::Agent,
                scope: crate::Scope::Project,
                id: definition.id.clone(),
                version: 1,
            },
            patch: definition.patch(),
        }])
        .unwrap();
        ResolvedAgent {
            id: definition.id.clone(),
            name: definition.name.clone(),
            description: definition.description.clone(),
            kind: definition.kind,
            metadata: definition.metadata.clone(),
            grants: definition.grants.clone(),
            context: definition.context.clone().unwrap_or_default(),
            merged,
        }
    }

    #[test]
    fn a_claude_file_round_trips_what_the_format_holds() {
        let text = "---\nname: spec-validator\ndescription: Validates implementation against specifications.\ntools: Read, Grep, Glob\nmodel: sonnet\nmaxTurns: 30\n---\n\nCheck the code.\n";
        let adapter = adapter("claude").unwrap();
        let definition = adapter.import(text).unwrap();
        assert_eq!(definition.id, "spec-validator");
        assert_eq!(definition.instructions.as_deref(), Some("Check the code."));
        assert_eq!(definition.model.as_deref(), Some("sonnet"));
        let file = adapter.export(&resolved(&definition)).unwrap();
        assert_eq!(file.path, PathBuf::from(".claude/agents/spec-validator.md"));
        assert!(file.report.dropped.is_empty(), "{:?}", file.report);
        assert_eq!(adapter.import(&file.content).unwrap(), definition);
        assert!(file.content.contains("tools: Glob, Grep, Read"));
        assert!(file.content.contains("maxTurns: 30"));
    }

    #[test]
    fn an_export_names_every_property_the_file_cannot_hold() {
        let definition = crate::parse_definition(
            r#"{"id":"a","name":"A","skills":["x"],"permissions":{"filesystem":"write"},
                "budget":{"maxCostUsd":1},"tools":{"deny":["rm"]},
                "executionPolicy":{"timeoutSecs":60},"metadata":{"tags":["t"]}}"#,
        )
        .unwrap();
        let report = adapter("claude")
            .unwrap()
            .export(&resolved(&definition))
            .unwrap()
            .report;
        let fields: Vec<&str> = report.dropped.iter().map(|d| d.field.as_str()).collect();
        assert_eq!(
            fields,
            [
                "permissions",
                "tools.deny",
                "budget",
                "executionPolicy",
                "skills",
                "metadata"
            ]
        );
    }

    #[test]
    fn a_vendor_without_a_verified_format_has_no_adapter() {
        assert!(matches!(adapter("cursor"), Err(Error::Unsupported(..))));
        assert!(matches!(adapter("nobody"), Err(Error::NotFound(_))));
        let matrix = matrix().unwrap();
        assert_eq!(matrix["vendors"].as_array().unwrap().len(), 24);
        assert_eq!(matrix_entry("cursor").unwrap()["runtime"], "not_verified");
        assert!(adapter("claude")
            .unwrap()
            .validate("no front matter")
            .is_err());
    }
}
