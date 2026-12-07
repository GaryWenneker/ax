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
//! Where the environment cannot be read, the process is **not** treated as
//! the trainer and is never signalled (P08-R06-F06): recovery closes the
//! job as interrupted instead.
//!
//! **Marked processes** (Linux, [`marked_processes`]): every live process
//! whose environment carries a job's marker. Recovery uses it when a job
//! has no recorded pid (a crash between spawn and `set_pid`), when the
//! group leader is gone but members remain, and for helpers that left the
//! group (P08-R06-F05, F18). On other systems the list is empty and only
//! the recorded pid's group is signalled.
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

/// The live processes (not zombies) whose environment carries
/// `AX_TRAINER_JOB=<job_id>`, ax itself excluded. Linux only (reads every
/// `/proc/<pid>/environ` this user may read); empty elsewhere.
#[cfg(target_os = "linux")]
pub fn marked_processes(job_id: &str) -> Vec<u32> {
    let Ok(entries) = std::fs::read_dir("/proc") else {
        return Vec::new();
    };
    let own = std::process::id();
    let mut found = Vec::new();
    for entry in entries.flatten() {
        let Some(pid) = entry
            .file_name()
            .to_str()
            .and_then(|name| name.parse::<u32>().ok())
        else {
            continue;
        };
        if pid <= 1 || pid == own {
            continue;
        }
        let Some(environ) = read_environment(pid) else {
            continue;
        };
        if environ_marks_job(&environ, job_id) && is_alive(pid) {
            found.push(pid);
        }
    }
    found.sort_unstable();
    found
}

/// Not available on this operating system.
#[cfg(not(target_os = "linux"))]
pub fn marked_processes(_job_id: &str) -> Vec<u32> {
    Vec::new()
}

/// The process group of `pid` (Linux: `/proc/<pid>/stat`; other unix:
/// `getpgid`). `None` when it cannot be read.
#[cfg(target_os = "linux")]
pub fn process_group(pid: u32) -> Option<u32> {
    crate::runner::limits::proc_stat(pid).map(|stat| stat.pgrp)
}

/// The process group of `pid` (`getpgid`).
#[cfg(all(unix, not(target_os = "linux")))]
pub fn process_group(pid: u32) -> Option<u32> {
    let pid = libc::pid_t::try_from(pid).ok().filter(|pid| *pid > 1)?;
    // SAFETY: getpgid only reads the group id of `pid`.
    let group = unsafe { libc::getpgid(pid) };
    u32::try_from(group).ok().filter(|group| *group > 0)
}

/// Process groups are not used on this system.
#[cfg(not(unix))]
pub fn process_group(_pid: u32) -> Option<u32> {
    None
}

/// Whether any live (non-zombie) process is still in group `pgid`. Linux
/// reads `/proc`; other unix systems ask `killpg(pgid, 0)`, which also
/// counts a zombie leader.
#[cfg(target_os = "linux")]
pub fn group_alive(pgid: u32) -> bool {
    let Ok(entries) = std::fs::read_dir("/proc") else {
        return false;
    };
    entries.flatten().any(|entry| {
        entry
            .file_name()
            .to_str()
            .and_then(|name| name.parse::<u32>().ok())
            .and_then(crate::runner::limits::proc_stat)
            .is_some_and(|stat| stat.pgrp == pgid && stat.state != 'Z' && stat.state != 'X')
    })
}

/// Whether group `pgid` still exists (`killpg(pgid, 0)`).
#[cfg(all(unix, not(target_os = "linux")))]
pub fn group_alive(pgid: u32) -> bool {
    let Ok(group) = libc::pid_t::try_from(pgid) else {
        return false;
    };
    if group <= 1 {
        return false;
    }
    // SAFETY: signal 0 only checks that the group exists.
    unsafe { libc::killpg(group, 0) == 0 }
}

/// Process groups are not used on this system.
#[cfg(not(unix))]
pub fn group_alive(_pgid: u32) -> bool {
    false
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

#[cfg(unix)]
fn signal_group(pgid: u32, signal: libc::c_int) -> bool {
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
    unsafe { libc::killpg(group, signal) == 0 }
}

/// Send SIGKILL to process group `pgid`. Refused (false) for 0, 1 and
/// ax's own group. `true` when the signal was delivered. The group is
/// signalled even when its leader is gone, as long as a member remains
/// (a live group's id is never reused).
#[cfg(unix)]
pub fn kill_group(pgid: u32) -> bool {
    signal_group(pgid, libc::SIGKILL)
}

/// Send SIGTERM to process group `pgid` (the shutdown's request to stop;
/// the same refusals as [`kill_group`]).
#[cfg(unix)]
pub fn terminate_group(pgid: u32) -> bool {
    signal_group(pgid, libc::SIGTERM)
}

/// Process groups are not used on this system; nothing is signalled.
#[cfg(not(unix))]
pub fn kill_group(_pgid: u32) -> bool {
    false
}

/// Process groups are not used on this system; nothing is signalled.
#[cfg(not(unix))]
pub fn terminate_group(_pgid: u32) -> bool {
    false
}

/// Send SIGKILL to one process. Refused (false) for pids 0 and 1 and ax
/// itself. Callers pass only processes that carry a job's marker.
#[cfg(unix)]
pub fn kill_pid(pid: u32) -> bool {
    let Ok(target) = libc::pid_t::try_from(pid) else {
        return false;
    };
    if target <= 1 || pid == std::process::id() {
        return false;
    }
    // SAFETY: kill only sends a signal to a checked, marked process.
    unsafe { libc::kill(target, libc::SIGKILL) == 0 }
}

/// Nothing is signalled on this system.
#[cfg(not(unix))]
pub fn kill_pid(_pid: u32) -> bool {
    false
}

/// Kill every process that carries `job_id`'s marker. A marked process's
/// whole group is killed only when the group's leader (the process whose
/// pid is the group id) carries the marker too: a marked helper that
/// joined another group must not take that unrelated group down
/// (P08-C01-N08). Returns the pids found. Linux only; empty elsewhere.
pub fn kill_marked(job_id: &str) -> Vec<u32> {
    let marked = marked_processes(job_id);
    for pid in &marked {
        if let Some(group) = process_group(*pid) {
            if marked.contains(&group) {
                kill_group(group);
            }
        }
        kill_pid(*pid);
    }
    marked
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

    #[cfg(unix)]
    #[test]
    fn ax_never_kills_itself_or_init() {
        assert!(!kill_pid(0));
        assert!(!kill_pid(1));
        assert!(!kill_pid(std::process::id()));
        assert!(!terminate_group(0));
    }

    #[test]
    fn nothing_carries_an_unused_marker() {
        assert!(marked_processes("job_ffffffffffffffffffffffffffffffff").is_empty());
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
