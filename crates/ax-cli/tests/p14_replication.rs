//! P14-R09 (AC01, AC02): replication of a project across a Primary and two
//! Replicas, end to end with the built `ax`.
//!
//! - A Replica's contribution reaches the other Replica through the
//!   Primary's merge, under a replica identity (decision 1).
//! - When the Primary revokes one Replica's project access, that Replica's
//!   next sync is refused and its binding records the refusal (decisions 5
//!   and 6), and its contributions leave the Primary's merge (decision 2).
//! - Copies already applied on the other Replica stay there: deletion does
//!   not cross nodes (OD-37 q4, a documented limitation).
//! - Policy from the Primary is staged for review, never applied.
//!
//! Every node runs with its own home, so the machine's access database and
//! credential store are never touched (the harness of `server_command.rs`).
#![cfg(feature = "replication")]

mod common;

use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use common::ax_bin;

const TOKEN_ENV: &str = "AX_SERVER_KNOWLEDGE_TOKEN";
const TOKEN: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";
const CLUSTER: &str = "studio";
const PROJECT: &str = "knowledge";

const PRIMARY_BODY: &str = "The Primary keeps the release checklist in docs/release.md.";
const REPLICA_BODY: &str = "Replica one measured the import at forty seconds on cold cache.";

fn ax(home: &Path) -> Command {
    let mut cmd = Command::new(ax_bin());
    cmd.env("HOME", home)
        .env("AX_HOME_DIR", home)
        .env("USERPROFILE", home)
        .env_remove("AX_GLOBAL_DB")
        .env_remove("AX_USAGE_DB")
        .env_remove("AX_COMMAND_CENTER_NODE_CONTROL")
        .env_remove("AX_COMMAND_CENTER_REPLICATION_TOKEN")
        .env("AX_NO_UPDATE_CHECK", "1")
        .env("NO_COLOR", "1")
        .stdin(Stdio::null());
    cmd
}

struct Node {
    _dir: tempfile::TempDir,
    home: tempfile::TempDir,
    root: PathBuf,
    config: PathBuf,
}

impl Node {
    fn config(&self) -> String {
        self.config.to_str().unwrap().to_owned()
    }

    /// The node id `ax server init` wrote into the configuration.
    fn node_id(&self) -> String {
        let text = std::fs::read_to_string(&self.config).unwrap();
        let value: serde_json::Value = serde_json::from_str(&text).unwrap();
        value["node_id"].as_str().expect("node_id").to_owned()
    }
}

