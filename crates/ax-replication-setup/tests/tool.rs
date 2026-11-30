//! `ax_replication` against a real (stand-in) service process.
//! docs/specs/remote-admin-access/SPEC-C.md. Run with `--features test-fake-node`.
use ax_replication_setup::{
    setup,
    tool::{self, Audit, Caller, Host},
};
use fs2::FileExt;
use serde_json::{json, Value};
use std::{
    io::{Read, Write},
    path::{Path, PathBuf},
    sync::Once,
};

const TOKEN: &str = "test-replication-credential-0123456789abcdef";
const CONTROL: &str = "test-control-credential-0123456789abcdef-xyz";

/// Both credentials come from the environment, as on a server without an OS
/// credential store, so no test touches the keychain of this machine.
fn environment() {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        std::env::set_var("AX_COMMAND_CENTER_REPLICATION_TOKEN", TOKEN);
        std::env::set_var("AX_COMMAND_CENTER_NODE_CONTROL", CONTROL);
    });
}

fn fake() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_ax-replication-fake-node"))
}

/// One test at a time. Starting a service forks, and for a moment the new
/// process holds every open file of this one, another test's lock file
/// included; that test would then see "another Ax process" where there is none.
static SERIAL: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

struct Fixture {
    _serial: tokio::sync::MutexGuard<'static, ()>,
    dir: tempfile::TempDir,
    graph: sqlx::SqlitePool,
    access: sqlx::SqlitePool,
}

impl Fixture {
    async fn new() -> Self {
        let serial = SERIAL.lock().await;
        environment();
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("project");
        std::fs::create_dir_all(root.join(".ax")).unwrap();
        let graph = sqlx::sqlite::SqlitePoolOptions::new()
            .connect_with(
                sqlx::sqlite::SqliteConnectOptions::new()
                    .filename(root.join(".ax/ax.db"))
                    .create_if_missing(true),
            )
            .await
            .unwrap();
        for table in ["memories", "policy_rules", "policy_skills"] {
            sqlx::query(sqlx::AssertSqlSafe(format!(
                "CREATE TABLE {table} (id TEXT)"
            )))
            .execute(&graph)
            .await
            .unwrap();
        }
        let access = ax_global_db::open_and_init(&dir.path().join("global.db"))
            .await
            .unwrap();
        Self {
            _serial: serial,
            dir,
            graph,
            access,
        }
    }

    fn root(&self) -> PathBuf {
        self.dir.path().join("project")
    }

    async fn call(&self, host: &Host, caller: &Caller, params: Value) -> Result<Value, String> {
        self.audited(host, caller, params, &mut Vec::new()).await
    }

    async fn audited(
        &self,
        host: &Host,
        caller: &Caller,
        params: Value,
        audit: &mut Vec<Audit>,
    ) -> Result<Value, String> {
        tool::tool(
            host,
            &self.root(),
            &self.graph,
            Ok(self.access.clone()),
            caller,
            &params,
            audit,
        )
        .await
    }

    fn port(&self) -> Option<u16> {
        setup::saved_summary(&self.root())
            .ok()
            .flatten()
            .and_then(|s| s["port"].as_u64())
            .map(|p| p as u16)
    }
}

/// Stops a service a failed test left behind.
impl Drop for Fixture {
    fn drop(&mut self) {
        if let Some(port) = self.port() {
            control(port, "stop");
        }
    }
}

/// Talks to the service's control address directly, as an unrelated process would.
fn control(port: u16, action: &str) -> String {
    let Ok(mut stream) = std::net::TcpStream::connect(("127.0.0.1", port)) else {
        return String::new();
    };
    let request = format!(
        "POST /managed/{action} HTTP/1.1\r\nhost: 127.0.0.1\r\nauthorization: Bearer {CONTROL}\r\ncontent-length: 0\r\n\r\n"
    );
    let _ = stream.write_all(request.as_bytes());
    let mut answer = String::new();
    let _ = stream.read_to_string(&mut answer);
    answer
}

fn admin() -> Caller {
    Caller { admin: true }
}

