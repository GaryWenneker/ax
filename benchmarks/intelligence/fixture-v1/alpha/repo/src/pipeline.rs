//! The batch pipeline: parse, check, price, store.

use crate::parser::{self, Record};
use crate::{config, pricing, store, validate};

/// A priced order.
#[derive(Debug, Clone)]
pub struct Order {
    pub record: Record,
    pub total_cents: u64,
}

/// Processes every non-blank line of a batch file.
pub fn process_batch(text: &str) -> Result<Vec<Order>, String> {
    let mut orders = Vec::new();
    for (n, line) in text.lines().filter(|l| !l.trim().is_empty()).enumerate() {
        if n >= config::batch_size() {
            return Err(format!("batch exceeds {} records", config::batch_size()));
        }
        let record = parser::parse_record(line)?;
        validate::check_record(&record)?;
        let total_cents = pricing::compute_total(&record);
        let order = Order {
            record,
            total_cents,
        };
        store::save_order(&order)?;
        orders.push(order);
    }
    Ok(orders)
}
