//! Process helpers: liveness, trainer identity, process-group kills.
//!
//! The trainer leads its own process group (unix: `process_group(0)`), so
//! its pid is also its group id and one `killpg` ends the whole tree.
//! [`kill_group`] refuses group ids 0 and 1 and ax's own group, so a stale
//! or zero pid can never signal ax itself or every process.
//!
//! **Identity.** The trainer's environment carries
//! `AX_TRAINER_JOB=<job id>` ([`crate::runner::spawn::JOB_ENV`]). Before
//! recovery kills a recorded pid it checks that marker
//! ([`ownership`]: `/proc/<pid>/environ` on Linux, `KERN_PROCARGS2` on
//! macOS), so a pid the OS has reused for another program is left alone.
//! Where the environment cannot be read, only a process that still leads
//! its own group is treated as the trainer.
//!
//! On non-unix systems nothing is signalled here: the runner kills its
//! direct child only, and the tree is not enforced (documented).

use std::time::Duration;

use crate::runner::spawn::JOB_ENV;

/// Whether `pid` is a live process (a zombie is not live on Linux).
pub fn is_alive(pid: u32) -> bool {
    if pid == 0 || !ax_utils::process::is_pid_alive(pid) {
        return false;
    }
    match crate::runner::limits::proc_stat(pid) {
        Some(stat) => stat.state != 'Z' && stat.state != 'X',
        None => true,
    }
}

/// Wait up to `timeout` for `pid` to be gone. `true` when it is.
pub async fn wait_gone(pid: u32, timeout: Duration) -> bool {
    let deadline = std::time::Instant::now() + timeout;
    loop {
        if !is_alive(pid) {
            return true;
        }
        if std::time::Instant::now() >= deadline {
            return false;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

/// Whether a process is the trainer of a job.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ownership {
    /// Its environment carries the job's marker.
    Trainer,
    /// Its environment was read and does not carry the marker (a reused
    /// pid).
    Other,
    /// Its environment cannot be read here.
    Unknown,
}

/// Whether the NUL-separated `environ` holds `AX_TRAINER_JOB=<job_id>`.
/// Pure.
pub fn environ_marks_job(environ: &[u8], job_id: &str) -> bool {
    let wanted = format!("{JOB_ENV}={job_id}");
    environ
        .split(|byte| *byte == 0)
        .any(|entry| entry == wanted.as_bytes())
}

#[cfg(target_os = "linux")]
fn read_environment(pid: u32) -> Option<Vec<u8>> {
    std::fs::read(format!("/proc/{pid}/environ")).ok()
}

#[cfg(target_os = "macos")]
fn read_environment(pid: u32) -> Option<Vec<u8>> {
    ax_utils::process::process_environment(pid).map(|entries| entries.join(&0u8))
}

#[cfg(not(any(target_os = "linux", target_os = "macos")))]
fn read_environment(_pid: u32) -> Option<Vec<u8>> {
    None
}

/// Whether `pid` is the trainer of `job_id`. An empty environment (macOS
/// platform binaries, kernel threads) is `Unknown`.
pub fn ownership(pid: u32, job_id: &str) -> Ownership {
    match read_environment(pid) {
        Some(environ) if !environ.is_empty() => {
            if environ_marks_job(&environ, job_id) {
                Ownership::Trainer
            } else {
                Ownership::Other
            }
        }
        _ => Ownership::Unknown,
    }
}

/// Whether `pid` leads its own process group.
#[cfg(unix)]
pub fn is_group_leader(pid: u32) -> bool {
    let Ok(pid) = libc::pid_t::try_from(pid) else {
        return false;
    };
    if pid <= 1 {
        return false;
    }
    // SAFETY: getpgid only reads the group id of `pid`.
    unsafe { libc::getpgid(pid) == pid }
}

/// Process groups are not used on this system.
#[cfg(not(unix))]
pub fn is_group_leader(_pid: u32) -> bool {
    false
}

/// Whether `pgid` may be signalled: not 0 or 1 (which would reach ax's
/// own group or every process) and not ax's own group. Pure but for
/// `own_group`.
pub fn may_signal_group(pgid: i64, own_group: i64) -> bool {
    pgid > 1 && pgid != own_group
}

/// Send SIGKILL to process group `pgid`. Refused (false) for 0, 1 and
/// ax's own group. `true` when the signal was delivered.
#[cfg(unix)]
pub fn kill_group(pgid: u32) -> bool {
    let Ok(group) = libc::pid_t::try_from(pgid) else {
        return false;
    };
    // SAFETY: getpgrp only reads this process's group id.
    let own = unsafe { libc::getpgrp() };
    if !may_signal_group(i64::from(group), i64::from(own)) {
        return false;
    }
    // SAFETY: killpg only sends a signal; the group id is a trainer's own
    // pid (it was started with process_group(0)) and is checked above.
    unsafe { libc::killpg(group, libc::SIGKILL) == 0 }
}

/// Process groups are not used on this system; nothing is signalled.
#[cfg(not(unix))]
pub fn kill_group(_pgid: u32) -> bool {
    false
}

/// Kills the trainer's process group when dropped while armed, so an
/// aborted run (a dropped future, a panic) does not leave the tree
/// running. `kill_on_drop` covers the direct child on every OS.
#[derive(Debug)]
pub struct GroupGuard {
    pgid: Option<u32>,
}

impl GroupGuard {
    pub fn new(pgid: Option<u32>) -> Self {
        Self { pgid }
    }

    /// Kill the group now (the guard stays armed).
    pub fn kill(&self) -> bool {
        self.pgid.is_some_and(kill_group)
    }

    /// Stop guarding (after the final kill and reap).
    pub fn disarm(&mut self) {
        self.pgid = None;
    }
}

impl Drop for GroupGuard {
    fn drop(&mut self) {
        if let Some(pgid) = self.pgid.take() {
            kill_group(pgid);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_job_marker_is_matched_exactly() {
        let job = "job_0123456789abcdef0123456789abcdef";
        let environ = format!("PATH=/bin\0{JOB_ENV}={job}\0HOME=/h\0");
        assert!(environ_marks_job(environ.as_bytes(), job));
        assert!(!environ_marks_job(
            environ.as_bytes(),
            "job_ffffffffffffffffffffffffffffffff"
        ));
        let prefixed = format!("X{JOB_ENV}={job}\0");
        assert!(!environ_marks_job(prefixed.as_bytes(), job));
        assert!(!environ_marks_job(b"", job));
    }

    #[test]
    fn ax_never_signals_its_own_group_or_everyone() {
        assert!(!may_signal_group(0, 500));
        assert!(!may_signal_group(1, 500));
        assert!(!may_signal_group(-1, 500));
        assert!(!may_signal_group(500, 500));
        assert!(may_signal_group(501, 500));
        assert!(!kill_group(0));
        assert!(!kill_group(1));
    }

    #[test]
    fn liveness() {
        assert!(is_alive(std::process::id()));
        assert!(!is_alive(0));
        #[cfg(target_os = "linux")]
        assert_eq!(
            ownership(std::process::id(), "job_0123456789abcdef0123456789abcdef"),
            Ownership::Other
        );
    }
}
