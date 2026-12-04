//! Styled terminal output: glyphs, colors, and progress spinners.

mod banner;
mod glyphs;
pub mod install_log;
mod paint;
mod progress;
mod spinner;
mod spinner_verbs;
mod style;
mod terminal;
mod update_notice;

pub use banner::print_banner;
pub use paint::Paint;
pub use progress::{
    finish_progress_bar, format_duration_ms, index_progress_bar, index_progress_callback,
};
pub use spinner::SpinnerGuard;
pub use style::{accent, dim, err_line, info_line, kv_line, ok_line, warn_line};
pub use terminal::{configure_clap, init as init_terminal};
pub use update_notice::print_update_notice;
