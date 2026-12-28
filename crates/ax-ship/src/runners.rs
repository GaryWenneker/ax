//! Execute impacted tests via per-language runner hints (cargo / pytest / jest / go).

use std::collections::HashMap;
use std::process::Command;
use std::time::Duration;

use ax_remote::ShipConfig;
use ax_tia::TiaResult;

/// Run impacted tests grouped by detected runner. Returns true when all succeed
/// (or when there are no tests).
pub async fn run_impacted_tests(config: &ShipConfig, tia: &TiaResult) -> bool {
    if tia.tests.is_empty() {
        return true;
    }

    let mut by_runner: HashMap<String, Vec<&str>> = HashMap::new();
    for t in &tia.tests {
        let key = runner_family(
            &t.runner_hint,
            &t.file_path,
            &config.quality_gate.tests.runner,
        );
        by_runner.entry(key).or_default().push(t.name.as_str());
    }

    let mut ok = true;
    for (family, names) in by_runner {
        if !run_family(&family, &names, config).await {
            ok = false;
        }
    }
    ok
}

fn runner_family(hint: &str, file_path: &str, configured: &str) -> String {
    let h = hint.to_ascii_lowercase();
    let p = file_path.to_ascii_lowercase();
    if h.starts_with("cargo ") || p.ends_with(".rs") {
        "cargo".into()
    } else if h.starts_with("pytest") || p.ends_with(".py") {
        "pytest".into()
    } else if h.contains("jest")
        || h.contains("vitest")
        || p.ends_with(".ts")
        || p.ends_with(".tsx")
        || p.ends_with(".js")
        || p.ends_with(".jsx")
    {
        if h.contains("jest") || configured.to_ascii_lowercase().contains("jest") {
            "jest".into()
        } else {
            "vitest".into()
        }
    } else if h.starts_with("go test") || p.ends_with("_test.go") || p.ends_with(".go") {
        "go".into()
    } else {
        "configured".into()
    }
}

/// Runs one runner without blocking the async runtime. The runner gets its
/// own process group, so a timeout stops the test processes it started too.
/// Because that group is not the terminal's foreground group, a Ctrl+C does
/// not reach it; a cancelled evaluate (the CLI drops it on Ctrl+C, an MCP
/// request is dropped, the runtime shuts down) stops the group through
/// [`RunnerGroup`].
async fn run_family(family: &str, names: &[&str], config: &ShipConfig) -> bool {
    if names.is_empty() {
        return true;
    }
    let mut command = tokio::process::Command::from(family_command(family, names, config));
    command.kill_on_drop(true);
    // The runner reports on our stderr. Our stdout carries data: the JSON of
    // `ax ship --ci`, and the protocol when the MCP server runs the gate. A
    // runner that inherits it puts its report in front of that data.
    command.stdout(std::process::Stdio::from(std::io::stderr()));
    #[cfg(unix)]
    command.process_group(0);
    let Ok(mut child) = command.spawn() else {
        return false;
    };
    let mut group = RunnerGroup::new(&child);
    let limit = config.quality_gate.tests.timeout_secs;
    if limit == 0 {
        let ok = matches!(child.wait().await, Ok(status) if status.success());
        group.finished();
        return ok;
    }
    match tokio::time::timeout(Duration::from_secs(limit), child.wait()).await {
        Ok(Ok(status)) => {
            group.finished();
            status.success()
        }
        Ok(Err(_)) => false,
        Err(_) => {
            tracing::warn!(
                family,
                timeout_secs = limit,
                "impacted tests timed out; stopping the runner"
            );
            drop(group);
            let _ = child.kill().await;
            false
        }
    }
}

/// The runner's process group, killed when this is dropped before the
/// runner finished: on a timeout, and when the evaluate is cancelled.
struct RunnerGroup {
    #[cfg(unix)]
    pgid: Option<i32>,
}

impl RunnerGroup {
    fn new(child: &tokio::process::Child) -> Self {
        #[cfg(not(unix))]
        let _ = child;
        Self {
            #[cfg(unix)]
            pgid: child.id().and_then(|pid| i32::try_from(pid).ok()),
        }
    }

    /// The runner exited on its own and was reaped; its pid may be reused,
    /// so the group is left alone.
    fn finished(&mut self) {
        #[cfg(unix)]
        {
            self.pgid = None;
        }
    }
}

