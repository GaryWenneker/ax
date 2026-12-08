//! Reader for the old comma-separated batch format.

use crate::pipeline::{self, Order};
use crate::util;

/// Converts `sku,quantity,unit_price_cents` lines to the pipe format and
/// runs the normal pipeline on them.
pub fn import_legacy_csv(text: &str) -> Result<Vec<Order>, String> {
    let converted: Vec<String> = text
        .lines()
        .filter(|l| !util::is_blank(l))
        .map(|l| util::trim_fields(l, ',').join("|"))
        .collect();
    pipeline::process_batch(&converted.join("\n"))
}