/// Stops the service when the test ends, also when it fails.
struct Service(Child);
impl Drop for Service {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn run(node: &Node, args: &[&str]) -> (bool, String, String) {
    let out = ax(node.home.path())
        .env(TOKEN_ENV, TOKEN)
        .current_dir(&node.root)
        .args(args)
        .output()
        .expect("spawn ax");
    (
        out.status.success(),
        String::from_utf8_lossy(&out.stdout).into_owned(),
        String::from_utf8_lossy(&out.stderr).into_owned(),
    )
}

fn must(node: &Node, args: &[&str]) -> String {
    let (ok, stdout, stderr) = run(node, args);
    assert!(ok, "ax {args:?}\nstdout {stdout}\nstderr {stderr}");
    stdout
}

/// An initialized project with its own home, and a node configuration.
fn node(role: &str, primary: Option<&str>) -> Node {
    let dir = tempfile::tempdir().unwrap();
    let home = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap().join("project");
    std::fs::create_dir(&root).unwrap();
    std::fs::write(root.join("main.rs"), "fn main() {}\n").unwrap();
    let config = dir.path().canonicalize().unwrap().join("node.json");
    let node = Node {
        _dir: dir,
        home,
        root,
        config,
    };
    must(&node, &["init"]);
    let root = node.root.to_str().unwrap().to_owned();
    let config = node.config();
    let mut args = vec![
        "server",
        "init",
        "--config",
        &config,
        "--role",
        role,
        "--cluster",
        CLUSTER,
        "--project",
        PROJECT,
        "--path",
        &root,
    ];
    if let Some(url) = primary {
        args.extend(["--primary", url]);
    }
    must(&node, &args);
    node
}

fn free_port() -> u16 {
    TcpListener::bind(("127.0.0.1", 0))
        .unwrap()
        .local_addr()
        .unwrap()
        .port()
}

/// Starts `ax server run` for `node` and waits until it accepts connections.
fn serve(node: &Node, port: u16) -> Service {
    let child = ax(node.home.path())
        .env(TOKEN_ENV, TOKEN)
        .current_dir(&node.root)
        .args(["server", "run", "--config"])
        .arg(&node.config)
        .args(["--bind", &format!("127.0.0.1:{port}"), "--push-port", "0"])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .expect("spawn ax server run");
    let mut service = Service(child);
    let deadline = Instant::now() + Duration::from_secs(60);
    loop {
        if std::net::TcpStream::connect(("127.0.0.1", port)).is_ok() {
            return service;
        }
        if let Some(status) = service.0.try_wait().unwrap() {
            panic!("ax server run stopped before it listened: {status}");
        }
        assert!(Instant::now() < deadline, "ax server run never listened");
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// Memories whose title is `title`, found by searching for it.
fn recalled(node: &Node, title: &str) -> Vec<serde_json::Value> {
    let out = must(node, &["recall", title, "--json"]);
    let value: serde_json::Value =
        serde_json::from_str(&out).unwrap_or_else(|e| panic!("{e}: {out}"));
    value["matches"]
        .as_array()
        .cloned()
        .unwrap_or_default()
        .into_iter()
        .filter(|found| found["title"] == title)
        .collect()
}

/// The memories of the revision a Replica staged last from `primary`.
fn staged_memories(replica: &Node, primary: &Node) -> Vec<serde_json::Value> {
    let mirror = replica
        .root
        .join(".ax/server/replicas")
        .join(CLUSTER)
        .join(PROJECT)
        .join(primary.node_id());
    let current: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(mirror.join("current.json")).unwrap())
            .unwrap();
    let revision = current["revision"].as_str().expect("revision");
    let text = std::fs::read_to_string(mirror.join(revision).join("state/memories.json")).unwrap();
    serde_json::from_str(&text).unwrap()
}

fn bodies(memories: &[serde_json::Value]) -> Vec<String> {
    memories
        .iter()
        .filter_map(|m| m["body"].as_str().map(str::to_owned))
        .collect()
}

fn pending_rules(node: &Node) -> Vec<String> {
    let dir = ax_policy::paths::pending_rules_dir(&node.root.join(".ax"));
    std::fs::read_dir(dir)
        .map(|entries| {
            entries
                .flatten()
                .map(|e| e.path())
                .filter(|path| path.extension().is_some_and(|e| e == "mdc"))
                .map(|path| std::fs::read_to_string(path).unwrap())
                .collect()
        })
        .unwrap_or_default()
}

fn runtime() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap()
}

/// The replication binding a Replica recorded in its project database.
fn binding(node: &Node) -> ax_db::replication_binding::Binding {
    runtime().block_on(async {
        let db = ax_db::Database::open(&node.root.join(".ax").join("ax.db"))
            .await
            .expect("open ax.db");
        ax_db::replication_binding::read_recorded(db.pool())
            .await
            .expect("read binding")
            .expect("a binding")
    })
}

/// The Primary revokes `replica`'s access to the project in its own access
/// database (`<home>/.ax/global.db`, as `ax server run` resolves it).
fn revoke(primary: &Node, replica: &Node) {
    let path = primary.home.path().join(".ax").join("global.db");
    let node_id = replica.node_id();
    let revoked = runtime().block_on(async {
        let pool = ax_global_db::open_pool(&path, false)
            .await
            .expect("open the Primary's access database");
        let revoked = ax_global_db::access::revoke_node_project(&pool, &node_id, PROJECT)
            .await
            .expect("revoke");
        pool.close().await;
        revoked
    });
    assert!(revoked, "{node_id} had no live grant for {PROJECT}");
}

#[test]
fn a_revoked_replica_leaves_the_merge_and_applied_copies_stay() {
    let primary = node("primary", None);
    must(
        &primary,
        &[
            "remember",
            PRIMARY_BODY,
            "--title",
            "Release checklist",
            "--json",
        ],
    );
    let rules = primary.root.join(".agents/rules");
    std::fs::create_dir_all(&rules).unwrap();
    std::fs::write(
        rules.join("primary-only.mdc"),
        "---\nid: primary-only\nlevel: INFO\nalwaysApply: true\nenabled: true\n---\n\n# Primary only\n\nA rule that exists on the Primary.\n",
    )
    .unwrap();
    must(&primary, &["policy", "index"]);

    let port = free_port();
    let _service = serve(&primary, port);
    let url = format!("http://127.0.0.1:{port}");

    // Replica one pairs, writes a memory of its own and contributes it.
    let one = node("replica", Some(&url));
    must(&one, &["server", "enroll", "--config", &one.config()]);
    must(
        &one,
        &[
            "remember",
            REPLICA_BODY,
            "--title",
            "Cold import timing",
            "--json",
        ],
    );
    must(&one, &["server", "sync", "--config", &one.config()]);
    let bound = binding(&one);
    assert_eq!(bound.cluster_id, CLUSTER);
    assert_eq!(bound.project_id, PROJECT);
    assert!(bound.last_success_ms.is_some(), "{bound:?}");
    assert!(bound.refused_at_ms.is_none(), "{bound:?}");

    // Replica two pairs and applies: both memories arrive.
    let two = node("replica", Some(&url));
    must(&two, &["server", "enroll", "--config", &two.config()]);
    must(&two, &["server", "apply", "--config", &two.config()]);
    let staged = bodies(&staged_memories(&two, &primary));
    assert!(staged.iter().any(|b| b == PRIMARY_BODY), "{staged:?}");
    assert!(staged.iter().any(|b| b == REPLICA_BODY), "{staged:?}");

    // The Primary's memory arrives byte for byte, under a replica identity.
    let found = recalled(&two, "Release checklist");
    assert_eq!(found.len(), 1, "{found:?}");
    assert_eq!(found[0]["body"], PRIMARY_BODY);
    let source = found[0]["source"].as_str().unwrap_or_default();
    assert!(
        source.starts_with(&format!("ax-replica:{CLUSTER}:{PROJECT}:")),
        "{source}"
    );
    let applied = recalled(&two, "Cold import timing");
    assert_eq!(applied.len(), 1, "{applied:?}");
    assert_eq!(applied[0]["body"], REPLICA_BODY);

    // Policy from the Primary waits for review.
    let staged_rules: Vec<String> = pending_rules(&two)
        .into_iter()
        .filter(|rule| rule.contains("A rule that exists on the Primary."))
        .collect();
    assert_eq!(staged_rules.len(), 1, "{staged_rules:?}");
    assert!(staged_rules[0].contains("status: pending"));
    let active = must(&two, &["policy", "rules"]);
    assert!(!active.contains("primary-only"), "{active}");

    // The Primary revokes replica one's project access.
    let before = binding(&one);
    revoke(&primary, &one);

    // Its next sync is refused; the binding records the refusal and keeps
    // the last success.
    let (ok, _, stderr) = run(&one, &["server", "sync", "--config", &one.config()]);
    assert!(!ok, "a revoked replica synced");
    assert!(!stderr.contains(TOKEN));
    let refused = binding(&one);
    assert!(refused.refused_at_ms.is_some(), "{refused:?}");
    assert_eq!(refused.last_success_ms, before.last_success_ms);

    // Replica two's next sync no longer carries replica one's memory...
    must(&two, &["server", "sync", "--config", &two.config()]);
    let staged = bodies(&staged_memories(&two, &primary));
    assert!(staged.iter().any(|b| b == PRIMARY_BODY), "{staged:?}");
    assert!(!staged.iter().any(|b| b == REPLICA_BODY), "{staged:?}");

    // ...but the copy it applied before stays: deletion does not cross
    // nodes (OD-37 q4).
    let kept = recalled(&two, "Cold import timing");
    assert_eq!(kept.len(), 1, "{kept:?}");
    assert_eq!(kept[0]["body"], REPLICA_BODY);
}
