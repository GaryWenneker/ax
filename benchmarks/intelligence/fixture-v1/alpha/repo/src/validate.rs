//! Checks a parsed record before it is priced.

use crate::parser::Record;
use crate::{config, util};

/// Rejects a blank SKU, a zero quantity and a quantity above the limit.
pub fn check_record(record: &Record) -> Result<(), String> {
    if util::is_blank(&record.sku) {
        return Err("blank sku".into());
    }
    if record.quantity == 0 {
        return Err(format!("{}: zero quantity", record.sku));
    }
    if record.quantity > config::max_quantity() {
        return Err(format!(
            "{}: quantity {} above limit {}",
            record.sku,
            record.quantity,
            config::max_quantity()
        ));
    }
    Ok(())
}