/// A client token with `admin:nodes` and no admin grant.
fn nodes_only() -> Caller {
    Caller { admin: false }
}

fn host() -> Host {
    Host::with_executable(fake())
}

fn primary() -> Value {
    json!({"action": "start", "role": "primary", "port": 0})
}

#[tokio::test]
async fn status_before_setup_says_nothing_is_set_up() {
    let f = Fixture::new().await;
    for params in [
        json!({}),
        json!({"action": "status"}),
        json!({"action": null}),
    ] {
        let out = f.call(&host(), &admin(), params).await.unwrap();
        assert_eq!(out["settings"], Value::Null);
        assert_eq!(out["running"], false);
        assert_eq!(out["available"], true);
        assert_eq!(out["can"], json!({"credential": true, "replica": true}));
        assert_eq!(out["text"], "Replication is not set up for this project");
        assert_eq!(out["safety"]["memories"], 0);
    }
    let out = f.call(&host(), &nodes_only(), json!({})).await.unwrap();
    assert_eq!(out["can"], json!({"credential": false, "replica": false}));
}

/// Rule 4: the service belongs to no process. `a` and `b` stand for the
/// remote server and the Command Center.
#[tokio::test]
async fn a_service_started_by_one_process_is_seen_and_stopped_by_another() {
    let f = Fixture::new().await;
    let (a, b) = (host(), host());
    let mut audit = Vec::new();
    let out = f
        .audited(&a, &admin(), primary(), &mut audit)
        .await
        .unwrap();
    assert_eq!(out["started"], true);
    assert_eq!(out["running"], true);
    assert_eq!(out["settings"]["role"], "primary");
    assert_eq!(out["settings"]["enabled"], true);
    let port = out["settings"]["port"].as_u64().unwrap();
    assert!(port >= 1024, "a free port was chosen: {port}");
    assert!(out["settings"]["cluster_id"]
        .as_str()
        .unwrap()
        .starts_with("cluster_"));
    assert_eq!(
        audit,
        [Audit {
            event: "replication.started",
            details: json!({"role": "primary"})
        }]
    );
    // Nothing about the machine, and no credential, in the answer.
    let text = out.to_string();
    for secret in [
        TOKEN,
        CONTROL,
        "token_env",
        "AX_COMMAND_CENTER",
        f.root().to_str().unwrap(),
    ] {
        assert!(!text.contains(secret), "{secret} in {text}");
    }
    // The settings file holds no credential either.
    let saved = std::fs::read_to_string(f.root().join(".ax/command-center-node.json")).unwrap();
    assert!(!saved.contains(TOKEN) && !saved.contains(CONTROL));

    // The other process sees it running, though it started nothing.
    let seen = f.call(&b, &admin(), json!({})).await.unwrap();
    assert_eq!(seen["running"], true);
    assert_eq!(seen["text"], "Replication is running");
    assert_eq!(seen["settings"]["port"], port);

    // A running service must be stopped before it is set up again, by either.
    for other in [&a, &b] {
        let error = f.call(other, &admin(), primary()).await.unwrap_err();
        assert!(error.starts_with("Stop the running managed"), "{error}");
    }

    // The other process stops it; the first one sees that.
    let mut audit = Vec::new();
    let stopped = f
        .audited(&b, &admin(), json!({"action": "stop"}), &mut audit)
        .await
        .unwrap();
    assert_eq!(stopped["running"], false);
    assert_eq!(stopped["settings"]["enabled"], false);
    assert_eq!(
        audit,
        [Audit {
            event: "replication.stopped",
            details: json!({})
        }]
    );
    let seen = f.call(&a, &admin(), json!({})).await.unwrap();
    assert_eq!(seen["running"], false);
    assert_eq!(seen["text"], "Replication is set up and stopped");
    assert!(
        control(port as u16, "status").is_empty(),
        "the service process is gone"
    );

    // Started again by the second, removed by the first.
    let again = f.call(&b, &admin(), primary()).await.unwrap();
    assert_eq!(again["running"], true);
    assert_eq!(
        again["settings"]["node_id"], out["settings"]["node_id"],
        "the node keeps its identity"
    );
    let new_port = again["settings"]["port"].as_u64().unwrap() as u16;
    let mut audit = Vec::new();
    let removed = f
        .audited(&a, &admin(), json!({"action": "remove"}), &mut audit)
        .await
        .unwrap();
    assert_eq!(removed["settings"], Value::Null);
    assert_eq!(removed["running"], false);
    assert_eq!(
        audit,
        [Audit {
            event: "replication.removed",
            details: json!({})
        }]
    );
    assert!(!f.root().join(".ax/command-center-node.json").exists());
    assert!(control(new_port, "status").is_empty());
    // The project's own data is untouched.
    assert!(f.root().join(".ax/ax.db").is_file());
    // Removing again is harmless.
    f.call(&b, &admin(), json!({"action": "remove"}))
        .await
        .unwrap();
}

