//! Starting the trainer and reading its streams (plan decisions 2 and 6).
//!
//! - **No shell.** The program and its arguments come from
//!   `learnedMemory.training.trainer.command` (machine config) and go to
//!   the OS as an argv list.
//! - **Clean environment** ([`trainer_env`]). The environment is cleared,
//!   then only an allow-list is passed: `PATH`, `HOME`, `LANG`,
//!   `LANGUAGE`, `TZ`, `LC_*`, on Windows also `SYSTEMROOT`, `WINDIR` and
//!   `USERPROFILE`; `TMPDIR`, `TMP` and `TEMP` set to the job's own
//!   temporary directory; `AX_TRAINER_PROTOCOL=1`; and
//!   `AX_TRAINER_JOB=<job id>` (the identity marker recovery checks). Proxy
//!   variables (`HTTP_PROXY`, `HTTPS_PROXY`, `ALL_PROXY`, `NO_PROXY`, in
//!   any case) and anything that looks like a credential (`TOKEN`,
//!   `SECRET`, `KEY`, `PASSWORD`, `CREDENTIAL`, `AUTH`, `COOKIE`,
//!   `SESSION`, `PROXY` in the name) never pass, even under an allowed
//!   prefix. Test and operator overrides may add `AX_TRAINER_*` names only
//!   (`RunOptions::extra_env`), under the same deny rules.
//! - **Own process group, low priority** (unix): `process_group(0)` so a
//!   cancel or limit kill ends the whole tree, and `setpriority` to nice
//!   [`TRAINER_NICE`] in the child before `exec`, so normal ax work stays
//!   responsive. On other systems neither applies (documented).
//! - **Streams.** stdin is piped (the request line, then control lines);
//!   stdout is read line by line with a hard cap of
//!   [`crate::protocol::MAX_EVENT_LINE_BYTES`] ([`read_lines`]); stderr is
//!   copied to the job's local `trainer.log` up to a byte cap and then
//!   drained and dropped ([`drain_stderr`]). Nothing from stderr reaches
//!   the job store or an error text.

use std::collections::BTreeMap;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::Stdio;

use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::process::{ChildStderr, ChildStdout, Command};
use tokio::sync::mpsc;

use crate::config::TrainerCommand;
use crate::error::{Result, TrainingError};
use crate::protocol::{MAX_EVENT_LINE_BYTES, PROTOCOL_VERSION};

/// The protocol version the trainer is told about.
pub const PROTOCOL_ENV: &str = "AX_TRAINER_PROTOCOL";
/// The job id marker recovery checks before it kills a recorded pid.
pub const JOB_ENV: &str = "AX_TRAINER_JOB";
/// The only prefix extra variables may use.
pub const EXTRA_ENV_PREFIX: &str = "AX_TRAINER_";
/// Most extra variables.
pub const MAX_EXTRA_ENV: usize = 16;
/// The nice value of the trainer (unix).
pub const TRAINER_NICE: i32 = 10;

/// Inherited when present (compared without case).
const INHERITED: &[&str] = &[
    "PATH",
    "HOME",
    "LANG",
    "LANGUAGE",
    "TZ",
    "SYSTEMROOT",
    "WINDIR",
    "USERPROFILE",
];

/// Name fragments that never pass (compared upper-case).
const DENIED_FRAGMENTS: &[&str] = &[
    "PROXY",
    "TOKEN",
    "SECRET",
    "PASSWORD",
    "PASSWD",
    "CREDENTIAL",
    "KEY",
    "AUTH",
    "COOKIE",
    "SESSION",
];

/// Whether `name` looks like a proxy setting or a credential.
pub fn is_denied_name(name: &str) -> bool {
    let upper = name.to_ascii_uppercase();
    DENIED_FRAGMENTS
        .iter()
        .any(|fragment| upper.contains(fragment))
}

fn is_inherited(name: &str) -> bool {
    if is_denied_name(name) {
        return false;
    }
    if INHERITED
        .iter()
        .any(|allowed| allowed.eq_ignore_ascii_case(name))
    {
        return true;
    }
    name.strip_prefix("LC_").is_some_and(|rest| {
        !rest.is_empty()
            && rest
                .bytes()
                .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || b == b'_')
    })
}

fn check_extra(name: &str, value: &str) -> Result<()> {
    let shaped = name.len() > EXTRA_ENV_PREFIX.len()
        && name.len() <= 64
        && name.starts_with(EXTRA_ENV_PREFIX)
        && name
            .bytes()
            .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || b == b'_');
    if !shaped || name == PROTOCOL_ENV || name == JOB_ENV || is_denied_name(name) {
        return Err(TrainingError::Invalid(format!(
            "extra trainer variables must be {EXTRA_ENV_PREFIX}* names (not {PROTOCOL_ENV} or {JOB_ENV}, no credential or proxy names)"
        )));
    }
    if value.contains('\0') || value.len() > 4096 {
        return Err(TrainingError::Invalid(
            "extra trainer variable values must be at most 4096 bytes without NUL".into(),
        ));
    }
    Ok(())
}

