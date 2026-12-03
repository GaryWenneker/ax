//! Vendor adapters: turn a resolved agent into a vendor's own configuration
//! and back, and say plainly what a vendor file cannot hold.

use crate::error::{Error, Result};
use crate::exec::{CommandSpec, Enforced};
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

/// The operations of a vendor adapter (SPEC-06 V1, old D8), in the order the
/// trait declares them.
pub const OPERATIONS: [&str; 12] = [
    "detect",
    "version",
    "capabilities",
    "validate",
    "import",
    "export",
    "availability",
    "execute",
    "cancel",
    "normalizeOutput",
    "usage",
    "continueSession",
];

/// The answer of an operation the adapter does not have.
fn unsupported<T>(vendor: &str, operation: &str) -> Result<T> {
    Err(Error::Unsupported(
        format!("{operation} for vendor {vendor}"),
        "the adapter does not have this operation".into(),
    ))
}

/// Whether a vendor can run an agent on this machine now.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Availability {
    pub available: bool,
    /// Why not, when it is not available.
    pub reason: Option<String>,
}

/// How a run of the vendor is stopped.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum CancelMethod {
    /// SIGTERM, a grace period, then SIGKILL to the process group (a job
    /// object on Windows): the executor's own stop (SPEC-05 X7).
    ProcessGroup,
}

/// What a vendor's output says, besides its usage.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NormalizedOutput {
    /// The answer of the run, without the vendor's wrapping.
    pub result: Option<String>,
    /// The vendor's session id, to continue the session.
    pub session_id: Option<String>,
}

/// What a run used, as the vendor reports it.
#[derive(Debug, Clone, PartialEq, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Usage {
    pub cost_usd: Option<f64>,
    pub turns: Option<u64>,
}