/// Rule 1: `admin:nodes` alone does not reach the credential or a replica.
#[tokio::test]
async fn the_credential_and_a_replica_need_the_admin_grant() {
    let f = Fixture::new().await;
    let h = host();
    let replica = json!({"action": "start", "role": "replica", "primary_url": "https://primary.example.com", "token": "the-primary-credential-0123456789abcdef"});
    for (params, action, reason) in [
        (
            json!({"action": "credential"}),
            "credential",
            "Reading the replication credential needs the admin grant",
        ),
        (
            replica.clone(),
            "start",
            "Connecting this project as a replica needs the admin grant",
        ),
    ] {
        let mut audit = Vec::new();
        assert_eq!(
            f.audited(&h, &nodes_only(), params, &mut audit)
                .await
                .unwrap_err(),
            reason
        );
        assert_eq!(
            audit,
            [Audit {
                event: "replication.denied",
                details: json!({"action": action, "reason": reason})
            }]
        );
    }
    assert_eq!(
        setup::saved_summary(&f.root()).unwrap(),
        None,
        "nothing was saved"
    );

    // What it may do: set up a Primary, look, stop and remove.
    let out = f.call(&h, &nodes_only(), primary()).await.unwrap();
    assert_eq!(out["running"], true);
    assert!(out.get("credential").is_none());
    for action in ["status", "interfaces"] {
        f.call(&h, &nodes_only(), json!({"action": action}))
            .await
            .unwrap();
    }
    // Still no credential for it once a node exists.
    let mut audit = Vec::new();
    f.audited(
        &h,
        &nodes_only(),
        json!({"action": "credential"}),
        &mut audit,
    )
    .await
    .unwrap_err();
    assert_eq!(audit[0].event, "replication.denied");

    // The admin grant reads it: in the structured answer, never in the text, and audited without it.
    let mut audit = Vec::new();
    let out = f
        .audited(&h, &admin(), json!({"action": "credential"}), &mut audit)
        .await
        .unwrap();
    assert_eq!(out["credential"]["token"], TOKEN);
    assert!(!out["text"].as_str().unwrap().contains(TOKEN));
    assert_eq!(
        audit,
        [Audit {
            event: "replication.credential_read",
            details: json!({})
        }]
    );
    assert!(
        !out.to_string().contains(CONTROL),
        "the control credential is never returned"
    );

    f.call(&h, &nodes_only(), json!({"action": "stop"}))
        .await
        .unwrap();
    f.call(&h, &nodes_only(), json!({"action": "remove"}))
        .await
        .unwrap();
    // Without a node there is no credential to read.
    assert_eq!(
        f.call(&h, &admin(), json!({"action": "credential"}))
            .await
            .unwrap_err(),
        "No local replication configuration"
    );
}

