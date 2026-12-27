//! EXPERIMENT, not for main. See scripts/windows_alive_probe.py.
#![cfg(windows)]

mod common;

use common::{asleep, command_lines};
use std::process::Stdio;
use std::time::{Duration, Instant};

fn number(name: &str, default: u64) -> u64 {
    std::env::var(name)
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(default)
}

fn start(marker: &str) -> tokio::process::Child {
    // As exec.rs starts a run: pipes, the job object right after the start.
    tokio::process::Command::new("sh")
        .args(["-c", &format!("sleep {marker}")])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .unwrap()
}

/// What `ps -eo stat=,args=` gives while the process is up.
#[tokio::test]
#[ignore]
async fn what_ps_sees() {
    let marker = format!(
        "45.{}",
        std::env::var("AX_PROBE_MARKER").unwrap_or_default()
    );
    let mut child = start(&marker);
    let job = ax_utils::group::KillOnCloseJob::assign(child.raw_handle().unwrap(), None).unwrap();
    let begun = Instant::now();
    while !asleep(&marker) && begun.elapsed() < Duration::from_secs(15) {
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    println!(
        "PROBE the new list, after {} ms: {:?}",
        begun.elapsed().as_millis(),
        command_lines(&marker)
    );
    let out = std::process::Command::new("ps")
        .args(["-eo", "stat=,args="])
        .output();
    match out {
        Ok(out) => println!(
            "PROBE ps -eo: status={:?} stdout_bytes={} marker_found={} stderr={:?}",
            out.status.code(),
            out.stdout.len(),
            String::from_utf8_lossy(&out.stdout).contains(&marker),
            String::from_utf8_lossy(&out.stderr)
                .chars()
                .take(200)
                .collect::<String>()
        ),
        Err(error) => println!("PROBE ps -eo: cannot start: {error}"),
    }
    drop(job);
    let _ = child.kill().await;
    for wait in [0u64, 5, 20, 100, 400] {
        tokio::time::sleep(Duration::from_millis(wait)).await;
        println!("PROBE {wait} ms later: {:?}", command_lines(&marker));
    }
}

/// Start a run's process, put it in its job, wait until the whole tree is up,
/// close the job, and see whether anything is left.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore]
async fn start_race() {
    let seconds = number("AX_PROBE_SECONDS", 10);
    let whole = Instant::now();
    let mut round = 0;
    let late = number("AX_PROBE_LATE_MS", 0);
    let base = std::env::var("AX_PROBE_MARKER").unwrap_or_default();
    while whole.elapsed() < Duration::from_secs(seconds) {
        round += 1;
        let marker = format!("47.{base}{round:05}");
        let mut child = start(&marker);
        let begun = Instant::now();
        if late > 0 {
            std::thread::sleep(Duration::from_millis(late));
        }
        let job = ax_utils::group::KillOnCloseJob::assign(child.raw_handle().unwrap(), None);
        let assign_us = begun.elapsed().as_micros();
        let job = match job {
            Ok(job) => job,
            Err(error) => {
                println!("PROBE never up: the job was refused: {error}");
                let _ = child.kill().await;
                continue;
            }
        };
        while !asleep(&marker) && begun.elapsed() < Duration::from_secs(20) {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        let up_ms = begun.elapsed().as_millis();
        if !asleep(&marker) {
            println!(
                "PROBE never up after {up_ms} ms: {:?}",
                command_lines(&marker)
            );
        }
        // As the drop guard of exec.rs: the job's handle is closed.
        drop(job);
        let _ = child.kill().await;
        let closed = Instant::now();
        let mut left = command_lines(&marker);
        while !left.is_empty() && closed.elapsed() < Duration::from_secs(4) {
            tokio::time::sleep(Duration::from_millis(20)).await;
            left = command_lines(&marker);
        }
        println!(
            "PROBE round {round} assign_us={assign_us} up_ms={up_ms} gone_ms={} left={} {}",
            closed.elapsed().as_millis(),
            left.len(),
            if left.is_empty() {
                String::new()
            } else {
                format!("{left:?}")
            }
        );
        if !left.is_empty() {
            // Clean up, so a survivor does not weigh on the next rounds.
            let _ = std::process::Command::new("powershell")
                .args([
                    "-NoProfile",
                    "-Command",
                    &format!(
                        "Get-CimInstance Win32_Process | Where-Object {{ $_.CommandLine -like '*{marker}*' -and $_.Name -ne 'powershell.exe' }} | ForEach-Object {{ Stop-Process -Id $_.ProcessId -Force }}"
                    ),
                ])
                .output();
        }
    }
}
