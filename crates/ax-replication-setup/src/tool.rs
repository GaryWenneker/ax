//! The `ax_replication` tool: set this Ax up as a replication Primary or
//! Replica for one project, over remote MCP. It calls the same setup code as
//! the Command Center, so both control the same service.
use crate::setup::{self, ManagedNode};
use serde_json::{json, Value};
use std::path::Path;

/// What the server process keeps between calls: the handle of a service it
/// started itself. The service does not depend on it.
#[derive(Default)]
pub struct Host {
    node: tokio::sync::Mutex<ManagedNode>,
}

impl Host {
    pub fn new() -> Self {
        Self::default()
    }

    /// Runs `executable` as the service. For tests.
    pub fn with_executable(executable: std::path::PathBuf) -> Self {
        Self {
            node: tokio::sync::Mutex::new(ManagedNode::with_executable(executable)),
        }
    }
}

/// Who calls. Reaching the tool at all needs the admin grant or `admin:nodes`.
#[derive(Clone, Debug)]
pub struct Caller {
    /// The project admin grant. Without it the credential stays out of reach.
    pub admin: bool,
}

/// One row for the audit log. Never holds a credential.
#[derive(Debug, PartialEq)]
pub struct Audit {
    pub event: &'static str,
    pub details: Value,
}

const ACTIONS: [&str; 7] = [
    "status",
    "interfaces",
    "discover",
    "start",
    "stop",
    "credential",
    "remove",
];

pub fn definition() -> Value {
    json!({
        "name": "ax_replication",
        "description": "Replication of this project on the server machine: set this Ax up as a Primary or connect it as a Replica, start, stop and remove the service. Actions: status (default), interfaces, discover, start, stop, credential, remove. The Command Center on that machine controls the same service. credential, and start with role replica, need the admin grant.",
        "inputSchema": {
            "type": "object",
            "properties": {
                "action": {"type": "string", "enum": ACTIONS},
                "role": {"type": "string", "enum": ["primary", "replica"]},
                "port": {"type": "integer", "description": "Service port, 1024 or higher; 0 picks a free one"},
                "advertise": {"type": "string", "description": "Address other nodes reach this Primary on: http://<private interface IP>:<port>"},
                "cluster_id": {"type": "string"},
                "project_id": {"type": "string"},
                "primary_url": {"type": "string", "description": "For a replica: the HTTPS address of the Primary"},
                "token": {"type": "string", "description": "For a replica: the Primary's replication credential. Never returned"}
            }
        }
    })
}

fn refused(audit: &mut Vec<Audit>, action: &str, reason: &str) -> String {
    audit.push(Audit {
        event: "replication.denied",
        details: json!({"action": action, "reason": reason}),
    });
    reason.to_owned()
}

/// The arguments of `start` or `discover` as the setup code's own request
/// type, so the same fields are accepted and unknown ones refused.
fn request<T: serde::de::DeserializeOwned>(params: &Value) -> Result<T, String> {
    let mut fields = params.as_object().cloned().unwrap_or_default();
    fields.remove("action");
    serde_json::from_value(Value::Object(fields)).map_err(|error| {
        // serde names the field; it never repeats a value.
        format!(
            "Invalid arguments: {}",
            error
                .to_string()
                .split(" at line")
                .next()
                .unwrap_or_default()
        )
    })
}

/// The state every answer carries: settings without machine details, and
/// whether the service runs.
async fn state(
    host: &Host,
    root: &Path,
    graph: &sqlx::SqlitePool,
    access: &Result<sqlx::SqlitePool, String>,
    caller: &Caller,
) -> Result<Value, String> {
    let access = access.as_ref().map_err(Clone::clone)?;
    let mut node = host.node.lock().await;
    let mut status = setup::status(root, graph, access, &mut node)
        .await
        .map_err(|failure| failure.message)?;
    status["settings"] = json!(setup::saved_summary(root)?);
    status["available"] = json!(true);
    status["can"] = json!({"credential": caller.admin, "replica": caller.admin});
    if status["settings"].is_null() && !setup::credentials_from_environment() {
        if let Err(error) = store_usable(root).await {
            status["runtime_error"] = json!(error);
        }
    }
    Ok(status)
}

async fn store_usable(root: &Path) -> Result<(), String> {
    if setup::credentials_from_environment() {
        return Ok(());
    }
    let root = root.to_owned();
    tokio::task::spawn_blocking(move || crate::credentials::usable(&root))
        .await
        .map_err(|_| "Cannot access replication credential store".to_string())?
}

/// Puts a newly generated Primary credential in the answer, once, and only
/// for a caller with the admin grant. Returns the text part, which never
/// holds the credential.
fn started_answer(out: &mut Value, started: &Value, caller: &Caller) -> &'static str {
    match started.get("credential").filter(|c| !c.is_null()) {
        Some(credential) if caller.admin => {
            out["credential"] = credential.clone();
            "Replication started. The credential is shown once"
        }
        Some(_) => {
            out["credential_withheld"] = json!(true);
            "Replication started. Its credential can be read with an admin credential"
        }
        None => "Replication started",
    }
}

