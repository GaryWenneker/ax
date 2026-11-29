//! `ax server` in the headless build: docs/specs/headless-replication/SPEC.md.
//!
//! Every test runs the built `ax` with its own home folder, so the machine's
//! access database and credential store are never touched.

mod common;

use std::path::Path;
use std::process::{Command, Stdio};

use common::ax_bin;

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

/// R1: a build without the web interface says so, on the line scripts read.
#[cfg(not(feature = "web"))]
#[test]
fn version_names_the_headless_build() {
    let home = tempfile::tempdir().unwrap();
    let out = ax(home.path()).arg("version").output().unwrap();
    assert!(out.status.success());
    // The name is printed in the accent color, also into a pipe.
    let plain = String::from_utf8_lossy(&out.stdout)
        .replace("\u{1b}[1m", "")
        .replace("\u{1b}[36m", "")
        .replace("\u{1b}[39m", "")
        .replace("\u{1b}[0m", "");
    assert_eq!(
        plain,
        format!("ax {} (headless)\n", env!("CARGO_PKG_VERSION"))
    );
}

/// A3: without the `replication` feature the command does not exist.
#[cfg(not(feature = "replication"))]
#[test]
fn server_is_unknown_without_the_replication_feature() {
    let home = tempfile::tempdir().unwrap();
    let out = ax(home.path()).args(["server", "--help"]).output().unwrap();
    assert!(!out.status.success());
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        stderr.contains("unrecognized subcommand 'server'"),
        "{stderr}"
    );
}

#[cfg(feature = "replication")]
mod with_replication {
    use super::*;
    use std::net::TcpListener;
    use std::path::PathBuf;
    use std::process::Child;
    use std::time::{Duration, Instant};

    const TOKEN_ENV: &str = "AX_SERVER_KNOWLEDGE_TOKEN";
    const TOKEN: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";
    const OTHER_TOKEN: &str = "fedcba9876543210fedcba9876543210fedcba9876543210fedcba9876543210";

    struct Node {
        _dir: tempfile::TempDir,
        home: tempfile::TempDir,
        root: PathBuf,
        config: PathBuf,
    }

    /// Stops the service when the test ends, also when it fails.
    struct Service(Child);
    impl Drop for Service {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }

