//! Adds tax to a net amount.

use crate::{config, util};

/// Net plus tax, in cents. The tax part is rounded half to even, so a
/// fraction of a cent is no longer dropped.
pub fn apply_tax(net_cents: u64) -> u64 {
    net_cents + util::round_half_even(net_cents * config::tax_rate(), 10_000)
}
