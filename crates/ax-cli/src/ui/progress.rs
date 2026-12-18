//! indicatif progress bars with glyph-aware spinners and colors.

use std::sync::{Arc, Mutex};

use super::paint::Paint;

use ax_types::{IndexPhase, IndexProgress};
use indicatif::{ProgressBar, ProgressDrawTarget, ProgressStyle};

use super::glyphs::glyphs;

pub fn index_progress_bar(quiet: bool) -> Option<Arc<Mutex<ProgressState>>> {
    if quiet {
        return None;
    }
    // A bar draws nothing when stderr is not a terminal (CI, an agent's shell,
    // a pipe), so a long run would print nothing at all: plain lines instead.
    if !std::io::IsTerminal::is_terminal(&std::io::stderr()) {
        return Some(Arc::new(Mutex::new(ProgressState {
            pb: ProgressBar::hidden(),
            last_phase: None,
            plain: Some(PlainProgress::new(std::time::Instant::now())),
        })));
    }

    let pb = ProgressBar::new(0);
    pb.set_draw_target(ProgressDrawTarget::stderr());
    let g = glyphs();
    let tick_strings: Vec<String> = g.spinner_ticks.iter().map(|s| s.to_string()).collect();
    let tick_refs: Vec<&str> = tick_strings.iter().map(|s| s.as_str()).collect();
    let progress_chars = format!("{}{}", g.bar_filled, g.bar_empty);

    let mut style = ProgressStyle::with_template(
        "{spinner:.green} {prefix:.bold}… [{bar:40.green/black}] {percent:>3}% {pos}/{len} {elapsed_precise} {msg:.dim}",
    )
    .unwrap()
    .progress_chars(&progress_chars);
    if !tick_refs.is_empty() {
        style = style.tick_strings(&tick_refs);
    }
    pb.set_style(style);
    pb.set_prefix(super::spinner::random_verb());
    pb.enable_steady_tick(std::time::Duration::from_millis(80));
    super::spinner::rotate_verbs(pb.clone());

    Some(Arc::new(Mutex::new(ProgressState {
        pb,
        last_phase: None,
        plain: None,
    })))
}

pub struct ProgressState {
    pb: ProgressBar,
    last_phase: Option<IndexPhase>,
    /// Set when stderr is not a terminal: progress as plain lines.
    plain: Option<PlainProgress>,
}

/// How often a plain-line run repeats the count of a long phase.
const PLAIN_EVERY: std::time::Duration = std::time::Duration::from_secs(10);

/// Progress as plain lines for a stderr that is not a terminal: one line per
/// phase, one per finalize stage, and the count of a long phase every
/// [`PLAIN_EVERY`], each with the time since the start.
struct PlainProgress {
    started: std::time::Instant,
    last_line: std::time::Instant,
    phase: Option<IndexPhase>,
    stage: Option<String>,
}

impl PlainProgress {
    fn new(now: std::time::Instant) -> Self {
        Self {
            started: now,
            last_line: now,
            phase: None,
            stage: None,
        }
    }

    /// The lines `p` adds at `now`.
    fn lines(&mut self, p: &IndexProgress, now: std::time::Instant) -> Vec<String> {
        let at = format_duration_ms(now.duration_since(self.started).as_millis() as u64);
        let mut out = Vec::new();
        if self.phase != Some(p.phase) {
            self.phase = Some(p.phase);
            self.stage = None;
            out.push(format!("ax: {} [{at}]", plain_heading(p.phase)));
        }
        if p.phase == IndexPhase::Optimizing {
            // Finalize reports each stage by name: the stage a stalled run is in.
            if let Some(stage) = p.file_path.as_deref() {
                if self.stage.as_deref() != Some(stage) {
                    self.stage = Some(stage.to_string());
                    out.push(format!("ax: finalize: {stage} [{at}]"));
                }
            }
        } else if out.is_empty() && now.duration_since(self.last_line) >= PLAIN_EVERY {
            let count = if p.total > 0 {
                format!("{}/{}", p.current, p.total)
            } else {
                p.current.to_string()
            };
            out.push(format!("ax: {} {count} [{at}]", phase_verb(p.phase)));
        }
        if !out.is_empty() {
            self.last_line = now;
        }
        out
    }
}

fn plain_heading(phase: IndexPhase) -> &'static str {
    match phase {
        IndexPhase::Scanning => "scanning project for changes",
        IndexPhase::Parsing => "parsing source files",
        IndexPhase::Extracting => "writing index to database",
        IndexPhase::Resolving => "resolving cross-references",
        IndexPhase::Optimizing => "finalizing the index",
    }
}

pub fn index_progress_callback(
    state: Arc<Mutex<ProgressState>>,
) -> Box<dyn FnMut(IndexProgress) + Send> {
    Box::new(move |p: IndexProgress| {
        if let Ok(mut guard) = state.lock() {
            if let Some(plain) = guard.plain.as_mut() {
                for line in plain.lines(&p, std::time::Instant::now()) {
                    eprintln!("{line}");
                }
                return;
            }
            if guard.last_phase != Some(p.phase) {
                guard.last_phase = Some(p.phase);
                // The steady tick redraws the bar line; suspend it so the
                // heading lands above the bar instead of being overwritten.
                let heading = phase_heading_text(&p);
                guard.pb.suspend(|| eprint!("\n{heading}"));
            }

            if p.total > 0 {
                guard.pb.set_length(p.total as u64);
            }
            guard.pb.set_position(p.current as u64);

            let label = phase_verb(p.phase);
            let msg = match p.file_path.as_deref() {
                Some(f) if p.phase != IndexPhase::Resolving || p.current > 0 => {
                    format!("{label} {}", truncate_path(f, 56))
                }
                _ => label.to_string(),
            };
            guard.pb.set_message(msg);
        }
    })
}