/// One vendor: everything ax does with it goes through this trait. Each
/// operation a vendor does not have returns [`Error::Unsupported`], never a
/// silent no-op; an adapter implements only what it really does.
pub trait VendorAdapter: Send + Sync {
    /// The vendor id used in definitions and in the matrix.
    fn id(&self) -> &str;
    /// What this vendor enforces on this worker. An instruction to the agent
    /// never counts as enforcement; the default enforces nothing.
    fn enforced(&self) -> Enforced {
        Enforced::default()
    }
    /// Look for the vendor's configuration folder and executable.
    fn detect(&self, _project_root: &Path) -> Result<Detection> {
        unsupported(self.id(), "detect")
    }
    /// The version of the installed vendor.
    fn version(&self) -> Result<String> {
        unsupported(self.id(), "version")
    }
    /// The vendor's row of the capability matrix.
    fn capabilities(&self) -> Result<serde_json::Value> {
        unsupported(self.id(), "capabilities")
    }
    /// Check that a vendor file is well formed.
    fn validate(&self, _text: &str) -> Result<()> {
        unsupported(self.id(), "validate")
    }
    /// Read a vendor file into a draft definition.
    fn import(&self, _text: &str) -> Result<AgentDefinition> {
        unsupported(self.id(), "import")
    }
    /// Render a resolved agent as the vendor's file.
    fn export(&self, _agent: &ResolvedAgent) -> Result<ExportFile> {
        unsupported(self.id(), "export")
    }
    /// Whether the vendor can run an agent here now.
    fn availability(&self) -> Result<Availability> {
        unsupported(self.id(), "availability")
    }
    /// The command for one run. The prompt goes to standard input, never to
    /// argv or the environment (SPEC-05 X6).
    fn execute(&self, _agent: &ResolvedAgent, _prompt: &str) -> Result<CommandSpec> {
        unsupported(self.id(), "execute")
    }
    /// How a run of this vendor is stopped.
    fn cancel(&self) -> Result<CancelMethod> {
        unsupported(self.id(), "cancel")
    }
    /// The answer and session in the vendor's output.
    fn normalize_output(&self, _stdout: &str) -> Result<NormalizedOutput> {
        unsupported(self.id(), "normalizeOutput")
    }
    /// The cost and turns the vendor reported in its output.
    fn usage(&self, _stdout: &str) -> Result<Usage> {
        unsupported(self.id(), "usage")
    }
    /// The command that continues a vendor session with a new prompt.
    fn continue_session(
        &self,
        _agent: &ResolvedAgent,
        _session_id: &str,
        _prompt: &str,
    ) -> Result<CommandSpec> {
        unsupported(self.id(), "continueSession")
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

impl ClaudeCode {
    /// The version `claude --version` prints, when it runs.
    fn version_of(path: &Path) -> Option<String> {
        let output = std::process::Command::new(path)
            .arg("--version")
            .output()
            .ok()?;
        let text = String::from_utf8_lossy(&output.stdout).trim().to_string();
        (output.status.success() && !text.is_empty()).then_some(text)
    }
}

impl VendorAdapter for ClaudeCode {
    fn id(&self) -> &str {
        "claude"
    }

    fn enforced(&self) -> Enforced {
        // The tool lists are passed to the vendor, which applies them.
        // Nothing else. That the vendor applies them is a claim until a
        // recorded run shows it (SPEC-06 V4).
        Enforced {
            tools: true,
            ..Enforced::default()
        }
    }

    fn detect(&self, project_root: &Path) -> Result<Detection> {
        let executable = find_on_path("claude");
        let version = executable.as_deref().and_then(Self::version_of);
        Ok(Detection {
            vendor: self.id().into(),
            configured: project_root.join(".claude").is_dir(),
            executable,
            version,
        })
    }

    fn version(&self) -> Result<String> {
        let path = find_on_path("claude")
            .ok_or_else(|| Error::NotFound("the claude executable on PATH".into()))?;
        Self::version_of(&path)
            .ok_or_else(|| Error::Invalid("claude --version printed no version".into()))
    }

    fn capabilities(&self) -> Result<serde_json::Value> {
        matrix_entry(self.id())
    }

    fn validate(&self, text: &str) -> Result<()> {
        self.import(text).map(|_| ())
    }

    fn availability(&self) -> Result<Availability> {
        Ok(match find_on_path("claude") {
            Some(_) => Availability {
                available: true,
                reason: None,
            },
            None => Availability {
                available: false,
                reason: Some("claude is not on PATH".into()),
            },
        })
    }

    fn execute(&self, agent: &ResolvedAgent, prompt: &str) -> Result<CommandSpec> {
        let merged = &agent.merged;
        // `claude -p` reads the prompt from standard input. The instructions go
        // in a private file (`--append-system-prompt-file`, in Claude Code
        // 2.1.335 `--help`), so no prompt text is in argv.
        let mut args = vec!["-p".to_string(), "--output-format".into(), "json".into()];
        let mut temporary = Vec::new();
        if !merged.instructions.trim().is_empty() {
            let file = crate::exec::private_file(&merged.instructions)?;
            args.extend([
                "--append-system-prompt-file".into(),
                file.to_string_lossy().into_owned(),
            ]);
            temporary.push(file);
        }
        if let Some(model) = &merged.model {
            args.extend(["--model".into(), model.clone()]);
        }
        if let Some(turns) = merged.budget.max_turns {
            args.extend(["--max-turns".into(), turns.to_string()]);
        }
        if let Some(allow) = &merged.tools.allow {
            let list = allow.iter().cloned().collect::<Vec<_>>().join(",");
            args.extend(["--allowedTools".into(), list]);
        }
        if !merged.tools.deny.is_empty() {
            let list = merged
                .tools
                .deny
                .iter()
                .cloned()
                .collect::<Vec<_>>()
                .join(",");
            args.extend(["--disallowedTools".into(), list]);
        }
        Ok(CommandSpec {
            program: "claude".into(),
            args,
            env: Vec::new(),
            stdin: prompt.to_string(),
            temporary,
        })
    }

    fn cancel(&self) -> Result<CancelMethod> {
        Ok(CancelMethod::ProcessGroup)
    }

    fn usage(&self, stdout: &str) -> Result<Usage> {
        let cost_usd = serde_json::from_str::<serde_json::Value>(stdout.trim())
            .ok()
            .and_then(|value| value.get("total_cost_usd")?.as_f64());
        Ok(Usage {
            cost_usd,
            turns: None,
        })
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

    /// An adapter that implements no operation.
    struct Bare;

    impl VendorAdapter for Bare {
        fn id(&self) -> &str {
            "bare"
        }
    }

    /// SPEC-06 scenario 1: the trait has the twelve operations, and an
    /// adapter that implements none says so for each.
    #[test]
    fn the_adapter_has_twelve_operations_and_a_bare_one_supports_none() {
        assert_eq!(
            OPERATIONS,
            [
                "detect",
                "version",
                "capabilities",
                "validate",
                "import",
                "export",
                "availability",
                "execute",
                "cancel",
                "normalizeOutput",
                "usage",
                "continueSession",
            ]
        );
        let bare = Bare;
        let agent = resolved(&AgentDefinition {
            id: "a".into(),
            name: "a".into(),
            ..AgentDefinition::default()
        });
        let root = Path::new(".");
        let errors: Vec<(&str, Option<Error>)> = vec![
            ("detect", bare.detect(root).err()),
            ("version", bare.version().err()),
            ("capabilities", bare.capabilities().err()),
            ("validate", bare.validate("x").err()),
            ("import", bare.import("x").err()),
            ("export", bare.export(&agent).err()),
            ("availability", bare.availability().err()),
            ("execute", bare.execute(&agent, "p").err()),
            ("cancel", bare.cancel().err()),
            ("normalizeOutput", bare.normalize_output("o").err()),
            ("usage", bare.usage("o").err()),
            (
                "continueSession",
                bare.continue_session(&agent, "s", "p").err(),
            ),
        ];
        assert_eq!(
            errors.iter().map(|(op, _)| *op).collect::<Vec<_>>(),
            OPERATIONS.to_vec()
        );
        for (operation, error) in errors {
            match error {
                Some(Error::Unsupported(subject, _)) => {
                    assert_eq!(subject, format!("{operation} for vendor bare"))
                }
                other => panic!("{operation}: {other:?}"),
            }
        }
    }

    /// SPEC-06 scenario 2: Claude Code and the shell stand-in are both
    /// adapters, and the executor takes either.
    #[test]
    fn claude_code_and_the_shell_runtime_are_one_trait() {
        fn adapter_id(adapter: &dyn VendorAdapter) -> String {
            adapter.id().to_string()
        }
        let shell = crate::exec::ShellRuntime {
            vendor: "mock".into(),
            script: "true".into(),
            enforced: crate::exec::Enforced::all(),
        };
        assert_eq!(adapter_id(&shell), "mock");
        assert_eq!(adapter_id(&ClaudeCode), "claude");
        let runtime = crate::exec::runtime_for("claude").unwrap();
        let agent = resolved(&AgentDefinition {
            id: "a".into(),
            name: "a".into(),
            ..AgentDefinition::default()
        });
        let command = runtime.execute(&agent, "the prompt").unwrap();
        assert_eq!(command.program, "claude");
        assert_eq!(command.stdin, "the prompt");
        assert!(!command.args.iter().any(|arg| arg.contains("the prompt")));
        assert_eq!(
            runtime
                .usage("{\"total_cost_usd\": 0.25}")
                .unwrap()
                .cost_usd,
            Some(0.25)
        );
        // Not verified, so not offered.
        assert!(matches!(
            runtime.continue_session(&agent, "s", "p"),
            Err(Error::Unsupported(..))
        ));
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
