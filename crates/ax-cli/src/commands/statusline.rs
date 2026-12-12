//! `ax statusline`: Claude Code's status line command. Claude Code pipes a JSON
//! object on stdin after each response; ax keeps the plan limits in it as a
//! snapshot in usage.db (throttled) and prints a short line. A status line the
//! user had before is run first with the same input, and its output is kept.
//!
//! It must be fast and quiet: no logging, no session binding, no update check,
//! and every failure still prints a line and exits 0.

use std::io::{Read, Write};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use ax_installer::statusline::{self, StatuslineState};

/// The most stdin ax reads (the input is a few KB).
const MAX_INPUT: u64 = 1 << 20;
/// How long the user's own status line may take.
const CHAIN_TIMEOUT: Duration = Duration::from_secs(3);

#[derive(clap::Subcommand, Debug, Clone)]
pub enum StatuslineAction {
    /// Set Claude Code's statusLine to `ax statusline` (an existing command is chained, not replaced)
    Install,
    /// Take ax out of the status line, put back your own command, and keep it off on install/upgrade
    Uninstall,
    /// Show what Claude Code's statusLine runs now
    Status,
}

fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

/// Run the user's chained status line with `input` on stdin; its stdout, or
/// nothing when it fails or takes too long.
fn run_chained(command: &str, input: &[u8]) -> Option<std::thread::JoinHandle<Option<String>>> {
    #[cfg(windows)]
    let mut cmd = {
        let mut c = Command::new("cmd");
        c.args(["/C", command]);
        c
    };
    #[cfg(not(windows))]
    let mut cmd = {
        let mut c = Command::new("sh");
        c.args(["-c", command]);
        c
    };
    let mut child = cmd
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let input = input.to_vec();
    Some(std::thread::spawn(move || {
        if let Some(mut stdin) = child.stdin.take() {
            let _ = stdin.write_all(&input);
        }
        let mut stdout = child.stdout.take()?;
        let reader = std::thread::spawn(move || {
            let mut out = String::new();
            let _ = stdout.read_to_string(&mut out);
            out
        });
        let started = Instant::now();
        loop {
            match child.try_wait() {
                Ok(Some(_)) => break,
                Ok(None) if started.elapsed() < CHAIN_TIMEOUT => {
                    std::thread::sleep(Duration::from_millis(5));
                }
                _ => {
                    let _ = child.kill();
                    let _ = child.wait();
                    return None;
                }
            }
        }
        reader.join().ok()
    }))
}

/// The status line itself. Never fails: a broken input still prints a line.
pub fn run_fast() {
    let mut raw = Vec::new();
    let _ = std::io::stdin().take(MAX_INPUT).read_to_end(&mut raw);
    let value: serde_json::Value = serde_json::from_slice(&raw).unwrap_or(serde_json::Value::Null);
    let input = ax_usage::plan_limits::parse_status_input(&value);
    let now = now_ms();

    let chained = statusline::config_path()
        .map(|p| statusline::load_config(&p))
        .and_then(|c| c.chained_command().map(str::to_string))
        .and_then(|command| run_chained(&command, &raw));

    if ax_usage::plan_limits::should_write(
        ax_usage::plan_limits::load_throttle(&ax_usage::plan_limits::throttle_path()).as_ref(),
        &input,
        now,
    ) {
        if let Ok(rt) = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
        {
            let _ = rt.block_on(async {
                tokio::time::timeout(
                    Duration::from_secs(2),
                    ax_usage::plan_limits::record_throttled(&input, now),
                )
                .await
            });
        }
    }

    let ours = ax_usage::plan_limits::render_line(&input, now);
    let theirs = chained
        .and_then(|h| h.join().ok().flatten())
        .map(|s| s.trim_end_matches(['\n', '\r']).to_string())
        .filter(|s| !s.trim().is_empty());
    let mut out = std::io::stdout().lock();
    match theirs {
        Some(theirs) if ours.is_empty() => {
            let _ = writeln!(out, "{theirs}");
        }
        Some(theirs) => {
            let _ = writeln!(out, "{theirs}\n{ours}");
        }
        None => {
            let _ = writeln!(out, "{}", if ours.is_empty() { "ax" } else { &ours });
        }
    }
}

fn paths() -> Result<(std::path::PathBuf, std::path::PathBuf), String> {
    let settings = statusline::claude_settings_path().ok_or("no home directory")?;
    let config = statusline::config_path().ok_or("no home directory")?;
    Ok((settings, config))
}

fn this_bin() -> String {
    ax_installer::ax_command::current().path
}

pub fn run(action: Option<StatuslineAction>) -> Result<(), String> {
    let Some(action) = action else {
        run_fast();
        return Ok(());
    };
    let (settings, config) = paths()?;
    match action {
        StatuslineAction::Install => {
            statusline::clear_opt_out(&config)?;
            let done = statusline::install(&settings, &config, &this_bin())?;
            println!("{} {}", done.action.verb(), settings.display());
            if let Some(note) = done.note {
                println!("{note}");
            }
            println!("Claude Code shows the new status line after its next response.");
        }
        StatuslineAction::Uninstall => {
            let action = statusline::uninstall(&settings, &config, &this_bin(), true)?;
            println!("{} {}", action.verb(), settings.display());
            println!("The status line stays off on install and upgrade; `ax statusline install` turns it on again.");
        }
        StatuslineAction::Status => println!(
            "{}",
            describe(&statusline::state(&settings, &config, &this_bin()))
        ),
    }
    Ok(())
}

/// One line on the status line state, for `ax statusline status` and `ax doctor`.
pub fn describe(state: &StatuslineState) -> String {
    match state {
        StatuslineState::NotSet => {
            "not set: run `ax statusline install` so ax records Claude's plan limits".into()
        }
        StatuslineState::Ax {
            command,
            chained: None,
        } => format!("ax ({command})"),
        StatuslineState::Ax {
            command,
            chained: Some(theirs),
        } => {
            format!("ax ({command}), running your `{theirs}` first")
        }
        StatuslineState::Other(cmd) => {
            format!("`{cmd}` (not ax): `ax statusline install` keeps it and adds plan limits")
        }
        StatuslineState::OptedOut { .. } => {
            "off (opted out): `ax statusline install` turns it on".into()
        }
        StatuslineState::Unreadable(e) => format!("settings unreadable: {e}"),
    }
}

/// `--no-statusline` on install and init: remember the opt-out before anything is written.
pub fn opt_out() {
    if let Some(config) = statusline::config_path() {
        let _ = statusline::set_opt_out(&config);
    }
}
