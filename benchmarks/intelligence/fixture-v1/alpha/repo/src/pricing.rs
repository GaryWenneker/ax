//! Prices a record: discount first, then tax.

use crate::parser::Record;
use crate::{discount, tax};

/// Total in cents for one record.
pub fn compute_total(record: &Record) -> u64 {
    let gross = record.unit_price_cents * u64::from(record.quantity);
    let net = discount::apply_discount(gross);
    tax::apply_tax(net)
}
