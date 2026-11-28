//! Terminal setup: ANSI colors on Windows, NO_COLOR / force-color support.
//!
//! Every styled string in ax-cli goes through [`Tint`], which writes ANSI
//! escapes only while colors are on. Colors are decided per stream: stdout
//! output is colored only when stdout is a terminal, stderr output only when
//! stderr is, and [`Tint`] (whose strings may go to either) only when both are.

use std::fmt::Display;
use std::io::IsTerminal;
use std::sync::atomic::{AtomicBool, Ordering};

/// Whether [`Tint`] writes escapes. Off until [`init`] decides otherwise.
static TINT: AtomicBool = AtomicBool::new(false);

/// Enable ANSI colors and VT processing where supported.
pub fn init() {
    #[cfg(windows)]
    {
        enable_windows_vt();
    }
    let (stdout, stderr) = decide(
        &Env::read(),
        std::io::stdout().is_terminal(),
        std::io::stderr().is_terminal(),
    );
    console::set_colors_enabled(stdout);
    console::set_colors_enabled_stderr(stderr);
    apply(stdout && stderr);
}

/// Switch [`Tint`] styling on or off for the whole process.
pub fn apply(enabled: bool) {
    TINT.store(enabled, Ordering::Relaxed);
}

/// The color settings from the environment.
#[derive(Debug, Default)]
struct Env {
    /// `AX_FORCE_COLOR`, `CLICOLOR_FORCE=1` or `FORCE_COLOR=1`.
    force: bool,
    /// `NO_COLOR` is set, or `FORCE_COLOR=0`.
    no_color: bool,
}

impl Env {
    fn read() -> Self {
        Env {
            force: force_color(),
            no_color: std::env::var_os("NO_COLOR").is_some()
                || matches!(std::env::var("FORCE_COLOR").as_deref(), Ok("0")),
        }
    }
}

/// Colors for (stdout, stderr).
fn decide(env: &Env, stdout_tty: bool, stderr_tty: bool) -> (bool, bool) {
    if env.force {
        return (true, true);
    }
    if env.no_color {
        return (false, false);
    }
    (stdout_tty, stderr_tty)
}

/// Whether output on stdout (clap help, tables) should use ANSI colors.
pub fn colors_enabled() -> bool {
    decide(&Env::read(), std::io::stdout().is_terminal(), false).0
}

/// ANSI styling that is written only while colors are on (see [`apply`]).
pub trait Tint: Display {
    fn bold(&self) -> String {
        paint(self, "1", "22")
    }
    fn dimmed(&self) -> String {
        paint(self, "2", "22")
    }
    fn red(&self) -> String {
        paint(self, "31", "39")
    }
    fn green(&self) -> String {
        paint(self, "32", "39")
    }
    fn yellow(&self) -> String {
        paint(self, "33", "39")
    }
    fn magenta(&self) -> String {
        paint(self, "35", "39")
    }
    fn cyan(&self) -> String {
        paint(self, "36", "39")
    }
    fn white(&self) -> String {
        paint(self, "37", "39")
    }
    fn bright_black(&self) -> String {
        paint(self, "90", "39")
    }
}

impl<T: Display + ?Sized> Tint for T {}

fn paint<T: Display + ?Sized>(text: &T, on: &str, off: &str) -> String {
    if TINT.load(Ordering::Relaxed) {
        format!("\x1b[{on}m{text}\x1b[{off}m")
    } else {
        text.to_string()
    }
}

pub fn configure_clap(cmd: &mut clap::Command) {
    let env = Env::read();
    // clap writes help to stdout and errors to stderr; Auto checks each one.
    let choice = if env.force {
        clap::ColorChoice::Always
    } else if env.no_color {
        clap::ColorChoice::Never
    } else {
        clap::ColorChoice::Auto
    };
    *cmd = cmd.clone().color(choice);
}

fn force_color() -> bool {
    env_is_truthy("AX_FORCE_COLOR")
        || matches!(std::env::var("CLICOLOR_FORCE").as_deref(), Ok("1"))
        || matches!(
            std::env::var("FORCE_COLOR").as_deref(),
            Ok("1") | Ok("true") | Ok("yes")
        )
}

fn env_is_truthy(name: &str) -> bool {
    matches!(
        std::env::var(name).as_deref(),
        Ok("1") | Ok("true") | Ok("yes")
    )
}

#[cfg(windows)]
fn enable_windows_vt() {
    use std::os::windows::io::AsRawHandle;

    const ENABLE_VIRTUAL_TERMINAL_PROCESSING: u32 = 0x0004;

    unsafe {
        let stdout = std::io::stdout().as_raw_handle() as *mut std::ffi::c_void;
        let stderr = std::io::stderr().as_raw_handle() as *mut std::ffi::c_void;
        for handle in [stdout, stderr] {
            let mut mode: u32 = 0;
            if windows_sys::Win32::System::Console::GetConsoleMode(handle, &mut mode) != 0 {
                let _ = windows_sys::Win32::System::Console::SetConsoleMode(
                    handle,
                    mode | ENABLE_VIRTUAL_TERMINAL_PROCESSING,
                );
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn disabled_colors_write_no_escape_sequences() {
        apply(false);
        for line in [
            crate::ui::style::ok_line("done"),
            crate::ui::style::warn_line("careful"),
            crate::ui::style::kv_line("key", "value"),
            crate::ui::style::accent("name"),
        ] {
            assert!(!line.contains('\x1b'), "{line:?}");
        }
    }

    #[test]
    fn a_redirected_stream_gets_no_colors() {
        let plain = Env::default();
        // Only stderr is a terminal: stdout output is redirected.
        assert_eq!(decide(&plain, false, true), (false, true));
        assert_eq!(decide(&plain, true, false), (true, false));
        assert_eq!(decide(&plain, true, true), (true, true));
        let no_color = Env {
            no_color: true,
            ..Env::default()
        };
        assert_eq!(decide(&no_color, true, true), (false, false));
        let forced = Env {
            force: true,
            ..Env::default()
        };
        assert_eq!(decide(&forced, false, false), (true, true));
    }
}