impl Drop for RunnerGroup {
    fn drop(&mut self) {
        #[cfg(unix)]
        if let Some(pgid) = self.pgid.take() {
            // SAFETY: killpg only sends a signal; the group id is the
            // runner's own pid because it was started with process_group(0),
            // and the runner has not been reaped (`finished` was not called).
            unsafe {
                libc::killpg(pgid, libc::SIGKILL);
            }
        }
    }
}

fn family_command(family: &str, names: &[&str], config: &ShipConfig) -> Command {
    let filter = names.join("|");
    match family {
        "cargo" => cargo_command(&["test"], names),
        "pytest" => {
            let mut command = Command::new("pytest");
            command.arg("-k").arg(names.join(" or "));
            command
        }
        "jest" => {
            let mut command = Command::new("npx");
            command.args(["jest", "-t", &filter]);
            command
        }
        "vitest" => {
            let mut command = Command::new("npx");
            command.args(["vitest", "run", "-t", &filter]);
            command
        }
        "go" => {
            let mut command = Command::new("go");
            command.args(["test", "./...", "-run", &filter]);
            command
        }
        _ => configured_command(&config.quality_gate.tests.runner, names),
    }
}

/// `cargo <args> -- <names>`: cargo takes a single positional filter, so
/// several names go to libtest after `--`. They are name filters, never
/// libtest's `--exact`: that matches a test's full path (`module::name`),
/// which a test node does not carry, and a name that is not the full path
/// runs no test while cargo still exits 0. A filter may run a few more
/// tests but never none. `ax-tia` builds its runner hints the same way.
fn cargo_command(args: &[&str], names: &[&str]) -> Command {
    let mut command = Command::new("cargo");
    command.args(args).arg("--").args(names);
    command
}

