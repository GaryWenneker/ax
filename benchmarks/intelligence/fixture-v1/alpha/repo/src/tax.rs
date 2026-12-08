//! Adds tax to a net amount.

use crate::config;

/// Net plus tax, in cents. The tax part is truncated to whole cents.
pub fn apply_tax(net_cents: u64) -> u64 {
    net_cents + net_cents * config::tax_rate() / 10_000
}