/// The trainer's environment: the allow-listed entries of `parent`, the
/// temporary directory, the protocol version and the job marker, then
/// `extra` (checked). Sorted by name. Pure.
pub fn trainer_env<I>(
    parent: I,
    tmp_dir: &Path,
    job_id: &str,
    extra: &[(String, String)],
) -> Result<Vec<(OsString, OsString)>>
where
    I: IntoIterator<Item = (OsString, OsString)>,
{
    if extra.len() > MAX_EXTRA_ENV {
        return Err(TrainingError::Invalid(format!(
            "at most {MAX_EXTRA_ENV} extra trainer variables"
        )));
    }
    let mut env: BTreeMap<String, OsString> = BTreeMap::new();
    for (name, value) in parent {
        let Some(name) = name.to_str() else {
            continue;
        };
        if is_inherited(name) {
            env.insert(name.to_string(), value);
        }
    }
    for name in ["TMPDIR", "TMP", "TEMP"] {
        env.insert(name.to_string(), tmp_dir.as_os_str().to_os_string());
    }
    env.insert(
        PROTOCOL_ENV.to_string(),
        OsString::from(PROTOCOL_VERSION.to_string()),
    );
    env.insert(JOB_ENV.to_string(), OsString::from(job_id));
    for (name, value) in extra {
        check_extra(name, value)?;
        env.insert(name.clone(), OsString::from(value));
    }
    Ok(env
        .into_iter()
        .map(|(name, value)| (OsString::from(name), value))
        .collect())
}

#[cfg(unix)]
fn lower_priority() {
    // SAFETY: setpriority only changes the nice value of the calling
    // process (the forked child, before exec).
    unsafe {
        libc::setpriority(libc::PRIO_PROCESS, 0, TRAINER_NICE);
    }
}

/// The trainer command: argv without a shell, `working_dir`, exactly
/// `env`, piped stdio, killed when dropped; on unix its own process group
/// and a lowered priority.
pub fn build_command(
    trainer: &TrainerCommand,
    working_dir: &Path,
    env: &[(OsString, OsString)],
) -> Result<Command> {
    let (program, args) = trainer
        .command
        .split_first()
        .ok_or_else(|| TrainingError::Invalid("the trainer command is empty".into()))?;
    let mut command = Command::new(program);
    command
        .args(args)
        .current_dir(working_dir)
        .env_clear()
        .envs(
            env.iter()
                .map(|(name, value)| (name.as_os_str(), value.as_os_str())),
        )
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    #[cfg(unix)]
    {
        command.process_group(0);
        // SAFETY: the closure only calls setpriority, a single system call
        // that is safe between fork and exec; it allocates nothing.
        unsafe {
            command.pre_exec(|| {
                lower_priority();
                Ok(())
            });
        }
    }
    Ok(command)
}

/// One stdout line of the trainer, or why reading stopped.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LineRead {
    /// A complete line (with its newline, when it had one).
    Line(String),
    /// A line longer than [`MAX_EVENT_LINE_BYTES`].
    TooLong,
    /// A line that is not UTF-8.
    NotUtf8,
    /// Reading failed (the error kind only).
    Failed(String),
}

/// Read `stdout` line by line into `tx`, never buffering more than one
/// capped line. Stops after the first bad line, at end of file, or when
/// the receiver is gone. A last line without a newline is still sent.
pub async fn read_lines(stdout: ChildStdout, tx: mpsc::Sender<LineRead>) {
    // A line may end in "\r\n".
    let cap = MAX_EVENT_LINE_BYTES + 2;
    let mut reader = BufReader::with_capacity(64 * 1024, stdout);
    let mut line: Vec<u8> = Vec::new();
    loop {
        let available = match reader.fill_buf().await {
            Ok(available) => available,
            Err(error) => {
                let _ = tx.send(LineRead::Failed(error.kind().to_string())).await;
                return;
            }
        };
        if available.is_empty() {
            if !line.is_empty() {
                let _ = tx.send(finish_line(std::mem::take(&mut line))).await;
            }
            return;
        }
        let (take, complete) = match available.iter().position(|byte| *byte == b'\n') {
            Some(index) => (index + 1, true),
            None => (available.len(), false),
        };
        if line.len() + take > cap {
            let _ = tx.send(LineRead::TooLong).await;
            return;
        }
        line.extend_from_slice(&available[..take]);
        reader.consume(take);
        if complete {
            let read = finish_line(std::mem::take(&mut line));
            let stop = !matches!(read, LineRead::Line(_));
            if tx.send(read).await.is_err() || stop {
                return;
            }
        }
    }
}

fn finish_line(bytes: Vec<u8>) -> LineRead {
    match String::from_utf8(bytes) {
        Ok(text) => LineRead::Line(text),
        Err(_) => LineRead::NotUtf8,
    }
}

/// Create (truncate) `path` for the trainer log, 0600 on unix.
pub fn create_log(path: &Path) -> Result<std::fs::File> {
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    Ok(options.open(path)?)
}

