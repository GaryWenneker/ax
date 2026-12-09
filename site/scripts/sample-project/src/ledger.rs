use crate::money::Cents;

/// The ledger is append-only: a correction is a new row.
pub struct Entry { pub invoice: u64, pub amount: Cents }

pub fn record_payment(invoice: u64, amount: Cents) -> u64 {
    let entry = Entry { invoice, amount };
    append(entry)
}

pub fn correct(invoice: u64, amount: Cents) -> u64 {
    record_payment(invoice, amount)
}

fn append(entry: Entry) -> u64 { entry.invoice }

pub fn total(entries: &[Entry]) -> Cents {
    Cents(entries.iter().map(|entry| entry.amount.0).sum())
}
