//! Every integration test that starts `ax` keeps it away from the developer's
//! home directory and from the network: a non-interactive `ax init` connects
//! installed IDEs, registers the project in the global database and checks for
//! updates, and none of that may touch the real machine.

use std::fs;
use std::path::Path;

fn tests_dir() -> &'static Path {
    Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/tests"))
}

#[test]
fn every_test_that_starts_ax_uses_a_temporary_home() {
    let mut offenders = Vec::new();
    for entry in fs::read_dir(tests_dir()).unwrap() {
        let path = entry.unwrap().path();
        if path.extension().and_then(|e| e.to_str()) != Some("rs")
            || path.file_name().and_then(|n| n.to_str()) == Some("test_isolation.rs")
        {
            continue;
        }
        let text = fs::read_to_string(&path).unwrap();
        let starts_ax = text.contains("CARGO_BIN_EXE_ax")
            || text.contains("ax_bin()")
            || text.contains("run_ax_env(");
        let isolated = text.contains("ax_command(")
            || text.contains("isolate(")
            || text.contains("run_ax_env(")
            || (text.contains("AX_HOME_DIR") && text.contains("AX_NO_UPDATE_CHECK"));
        if starts_ax && !isolated {
            offenders.push(format!("{} starts ax with the real home", path.display()));
        }
        // The in-process MCP engine reads the home from this process.
        if text.contains("ax_mcp::") && !text.contains("isolated_home(") {
            offenders.push(format!(
                "{} runs MCP tools in-process with the real home",
                path.display()
            ));
        }
    }
    let common = fs::read_to_string(tests_dir().join("common/mod.rs")).unwrap();
    let run_ax_env = common
        .split("pub fn run_ax_env(")
        .nth(1)
        .and_then(|rest| rest.split("\npub fn ").next())
        .unwrap_or_default();
    if !run_ax_env.contains("isolate(") {
        offenders.push("common::run_ax_env starts ax with the real home".into());
    }
    assert!(offenders.is_empty(), "{}", offenders.join("\n"));
}