/// The configured runner (`quality_gate.tests.runner`). A `{filter}` argument
/// becomes the names joined with `|`; without one the names are appended as
/// arguments (after `--` for a cargo runner).
fn configured_command(runner: &str, names: &[&str]) -> Command {
    let filter = names.join("|");
    let mut parts = runner.split_whitespace();
    let program = parts.next().unwrap_or("cargo");
    let args: Vec<&str> = parts.collect();
    if args.contains(&"{filter}") {
        let mut command = Command::new(program);
        for arg in args {
            command.arg(if arg == "{filter}" {
                filter.as_str()
            } else {
                arg
            });
        }
        return command;
    }
    if program == "cargo" {
        return cargo_command(&args, names);
    }
    let mut command = Command::new(program);
    command.args(args).args(names);
    command
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classifies_rust_hint() {
        assert_eq!(
            runner_family("cargo test foo -- --exact", "src/lib.rs", "cargo test"),
            "cargo"
        );
    }

    #[test]
    fn classifies_pytest() {
        assert_eq!(
            runner_family("pytest -k test_x", "tests/test_x.py", "cargo test"),
            "pytest"
        );
    }

    #[test]
    fn pytest_filter_stays_one_argument() {
        let hostile = "ok; touch /tmp/ax-ship-pwned";
        let command = family_command("pytest", &[hostile], &ShipConfig::default());
        let program = command.get_program().to_string_lossy();
        assert_eq!(program, "pytest");
        let args: Vec<_> = command
            .get_args()
            .map(|arg| arg.to_string_lossy().into_owned())
            .collect();
        assert_eq!(args, vec!["-k", hostile]);
    }

    fn args(command: &Command) -> Vec<String> {
        command
            .get_args()
            .map(|arg| arg.to_string_lossy().into_owned())
            .collect()
    }

    /// `cargo test a b` is rejected by cargo ("unexpected argument"); several
    /// filters go to libtest after `--`.
    #[test]
    fn cargo_gets_several_filters_after_the_separator() {
        let command = family_command("cargo", &["one", "two"], &ShipConfig::default());
        assert_eq!(command.get_program().to_string_lossy(), "cargo");
        assert_eq!(args(&command), vec!["test", "--", "one", "two"]);
    }

    /// A test node carries `tax_is_a_fifth`, not `price_test::tax_is_a_fifth`.
    /// With `--exact` libtest runs no test for that name and cargo exits 0,
    /// so the gate would call an impacted test passed without running it.
    #[test]
    fn cargo_filters_by_name_and_never_by_exact_path() {
        let command = family_command("cargo", &["tax_is_a_fifth"], &ShipConfig::default());
        assert!(!args(&command).iter().any(|arg| arg == "--exact"));
        let command = configured_command("cargo test --workspace", &["tax_is_a_fifth"]);
        assert!(!args(&command).iter().any(|arg| arg == "--exact"));
    }

    #[test]
    fn configured_runner_fills_the_filter_placeholder() {
        let command = configured_command("npx mocha --grep {filter}", &["a", "b"]);
        assert_eq!(command.get_program().to_string_lossy(), "npx");
        assert_eq!(args(&command), vec!["mocha", "--grep", "a|b"]);
    }

    #[test]
    fn configured_runner_without_placeholder_gets_the_names_as_arguments() {
        let command = configured_command("./run-tests.sh --ci", &["a", "b"]);
        assert_eq!(args(&command), vec!["--ci", "a", "b"]);
        let command = configured_command("cargo test --workspace", &["a", "b"]);
        assert_eq!(args(&command), vec!["test", "--workspace", "--", "a", "b"]);
    }

    #[cfg(unix)]
    fn hanging_runner(dir: &std::path::Path, marker: &std::path::Path) -> (ShipConfig, TiaResult) {
        use std::os::unix::fs::PermissionsExt;
        let script = dir.join("hang.sh");
        std::fs::write(
            &script,
            format!(
                "#!/bin/sh\n(sleep 2; touch '{}') &\nwait\n",
                marker.display()
            ),
        )
        .unwrap();
        std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
        let mut config = ShipConfig::default();
        config.quality_gate.tests.runner = format!("{} {{filter}}", script.display());
        config.quality_gate.tests.timeout_secs = 60;
        let tia = TiaResult {
            tests: vec![ax_tia::ImpactedTest {
                id: "t".into(),
                name: "t".into(),
                file_path: "tests/t.unknown".into(),
                qualified_name: "t".into(),
                runner_hint: String::new(),
            }],
            test_files: vec![],
            dirty_node_count: 0,
        };
        (config, tia)
    }

    /// An evaluate that is cancelled (Ctrl+C in the CLI, a dropped MCP
    /// request, a dropped runtime) stops the runner's whole process group,
    /// not only the runner itself: the runner is not in the terminal's
    /// foreground group, so nothing else would stop its children.
    #[cfg(unix)]
    #[tokio::test(flavor = "current_thread")]
    async fn a_cancelled_evaluate_stops_the_runners_children() {
        let dir = tempfile::tempdir().unwrap();
        let marker = dir.path().join("still-running");
        let (config, tia) = hanging_runner(dir.path(), &marker);
        let cancelled = tokio::time::timeout(
            std::time::Duration::from_millis(500),
            run_impacted_tests(&config, &tia),
        )
        .await;
        assert!(cancelled.is_err(), "the runner finished before the cancel");
        std::thread::sleep(std::time::Duration::from_secs(3));
        assert!(
            !marker.exists(),
            "a child of the runner outlived the cancelled evaluate"
        );
    }

    /// A hanging runner must not hold the evaluate (and a Tokio worker)
    /// forever: it is stopped with its whole process group at the timeout.
    #[cfg(unix)]
    #[tokio::test(flavor = "current_thread")]
    async fn a_hanging_runner_is_stopped_at_the_timeout() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let marker = dir.path().join("still-running");
        let script = dir.path().join("hang.sh");
        std::fs::write(
            &script,
            format!(
                "#!/bin/sh\n(sleep 3; touch '{}') &\nwait\n",
                marker.display()
            ),
        )
        .unwrap();
        std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
        let mut config = ShipConfig::default();
        config.quality_gate.tests.runner = format!("{} {{filter}}", script.display());
        config.quality_gate.tests.timeout_secs = 1;
        let tia = TiaResult {
            tests: vec![ax_tia::ImpactedTest {
                id: "t".into(),
                name: "t".into(),
                file_path: "tests/t.unknown".into(),
                qualified_name: "t".into(),
                runner_hint: String::new(),
            }],
            test_files: vec![],
            dirty_node_count: 0,
        };
        let ticks = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let ticker = {
            let ticks = ticks.clone();
            tokio::spawn(async move {
                loop {
                    tokio::time::sleep(std::time::Duration::from_millis(50)).await;
                    ticks.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                }
            })
        };
        let started = std::time::Instant::now();
        let ok = run_impacted_tests(&config, &tia).await;
        let took = started.elapsed();
        ticker.abort();
        assert!(!ok, "a timed-out runner is a failure");
        assert!(took < std::time::Duration::from_secs(3), "waited {took:?}");
        assert!(
            ticks.load(std::sync::atomic::Ordering::SeqCst) > 5,
            "the runner blocked the runtime thread"
        );
        std::thread::sleep(std::time::Duration::from_secs(3));
        assert!(
            !marker.exists(),
            "a child of the runner outlived the timeout"
        );
    }
}
