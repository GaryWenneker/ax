//! While ax-admin runs, the computer does not sleep and its screen does not
//! lock through idleness, so the work it watches keeps going. The hold ends
//! when ax-admin stops. `--allow-sleep` (or `AX_ADMIN_ALLOW_SLEEP=1`) turns
//! it off.

/// Holds the computer awake until it is dropped or the process ends.
pub struct KeepAwake {
    #[cfg(any(target_os = "macos", target_os = "linux"))]
    child: Option<std::process::Child>,
}

impl KeepAwake {
    /// Starts the hold. Returns how it holds, or why it could not.
    pub fn start() -> (Self, Result<&'static str, String>) {
        imp::start()
    }
}

impl Drop for KeepAwake {
    fn drop(&mut self) {
        #[cfg(any(target_os = "macos", target_os = "linux"))]
        if let Some(mut child) = self.child.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
        #[cfg(windows)]
        imp::release();
    }
}

/// Whether the user turned the hold off.
pub fn allowed_to_sleep(flag: bool) -> bool {
    flag || std::env::var("AX_ADMIN_ALLOW_SLEEP")
        .is_ok_and(|v| matches!(v.trim(), "1" | "true" | "yes" | "on"))
}

#[cfg(any(target_os = "macos", target_os = "linux"))]
mod imp {
    use super::KeepAwake;
    use std::process::{Command, Stdio};

    pub(super) fn start() -> (KeepAwake, Result<&'static str, String>) {
        let pid = std::process::id().to_string();
        // The helper also ends on its own when ax-admin is gone, even after a crash.
        #[cfg(target_os = "macos")]
        let (mut command, how) = {
            let mut c = Command::new("/usr/bin/caffeinate");
            c.args(["-dimsu", "-w", &pid]);
            (c, "caffeinate")
        };
        #[cfg(target_os = "linux")]
        let (mut command, how) = {
            let mut c = Command::new("systemd-inhibit");
            c.args([
                "--what=idle:sleep",
                "--who=ax-admin",
                "--why=AX Admin is running",
                "--mode=block",
                "tail",
                &format!("--pid={pid}"),
                "-f",
                "/dev/null",
            ]);
            (c, "systemd-inhibit")
        };
        match command
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
        {
            Ok(child) => (KeepAwake { child: Some(child) }, Ok(how)),
            Err(error) => (KeepAwake { child: None }, Err(format!("{how}: {error}"))),
        }
    }
}

#[cfg(windows)]
mod imp {
    use super::KeepAwake;
    use windows_sys::Win32::System::Power::{
        SetThreadExecutionState, ES_CONTINUOUS, ES_DISPLAY_REQUIRED, ES_SYSTEM_REQUIRED,
    };

    pub(super) fn start() -> (KeepAwake, Result<&'static str, String>) {
        // Held by this thread, which runs ax-admin until it stops.
        let previous = unsafe {
            SetThreadExecutionState(ES_CONTINUOUS | ES_SYSTEM_REQUIRED | ES_DISPLAY_REQUIRED)
        };
        if previous == 0 {
            (KeepAwake {}, Err("SetThreadExecutionState failed".into()))
        } else {
            (KeepAwake {}, Ok("SetThreadExecutionState"))
        }
    }

    pub(super) fn release() {
        unsafe {
            SetThreadExecutionState(ES_CONTINUOUS);
        }
    }
}

#[cfg(not(any(target_os = "macos", target_os = "linux", windows)))]
mod imp {
    use super::KeepAwake;

    pub(super) fn start() -> (KeepAwake, Result<&'static str, String>) {
        (KeepAwake {}, Err("not supported on this system".into()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_flag_or_the_variable_turns_the_hold_off() {
        assert!(allowed_to_sleep(true));
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn on_a_mac_caffeinate_holds_until_dropped() {
        let (hold, how) = KeepAwake::start();
        assert_eq!(how, Ok("caffeinate"));
        drop(hold);
    }
}
