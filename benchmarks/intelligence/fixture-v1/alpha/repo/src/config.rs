//! Runtime settings. Several modules read these values.

/// Tax rate in basis points (2100 = 21%).
pub const TAX_RATE_BP: u64 = 2100;

/// Tax rate in basis points.
pub fn tax_rate() -> u64 {
    TAX_RATE_BP
}

/// Largest quantity a single record may order.
pub fn max_quantity() -> u32 {
    400
}

/// Most records one batch may hold.
pub fn batch_size() -> usize {
    250
}

/// Attempts `retry::with_retry` makes before it gives up.
pub fn retry_limit() -> u32 {
    5
}

/// Discount tiers: (minimum gross in cents, discount in basis points).
/// The highest tier whose minimum is reached applies.
pub fn discount_tiers() -> &'static [(u64, u64)] {
    &[(10_000, 200), (50_000, 500)]
}