/// Copy `stderr` into `log` up to `cap` bytes, then keep draining (so the
/// trainer never blocks on a full pipe) and drop the rest. Returns the
/// bytes written.
pub async fn drain_stderr(mut stderr: ChildStderr, log: Option<PathBuf>, cap: u64) -> u64 {
    let mut file = log
        .as_deref()
        .and_then(|path| create_log(path).ok())
        .map(tokio::fs::File::from_std);
    let mut written: u64 = 0;
    let mut buf = vec![0u8; 8192];
    loop {
        let n = match stderr.read(&mut buf).await {
            Ok(0) | Err(_) => break,
            Ok(n) => n,
        };
        let room = usize::try_from(cap.saturating_sub(written)).unwrap_or(usize::MAX);
        let keep = n.min(room);
        if keep == 0 {
            continue;
        }
        if let Some(out) = file.as_mut() {
            if out.write_all(&buf[..keep]).await.is_err() {
                file = None;
                continue;
            }
        }
        written = written.saturating_add(keep as u64);
    }
    if let Some(mut out) = file {
        let _ = out.flush().await;
    }
    written
}

#[cfg(test)]
mod tests {
    use super::*;

    fn os(pairs: &[(&str, &str)]) -> Vec<(OsString, OsString)> {
        pairs
            .iter()
            .map(|(name, value)| (OsString::from(name), OsString::from(value)))
            .collect()
    }

    fn names(env: &[(OsString, OsString)]) -> Vec<String> {
        env.iter()
            .map(|(name, _)| name.to_string_lossy().into_owned())
            .collect()
    }

    const JOB: &str = "job_0123456789abcdef0123456789abcdef";

    #[test]
    fn the_environment_is_an_allow_list_without_proxies_or_credentials() {
        let parent = os(&[
            ("PATH", "/usr/bin"),
            ("HOME", "/home/u"),
            ("LANG", "en_US.UTF-8"),
            ("LC_ALL", "C"),
            ("LC_PROXY", "x"),
            ("lc_lower", "x"),
            ("HTTP_PROXY", "http://proxy"),
            ("https_proxy", "http://proxy"),
            ("ALL_PROXY", "socks://proxy"),
            ("NO_PROXY", "localhost"),
            ("no_proxy", "localhost"),
            ("GITHUB_TOKEN", "t"),
            ("AWS_SECRET_ACCESS_KEY", "s"),
            ("OPENAI_API_KEY", "k"),
            ("SSH_AUTH_SOCK", "/tmp/agent"),
            ("TMPDIR", "/tmp"),
            ("AX_HOME_DIR", "/elsewhere"),
            ("PYTHONPATH", "/x"),
            ("LD_PRELOAD", "/evil.so"),
        ]);
        let tmp = Path::new("/jobs/job/tmp");
        let env = trainer_env(parent, tmp, JOB, &[]).expect("env");
        assert_eq!(
            names(&env),
            vec![
                "AX_TRAINER_JOB",
                "AX_TRAINER_PROTOCOL",
                "HOME",
                "LANG",
                "LC_ALL",
                "PATH",
                "TEMP",
                "TMP",
                "TMPDIR"
            ]
        );
        let get = |name: &str| {
            env.iter()
                .find(|(key, _)| key == name)
                .map(|(_, value)| value.to_string_lossy().into_owned())
        };
        assert_eq!(get("TMPDIR").as_deref(), Some("/jobs/job/tmp"));
        assert_eq!(get("AX_TRAINER_PROTOCOL").as_deref(), Some("1"));
        assert_eq!(get("AX_TRAINER_JOB").as_deref(), Some(JOB));
        for (name, value) in &env {
            let name = name.to_string_lossy();
            assert!(!is_denied_name(&name), "{name}");
            assert!(!value.to_string_lossy().contains("proxy"), "{name}");
        }
    }

    #[test]
    fn extra_variables_are_limited_to_the_trainer_prefix() {
        let tmp = Path::new("/t");
        let env = trainer_env(
            Vec::new(),
            tmp,
            JOB,
            &[("AX_TRAINER_STUB".into(), "full".into())],
        )
        .expect("env");
        assert!(names(&env).contains(&"AX_TRAINER_STUB".to_string()));
        for bad in [
            "HTTPS_PROXY",
            "AX_TRAINER_PROXY",
            "AX_TRAINER_TOKEN",
            "AX_TRAINER_JOB",
            "AX_TRAINER_PROTOCOL",
            "AX_TRAINER_",
            "ax_trainer_stub",
            "PATH",
        ] {
            assert!(
                trainer_env(Vec::new(), tmp, JOB, &[(bad.into(), "v".into())]).is_err(),
                "{bad}"
            );
        }
        assert!(trainer_env(
            Vec::new(),
            tmp,
            JOB,
            &[("AX_TRAINER_X".into(), "a\0b".into())]
        )
        .is_err());
    }

    #[test]
    fn an_empty_command_is_refused() {
        let trainer = TrainerCommand {
            command: Vec::new(),
            working_dir: None,
        };
        assert!(build_command(&trainer, Path::new("/"), &[]).is_err());
    }
}
