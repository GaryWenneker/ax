//! One-line batch summary.

use crate::pipeline::Order;
use crate::{config, pricing};

/// `N orders, total T cents, tax R bp`. Re-prices each record as a check.
pub fn summarize(orders: &[Order]) -> String {
    let total: u64 = orders.iter().map(|o| pricing::compute_total(&o.record)).sum();
    format!(
        "{} orders, total {} cents, tax {} bp",
        orders.len(),
        total,
        config::tax_rate()
    )
}
