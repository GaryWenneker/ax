//! ANSI styling that follows the stream it is written to.
//!
//! `"text".green()` renders the escape codes only when color is on for the
//! stream being written: stdout by default, stderr inside [`on_stderr`].
//! Piped or redirected output therefore stays plain text.

use std::fmt;
use std::sync::atomic::{AtomicBool, Ordering};

static STDOUT_COLOR: AtomicBool = AtomicBool::new(false);
static STDERR_COLOR: AtomicBool = AtomicBool::new(false);
static TARGET_STDERR: AtomicBool = AtomicBool::new(false);

/// Set by `terminal::init`, once per process.
pub fn set_enabled(stdout: bool, stderr: bool) {
    STDOUT_COLOR.store(stdout, Ordering::Relaxed);
    STDERR_COLOR.store(stderr, Ordering::Relaxed);
}

fn enabled() -> bool {
    if TARGET_STDERR.load(Ordering::Relaxed) {
        STDERR_COLOR.load(Ordering::Relaxed)
    } else {
        STDOUT_COLOR.load(Ordering::Relaxed)
    }
}

/// Build text that goes to stderr: styles follow stderr inside `build`.
pub fn on_stderr<T>(build: impl FnOnce() -> T) -> T {
    let previous = TARGET_STDERR.swap(true, Ordering::Relaxed);
    let out = build();
    TARGET_STDERR.store(previous, Ordering::Relaxed);
    out
}

/// Text with one style. Styles nest: `"ax".green().bold()`.
pub struct Painted {
    text: String,
    open: &'static str,
    close: &'static str,
}

impl fmt::Display for Painted {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if enabled() {
            write!(f, "{}{}{}", self.open, self.text, self.close)
        } else {
            f.write_str(&self.text)
        }
    }
}

const FG_RESET: &str = "\x1b[39m";
const WEIGHT_RESET: &str = "\x1b[22m";

pub trait Paint: fmt::Display {
    fn paint(&self, open: &'static str, close: &'static str) -> Painted {
        Painted {
            text: self.to_string(),
            open,
            close,
        }
    }
    fn red(&self) -> Painted {
        self.paint("\x1b[31m", FG_RESET)
    }
    fn green(&self) -> Painted {
        self.paint("\x1b[32m", FG_RESET)
    }
    fn yellow(&self) -> Painted {
        self.paint("\x1b[33m", FG_RESET)
    }
    fn magenta(&self) -> Painted {
        self.paint("\x1b[35m", FG_RESET)
    }
    fn cyan(&self) -> Painted {
        self.paint("\x1b[36m", FG_RESET)
    }
    fn white(&self) -> Painted {
        self.paint("\x1b[37m", FG_RESET)
    }
    fn bright_black(&self) -> Painted {
        self.paint("\x1b[90m", FG_RESET)
    }
    /// The ax brand green (`#A2F50F`), as close as the terminal can show it.
    fn brand(&self) -> Painted {
        self.paint(brand_code(), FG_RESET)
    }
    fn bold(&self) -> Painted {
        self.paint("\x1b[1m", WEIGHT_RESET)
    }
    fn dimmed(&self) -> Painted {
        self.paint("\x1b[2m", WEIGHT_RESET)
    }
}

impl<T: fmt::Display + ?Sized> Paint for T {}

fn brand_code() -> &'static str {
    use std::sync::OnceLock;
    static CODE: OnceLock<&'static str> = OnceLock::new();
    CODE.get_or_init(|| {
        brand_code_for(
            std::env::var("COLORTERM").ok().as_deref(),
            std::env::var("TERM").ok().as_deref(),
            std::env::var("COLORFGBG").ok().as_deref(),
        )
    })
}

/// Bright lime is unreadable on a light background, so a terminal that reports
/// one (`COLORFGBG`) gets its own themed green instead.
fn brand_code_for(colorterm: Option<&str>, term: Option<&str>, fgbg: Option<&str>) -> &'static str {
    let light_background = fgbg
        .and_then(|v| v.rsplit(';').next())
        .and_then(|bg| bg.parse::<u8>().ok())
        .is_some_and(|bg| bg == 7 || bg == 15);
    if light_background {
        return "\x1b[32m";
    }
    if matches!(colorterm, Some("truecolor") | Some("24bit")) {
        return "\x1b[38;2;162;245;15m";
    }
    if term.is_some_and(|t| t.contains("256color")) {
        return "\x1b[38;5;118m";
    }
    "\x1b[92m"
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn brand_color_follows_terminal_capability() {
        assert_eq!(
            brand_code_for(Some("truecolor"), Some("xterm-256color"), None),
            "\x1b[38;2;162;245;15m"
        );
        assert_eq!(
            brand_code_for(None, Some("xterm-256color"), None),
            "\x1b[38;5;118m"
        );
        assert_eq!(brand_code_for(None, Some("xterm"), None), "\x1b[92m");
        assert_eq!(brand_code_for(None, None, None), "\x1b[92m");
    }

    #[test]
    fn light_background_gets_the_themed_green() {
        assert_eq!(
            brand_code_for(Some("truecolor"), Some("xterm-256color"), Some("0;15")),
            "\x1b[32m"
        );
        assert_eq!(
            brand_code_for(Some("truecolor"), None, Some("15;0")),
            "\x1b[38;2;162;245;15m"
        );
    }

    // One test owns the process-wide flags, so parallel tests cannot race on them.
    #[test]
    fn styles_follow_the_stream_they_are_written_to() {
        set_enabled(false, true);
        assert_eq!("ax".green().bold().to_string(), "ax");
        assert_eq!(
            on_stderr(|| "ax".green().bold().to_string()),
            "\x1b[1m\x1b[32max\x1b[39m\x1b[22m"
        );
        assert_eq!(
            "ax".red().to_string(),
            "ax",
            "target resets after on_stderr"
        );

        set_enabled(true, false);
        assert_eq!("ax".red().to_string(), "\x1b[31max\x1b[39m");
        assert_eq!(on_stderr(|| "ax".red().to_string()), "ax");
        set_enabled(false, false);
    }
}