/// Runs one `ax_replication` action for the project at `root`. `graph` is the
/// project's database, `access` the machine's access database.
pub async fn tool(
    host: &Host,
    root: &Path,
    graph: &sqlx::SqlitePool,
    access: Result<sqlx::SqlitePool, String>,
    caller: &Caller,
    params: &Value,
    audit: &mut Vec<Audit>,
) -> Result<Value, String> {
    let action = match params.get("action") {
        None | Some(Value::Null) => "status",
        Some(Value::String(action)) => action.as_str(),
        Some(_) => return Err("action must be text".into()),
    };
    let with_text = |mut value: Value, text: &str| {
        value["text"] = json!(text);
        value
    };
    match action {
        "status" => {
            let status = state(host, root, graph, &access, caller).await?;
            let text = match (status["settings"].is_null(), status["running"] == true) {
                (true, _) => "Replication is not set up for this project",
                (false, true) => "Replication is running",
                (false, false) => "Replication is set up and stopped",
            };
            Ok(with_text(status, text))
        }
        "interfaces" => setup::interfaces()
            .await
            .map(|value| with_text(value, "Private interfaces of the server machine"))
            .map_err(|failure| failure.message),
        "discover" => {
            let found = setup::discover(root, request(params)?)
                .await
                .map_err(|failure| failure.message)?;
            Ok(with_text(json!({"found": found}), "Primaries found on the local network"))
        }
        "start" => {
            let role = params.get("role").and_then(Value::as_str).unwrap_or("");
            if role == "replica" && !caller.admin {
                return Err(refused(
                    audit,
                    "start",
                    "Connecting this project as a replica needs the admin grant",
                ));
            }
            let request: setup::SetupRequest = request(params)?;
            store_usable(root).await?;
            let started = {
                let mut node = host.node.lock().await;
                setup::start(root, &mut node, request)
                    .await
                    .map_err(|failure| failure.message)?
            };
            audit.push(Audit {
                event: "replication.started",
                details: json!({"role": role}),
            });
            let mut out = state(host, root, graph, &access, caller).await?;
            out["started"] = json!(true);
            let text = started_answer(&mut out, &started, caller);
            Ok(with_text(out, text))
        }
        "stop" => {
            {
                let mut node = host.node.lock().await;
                setup::stop(root, &mut node)
                    .await
                    .map_err(|failure| failure.message)?;
            }
            audit.push(Audit {
                event: "replication.stopped",
                details: json!({}),
            });
            let out = state(host, root, graph, &access, caller).await?;
            Ok(with_text(out, "Replication stopped. Settings and credential are kept"))
        }
        "credential" => {
            if !caller.admin {
                return Err(refused(
                    audit,
                    "credential",
                    "Reading the replication credential needs the admin grant",
                ));
            }
            let credential = setup::credential(root)
                .await
                .map_err(|failure| failure.message)?;
            audit.push(Audit {
                event: "replication.credential_read",
                details: json!({}),
            });
            Ok(with_text(
                json!({"credential": credential}),
                "The replication credential of this node",
            ))
        }
        "remove" => {
            {
                let mut node = host.node.lock().await;
                setup::remove(root, access.clone(), &mut node)
                    .await
                    .map_err(|failure| failure.message)?;
            }
            audit.push(Audit {
                event: "replication.removed",
                details: json!({}),
            });
            let out = state(host, root, graph, &access, caller).await?;
            Ok(with_text(out, "Replication is removed from this project"))
        }
        other => Err(format!(
            "Unknown action \"{}\". Use status, interfaces, discover, start, stop, credential or remove",
            other.chars().take(40).collect::<String>()
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_new_credential_goes_to_the_admin_grant_only_and_never_into_the_text() {
        let started = json!({"started": true, "credential": {"token": "generated-secret"}});
        let mut out = json!({});
        let text = started_answer(&mut out, &started, &Caller { admin: true });
        assert_eq!(out["credential"]["token"], "generated-secret");
        assert!(!text.contains("generated-secret"));
        assert!(text.contains("shown once"));

        let mut out = json!({});
        let text = started_answer(&mut out, &started, &Caller { admin: false });
        assert_eq!(out, json!({"credential_withheld": true}));
        assert!(text.contains("admin credential"));

        // An existing node keeps its credential: nothing is returned to anyone.
        for started in [
            json!({"started": true, "credential": null}),
            json!({"started": true}),
        ] {
            let mut out = json!({});
            assert_eq!(
                started_answer(&mut out, &started, &Caller { admin: true }),
                "Replication started"
            );
            assert_eq!(out, json!({}));
        }
    }

    #[test]
    fn the_definition_names_every_action_and_no_control_credential() {
        let definition = definition();
        assert_eq!(definition["name"], "ax_replication");
        assert_eq!(
            definition["inputSchema"]["properties"]["action"]["enum"],
            json!(ACTIONS)
        );
        assert!(definition["inputSchema"]["properties"]
            .get("control")
            .is_none());
        assert!(definition["inputSchema"]["properties"]
            .get("projectPath")
            .is_none());
    }
}
