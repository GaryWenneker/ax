//! What the integration tests of the orchestrator share.
#![allow(dead_code)]

/// The command lines of the live processes that have `marker` in them.
///
/// For a run whose script is `sleep 36.101` the marker is the number alone: on
/// Windows the command line of `sleep` is its program path and then the
/// number, so `sleep 36.101` would miss it.
///
/// A list that cannot be read is a panic, never an empty list: a test that
/// asserts a process is gone would pass on it.
#[cfg(unix)]
pub fn command_lines(marker: &str) -> Vec<String> {
    let out = std::process::Command::new("ps")
        .args(["-eo", "stat=,args="])
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "ps cannot list the processes: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .filter_map(|line| line.trim_start().split_once(char::is_whitespace))
        // A defunct process has ended; its parent has not collected it yet.
        // `pgrep -f` would list such a leader of a run the test itself started.
        .filter(|(stat, args)| !stat.starts_with('Z') && args.contains(marker))
        .map(|(_, args)| args.trim().to_string())
        .collect()
}

/// As on Unix. Windows has no `ps` that takes `-eo`, so the command lines are
/// read in this process: about 10 ms a look on a CI runner. Asking WMI for them
/// through PowerShell took 0.4 to 1 s a look there, and 1.5 to 4.7 s beside
/// four busy processes, while a wait in `workflows_restart.rs` allows 30 s in
/// all (the CI log: "timed out waiting for the runtime up").
#[cfg(windows)]
pub fn command_lines(marker: &str) -> Vec<String> {
    use sysinfo::{ProcessRefreshKind, ProcessesToUpdate, System, UpdateKind};
    let mut system = System::new().unwrap();
    system.refresh_processes_specifics(
        ProcessesToUpdate::All,
        true,
        ProcessRefreshKind::nothing().with_cmd(UpdateKind::Always),
    );
    system
        .processes()
        .values()
        .map(|process| {
            let parts: Vec<_> = process.cmd().iter().map(|p| p.to_string_lossy()).collect();
            parts.join(" ")
        })
        .filter(|line| line.contains(marker))
        .collect()
}

/// A live process with this marker in its command line.
pub fn alive(marker: &str) -> bool {
    !command_lines(marker).is_empty()
}

/// The `sleep` of a run's script is up, not only the shell that starts it.
///
/// Wait for this before a stop. A run is `running` before its process starts,
/// and on Windows it is three processes (`sh`, `bash`, `sleep`): on a CI
/// runner the last one was never up yet at that moment (0 of 168 runs), so a
/// stop right then does not show that all three are ended.
pub fn asleep(marker: &str) -> bool {
    command_lines(marker)
        .iter()
        .any(|line| !line.contains(" -c "))
}
