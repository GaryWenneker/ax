//! ax-admin's own diagnostic log.
//!
//! It goes to this process's standard error and nowhere else. ax-admin has no
//! dependency on AX's storage crates, so a diagnostic line can never reach AX's
//! activity log, call log or usage database (a test in `tests/isolation.rs`
//! keeps it that way).
//!
//! The default level is WARN: failures and errors only. Verbose output is
//! switched on explicitly for troubleshooting, with `--verbose` or with an
//! `AX_ADMIN_LOG` filter such as `AX_ADMIN_LOG=ax_admin=trace`.

use tracing_subscriber::EnvFilter;

/// Environment variable with a `tracing` filter for ax-admin's diagnostics.
pub const LOG_ENV: &str = "AX_ADMIN_LOG";
/// WARN and ERROR only.
pub const DEFAULT_FILTER: &str = "warn";
/// `--verbose`: ax-admin's own debug lines, other crates still at WARN.
pub const VERBOSE_FILTER: &str = "warn,ax_admin=debug";

/// The filter to use: an `AX_ADMIN_LOG` value wins, then `--verbose`, then WARN.
pub fn filter(verbose: bool, env: Option<&str>) -> String {
    match env.map(str::trim).filter(|value| !value.is_empty()) {
        Some(value) => value.to_owned(),
        None if verbose => VERBOSE_FILTER.to_owned(),
        None => DEFAULT_FILTER.to_owned(),
    }
}

/// Starts the diagnostic log on standard error. A filter that does not parse
/// falls back to WARN and says so.
pub fn init(verbose: bool) {
    let spec = filter(verbose, std::env::var(LOG_ENV).ok().as_deref());
    let (env_filter, invalid) = match EnvFilter::try_new(&spec) {
        Ok(f) => (f, false),
        Err(_) => (EnvFilter::new(DEFAULT_FILTER), true),
    };
    let _ = tracing_subscriber::fmt()
        .with_env_filter(env_filter)
        .with_writer(std::io::stderr)
        .try_init();
    if invalid {
        tracing::warn!("{LOG_ENV}={spec:?} is not a valid filter; logging WARN and ERROR");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn warn_and_error_by_default() {
        assert_eq!(filter(false, None), "warn");
        assert_eq!(filter(false, Some("  ")), "warn");
    }

    #[test]
    fn verbose_only_when_asked() {
        assert_eq!(filter(true, None), VERBOSE_FILTER);
        assert_eq!(filter(false, Some("ax_admin=trace")), "ax_admin=trace");
        assert_eq!(filter(true, Some("error")), "error");
    }

    #[test]
    fn every_filter_parses() {
        for spec in [DEFAULT_FILTER, VERBOSE_FILTER] {
            assert!(EnvFilter::try_new(spec).is_ok(), "{spec}");
        }
    }
}
