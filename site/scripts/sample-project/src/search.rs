use crate::ledger::{total, Entry};
use crate::money::Cents;

/// Find the entries of one invoice, ordered by recorded amount.
pub fn find_by_invoice(entries: Vec<Entry>, invoice: u64) -> Vec<Entry> {
    let mut found: Vec<Entry> = entries.into_iter().filter(|entry| entry.invoice == invoice).collect();
    found.sort_by_key(|entry| entry.amount.0);
    found
}

pub fn recorded_amount(entries: &[Entry]) -> Cents { total(entries) }
