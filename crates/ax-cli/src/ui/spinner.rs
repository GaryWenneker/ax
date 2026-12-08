//! Indeterminate spinners for long-running CLI actions.
//!
//! The spinner draws on stderr only when stderr is a terminal (indicatif hides it
//! otherwise), so agents and pipes never see it. It shows a verb from
//! [`SPINNER_VERBS`], what ax is doing and the elapsed time:
//!
//! ```text
//! ⠹ Percolating… exploring "turn lifecycle" 3s
//! ```
//!
//! The verb changes every few seconds while the action runs. `AX_NO_SPINNER=1`
//! switches spinners off.

use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use indicatif::{ProgressBar, ProgressStyle};

use super::glyphs::glyphs;
use super::spinner_verbs::SPINNER_VERBS;

/// How long one verb stays before the next one.
const VERB_EVERY: Duration = Duration::from_secs(4);

/// Spinner shown while an async operation runs; clears on drop.
pub struct SpinnerGuard {
    pb: Option<ProgressBar>,
}

impl SpinnerGuard {
    pub fn new(message: impl Into<String>, quiet: bool) -> Self {
        if quiet || spinners_disabled() {
            return Self { pb: None };
        }

        let g = glyphs();
        let tick_strings: Vec<String> = g.spinner_ticks.iter().map(|s| s.to_string()).collect();
        let tick_refs: Vec<&str> = tick_strings.iter().map(|s| s.as_str()).collect();

        let mut style = ProgressStyle::with_template(
            "{spinner:.green} {prefix:.bold}… {msg:.dim} {elapsed:.dim}",
        )
        .unwrap();
        if !tick_refs.is_empty() {
            style = style.tick_strings(&tick_refs);
        }
        // Built in one go, so the first frame already has its verb and detail.
        let pb = ProgressBar::new_spinner()
            .with_style(style)
            .with_prefix(spinner_verb(seed()))
            .with_message(detail(&message.into()));
        pb.enable_steady_tick(Duration::from_millis(80));
        rotate_verbs(pb.clone());

        Self { pb: Some(pb) }
    }

    #[allow(dead_code)]
    pub fn set_message(&self, message: impl AsRef<str>) {
        if let Some(pb) = &self.pb {
            pb.set_message(detail(message.as_ref()));
        }
    }
}

impl Drop for SpinnerGuard {
    fn drop(&mut self) {
        if let Some(pb) = self.pb.take() {
            pb.finish_and_clear();
        }
    }
}

fn spinners_disabled() -> bool {
    matches!(
        std::env::var("AX_NO_SPINNER")
            .ok()
            .as_deref()
            .map(str::trim),
        Some("1" | "true" | "yes" | "on")
    )
}

/// A per-call seed without a random-number dependency: the clock, the process and
/// a counter, so two spinners in one process do not start on the same verb.
fn seed() -> u64 {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos() as u64)
        .unwrap_or(0);
    let mixed = nanos
        ^ (u64::from(std::process::id()) << 32)
        ^ NEXT.fetch_add(0x9E37_79B9_7F4A_7C15, Ordering::Relaxed);
    // splitmix64 finalizer: spreads nearby seeds over the whole list.
    let mut z = mixed.wrapping_add(0x9E37_79B9_7F4A_7C15);
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

/// A verb for a new spinner or progress bar.
pub(crate) fn random_verb() -> &'static str {
    spinner_verb(seed())
}

/// The verb for `seed`.
pub(crate) fn spinner_verb(seed: u64) -> &'static str {
    SPINNER_VERBS[(seed % SPINNER_VERBS.len() as u64) as usize]
}

/// What the action does, without the trailing "..." the verb already carries,
/// and starting lowercase so it reads after the verb.
fn detail(message: &str) -> String {
    let trimmed = message
        .trim()
        .trim_end_matches('…')
        .trim_end_matches("...")
        .trim_end();
    let mut chars = trimmed.chars();
    match chars.next() {
        Some(first) if chars.clone().next().is_some_and(char::is_lowercase) => {
            first.to_lowercase().chain(chars).collect()
        }
        Some(first) => std::iter::once(first).chain(chars).collect(),
        None => String::new(),
    }
}

/// Swap the verb every [`VERB_EVERY`] until the spinner is finished.
pub(crate) fn rotate_verbs(pb: ProgressBar) {
    if pb.is_hidden() {
        return;
    }
    let _ = std::thread::Builder::new()
        .name("ax-spinner-verbs".into())
        .spawn(move || {
            let step = Duration::from_millis(100);
            let mut waited = Duration::ZERO;
            while !pb.is_finished() {
                std::thread::sleep(step);
                waited += step;
                if waited >= VERB_EVERY {
                    waited = Duration::ZERO;
                    pb.set_prefix(spinner_verb(seed()));
                }
            }
        });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_seed_names_a_listed_verb() {
        for s in [0, 1, 185, 186, u64::MAX, seed(), seed()] {
            assert!(SPINNER_VERBS.contains(&spinner_verb(s)));
        }
        assert_eq!(SPINNER_VERBS.len(), 186);
        assert!(!SPINNER_VERBS.contains(&"Clauding"));
    }

    #[test]
    fn seeds_spread_over_the_list() {
        let verbs: std::collections::HashSet<_> = (0..200).map(|_| spinner_verb(seed())).collect();
        assert!(verbs.len() > 50, "only {} distinct verbs", verbs.len());
    }

    #[test]
    fn the_detail_reads_after_the_verb() {
        assert_eq!(detail("Exploring \"x\"..."), "exploring \"x\"");
        assert_eq!(
            detail("Resolving latest release…"),
            "resolving latest release"
        );
        assert_eq!(detail("OKF bundle"), "OKF bundle");
        assert_eq!(detail(""), "");
    }
}
