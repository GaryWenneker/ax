//! `ax ship --ci` in a project that is one git repository: the gate has to
//! find the test that covers a changed function, run it, fail when it fails,
//! and print nothing but its report on stdout.

mod common;

use std::ffi::OsStr;

use common::{price_crate_with_a_changed_tax, run_ax_env};
use serde_json::Value;

/// The outcome of one gate run: exit code, the report and stderr.
struct Gate {
    code: i32,
    report: Value,
    stderr: String,
}

impl Gate {
    fn step(&self, name: &str) -> &Value {
        self.report["quality_gate"]["steps"]
            .as_array()
            .expect("the gate's steps")
            .iter()
            .find(|step| step["step"] == name)
            .unwrap_or_else(|| panic!("no {name} step in {}", self.report))
    }

    fn impacted_tests(&self) -> Vec<&str> {
        self.report["tia"]["tests"]
            .as_array()
            .expect("the impacted tests")
            .iter()
            .filter_map(|test| test["name"].as_str())
            .collect()
    }
}

/// An initialized project: a crate whose branch `change` makes `with_tax`
/// compute `tax`. Its one test sits in a module of its own, so it has a path
/// (`price_test::tax_is_a_fifth`) that its bare name is not.
struct Project {
    dir: tempfile::TempDir,
}

impl Project {
    fn after_changing_the_tax_to(tax: &str) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("calc");
        price_crate_with_a_changed_tax(&root, tax);
        let (code, out, err) = run_ax_env(
            &root,
            &[
                "init",
                ".",
                "--non-interactive",
                "--no-hooks",
                "--mode",
                "cli",
            ],
            None,
            &[],
        );
        assert_eq!(code, 0, "ax init failed:\n{out}\n{err}");
        Self { dir }
    }

    /// Run `ax ship --ci` with stdout in a pipe, as a pipeline reads it.
    fn gate(&self) -> Gate {
        // The crate builds outside the project and outside this workspace's
        // own target directory, and never asks the network for anything.
        let target = self.dir.path().join("cargo-target");
        let (code, out, stderr) = run_ax_env(
            &self.dir.path().join("calc"),
            &["ship", "--ci"],
            None,
            &[
                ("CARGO_TARGET_DIR", target.as_os_str()),
                ("CARGO_NET_OFFLINE", OsStr::new("true")),
            ],
        );
        let report = serde_json::from_str(&out).unwrap_or_else(|e| {
            panic!("stdout of `ax ship --ci` is not one JSON document ({e}):\n{out}\n{stderr}")
        });
        Gate {
            code,
            report,
            stderr,
        }
    }
}

fn gate_after_changing_the_tax_to(tax: &str) -> Gate {
    Project::after_changing_the_tax_to(tax).gate()
}

#[test]
fn a_change_that_breaks_a_covered_function_fails_the_gate() {
    let gate = gate_after_changing_the_tax_to("cents + cents / 4");

    assert_eq!(
        gate.report["changed_files"],
        serde_json::json!(["src/price.rs"]),
        "the changed path is written as the index stores it"
    );
    assert_eq!(gate.impacted_tests(), ["tax_is_a_fifth"]);
    assert_eq!(gate.step("tests")["status"], "failed", "{}", gate.report);
    assert_eq!(gate.report["quality_gate"]["passed"], false);
    assert_eq!(gate.code, 1, "{}", gate.stderr);
    assert!(
        gate.stderr
            .contains("test price_test::tax_is_a_fifth ... FAILED"),
        "the runner's own report is on stderr:\n{}",
        gate.stderr
    );
}

#[test]
fn a_change_that_keeps_a_covered_function_right_passes_after_running_its_test() {
    let gate = gate_after_changing_the_tax_to("cents / 5 + cents");

    assert_eq!(gate.impacted_tests(), ["tax_is_a_fifth"]);
    assert_eq!(gate.step("tests")["status"], "passed", "{}", gate.report);
    assert_eq!(gate.report["quality_gate"]["passed"], true);
    assert_eq!(gate.code, 0, "{}", gate.stderr);
    // The test ran: a filter that matches nothing also exits 0.
    assert!(
        gate.stderr
            .contains("test price_test::tax_is_a_fifth ... ok"),
        "the impacted test was run:\n{}",
        gate.stderr
    );
}

#[test]
fn a_failing_gate_prints_its_whole_report_every_time() {
    // The report goes through a pipe inside ax before it reaches stdout. A
    // gate that ends the process itself can end it before the report is
    // through, so one run that happens to print it shows nothing.
    let project = Project::after_changing_the_tax_to("cents + cents / 4");

    for run in 1..=6 {
        let gate = project.gate();
        assert_eq!(gate.code, 1, "run {run}: {}", gate.stderr);
        assert_eq!(
            gate.report["quality_gate"]["passed"], false,
            "run {run}: {}",
            gate.report
        );
        assert!(
            gate.report["git"]["base_oid"].is_string(),
            "run {run}: {}",
            gate.report
        );
    }
}
