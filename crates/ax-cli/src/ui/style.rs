//! Styled line helpers for CLI messages.

use super::glyphs::glyphs;
use super::paint::{on_stderr, Paint};

pub fn ok_line(msg: impl AsRef<str>) -> String {
    format!("{} {}", glyphs().ok.green().bold(), msg.as_ref())
}

/// Errors are printed to stderr, so the style follows that stream.
pub fn err_line(msg: impl AsRef<str>) -> String {
    on_stderr(|| format!("{} {}", glyphs().err.red().bold(), msg.as_ref()))
}

pub fn warn_line(msg: impl AsRef<str>) -> String {
    format!("{} {}", glyphs().warn.yellow().bold(), msg.as_ref())
}

pub fn info_line(msg: impl AsRef<str>) -> String {
    format!("{} {}", glyphs().info.brand().bold(), msg.as_ref())
}

pub fn dim(msg: impl AsRef<str>) -> String {
    msg.as_ref().dimmed().to_string()
}

pub fn bold(msg: impl AsRef<str>) -> String {
    msg.as_ref().bold().to_string()
}

pub fn accent(msg: impl AsRef<str>) -> String {
    msg.as_ref().brand().bold().to_string()
}

pub fn kv_line(label: impl AsRef<str>, value: impl AsRef<str>) -> String {
    format!(
        "{} {}",
        format!("{}:", label.as_ref()).dimmed(),
        value.as_ref().bold()
    )
}
