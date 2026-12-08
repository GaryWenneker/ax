//! SPEC-06 slice 06-E, scenario 8: a template installs as a policy agent,
//! disabled and with no permissions; its vendor is the machine's
//! `orchestration.defaultRuntime` when one is set, else none.
#![cfg(feature = "orchestration")]

use ax_mcp::orchestration_host::policy_definitions;
use ax_orchestrator::settings::status_from;
use ax_orchestrator::{templates, ModuleStatus, Registry, Scope};
use std::sync::Arc;

struct Project {
    dir: tempfile::TempDir,
    db: ax_db::Database,
}

impl Project {
    async fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join(".ax")).unwrap();
        let db = ax_db::Database::open(&dir.path().join(".ax").join("ax.db"))
            .await
            .unwrap();
        Self { dir, db }
    }

    async fn registry(&self, module: ModuleStatus) -> Registry {
        let global = ax_global_db::open_and_init(&ax_global_db::global_db_path().unwrap())
            .await
            .unwrap();
        Registry::new(global, Some(self.db.pool().clone()))
            .with_module(Arc::new(module))
            .with_definitions(policy_definitions(self.db.pool(), self.dir.path()))
    }

    fn file(&self, id: &str) -> String {
        std::fs::read_to_string(self.dir.path().join(format!(".agents/agents/{id}.md")))
            .unwrap_or_else(|error| panic!(".agents/agents/{id}.md: {error}"))
    }
}

/// The front matter of a policy agent file, as YAML.
fn front_matter(text: &str) -> serde_yaml::Value {
    let rest = text.strip_prefix("---\n").expect("front matter");
    let end = rest.find("\n---").expect("closed front matter");
    serde_yaml::from_str(&rest[..end]).unwrap()
}

#[tokio::test]
async fn a_template_installs_disabled_with_the_default_vendor_or_none() {
    let project = Project::new().await;
    let with_default = status_from(
        Some(r#"{"orchestration": {"enabled": true, "defaultRuntime": "claude"}}"#),
        None,
    );
    assert_eq!(
        with_default.machine.default_runtime.as_deref(),
        Some("claude")
    );
    let registry = project.registry(with_default).await;
    let installed = templates::install(&registry, "code-reviewer", None, Scope::Project, "gary")
        .await
        .unwrap();
    assert_eq!(installed.definition.vendor.as_deref(), Some("claude"));
    assert!(!installed.enabled);
    assert_eq!(installed.definition.permissions, None);

    let text = project.file("code-reviewer");
    let front = front_matter(&text);
    assert_eq!(front["enabled"], serde_yaml::Value::Bool(false), "{text}");
    assert_eq!(front["vendor"].as_str(), Some("claude"), "{text}");
    for key in ["permissions", "grants", "budget"] {
        assert!(front.get(key).is_none(), "{key} in {text}");
    }

    // Without a default runtime, no vendor.
    let registry = project.registry(ModuleStatus::on()).await;
    let installed = templates::install(
        &registry,
        "code-reviewer",
        Some("plain-reviewer"),
        Scope::Project,
        "gary",
    )
    .await
    .unwrap();
    assert_eq!(installed.definition.vendor, None);
    let text = project.file("plain-reviewer");
    let front = front_matter(&text);
    assert_eq!(front["enabled"], serde_yaml::Value::Bool(false), "{text}");
    assert!(front.get("vendor").is_none(), "{text}");
    assert!(front.get("permissions").is_none(), "{text}");
}
