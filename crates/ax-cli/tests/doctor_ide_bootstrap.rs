//! `ax doctor` reports the IDE / instructions bootstrap of every integration
//! recorded in `ax.json` and states the vendor discovery limitation
//! (P05 decision 6). Runs with the isolated home of `common`.

mod common;

use std::path::Path;

fn doctor_json(project: &Path) -> serde_json::Value {
    let path = project.to_str().unwrap();
    let (code, stdout, stderr) =
        common::run_ax_env(project, &["doctor", "--json", "--path", path], None, &[]);
    assert_eq!(code, 0, "ax doctor failed:\n{stdout}\n{stderr}");
    serde_json::from_str(&stdout).unwrap_or_else(|e| panic!("{e}: {stdout}"))
}

fn check<'a>(report: &'a serde_json::Value, id: &str) -> &'a serde_json::Value {
    report["checks"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["id"] == id)
        .unwrap_or_else(|| panic!("no {id} check in {report}"))
}

#[test]
fn doctor_reports_recorded_integrations_and_the_vendor_limitation() {
    let dir = tempfile::tempdir().unwrap();
    let project = dir.path();
    std::fs::write(
        project.join("ax.json"),
        r#"{"agents":{"ides":["claude","codex"]}}"#,
    )
    .unwrap();

    let report = doctor_json(project);
    let claude = check(&report, "ide_bootstrap.claude");
    let surfaces = claude["surfaces"].as_array().unwrap();
    assert!(
        surfaces
            .iter()
            .any(|s| s["path"] == ".claude/CLAUDE.md" && s["status"] == "missing"),
        "{claude}"
    );
    assert_eq!(claude["status"], "degraded", "{claude}");
    assert!(check(&report, "ide_bootstrap.codex")["detail"]
        .as_str()
        .unwrap()
        .contains("AGENTS.md"));
    assert!(check(&report, "vendor_discovery")["detail"]
        .as_str()
        .unwrap()
        .contains("vendor discovery is documented, not verified by ax"));

    // The text output states the limitation as well.
    let path = project.to_str().unwrap();
    let (code, stdout, stderr) =
        common::run_ax_env(project, &["doctor", "--path", path], None, &[]);
    assert_eq!(code, 0, "{stdout}\n{stderr}");
    assert!(
        stdout.contains("vendor discovery is documented, not verified by ax"),
        "{stdout}"
    );
    assert!(stdout.contains("ide_bootstrap.claude"), "{stdout}");
}

#[test]
fn doctor_without_recorded_integrations_checks_the_baseline() {
    let dir = tempfile::tempdir().unwrap();
    let report = doctor_json(dir.path());
    let baseline = check(&report, "ide_bootstrap");
    assert!(
        baseline["detail"]
            .as_str()
            .unwrap()
            .contains("no integrations recorded"),
        "{baseline}"
    );
    assert!(check(&report, "vendor_discovery").is_object());
}