pub fn finish_progress_bar(state: Option<Arc<Mutex<ProgressState>>>) {
    if let Some(state) = state {
        if let Ok(guard) = state.lock() {
            guard.pb.finish_and_clear();
            if guard.plain.is_none() {
                eprintln!();
            }
        }
    }
}

pub fn format_duration_ms(ms: u64) -> String {
    if ms < 1000 {
        return format!("{ms}ms");
    }
    let secs = ms as f64 / 1000.0;
    if secs < 60.0 {
        return format!("{secs:.1}s");
    }
    let mins = ms / 1000 / 60;
    let sec = (ms / 1000) % 60;
    if mins < 60 {
        return format!("{mins}m {sec}s");
    }
    let hrs = mins / 60;
    let min = mins % 60;
    format!("{hrs}h {min}m")
}

/// The line printed when a new phase starts, ending in a newline.
fn phase_heading_text(p: &IndexProgress) -> String {
    let mut text = format!("  {}", phase_heading(p.phase));
    if let Some(ref path) = p.file_path {
        if p.phase == IndexPhase::Resolving && p.current == 0 {
            text.push_str(&format!(" {}", path.dimmed()));
        }
    }
    text.push('\n');
    text
}

fn phase_heading(phase: IndexPhase) -> String {
    match phase {
        IndexPhase::Scanning => "Scanning project for changes…".cyan().bold().to_string(),
        IndexPhase::Parsing => "Parsing source files (parallel)…".cyan().bold().to_string(),
        IndexPhase::Extracting => "Writing index to database…".cyan().bold().to_string(),
        IndexPhase::Resolving => "Resolving cross-references…".cyan().bold().to_string(),
        IndexPhase::Optimizing => "Optimizing database…".cyan().bold().to_string(),
    }
}

fn phase_verb(phase: IndexPhase) -> &'static str {
    match phase {
        IndexPhase::Scanning => "scanning",
        IndexPhase::Parsing => "parsing",
        IndexPhase::Extracting => "indexing",
        IndexPhase::Resolving => "resolving",
        IndexPhase::Optimizing => "optimizing",
    }
}

fn truncate_path(path: &str, max: usize) -> String {
    if path.chars().count() <= max {
        return path.to_string();
    }
    let tail: String = path
        .chars()
        .rev()
        .take(max.saturating_sub(1))
        .collect::<String>()
        .chars()
        .rev()
        .collect();
    format!("…{tail}")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn progress(phase: IndexPhase, current: u32, file_path: Option<&str>) -> IndexProgress {
        IndexProgress {
            phase,
            current,
            total: 10,
            file_path: file_path.map(str::to_string),
        }
    }

    #[test]
    fn without_a_terminal_progress_is_plain_lines() {
        let start = std::time::Instant::now();
        let at = |secs: u64| start + std::time::Duration::from_secs(secs);
        let mut plain = PlainProgress::new(start);
        let parse = |current| IndexProgress {
            phase: IndexPhase::Parsing,
            current,
            total: 100,
            file_path: Some("src/a.rs".into()),
        };
        assert_eq!(
            plain.lines(&parse(0), at(0)),
            vec!["ax: parsing source files [0ms]".to_string()]
        );
        // Quiet until the count is due.
        assert!(plain.lines(&parse(5), at(3)).is_empty());
        assert_eq!(
            plain.lines(&parse(40), at(11)),
            vec!["ax: parsing 40/100 [11.0s]".to_string()]
        );
        let stage = |label: &str| IndexProgress {
            phase: IndexPhase::Optimizing,
            current: 0,
            total: 0,
            file_path: Some(label.into()),
        };
        assert_eq!(
            plain.lines(&stage("markdown docs"), at(12)),
            vec![
                "ax: finalizing the index [12.0s]".to_string(),
                "ax: finalize: markdown docs [12.0s]".to_string()
            ]
        );
        assert!(plain.lines(&stage("markdown docs"), at(13)).is_empty());
        assert_eq!(
            plain.lines(&stage("contracts"), at(14)),
            vec!["ax: finalize: contracts [14.0s]".to_string()]
        );
        for line in plain.lines(&stage("graph episodes"), at(15)) {
            assert!(!line.contains('\u{1b}'), "no color codes: {line:?}");
        }
    }

    /// The bar redraws its own line, so a heading must be whole lines that
    /// indicatif prints above it.
    #[test]
    fn phase_headings_are_whole_lines() {
        for p in [
            progress(IndexPhase::Parsing, 0, None),
            progress(IndexPhase::Parsing, 3, Some("src/main.rs")),
            progress(IndexPhase::Resolving, 0, Some("4 files")),
        ] {
            let text = phase_heading_text(&p);
            assert!(text.ends_with('\n'), "{text:?}");
            assert!(!text.starts_with('\n'), "{text:?}");
            assert!(text.contains(&phase_heading(p.phase)), "{text:?}");
        }
        assert!(
            phase_heading_text(&progress(IndexPhase::Resolving, 0, Some("4 files")))
                .contains("4 files")
        );
    }
}
