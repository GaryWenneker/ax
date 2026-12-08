//! Parses one batch line into a record.

use crate::util;

/// One order line of a batch file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Record {
    pub sku: String,
    pub quantity: u32,
    pub unit_price_cents: u64,
}

/// Parses `sku|quantity|unit_price_cents`.
pub fn parse_record(line: &str) -> Result<Record, String> {
    let fields = util::trim_fields(line, '|');
    if fields.len() != 3 {
        return Err(format!("expected 3 fields, got {}", fields.len()));
    }
    let quantity = fields[1]
        .parse::<u32>()
        .map_err(|err| format!("quantity: {err}"))?;
    let unit_price_cents = fields[2]
        .parse::<u64>()
        .map_err(|err| format!("price: {err}"))?;
    Ok(Record {
        sku: fields[0].clone(),
        quantity,
        unit_price_cents,
    })
}
