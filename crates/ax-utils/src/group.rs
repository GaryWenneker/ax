//! Stopping a process group from code that cannot wait: a drop guard.
//!
//! Unix: [`kill_group`] sends SIGKILL to the group a process leads.
//! Windows: [`KillOnCloseJob`] holds a process in a job object that kills
//! every process in it when the job's handle is closed.

/// Send SIGKILL to the process group `leader` leads (it was started with
/// `process_group(0)`). Does nothing for pid 0 or 1, or off Unix.
pub fn kill_group(leader: u32) {
    #[cfg(unix)]
    if let Ok(pid) = libc::pid_t::try_from(leader) {
        if pid > 1 {
            // SAFETY: kill(2) takes no pointers; a negative pid names the group.
            unsafe {
                libc::kill(-pid, libc::SIGKILL);
            }
        }
    }
    #[cfg(not(unix))]
    let _ = leader;
}

/// The process group of this process (Unix). `None` elsewhere.
pub fn own_group() -> Option<u32> {
    #[cfg(unix)]
    {
        // SAFETY: getpgrp(2) takes no arguments and cannot fail.
        let group = unsafe { libc::getpgrp() };
        u32::try_from(group).ok()
    }
    #[cfg(not(unix))]
    None
}

#[cfg(windows)]
pub use windows::{in_named_job, KillOnCloseJob};

/// A Windows job object that kills every process in it when it is closed.
#[cfg(windows)]
mod windows {
    use std::ffi::c_void;
    use windows_sys::Win32::Foundation::{CloseHandle, HANDLE};
    use windows_sys::Win32::System::JobObjects::{
        AssignProcessToJobObject, CreateJobObjectW, IsProcessInJob,
        JobObjectExtendedLimitInformation, OpenJobObjectW, SetInformationJobObject,
        TerminateJobObject, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
        JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
    };

    /// `JOB_OBJECT_QUERY` (winnt.h), the right to ask who is in a job.
    const JOB_OBJECT_QUERY: u32 = 0x0004;
    use windows_sys::Win32::System::Threading::GetCurrentProcess;

    pub struct KillOnCloseJob(HANDLE);

    // SAFETY: a job handle may be used and closed from any thread.
    unsafe impl Send for KillOnCloseJob {}
    unsafe impl Sync for KillOnCloseJob {}

    impl KillOnCloseJob {
        /// A new job with kill-on-close, holding `process`. A process the
        /// runtime started before this call is not in the job. A `name` lets
        /// another process ask whether it is in this job ([`in_named_job`]).
        pub fn assign(process: *mut c_void, name: Option<&str>) -> std::io::Result<KillOnCloseJob> {
            let wide = name.map(wide);
            // SAFETY: plain Win32 calls; every pointer passed lives for the call.
            unsafe {
                let handle = CreateJobObjectW(
                    std::ptr::null(),
                    wide.as_ref().map_or(std::ptr::null(), |name| name.as_ptr()),
                );
                if handle.is_null() {
                    return Err(std::io::Error::last_os_error());
                }
                let job = KillOnCloseJob(handle);
                let mut info: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = std::mem::zeroed();
                info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
                if SetInformationJobObject(
                    job.0,
                    JobObjectExtendedLimitInformation,
                    &info as *const _ as *const c_void,
                    std::mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
                ) == 0
                {
                    return Err(std::io::Error::last_os_error());
                }
                if AssignProcessToJobObject(job.0, process as HANDLE) == 0 {
                    return Err(std::io::Error::last_os_error());
                }
                Ok(job)
            }
        }

        pub fn terminate(&self) {
            // SAFETY: the handle is open until drop.
            unsafe {
                TerminateJobObject(self.0, 1);
            }
        }
    }

    fn wide(text: &str) -> Vec<u16> {
        text.encode_utf16().chain(std::iter::once(0)).collect()
    }

    /// Whether this process is in the job object called `name`.
    pub fn in_named_job(name: &str) -> bool {
        let name = wide(name);
        // SAFETY: plain Win32 calls; `name` lives for the call and the handle
        // is closed before returning.
        unsafe {
            let job = OpenJobObjectW(JOB_OBJECT_QUERY, 0, name.as_ptr());
            if job.is_null() {
                return false;
            }
            let mut inside = 0;
            let asked = IsProcessInJob(GetCurrentProcess(), job, &mut inside);
            CloseHandle(job);
            asked != 0 && inside != 0
        }
    }

    impl Drop for KillOnCloseJob {
        fn drop(&mut self) {
            // SAFETY: the handle is open and closed once.
            unsafe {
                CloseHandle(self.0);
            }
        }
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::os::unix::process::CommandExt;

    #[test]
    fn the_whole_group_goes() {
        // A leader that starts a grandchild and ignores SIGTERM.
        let mut leader = std::process::Command::new("sh")
            .args(["-c", "trap '' TERM; sleep 60 & wait"])
            .process_group(0)
            .spawn()
            .unwrap();
        std::thread::sleep(std::time::Duration::from_millis(200));
        kill_group(leader.id());
        let status = leader.wait().unwrap();
        assert!(!status.success());
        // No live member of the group is left. A killed grandchild can stay a
        // zombie for a while where nothing reaps orphans (some containers).
        let group = leader.id() as libc::pid_t;
        let gone = (0..30).any(|_| {
            // SAFETY: signal 0 only checks that the group exists.
            let exists = unsafe { libc::kill(-group, 0) } == 0;
            if !exists || only_zombies(group) {
                return true;
            }
            std::thread::sleep(std::time::Duration::from_millis(100));
            false
        });
        assert!(gone, "a member of the group still runs");
    }

    /// Linux: every process left in `group` is a zombie. Elsewhere: false.
    fn only_zombies(group: libc::pid_t) -> bool {
        let Ok(entries) = std::fs::read_dir("/proc") else {
            return false;
        };
        entries.flatten().all(|entry| {
            let Ok(stat) = std::fs::read_to_string(entry.path().join("stat")) else {
                return true;
            };
            let Some((_, rest)) = stat.rsplit_once(')') else {
                return true;
            };
            let fields: Vec<&str> = rest.split_whitespace().collect();
            let in_group = fields.get(2).and_then(|pgrp| pgrp.parse().ok()) == Some(group);
            !in_group || fields.first() == Some(&"Z")
        })
    }
}

#[cfg(all(test, windows))]
mod windows_tests {
    use super::*;
    use std::os::windows::io::AsRawHandle;

    /// Closing the job kills the process in it and the one it started.
    #[test]
    fn closing_the_job_kills_its_processes() {
        let mut leader = std::process::Command::new("cmd")
            .args([
                "/C",
                "start /B ping -n 120 127.0.0.1 >NUL & ping -n 120 127.0.0.1 >NUL",
            ])
            .spawn()
            .unwrap();
        let job = KillOnCloseJob::assign(leader.as_raw_handle(), Some("ax-test-job-1")).unwrap();
        // This test process is not in the job; the leader is.
        assert!(!in_named_job("ax-test-job-1"));
        std::thread::sleep(std::time::Duration::from_millis(500));
        drop(job);
        let started = std::time::Instant::now();
        let status = leader.wait().unwrap();
        // The leader would ping for about 2 minutes; it ends within seconds
        // only because the job killed it. Its exit code says nothing: a
        // process ended by a kill-on-close job exits with 0 on the
        // windows-latest runner.
        let elapsed = started.elapsed();
        assert!(
            elapsed < std::time::Duration::from_secs(10),
            "the leader ran on for {elapsed:?} ({status:?})"
        );
    }
}
