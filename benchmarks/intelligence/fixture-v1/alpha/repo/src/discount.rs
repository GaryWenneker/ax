//! Volume discount.

use crate::{config, util};

/// Gross minus the discount of the highest tier reached, in cents.
pub fn apply_discount(gross_cents: u64) -> u64 {
    let mut rate_bp = 0;
    for &(minimum, tier_bp) in config::discount_tiers() {
        if gross_cents >= minimum {
            rate_bp = tier_bp;
        }
    }
    gross_cents - util::round_half_even(gross_cents * rate_bp, 10_000)
}