/// Rule 2: the checks of the original, reached through the tool.
#[tokio::test]
async fn bad_input_is_refused_and_nothing_is_saved_or_audited() {
    let f = Fixture::new().await;
    let h = host();
    let secret = "a-primary-credential-that-must-not-echo-0123456789";
    let cases = [
        (json!({"action": 7}), "action must be text"),
        (json!({"action": "destroy"}), "Unknown action \"destroy\""),
        (
            json!({"action": "start"}),
            "Invalid arguments: missing field `role`",
        ),
        (
            json!({"action": "start", "role": "boss"}),
            "Invalid arguments: unknown variant `boss`",
        ),
        (
            json!({"action": "start", "role": "primary", "path": "/etc"}),
            "Invalid arguments: unknown field `path`",
        ),
        (
            json!({"action": "start", "role": "primary", "projectPath": "/elsewhere"}),
            "Invalid arguments: unknown field `projectPath`",
        ),
        (
            json!({"action": "start", "role": "primary", "port": 80}),
            "Choose a service port between 1024 and 65535",
        ),
        (
            json!({"action": "start", "role": "primary", "port": 70000}),
            "Invalid arguments: invalid value",
        ),
        (
            json!({"action": "start", "role": "primary", "port": 9070, "advertise": "http://8.8.8.8:9070"}),
            "Advertised IP is not a local private interface",
        ),
        (
            json!({"action": "start", "role": "primary", "port": 9070, "advertise": "http://127.0.0.1:9999"}),
            "Advertised port must match the local service port",
        ),
        (
            json!({"action": "start", "role": "replica", "token": secret}),
            "Enter the Primary URL",
        ),
        (
            json!({"action": "start", "role": "replica", "primary_url": "http://primary.example.com", "token": secret}),
            "",
        ),
        (
            json!({"action": "start", "role": "replica", "primary_url": "https://user:pw@primary.example.com", "token": secret}),
            "",
        ),
    ];
    for (params, expected) in cases {
        let mut audit = Vec::new();
        let error = f
            .audited(&h, &admin(), params.clone(), &mut audit)
            .await
            .unwrap_err();
        assert!(error.starts_with(expected), "{params}: {error}");
        assert!(
            !error.contains(secret),
            "a credential is not echoed: {error}"
        );
        assert!(audit.is_empty(), "{params}: {audit:?}");
    }
    assert_eq!(setup::saved_summary(&f.root()).unwrap(), None);
    assert!(!f.root().join(".ax/command-center-node.json").exists());
    // A long unknown action is not echoed back in full.
    let error = f
        .call(&h, &admin(), json!({"action": "z".repeat(9000)}))
        .await
        .unwrap_err();
    assert!(error.len() < 160, "{}", error.len());
}

/// Rule 2: an occupied port is never taken over and its owner is left alone.
#[tokio::test]
async fn an_occupied_port_is_refused_and_its_service_is_left_running() {
    let f = Fixture::new().await;
    let other = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let port = other.local_addr().unwrap().port();
    let error = f
        .call(
            &host(),
            &admin(),
            json!({"action": "start", "role": "primary", "port": port}),
        )
        .await
        .unwrap_err();
    assert_eq!(
        error,
        "Service port is already in use; stop that service or choose another port"
    );
    assert_eq!(setup::saved_summary(&f.root()).unwrap(), None);
    // The unrelated listener still accepts connections.
    assert!(std::net::TcpStream::connect(("127.0.0.1", port)).is_ok());
}

/// Rule 4: one change at a time, across processes; the second is refused, not queued.
#[tokio::test]
async fn a_change_is_refused_while_another_process_is_changing_replication() {
    let f = Fixture::new().await;
    let h = host();
    let lock = std::fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(f.root().join(".ax/command-center-node.lock"))
        .unwrap();
    lock.try_lock_exclusive().unwrap();
    for params in [
        primary(),
        json!({"action": "stop"}),
        json!({"action": "remove"}),
    ] {
        let mut audit = Vec::new();
        let error = f
            .audited(&h, &admin(), params.clone(), &mut audit)
            .await
            .unwrap_err();
        assert!(
            error.to_lowercase().contains("another") || error.to_lowercase().contains("progress"),
            "{params}: {error}"
        );
        assert!(audit.is_empty());
    }
    assert_eq!(setup::saved_summary(&f.root()).unwrap(), None);
    // Reading is not blocked.
    f.call(&h, &admin(), json!({})).await.unwrap();
    FileExt::unlock(&lock).unwrap();
    f.call(&h, &admin(), primary()).await.unwrap();
    f.call(&h, &admin(), json!({"action": "remove"}))
        .await
        .unwrap();
}

