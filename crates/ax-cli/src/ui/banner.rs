//! The ax logo for the terminal: the mark from `assets/logo.svg` in four rows.

use super::glyphs::supports_unicode;
use super::paint::Paint;

/// The mark, row by row: (letterforms, accent). The accent is the brand-green
/// stroke at the top right.
const MARK: [(&str, &str); 4] = [
    ("       ## ####   ", "####"),
    ("     ###### #### ", "##"),
    ("   ####  #### ####", ""),
    (" ####      #### ####", ""),
];

const MARK_WIDTH: usize = 21;

/// The logo is decoration: only on a terminal, and never with `AX_NO_BANNER`.
pub fn banner_enabled() -> bool {
    use std::io::IsTerminal;
    std::io::stdout().is_terminal() && !banner_disabled_by_env()
}

fn banner_disabled_by_env() -> bool {
    matches!(
        std::env::var("AX_NO_BANNER").as_deref(),
        Ok("1") | Ok("true") | Ok("yes")
    )
}

/// The mark with the name, version and tagline beside it. Ends with a newline.
pub fn render_banner(version: &str) -> String {
    render_banner_with(version, supports_unicode())
}

fn render_banner_with(version: &str, unicode: bool) -> String {
    let side = [
        String::new(),
        format!("{} {}", "ax".brand().bold(), version.dimmed()),
        "Structured context for AI agents".to_string(),
        "https://getax.wenneker.io".dimmed().to_string(),
    ];
    let mut out = String::new();
    for ((letters, accent), side) in MARK.iter().zip(side) {
        let used = letters.len() + accent.len();
        let block = |s: &str| {
            if unicode {
                s.replace('#', "\u{2588}")
            } else {
                s.to_string()
            }
        };
        let accent = if accent.is_empty() {
            String::new()
        } else {
            block(accent).brand().to_string()
        };
        let line = format!(
            "{}{accent}{}   {}",
            block(letters).bold(),
            " ".repeat(MARK_WIDTH - used),
            side
        );
        out.push_str(line.trim_end());
        out.push('\n');
    }
    out
}

/// Print the banner to stdout when it is a terminal. Returns whether it printed.
pub fn print_banner(version: &str) -> bool {
    if !banner_enabled() {
        return false;
    }
    println!();
    print!("{}", render_banner(version));
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mark_rows_fit_the_declared_width() {
        for (letters, accent) in MARK {
            assert!(letters.len() + accent.len() <= MARK_WIDTH);
        }
    }

    #[test]
    fn ascii_banner_has_no_block_glyphs_and_names_the_version() {
        let text = render_banner_with("1.2.3", false);
        assert!(!text.contains('\u{2588}'));
        assert!(text.contains("1.2.3"));
        assert_eq!(text.lines().count(), 4);
        assert!(text.lines().all(|l| l == l.trim_end()));
    }

    #[test]
    fn unicode_banner_uses_block_glyphs() {
        let text = render_banner_with("1.2.3", true);
        assert!(text.contains('\u{2588}'));
        assert!(!text.contains('#'));
    }
}