    fn run(node: &Node, token: &str, args: &[&str]) -> (bool, String, String) {
        let out = ax(node.home.path())
            .env(TOKEN_ENV, token)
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

    fn must(node: &Node, token: &str, args: &[&str]) -> String {
        let (ok, stdout, stderr) = run(node, token, args);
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
        must(&node, TOKEN, &["init"]);
        let root = node.root.to_str().unwrap().to_owned();
        let config = node.config.to_str().unwrap().to_owned();
        let mut args = vec![
            "server",
            "init",
            "--config",
            &config,
            "--role",
            role,
            "--cluster",
            "studio",
            "--project",
            "knowledge",
            "--path",
            &root,
        ];
        if let Some(url) = primary {
            args.extend(["--primary", url]);
        }
        must(&node, TOKEN, &args);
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

    /// Memories whose title is `title`, found by searching for it. A cue name
    /// is not used: replication carries the memory, not its cue.
    fn recalled(node: &Node, title: &str) -> Vec<serde_json::Value> {
        let out = must(node, TOKEN, &["recall", title, "--json"]);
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

    fn pending_rules(node: &Node) -> Vec<PathBuf> {
        let dir = ax_policy::paths::pending_rules_dir(&node.root.join(".ax"));
        std::fs::read_dir(dir)
            .map(|entries| entries.flatten().map(|e| e.path()).collect())
            .unwrap_or_default()
    }

    /// B1: the remote server of this build is compiled with the tool. Without
    /// `ax-mcp/replication` this does not compile.
    #[test]
    fn the_remote_server_of_this_build_has_the_replication_tool() {
        // In-process MCP code reads the home of this process: keep it temporary.
        common::isolated_home();
        let tool = ax_mcp::remote::replication::definition();
        assert_eq!(tool["name"], "ax_replication");
    }

    /// A1: the headless build has the command, with these actions and no other.
    #[test]
    fn server_help_lists_its_actions() {
        let home = tempfile::tempdir().unwrap();
        let out = ax(home.path()).args(["server", "--help"]).output().unwrap();
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        let help = String::from_utf8_lossy(&out.stdout);
        let actions: Vec<&str> = help
            .lines()
            .skip_while(|line| line.trim() != "Commands:")
            .skip(1)
            .take_while(|line| !line.trim().is_empty())
            .filter_map(|line| line.split_whitespace().next())
            .filter(|name| *name != "help")
            .collect();
        assert_eq!(
            actions,
            ["init", "run", "discover", "enroll", "sync", "apply", "status"]
        );
    }

    /// A5: `init` never overwrites a configuration.
    #[test]
    fn init_refuses_to_overwrite_a_configuration() {
        let node = node("primary", None);
        let before = std::fs::read(&node.config).unwrap();
        let (ok, _, stderr) = run(
            &node,
            TOKEN,
            &[
                "server",
                "init",
                "--config",
                node.config.to_str().unwrap(),
                "--role",
                "primary",
                "--cluster",
                "other",
                "--project",
                "knowledge",
                "--path",
                node.root.to_str().unwrap(),
            ],
        );
        assert!(!ok);
        assert!(
            stderr.contains("cannot create configuration without overwriting"),
            "{stderr}"
        );
        assert_eq!(std::fs::read(&node.config).unwrap(), before);
    }

    /// A6: a managed service needs its control credential.
    #[test]
    fn managed_run_without_its_control_credential_is_refused() {
        let node = node("primary", None);
        let (ok, _, stderr) = run(
            &node,
            TOKEN,
            &[
                "server",
                "run",
                "--config",
                node.config.to_str().unwrap(),
                "--bind",
                "127.0.0.1:0",
                "--push-port",
                "0",
                "--managed",
            ],
        );
        assert!(!ok);
        assert!(
            stderr.contains("managed node control credential is missing"),
            "{stderr}"
        );
    }

    const CONTROL: &str = "control-0123456789abcdef0123456789abcdef0123456789abcdef";

    /// Asks the managed service on `port` to do `action`, as the setup code does.
    fn managed(port: u16, action: &str) -> String {
        use std::io::{Read, Write};
        let Ok(mut stream) = std::net::TcpStream::connect(("127.0.0.1", port)) else {
            return String::new();
        };
        let request = format!(
            "POST /managed/{action} HTTP/1.1\r\nhost: 127.0.0.1\r\nauthorization: Bearer {CONTROL}\r\ncontent-length: 0\r\nconnection: close\r\n\r\n"
        );
        let _ = stream.write_all(request.as_bytes());
        let mut answer = String::new();
        let _ = stream.read_to_string(&mut answer);
        answer
    }

    /// Stops the managed service on this port when the test ends.
    struct Managed(u16);
    impl Drop for Managed {
        fn drop(&mut self) {
            managed(self.0, "stop");
        }
    }

    /// D5: a saved, enabled service is started again when the IDE's MCP server
    /// starts, by the headless build, as `ax server run --managed`.
    #[test]
    fn serve_mcp_brings_a_saved_service_back() {
        let node = node("primary", None);
        let port = free_port();
        let saved = serde_json::json!({
            "config": {
                "schema_version": 1,
                "cluster_id": "studio",
                "node_id": "11111111-2222-4333-8444-555555555555",
                "role": "primary",
                "primary_url": null,
                "projects": [{
                    "id": "knowledge",
                    "path": node.root,
                    "token_env": "AX_COMMAND_CENTER_REPLICATION_TOKEN",
                }],
            },
            "port": port,
            "advertise": null,
            "enabled": true,
        });
        std::fs::write(
            node.root.join(".ax/command-center-node.json"),
            saved.to_string(),
        )
        .unwrap();
        assert!(managed(port, "status").is_empty(), "nothing runs yet");

        let _stop = Managed(port);
        // The MCP server reads its closed input and ends; the service stays.
        let mut mcp = ax(node.home.path())
            .env("AX_COMMAND_CENTER_REPLICATION_TOKEN", TOKEN)
            .env("AX_COMMAND_CENTER_NODE_CONTROL", CONTROL)
            .current_dir(&node.root)
            .args(["serve", "--mcp", "--path"])
            .arg(&node.root)
            // A closed input: without this the child inherits the runner's stdin,
            // which stays open on Windows.
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        // The MCP server first waits until the saved service answers. On Windows a
        // probe of a port nobody listens on yet takes about two seconds instead of
        // failing at once, so that wait is far longer there.
        let limit = if cfg!(windows) { 180 } else { 60 };
        let deadline = Instant::now() + Duration::from_secs(limit);
        while mcp.try_wait().unwrap().is_none() {
            if Instant::now() > deadline {
                let _ = mcp.kill();
                panic!("ax serve --mcp did not end on a closed input");
            }
            std::thread::sleep(Duration::from_millis(100));
        }

        let answer = managed(port, "status");
        assert!(answer.contains("200 OK"), "{answer}");
        assert!(
            answer.contains("11111111-2222-4333-8444-555555555555"),
            "{answer}"
        );
        assert!(!answer.contains(TOKEN) && !answer.contains(CONTROL));
        managed(port, "stop");
        let deadline = Instant::now() + Duration::from_secs(10);
        while !managed(port, "status").is_empty() {
            assert!(Instant::now() < deadline, "the service did not stop");
            std::thread::sleep(Duration::from_millis(100));
        }
    }

    /// C1: a memory of the Primary is readable on the Replica after `apply`;
    /// a rule of the Primary waits for review there and is not active.
    #[test]
    fn two_nodes_apply_a_memory_and_stage_policy_for_review() {
        let primary = node("primary", None);
        must(
            &primary,
            TOKEN,
            &[
                "remember",
                "The Primary keeps the release checklist.",
                "--title",
                "Release checklist",
                "--trigger",
                "release-checklist",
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
        must(&primary, TOKEN, &["policy", "index"]);

        let port = free_port();
        let _service = serve(&primary, port);
        let replica = node("replica", Some(&format!("http://127.0.0.1:{port}")));
        assert!(recalled(&replica, "Release checklist").is_empty());
        // A replica pairs with its Primary once before it may sync.
        must(
            &replica,
            TOKEN,
            &[
                "server",
                "enroll",
                "--config",
                replica.config.to_str().unwrap(),
            ],
        );

        must(
            &replica,
            TOKEN,
            &[
                "server",
                "apply",
                "--config",
                replica.config.to_str().unwrap(),
            ],
        );

        let found = recalled(&replica, "Release checklist");
        assert_eq!(found.len(), 1, "{found:?}");
        assert_eq!(found[0]["body"], "The Primary keeps the release checklist.");
        // Under the Primary's identity, not as a memory of this node.
        let source = found[0]["source"].as_str().unwrap();
        assert!(
            source.starts_with("ax-replica:studio:knowledge:"),
            "{source}"
        );
        let staged: Vec<String> = pending_rules(&replica)
            .iter()
            .filter(|path| path.extension().is_some_and(|e| e == "mdc"))
            .map(|path| std::fs::read_to_string(path).unwrap())
            .filter(|rule| rule.contains("A rule that exists on the Primary."))
            .collect();
        assert_eq!(staged.len(), 1, "the Primary's rule waits for review");
        assert!(staged[0].contains("status: pending"), "{}", staged[0]);
        let active = must(&replica, TOKEN, &["policy", "rules"]);
        assert!(!active.contains("primary-only"), "{active}");
    }

    /// C2: a Replica with a wrong credential gets nothing and says the sync failed.
    #[test]
    fn a_wrong_credential_changes_nothing_on_the_replica() {
        let primary = node("primary", None);
        must(
            &primary,
            TOKEN,
            &[
                "remember",
                "Only for nodes that know the credential.",
                "--title",
                "Kept back",
                "--trigger",
                "kept-back",
                "--json",
            ],
        );
        let port = free_port();
        let _service = serve(&primary, port);
        let replica = node("replica", Some(&format!("http://127.0.0.1:{port}")));
        let config = replica.config.to_str().unwrap().to_owned();

        let (ok, _, stderr) = run(
            &replica,
            OTHER_TOKEN,
            &["server", "apply", "--config", &config],
        );
        assert!(!ok);
        assert!(stderr.contains("sync failed"), "{stderr}");
        assert!(!stderr.contains(TOKEN) && !stderr.contains(OTHER_TOKEN));

        assert!(recalled(&replica, "Kept back").is_empty());
        assert!(pending_rules(&replica).is_empty());
        let status = must(&replica, TOKEN, &["server", "status", "--config", &config]);
        let status: serde_json::Value = serde_json::from_str(&status).unwrap();
        assert_eq!(status["projects"][0]["replication"]["status"], "failed");
    }
}
