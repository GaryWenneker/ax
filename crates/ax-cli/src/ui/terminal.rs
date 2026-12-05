//! Terminal setup: ANSI colors on Windows, NO_COLOR / force-color support.

use std::io::IsTerminal;

/// Enable ANSI colors and VT processing where supported.
pub fn init() {
    #[cfg(windows)]
    {
        enable_windows_vt();
    }

    let stdout = stream_colors(color_policy(), std::io::stdout().is_terminal());
    let stderr = stream_colors(color_policy(), std::io::stderr().is_terminal());
    super::paint::set_enabled(stdout, stderr);
    console::set_colors_enabled(stdout);
    console::set_colors_enabled_stderr(stderr);
}

/// What the environment asks for, before looking at the streams.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum ColorPolicy {
    Always,
    Never,
    /// Color a stream only when it is a terminal.
    Auto,
}

fn color_policy() -> ColorPolicy {
    if force_color() {
        return ColorPolicy::Always;
    }
    if std::env::var("NO_COLOR").is_ok()
        || matches!(std::env::var("FORCE_COLOR").as_deref(), Ok("0"))
    {
        return ColorPolicy::Never;
    }
    ColorPolicy::Auto
}

/// Each stream decides for itself: `ax status | less` keeps stdout plain even
/// though stderr is still the terminal.
fn stream_colors(policy: ColorPolicy, is_terminal: bool) -> bool {
    match policy {
        ColorPolicy::Always => true,
        ColorPolicy::Never => false,
        ColorPolicy::Auto => is_terminal,
    }
}

pub fn configure_clap(cmd: &mut clap::Command) {
    // `Auto` lets clap check the stream it writes to: help goes to stdout,
    // errors to stderr.
    let choice = match color_policy() {
        ColorPolicy::Always => clap::ColorChoice::Always,
        ColorPolicy::Never => clap::ColorChoice::Never,
        ColorPolicy::Auto => clap::ColorChoice::Auto,
    };
    let mut configured = cmd.clone().color(choice);
    if super::banner::banner_enabled() {
        let banner = super::banner::render_banner(env!("CARGO_PKG_VERSION"));
        configured = configured.before_help(banner.trim_end().to_string());
    }
    *cmd = configured;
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
    fn auto_colors_only_a_terminal_stream() {
        assert!(stream_colors(ColorPolicy::Auto, true));
        assert!(!stream_colors(ColorPolicy::Auto, false));
    }

    #[test]
    fn forced_and_disabled_ignore_the_stream() {
        assert!(stream_colors(ColorPolicy::Always, false));
        assert!(!stream_colors(ColorPolicy::Never, true));
    }
}