#[tokio::test]
async fn two_starts_at_the_same_moment_leave_one_service() {
    let f = Fixture::new().await;
    let (a, b) = (host(), host());
    let caller = admin();
    let (first, second) = tokio::join!(
        f.call(&a, &caller, primary()),
        f.call(&b, &caller, primary()),
    );
    assert_eq!(
        [first.is_ok(), second.is_ok()]
            .iter()
            .filter(|ok| **ok)
            .count(),
        1,
        "{first:?} / {second:?}"
    );
    let seen = f.call(&a, &admin(), json!({})).await.unwrap();
    assert_eq!(seen["running"], true);
    let port = seen["settings"]["port"].as_u64().unwrap() as u16;
    assert!(control(port, "status").contains("200 OK"));
    f.call(&b, &admin(), json!({"action": "remove"}))
        .await
        .unwrap();
    assert!(control(port, "status").is_empty());
}

/// Rule 9: a saved, enabled service comes back; a stopped one stays stopped.
#[tokio::test]
async fn auto_start_brings_back_a_saved_service_and_respects_a_stop() {
    let f = Fixture::new().await;
    let exe = fake();
    // Nothing saved: nothing to do, no error.
    setup::auto_start_with(&f.root(), Some(&exe)).await.unwrap();
    assert_eq!(
        f.call(&host(), &admin(), json!({})).await.unwrap()["running"],
        false
    );

    f.call(&host(), &admin(), primary()).await.unwrap();
    let port = f.port().unwrap();
    // Already running: reused, not started twice.
    setup::auto_start_with(&f.root(), Some(&exe)).await.unwrap();
    assert!(control(port, "status").contains("200 OK"));

    // The service dies with the machine; the settings stay enabled.
    control(port, "stop");
    for _ in 0..50 {
        if control(port, "status").is_empty() {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    let seen = f.call(&host(), &admin(), json!({})).await.unwrap();
    assert_eq!(
        (seen["running"].clone(), seen["settings"]["enabled"].clone()),
        (json!(false), json!(true))
    );
    setup::auto_start_with(&f.root(), Some(&exe)).await.unwrap();
    assert_eq!(
        f.call(&host(), &admin(), json!({})).await.unwrap()["running"],
        true
    );

    // Stopped on purpose: not started again.
    f.call(&host(), &admin(), json!({"action": "stop"}))
        .await
        .unwrap();
    setup::auto_start_with(&f.root(), Some(&exe)).await.unwrap();
    assert_eq!(
        f.call(&host(), &admin(), json!({})).await.unwrap()["running"],
        false
    );
    f.call(&host(), &admin(), json!({"action": "remove"}))
        .await
        .unwrap();
}

/// Rule 8: without the access database the tool says so and changes nothing.
#[tokio::test]
async fn without_the_access_database_status_fails_plainly() {
    let f = Fixture::new().await;
    let error = tool::tool(
        &host(),
        &f.root(),
        &f.graph,
        Err("Access database unavailable".into()),
        &admin(),
        &json!({}),
        &mut Vec::new(),
    )
    .await
    .unwrap_err();
    assert_eq!(error, "Access database unavailable");
    let _: &Path = f.dir.path();
}

// docs/specs/headless-replication/SPEC.md: the same service, now also started
// by the headless build.

/// B3: looking at a project without replication leaves nothing behind.
#[tokio::test]
async fn status_without_setup_writes_nothing() {
    let f = Fixture::new().await;
    f.call(&host(), &admin(), json!({})).await.unwrap();
    f.call(&host(), &nodes_only(), json!({"action": "status"}))
        .await
        .unwrap();
    setup::auto_start_with(&f.root(), Some(&fake()))
        .await
        .unwrap();
    for file in [
        "command-center-node.json",
        "command-center-node-runtime.json",
    ] {
        assert!(!f.root().join(".ax").join(file).exists(), "{file}");
    }
    assert_eq!(f.port(), None);
}

/// B10: neither credential is in an answer, an audit row or a saved file,
/// except the replication credential in the answers meant to carry it.
#[tokio::test]
async fn no_answer_or_audit_row_holds_a_credential() {
    let f = Fixture::new().await;
    let h = host();
    let mut audit = Vec::new();
    let mut started = f
        .audited(&h, &admin(), primary(), &mut audit)
        .await
        .unwrap();
    // The one field that may carry the replication credential. With the
    // credentials from the environment, as here, a start does not return it.
    started.as_object_mut().unwrap().remove("credential");
    let mut seen = vec![started.to_string()];
    for params in [
        json!({}),
        json!({"action": "interfaces"}),
        json!({"action": "stop"}),
        primary(),
        json!({}),
    ] {
        let out = f.audited(&h, &admin(), params, &mut audit).await.unwrap();
        seen.push(out.to_string());
    }
    for file in [
        "command-center-node.json",
        "command-center-node-runtime.json",
    ] {
        seen.push(std::fs::read_to_string(f.root().join(".ax").join(file)).unwrap());
    }
    let out = f
        .audited(&h, &admin(), json!({"action": "remove"}), &mut audit)
        .await
        .unwrap();
    seen.push(out.to_string());
    seen.push(format!("{audit:?}"));
    assert!(audit.len() >= 4, "start, stop, start, remove: {audit:?}");
    for text in &seen {
        assert!(!text.contains(TOKEN), "{text}");
        assert!(!text.contains(CONTROL), "{text}");
    }
}

/// Failure model: a Primary set up without an advertised address answers on
/// this computer only.
#[tokio::test]
async fn start_without_advertise_binds_loopback_only() {
    let f = Fixture::new().await;
    let out = f.call(&host(), &admin(), primary()).await.unwrap();
    assert_eq!(out["settings"]["advertise"], Value::Null);
    let port = f.port().unwrap();
    assert!(control(port, "status").contains("200 OK"));
    let outside: Vec<std::net::IpAddr> = if_addrs::get_if_addrs()
        .unwrap()
        .into_iter()
        .filter(|interface| !interface.is_loopback())
        .map(|interface| interface.ip())
        .filter(std::net::IpAddr::is_ipv4)
        .collect();
    for ip in outside {
        let reached = std::net::TcpStream::connect_timeout(
            &std::net::SocketAddr::new(ip, port),
            std::time::Duration::from_millis(500),
        );
        assert!(reached.is_err(), "the service answers on {ip}");
    }
    f.call(&host(), &admin(), json!({"action": "remove"}))
        .await
        .unwrap();
}

/// D5: the IDE's MCP server and the remote server both bring a saved service
/// back at start. Together they leave one service, and neither fails the other.
#[tokio::test]
async fn concurrent_auto_starts_leave_one_service() {
    let f = Fixture::new().await;
    f.call(&host(), &admin(), primary()).await.unwrap();
    let port = f.port().unwrap();
    control(port, "stop");
    for _ in 0..50 {
        if control(port, "status").is_empty() {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    assert!(control(port, "status").is_empty(), "the service is down");

    let (root, exe) = (f.root(), fake());
    let (first, second) = tokio::join!(
        setup::auto_start_with(&root, Some(&exe)),
        setup::auto_start_with(&root, Some(&exe)),
    );
    // One starts it. The other finds it running, or finds the change under way.
    assert!(first.is_ok() || second.is_ok(), "{first:?} / {second:?}");
    for result in [&first, &second] {
        if let Err(error) = result {
            assert_eq!(
                error,
                "Replication is being changed by another Ax process; retry shortly"
            );
        }
    }
    assert!(control(port, "status").contains("200 OK"));
    let seen = f.call(&host(), &admin(), json!({})).await.unwrap();
    assert_eq!(seen["running"], true);
    assert_eq!(seen["settings"]["port"], port);
    f.call(&host(), &admin(), json!({"action": "remove"}))
        .await
        .unwrap();
    assert!(control(port, "status").is_empty());
}
